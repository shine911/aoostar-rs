// SPDX-License-Identifier: MIT OR Apache-2.0

//! Embedded single-file payload and build-time/dist fallback loading.
//!
//! `build.rs` writes the zip passed via `ASTER_SETUP_PAYLOAD` into
//! `$OUT_DIR/payload.zip` (empty when unset); it is embedded with
//! `include_bytes!`. Development builds without an embedded payload fall back
//! to an adjacent `payload.zip` or an adjacent `dist\` folder.

use crate::fsutil;
use crate::manifest::{MANIFEST_FILE_NAME, MANIFEST_PRODUCT};
use crate::paths::{resolve_relative, validate_relative_entry};
use std::collections::HashMap;
use std::fs;
use std::io::{self, Cursor, Write};
use std::path::{Path, PathBuf};
use zip::ZipArchive;

/// Payload bytes embedded at build time; empty when built without
/// `ASTER_SETUP_PAYLOAD`.
pub static EMBEDDED_PAYLOAD: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/payload.zip"));

/// Maximum accepted entries / uncompressed payload size (zip-bomb guard).
pub const MAX_PAYLOAD_ENTRIES: usize = 4096;
pub const MAX_PAYLOAD_UNCOMPRESSED_BYTES: u64 = 512 * 1024 * 1024;

/// Files that must exist in every payload before any destination is touched.
pub const REQUIRED_PAYLOAD_FILES: &[&str] = &[
    "aster-launcher.exe",
    "bin/aster-helper.exe",
    "bin/asterctl.exe",
    "bin/aster-sysinfo.exe",
    "uninstall.exe",
    "hwbridge/HwBridge.exe",
    "hwbridge/HwBridge.exe.config",
    "hwbridge/lib/LibreHardwareMonitorLib.dll",
    "cfg/Monitor3.json",
    "fonts/DejaVuSans.ttf",
    "launcher.default.toml",
];

