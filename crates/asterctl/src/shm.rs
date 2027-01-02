// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: Copyright (c) 2025 Markus Zehnder

//! Shared-memory sensor sources (`HwBridge.exe --shm-global` / `aster-sysinfo
//! --shm` -> shared regions).
//!
//! [`SharedMemoryProvider`] polls both producer slots and merges new sensor
//! values into the same `HashMap<String, String>` the file slurper fills, so
//! rendering and panel configs are unaffected. New data is detected via each
//! producer's sequence number ([`SharedStatsRegion::read_if_changed`] checks
//! it before copying the payload, so an idle poll allocates nothing);
//! timestamps are used to warn about stale data (e.g. a producer frozen after
//! sleep/resume).
//!
//! Windows has two regions:
//! - `aster-sysinfo` (slot 1) uses the per-session `AOOSTAR_HW_STATS` region
//!   (`SharedStatsRegion::open_named`, create-or-open as before);
//! - HwBridge (slot 0) is now launched by the LocalSystem `aoostar-helper`
//!   service (session 0) and writes the service-owned global mapping
//!   `Global\AOOSTAR_HW_STATS_SC` (`HELPER_REGION_NAME`). `asterctl` opens
//!   that mapping read-only (`open_existing_named`) so it never creates it
//!   or changes its DACL; when the helper service is not installed/running
//!   the HwBridge slot is simply unavailable and the other sources (sysinfo,
//!   sensor files) keep working.
//!
//! On Linux both slots live in the single `AOOSTAR_HW_STATS` POSIX shm object
//! as before.

#[cfg(windows)]
use aster_hwstats::HELPER_REGION_NAME;
use aster_hwstats::{Error, Producer, REGION_NAME, SharedStatsRegion, SlotUpdate, parse_key_value};
use log::{debug, info, warn};
use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

/// The producers whose slots this provider reads.
const PRODUCERS: [Producer; 2] = [Producer::HwBridge, Producer::SysInfo];

/// Warn when a producer's timestamp is older than this. Covers the largest
/// allowed refresh interval (30 s) plus margin.
const STALE_AFTER_MS: u64 = 60_000;

fn producer_index(producer: Producer) -> usize {
    match producer {
        Producer::HwBridge => 0,
        Producer::SysInfo => 1,
    }
}

fn producer_name(producer: Producer) -> &'static str {
    match producer {
        Producer::HwBridge => "HwBridge",
        Producer::SysInfo => "aster-sysinfo",
    }
}

#[cfg(windows)]
fn region_name(producer: Producer) -> &'static str {
    match producer {
        Producer::HwBridge => HELPER_REGION_NAME,
        Producer::SysInfo => REGION_NAME,
    }
}

#[cfg(not(windows))]
fn region_name(_producer: Producer) -> &'static str {
    REGION_NAME
}

