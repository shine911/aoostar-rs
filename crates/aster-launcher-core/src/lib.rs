// SPDX-License-Identifier: MIT OR Apache-2.0

//! Core logic shared by the existing `aster-launcher` tray binary and the
//! upcoming Tauri control-panel app: configuration, child process
//! supervision, LCD display state, power handling, and the shared
//! launcher actions (refresh/theme/display changes).
//!
//! The narrow platform FFI modules (`device.rs`, `display.rs`, `job.rs`,
//! `power.rs`) opt out of the crate-wide `unsafe_code` deny individually.

#![forbid(non_ascii_idents)]
#![deny(unsafe_code)]

pub mod actions;
pub mod config;
pub mod device;
pub mod display;
pub mod job;
pub mod logging;
pub mod paths;
pub mod power;
pub mod process;