/// Top-level entries that must never be shipped in a payload (mutable state,
/// installer binaries or manifest markers).
pub const PROHIBITED_TOP_LEVEL: &[&str] = &[
    "launcher.toml",
    "logs",
    MANIFEST_FILE_NAME,
    "aster-setup.exe",
    "aster-uninstall.exe",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PayloadEntry {
    pub is_dir: bool,
}

#[derive(Debug, Clone)]
pub struct PayloadInfo {
    pub entries: HashMap<String, PayloadEntry>,
    pub total_uncompressed: u64,
}

impl PayloadInfo {
    pub fn file_count(&self) -> usize {
        self.entries.values().filter(|entry| !entry.is_dir).count()
    }

    pub fn contains_file(&self, path: &str) -> bool {
        self.entries.get(path).is_some_and(|entry| !entry.is_dir)
    }
}

#[derive(Debug)]
pub enum PayloadSource {
    Zip(Vec<u8>),
    Directory(PathBuf),
}

impl PayloadSource {
    /// Loads the payload: embedded bytes first, then `payload.zip` next to the
    /// executable, then `dist\` next to the executable. Returns a clear error
    /// if none is available.
    pub fn load(exe_dir: &Path) -> Result<Self, String> {
        if !EMBEDDED_PAYLOAD.is_empty() {
            return Ok(PayloadSource::Zip(EMBEDDED_PAYLOAD.to_vec()));
        }
        let adjacent_zip = exe_dir.join("payload.zip");
        if adjacent_zip.is_file() {
            let bytes = fs::read(&adjacent_zip).map_err(|err| {
                format!(
                    "cannot read adjacent payload {}: {err}",
                    adjacent_zip.display()
                )
            })?;
            return Ok(PayloadSource::Zip(bytes));
        }
        let adjacent_dist = exe_dir.join("dist");
        if adjacent_dist.is_dir() {
            return Ok(PayloadSource::Directory(adjacent_dist));
        }
        Err(format!(
            "AOOSTAR LCD setup payload is missing: this installer was built without an embedded payload and neither {} nor {} exists. Build it with windows\\build-setup.ps1 (sets ASTER_SETUP_PAYLOAD) or place payload.zip / dist next to the executable.",
            adjacent_zip.display(),
            adjacent_dist.display()
        ))
    }

    pub fn validate(&self) -> Result<PayloadInfo, String> {
        match self {
            PayloadSource::Zip(bytes) => validate_zip(bytes),
            PayloadSource::Directory(dir) => validate_directory(dir),
        }
    }

    /// Extracts a validated payload into a fresh empty staging directory.
    pub fn extract_into(&self, staging: &Path) -> Result<(), String> {
        fsutil::assert_no_reparse_components(staging)?;
        let meta = fs::symlink_metadata(staging).map_err(|err| {
            format!(
                "{}: cannot inspect staging directory: {err}",
                staging.display()
            )
        })?;
        if !meta.is_dir() {
            return Err(format!(
                "staging path is not a directory: {}",
                staging.display()
            ));
        }
        match self {
            PayloadSource::Zip(bytes) => extract_zip(bytes, staging),
            PayloadSource::Directory(dir) => {
                let info = validate_directory(dir)?;
                extract_directory(&info, dir, staging)
            }
        }
    }
}

fn check_prohibited(canonical: &str) -> Result<(), String> {
    let lower = canonical.to_ascii_lowercase();
    for prohibited in PROHIBITED_TOP_LEVEL {
        if lower == *prohibited {
            return Err(format!(
                "payload must not contain prohibited entry {canonical:?}"
            ));
        }
        if lower.starts_with(&format!("{prohibited}/")) {
            return Err(format!(
                "payload must not contain prohibited path {canonical:?}"
            ));
        }
    }
    if lower == "launcher.toml" || lower.starts_with("logs/") {
        return Err(format!(
            "payload must not contain mutable state {canonical:?}"
        ));
    }
    if lower == MANIFEST_PRODUCT || lower.starts_with(&format!("{MANIFEST_PRODUCT}/")) {
        // Not prohibited per se; keep explicit manifest marker only.
    }
    Ok(())
}

fn record_entry(
    entries: &mut HashMap<String, PayloadEntry>,
    canonical: String,
    is_dir: bool,
) -> Result<(), String> {
    if canonical == MANIFEST_FILE_NAME {
        return Err(format!(
            "payload must not contain the install manifest marker {MANIFEST_FILE_NAME}"
        ));
    }
    if let Some(existing) = entries.get(&canonical) {
        if existing.is_dir != is_dir {
            return Err(format!(
                "payload path {canonical:?} is both a file and a directory"
            ));
        }
        return Err(format!("payload contains duplicate entry {canonical:?}"));
    }
    entries.insert(canonical, PayloadEntry { is_dir });
    Ok(())
}

fn validate_required(entries: &HashMap<String, PayloadEntry>) -> Result<(), String> {
    for required in REQUIRED_PAYLOAD_FILES {
        match entries.get(*required) {
            Some(entry) if !entry.is_dir => {}
            _ => {
                return Err(format!(
                    "payload is incomplete: required file {required:?} is missing"
                ));
            }
        }
    }
    Ok(())
}

/// Validates every zip entry before extraction: path-safe relative names, no
/// symlinks/special files, no prohibited entries, bounded count/size and all
/// required files present.
pub fn validate_zip(bytes: &[u8]) -> Result<PayloadInfo, String> {
    if bytes.is_empty() {
        return Err("embedded installer payload is empty".to_string());
    }
    let mut archive = ZipArchive::new(Cursor::new(bytes))
        .map_err(|err| format!("installer payload is not a valid zip archive: {err}"))?;
    if archive.len() == 0 {
        return Err("installer payload zip is empty".to_string());
    }
    if archive.len() > MAX_PAYLOAD_ENTRIES {
        return Err(format!(
            "installer payload has too many entries ({} > {MAX_PAYLOAD_ENTRIES})",
            archive.len()
        ));
    }
    let mut entries: HashMap<String, PayloadEntry> = HashMap::new();
    let mut total: u64 = 0;
    for index in 0..archive.len() {
        let file = archive
            .by_index(index)
            .map_err(|err| format!("cannot read payload entry {index}: {err}"))?;
        let raw_name = file.name().to_string();
        let trimmed = raw_name.trim_end_matches('/');
        if trimmed.is_empty() {
            return Err(format!("payload entry {index} has an empty name"));
        }
        let canonical = validate_relative_entry(trimmed)
            .map_err(|err| format!("unsafe payload entry {raw_name:?}: {err}"))?;
        if file.is_symlink() {
            return Err(format!(
                "payload entry {raw_name:?} is a symlink (not allowed)"
            ));
        }
        if let Some(mode) = file.unix_mode() {
            let kind = mode & 0o170000;
            if kind != 0 && kind != 0o100000 && kind != 0o040000 {
                return Err(format!(
                    "payload entry {raw_name:?} has unsupported file type 0o{kind:o}"
                ));
            }
            if kind == 0o040000 && !file.is_dir() && !raw_name.ends_with('/') {
                return Err(format!(
                    "payload entry {raw_name:?} has a directory mode but is not a directory"
                ));
            }
        }
        let is_dir = file.is_dir() || raw_name.ends_with('/');
        if !is_dir && !file.is_file() {
            return Err(format!(
                "payload entry {raw_name:?} is neither a regular file nor a directory"
            ));
        }
        if !is_dir {
            total = total
                .checked_add(file.size())
                .ok_or_else(|| "payload uncompressed size overflow".to_string())?;
            if total > MAX_PAYLOAD_UNCOMPRESSED_BYTES {
                return Err(format!(
                    "payload uncompressed size exceeds {MAX_PAYLOAD_UNCOMPRESSED_BYTES} bytes"
                ));
            }
        }
        check_prohibited(&canonical)?;
        record_entry(&mut entries, canonical, is_dir)?;
    }
    // Verify no file path is used as a parent directory of another entry.
    for (path, entry) in &entries {
        if entry.is_dir {
            continue;
        }
        let prefix = format!("{path}/");
        if entries.keys().any(|other| other.starts_with(&prefix)) {
            return Err(format!(
                "payload entry {path:?} is a file used as a directory prefix"
            ));
        }
    }
    validate_required(&entries)?;
    Ok(PayloadInfo {
        entries,
        total_uncompressed: total,
    })
}

/// Validates an adjacent `dist\` fallback directory like a payload zip.
pub fn validate_directory(dir: &Path) -> Result<PayloadInfo, String> {
    let items = fsutil::inspect_tree(dir)?;
    if items.len() - 1 > MAX_PAYLOAD_ENTRIES {
        return Err(format!(
            "payload directory has too many entries ({} > {MAX_PAYLOAD_ENTRIES})",
            items.len() - 1
        ));
    }
    let mut entries: HashMap<String, PayloadEntry> = HashMap::new();
    let mut total: u64 = 0;
    for item in items.iter().skip(1) {
        let canonical = validate_relative_entry(&item.rel)?;
        check_prohibited(&canonical)?;
        if !item.is_dir {
            let meta = fs::symlink_metadata(&item.path)
                .map_err(|err| format!("{}: cannot inspect: {err}", item.path.display()))?;
            total = total
                .checked_add(meta.len())
                .ok_or_else(|| "payload size overflow".to_string())?;
            if total > MAX_PAYLOAD_UNCOMPRESSED_BYTES {
                return Err(format!(
                    "payload size exceeds {MAX_PAYLOAD_UNCOMPRESSED_BYTES} bytes"
                ));
            }
        }
        record_entry(&mut entries, canonical, item.is_dir)?;
    }
    validate_required(&entries)?;
    Ok(PayloadInfo {
        entries,
        total_uncompressed: total,
    })
}

fn verify_staging_root(staging: &Path) -> Result<(), String> {
    fsutil::assert_no_reparse_components(staging)?;
    let meta = fs::symlink_metadata(staging).map_err(|err| {
        format!(
            "{}: cannot inspect staging directory: {err}",
            staging.display()
        )
    })?;
    if fsutil::metadata_is_reparse(&meta) {
        return Err(format!(
            "{} is a symlink, junction or other reparse point",
            staging.display()
        ));
    }
    if !meta.is_dir() {
        return Err(format!(
            "staging path is not a directory: {}",
            staging.display()
        ));
    }
    Ok(())
}

fn extract_zip(bytes: &[u8], staging: &Path) -> Result<(), String> {
    let info = validate_zip(bytes)?;
    verify_staging_root(staging)?;
    // Create explicit directory entries (shallow to deep; missing ancestors
    // are created safely by create_staging_dir). Files then create any
    // still-missing parent chain component by component, so extraction does
    // not depend on zip entry order or on explicit directory entries at all.
    let mut dirs: Vec<&String> = info
        .entries
        .iter()
        .filter(|(_, entry)| entry.is_dir)
        .map(|(path, _)| path)
        .collect();
    dirs.sort_by(|a, b| {
        a.matches('/')
            .count()
            .cmp(&b.matches('/').count())
            .then_with(|| a.cmp(b))
    });
    for dir in dirs {
        create_staging_dir(staging, dir)?;
    }
    let mut archive = ZipArchive::new(Cursor::new(bytes))
        .map_err(|err| format!("installer payload is not a valid zip archive: {err}"))?;
    let mut files: Vec<(String, usize)> = Vec::new();
    for index in 0..archive.len() {
        let file = archive
            .by_index(index)
            .map_err(|err| format!("cannot read payload entry {index}: {err}"))?;
        let raw_name = file.name().to_string();
        let trimmed = raw_name.trim_end_matches('/');
        let canonical = validate_relative_entry(trimmed)?;
        let is_dir = file.is_dir() || raw_name.ends_with('/');
        if !is_dir {
            files.push((canonical, index));
        }
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    for (canonical, index) in files {
        let target = resolve_relative(staging, &canonical)?;
        if let Some((parent_rel, _)) = canonical.rsplit_once('/') {
            fsutil::ensure_dir_below(staging, parent_rel)?;
        }
        if fs::symlink_metadata(&target).is_ok() {
            return Err(format!(
                "payload entry {canonical:?} already exists in staging"
            ));
        }
        let mut source = archive
            .by_index(index)
            .map_err(|err| format!("cannot read payload entry {canonical:?}: {err}"))?;
        let expected = source.size();
        let mut out = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
            .map_err(|err| format!("cannot create {}: {err}", target.display()))?;
        let copied = io::copy(&mut source, &mut out).map_err(|err| {
            format!(
                "cannot extract {canonical:?} to {}: {err}",
                target.display()
            )
        })?;
        out.flush()
            .map_err(|err| format!("cannot flush {}: {err}", target.display()))?;
        if copied != expected {
            return Err(format!(
                "payload entry {canonical:?} extracted {copied} bytes, expected {expected}"
            ));
        }
    }
    Ok(())
}

fn create_staging_dir(staging: &Path, canonical: &str) -> Result<(), String> {
    fsutil::ensure_dir_below(staging, canonical)
}

fn extract_directory(info: &PayloadInfo, source: &Path, staging: &Path) -> Result<(), String> {
    verify_staging_root(staging)?;
    let mut dirs: Vec<&String> = info
        .entries
        .iter()
        .filter(|(_, entry)| entry.is_dir)
        .map(|(path, _)| path)
        .collect();
    dirs.sort_by(|a, b| {
        a.matches('/')
            .count()
            .cmp(&b.matches('/').count())
            .then_with(|| a.cmp(b))
    });
    for dir in dirs {
        create_staging_dir(staging, dir)?;
    }
    let mut files: Vec<&String> = info
        .entries
        .iter()
        .filter(|(_, entry)| !entry.is_dir)
        .map(|(path, _)| path)
        .collect();
    files.sort();
    for canonical in files {
        if let Some((parent_rel, _)) = canonical.rsplit_once('/') {
            fsutil::ensure_dir_below(staging, parent_rel)?;
        }
        let src = resolve_relative(source, canonical)?;
        let dst = resolve_relative(staging, canonical)?;
        if fs::symlink_metadata(&dst).is_ok() {
            return Err(format!(
                "payload entry {canonical:?} already exists in staging"
            ));
        }
        let mut input =
            fs::File::open(&src).map_err(|err| format!("cannot open {}: {err}", src.display()))?;
        let mut output = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&dst)
            .map_err(|err| format!("cannot create {}: {err}", dst.display()))?;
        io::copy(&mut input, &mut output)
            .map_err(|err| format!("cannot copy {canonical:?} to staging: {err}"))?;
    }
    Ok(())
}

/// Lists all extracted entries (files and directories, slash-separated) in a
/// staging tree, rejecting reparse points.
pub fn list_staged_entries(staging: &Path) -> Result<Vec<String>, String> {
    let items = fsutil::inspect_tree(staging)?;
    let mut entries: Vec<String> = items.into_iter().skip(1).map(|item| item.rel).collect();
    entries.sort();
    Ok(entries)
}

/// Reads a single payload file for tests (never used to extract).
#[cfg(test)]
pub fn build_test_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut cursor);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, data) in files {
            writer.start_file(*name, options).unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap();
    }
    cursor.into_inner()
}