fn open_region(producer: Producer) -> Result<SharedStatsRegion, Error> {
    #[cfg(windows)]
    {
        match producer {
            // Service-owned global mapping: read-only, never create it.
            Producer::HwBridge => SharedStatsRegion::open_existing_named(HELPER_REGION_NAME),
            // Per-session user region shared with aster-sysinfo.
            Producer::SysInfo => SharedStatsRegion::open_named(REGION_NAME),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = producer;
        SharedStatsRegion::open_named(REGION_NAME)
    }
}

/// A poll-based reader for the HwBridge and SysInfo slots of the shared
/// memory region(s).
pub struct SharedMemoryProvider {
    regions: [Option<SharedStatsRegion>; 2],
    /// Sequence of the last snapshot merged per producer (`None`: nothing
    /// read yet, so the next read always copies).
    last_sequences: [Option<u64>; 2],
    /// Writer timestamp of that snapshot. It only changes together with the
    /// sequence, so it stays valid for the stale check while the slot is
    /// unchanged.
    last_timestamps: [Option<u64>; 2],
    open_failed_logged: [bool; 2],
    empty_logged: [bool; 2],
    stale_warned: [bool; 2],
}

impl SharedMemoryProvider {
    /// Creates a provider; the regions are opened lazily on the first
    /// [`update`](Self::update) call (and retried until available).
    pub fn new() -> Self {
        Self {
            regions: [None, None],
            last_sequences: [None; 2],
            last_timestamps: [None; 2],
            open_failed_logged: [false; 2],
            empty_logged: [false; 2],
            stale_warned: [false; 2],
        }
    }

    /// Polls the shared region(s) and merges new values into `values`.
    ///
    /// Safe to call on every render iteration: it is a no-op unless a
    /// producer bumped its sequence since the last call.
    pub fn update(&mut self, values: &mut HashMap<String, String>) {
        for producer in PRODUCERS {
            let idx = producer_index(producer);
            if self.regions[idx].is_none() {
                match open_region(producer) {
                    Ok(region) => {
                        self.regions[idx] = Some(region);
                        info!(
                            "Connected to shared memory sensor region '{}' for {}",
                            region_name(producer),
                            producer_name(producer)
                        );
                    }
                    Err(e) => {
                        if !self.open_failed_logged[idx] {
                            info!(
                                "Shared memory sensor region '{}' for {} not available: {e}",
                                region_name(producer),
                                producer_name(producer)
                            );
                            self.open_failed_logged[idx] = true;
                        }
                        continue;
                    }
                }
            }

            let region = self.regions[idx]
                .as_ref()
                .expect("region initialized above");
            match region.read_if_changed(producer, self.last_sequences[idx]) {
                Ok(SlotUpdate::Changed(snapshot)) => {
                    debug!(
                        "Shared memory sensors updated ({} slot, sequence {}): {} payload bytes",
                        producer_name(producer),
                        snapshot.sequence,
                        snapshot.payload.len()
                    );
                    for (key, value) in parse_key_value(&snapshot.payload) {
                        values.insert(key, value);
                    }
                    self.last_sequences[idx] = Some(snapshot.sequence);
                    self.last_timestamps[idx] = Some(snapshot.timestamp_ms);
                    self.empty_logged[idx] = false;
                }
                Ok(SlotUpdate::Unchanged) => {}
                Ok(SlotUpdate::Empty) => {
                    if !self.empty_logged[idx] {
                        info!(
                            "Shared memory sensor slot not written by {} yet",
                            producer_name(producer)
                        );
                        self.empty_logged[idx] = true;
                    }
                    continue;
                }
                Err(Error::Contended) => {
                    // The producer was mid-write for every retry: routine
                    // at high poll rates; the next poll picks it up.
                    debug!(
                        "Shared memory sensors busy ({} slot), retrying next poll",
                        producer_name(producer)
                    );
                    continue;
                }
                Err(e) => {
                    warn!(
                        "Failed to read shared memory sensors ({}): {e}",
                        producer_name(producer)
                    );
                    continue;
                }
            }
            let Some(timestamp_ms) = self.last_timestamps[idx] else {
                continue;
            };

            // Stale detection: producers update their timestamp on every
            // write, so an old timestamp means they stopped (e.g. after
            // resume).
            let now_ms = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0);
            let age_ms = now_ms.saturating_sub(timestamp_ms);
            if age_ms > STALE_AFTER_MS {
                if !self.stale_warned[idx] {
                    warn!(
                        "Shared memory sensors are stale ({} slot): last update {age_ms}ms ago (sequence {}) — producer may be stuck",
                        producer_name(producer),
                        self.last_sequences[idx].unwrap_or_default()
                    );
                    self.stale_warned[idx] = true;
                }
            } else if self.stale_warned[idx] {
                info!(
                    "Shared memory sensors are fresh again ({} slot)",
                    producer_name(producer)
                );
                self.stale_warned[idx] = false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn producer_names_and_indices_are_stable() {
        assert_eq!(producer_index(Producer::HwBridge), 0);
        assert_eq!(producer_index(Producer::SysInfo), 1);
        assert_eq!(producer_name(Producer::HwBridge), "HwBridge");
        assert_eq!(producer_name(Producer::SysInfo), "aster-sysinfo");
        #[cfg(windows)]
        assert_eq!(region_name(Producer::HwBridge), HELPER_REGION_NAME);
        #[cfg(windows)]
        assert_eq!(region_name(Producer::SysInfo), REGION_NAME);
        #[cfg(not(windows))]
        {
            assert_eq!(region_name(Producer::HwBridge), REGION_NAME);
            assert_eq!(region_name(Producer::SysInfo), REGION_NAME);
        }
    }

    #[test]
    fn provider_starts_with_no_open_regions() {
        let provider = SharedMemoryProvider::new();
        assert!(provider.regions.iter().all(Option::is_none));
        assert!(provider.last_sequences.iter().all(Option::is_none));
    }
}