/// Reads a zip entry name list (test helper).
#[cfg(test)]
pub fn read_zip_names(bytes: &[u8]) -> Vec<String> {
    let mut archive = ZipArchive::new(Cursor::new(bytes)).unwrap();
    (0..archive.len())
        .map(|index| archive.by_index(index).unwrap().name().to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn required_payload_files() -> Vec<(&'static str, &'static [u8])> {
        let mut files: Vec<(&'static str, &'static [u8])> = REQUIRED_PAYLOAD_FILES
            .iter()
            .map(|name| (*name, b"data".as_slice()))
            .collect();
        files.push(("install.ps1", b"# script".as_slice()));
        files.push(("hwbridge/NOTICE.md", b"notice".as_slice()));
        files.push(("cfg/sensors/.keep", b"".as_slice()));
        files
    }

    enum TestEntry<'a> {
        File(&'a str, &'a [u8]),
        Dir(&'a str),
    }

    fn build_test_zip_mixed(entries: &[TestEntry<'_>]) -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            for entry in entries {
                match entry {
                    TestEntry::File(name, data) => {
                        writer.start_file(*name, options).unwrap();
                        writer.write_all(data).unwrap();
                    }
                    TestEntry::Dir(name) => {
                        writer.add_directory(*name, options).unwrap();
                    }
                }
            }
            writer.finish().unwrap();
        }
        cursor.into_inner()
    }

    #[test]
    fn valid_payload_zip_is_validated_and_extracted() {
        let files = required_payload_files();
        let zip = build_test_zip(&files);
        let info = validate_zip(&zip).unwrap();
        assert!(info.contains_file("aster-launcher.exe"));
        assert_eq!(info.file_count(), files.len());
        let temp = tempfile::tempdir().unwrap();
        let staging = temp.path().join("staging");
        fs::create_dir(&staging).unwrap();
        extract_zip(&zip, &staging).unwrap();
        assert_eq!(
            fs::read(staging.join("bin/aster-helper.exe")).unwrap(),
            b"data"
        );
        assert_eq!(fs::read(staging.join("uninstall.exe")).unwrap(), b"data");
        let entries = list_staged_entries(&staging).unwrap();
        assert!(entries.contains(&"bin".to_string()));
        assert!(entries.contains(&"bin/aster-helper.exe".to_string()));
        assert!(entries.contains(&"cfg/sensors".to_string()));
    }

    #[test]
    fn extracts_payload_without_any_directory_entries() {
        // Compress-Archive-style zip: only file entries, nested paths with no
        // explicit directory entries at all.
        let files: Vec<(&'static str, &'static [u8])> = REQUIRED_PAYLOAD_FILES
            .iter()
            .map(|name| (*name, b"data".as_slice()))
            .chain([
                ("install.ps1", b"# script".as_slice()),
                ("hwbridge/NOTICE.md", b"notice".as_slice()),
            ])
            .collect();
        let zip = build_test_zip(&files);
        let info = validate_zip(&zip).unwrap();
        assert!(
            !info.entries.values().any(|entry| entry.is_dir),
            "fixture must not contain directory entries"
        );
        let temp = tempfile::tempdir().unwrap();
        let staging = temp.path().join("staging");
        fs::create_dir(&staging).unwrap();
        extract_zip(&zip, &staging).unwrap();
        for (name, expected) in &files {
            assert_eq!(
                fs::read(staging.join(name)).unwrap(),
                *expected,
                "missing or wrong content for {name}"
            );
        }
        assert!(staging.join("cfg").is_dir());
        assert!(staging.join("bin").is_dir());
        assert!(staging.join("hwbridge/lib").is_dir());
        assert!(staging.join("fonts").is_dir());
        assert!(!staging.join("cfg/sensors").exists());
    }

    #[test]
    fn extracts_payload_with_nested_explicit_dir_before_parent_and_after_files() {
        // Reproduces the real build-setup.ps1 payload shape: file entries
        // (including nested paths) come first and the only explicit directory
        // entry is `cfg/sensors/` at the very end, with no explicit `cfg/`.
        let files: Vec<(&'static str, &'static [u8])> = REQUIRED_PAYLOAD_FILES
            .iter()
            .map(|name| (*name, b"data".as_slice()))
            .chain([
                ("install.ps1", b"# script".as_slice()),
                ("hwbridge/NOTICE.md", b"notice".as_slice()),
            ])
            .collect();
        let mut entries: Vec<TestEntry<'_>> = files
            .iter()
            .map(|(name, data)| TestEntry::File(name, data))
            .collect();
        // Child directory entry before its parent, and parent entries after
        // the nested files that use them.
        entries.push(TestEntry::Dir("cfg/sensors/"));
        entries.push(TestEntry::Dir("cfg/"));
        entries.push(TestEntry::Dir("bin/"));
        entries.push(TestEntry::Dir("fonts/"));
        entries.push(TestEntry::Dir("hwbridge/"));
        let zip = build_test_zip_mixed(&entries);
        let temp = tempfile::tempdir().unwrap();
        let staging = temp.path().join("staging");
        fs::create_dir(&staging).unwrap();
        extract_zip(&zip, &staging).unwrap();
        for (name, expected) in &files {
            assert_eq!(
                fs::read(staging.join(name)).unwrap(),
                *expected,
                "missing or wrong content for {name}"
            );
        }
        assert!(staging.join("cfg/sensors").is_dir());
        assert!(staging.join("cfg/Monitor3.json").is_file());
        let listed = list_staged_entries(&staging).unwrap();
        assert!(listed.contains(&"cfg/sensors".to_string()));
        assert!(listed.contains(&"cfg".to_string()));
        assert!(listed.contains(&"hwbridge/lib".to_string()));
        assert!(listed.contains(&"hwbridge/lib/LibreHardwareMonitorLib.dll".to_string()));
    }

    #[test]
    fn extraction_rejects_conflicts_and_cleans_up_partial_staging() {
        let files = required_payload_files();
        let zip = build_test_zip(&files);
        let temp = tempfile::tempdir().unwrap();
        let staging = temp.path().join("staging");
        fs::create_dir(&staging).unwrap();
        // A file where the payload needs the `cfg` directory must fail after
        // some earlier files were already extracted.
        fs::write(staging.join("cfg"), b"blocker").unwrap();
        let err = extract_zip(&zip, &staging).unwrap_err();
        assert!(
            err.contains("conflict") || err.contains("not a directory"),
            "unexpected error: {err}"
        );
        assert!(!staging.join("cfg/Monitor3.json").exists());
        assert_eq!(fs::read(staging.join("cfg")).unwrap(), b"blocker");
        // The install engine drops its staging guard on error, which cleans
        // partial extraction trees.
        fsutil::cleanup_owned_tree(&staging);
        assert!(!staging.exists());
    }

    #[cfg(unix)]
    #[test]
    fn extraction_rejects_reparse_parent_in_staging() {
        let files = required_payload_files();
        let zip = build_test_zip(&files);
        let temp = tempfile::tempdir().unwrap();
        let staging = temp.path().join("staging");
        let outside = temp.path().join("outside");
        fs::create_dir(&staging).unwrap();
        fs::create_dir(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, staging.join("cfg")).unwrap();
        let err = extract_zip(&zip, &staging).unwrap_err();
        assert!(
            err.contains("reparse") || err.contains("symlink") || err.contains("conflict"),
            "unexpected error: {err}"
        );
        // Nothing may be written through the symlink outside staging.
        assert!(!outside.join("Monitor3.json").exists());
        assert!(fs::read_dir(&outside).unwrap().next().is_none());
    }

    #[test]
    fn rejects_traversal_symlink_prohibited_duplicate_and_missing_required() {
        let base = required_payload_files();
        let mut with_traversal = base.clone();
        with_traversal.push(("../escape.exe", b"x".as_slice()));
        assert!(validate_zip(&build_test_zip(&with_traversal)).is_err());

        let mut with_absolute = base.clone();
        with_absolute.push(("/abs.exe", b"x".as_slice()));
        assert!(validate_zip(&build_test_zip(&with_absolute)).is_err());

        let mut with_drive = base.clone();
        with_drive.push(("C:/x.exe", b"x".as_slice()));
        assert!(validate_zip(&build_test_zip(&with_drive)).is_err());

        let mut with_mutable = base.clone();
        with_mutable.push(("launcher.toml", b"x".as_slice()));
        assert!(validate_zip(&build_test_zip(&with_mutable)).is_err());

        let mut with_logs = base.clone();
        with_logs.push(("logs/a.log", b"x".as_slice()));
        assert!(validate_zip(&build_test_zip(&with_logs)).is_err());

        let mut with_manifest = base.clone();
        with_manifest.push((MANIFEST_FILE_NAME, b"{}".as_slice()));
        assert!(validate_zip(&build_test_zip(&with_manifest)).is_err());

        let mut with_setup = base.clone();
        with_setup.push(("aster-setup.exe", b"x".as_slice()));
        assert!(validate_zip(&build_test_zip(&with_setup)).is_err());

        let mut with_dup = base.clone();
        with_dup.push(("bin\\aster-helper.exe", b"x".as_slice()));
        assert!(validate_zip(&build_test_zip(&with_dup)).is_err());

        let missing: Vec<(&str, &[u8])> = base
            .iter()
            .copied()
            .filter(|(name, _)| *name != "uninstall.exe")
            .collect();
        assert!(validate_zip(&build_test_zip(&missing)).is_err());
    }

    #[test]
    fn rejects_symlink_entry() {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            for (name, data) in required_payload_files() {
                writer.start_file(name, options).unwrap();
                writer.write_all(data).unwrap();
            }
            writer
                .add_symlink("link.exe", "aster-launcher.exe", options)
                .unwrap();
            writer.finish().unwrap();
        }
        assert!(validate_zip(cursor.get_ref()).is_err());
    }

    #[test]
    fn empty_embedded_bytes_are_rejected_and_adjacent_fallback_loads() {
        assert!(validate_zip(&[]).is_err());
        let temp = tempfile::tempdir().unwrap();
        let zip_bytes = build_test_zip(&required_payload_files());
        fs::write(temp.path().join("payload.zip"), &zip_bytes).unwrap();
        if EMBEDDED_PAYLOAD.is_empty() {
            let source = PayloadSource::load(temp.path()).unwrap();
            assert!(matches!(source, PayloadSource::Zip(_)));
            assert!(source.validate().is_ok());
        }
    }

    #[test]
    fn directory_payload_validates_and_extracts() {
        let temp = tempfile::tempdir().unwrap();
        let dist = temp.path().join("dist");
        for (name, data) in required_payload_files() {
            let path = dist.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, data).unwrap();
        }
        let source = PayloadSource::Directory(dist);
        let info = source.validate().unwrap();
        assert!(info.contains_file("uninstall.exe"));
        let staging = temp.path().join("staging");
        fs::create_dir(&staging).unwrap();
        source.extract_into(&staging).unwrap();
        assert_eq!(
            fs::read_to_string(staging.join("install.ps1")).unwrap(),
            "# script"
        );
    }

    #[test]
    fn missing_executable_payload_error_is_clear() {
        let temp = tempfile::tempdir().unwrap();
        if EMBEDDED_PAYLOAD.is_empty() {
            let err = PayloadSource::load(temp.path()).err().unwrap();
            assert!(err.contains("payload is missing"));
            assert!(err.contains("payload.zip"));
        }
    }
}
