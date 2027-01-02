// SPDX-License-Identifier: MIT OR Apache-2.0

//! AOOSTAR LCD install manifest (`.aoastar-lcd-manifest.json`). Schema matches
//! `windows/install.ps1`:
//! `{"product":"aoostar-lcd","manifest_version":1,"entries":[...]}`.

use crate::paths::validate_relative_entry;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const MANIFEST_FILE_NAME: &str = ".aoastar-lcd-manifest.json";
pub const MANIFEST_PRODUCT: &str = "aoostar-lcd";
pub const MANIFEST_VERSION: u32 = 1;

/// Legacy A1 footprint relative files (must exist as files).
pub const LEGACY_REQUIRED_FILES: &[&str] = &[
    "aster-launcher.exe",
    "bin/asterctl.exe",
    "bin/aster-sysinfo.exe",
    "cfg/Monitor3.json",
    "fonts/DejaVuSans.ttf",
];

/// Legacy A1 footprint relative directories (must exist as directories).
pub const LEGACY_REQUIRED_DIRS: &[&str] = &["cfg", "fonts"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InstallManifest {
    pub product: String,
    #[serde(default = "default_manifest_version")]
    pub manifest_version: u32,
    pub entries: Vec<String>,
}

fn default_manifest_version() -> u32 {
    MANIFEST_VERSION
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DestinationState {
    /// Destination path does not exist yet.
    New,
    /// Destination exists and is an empty folder.
    Empty,
    /// Destination has a valid AOOSTAR LCD manifest; contains its entries.
    Manifest(Vec<String>),
    /// Destination has the legacy A1 layout footprint.
    Legacy,
}

impl DestinationState {
    pub fn label(&self) -> &'static str {
        match self {
            DestinationState::New => "new",
            DestinationState::Empty => "empty",
            DestinationState::Manifest(_) => "manifest",
            DestinationState::Legacy => "legacy",
        }
    }
}

pub fn manifest_path(destination: &Path) -> PathBuf {
    destination.join(MANIFEST_FILE_NAME)
}

/// Parses and validates a manifest document. Every entry must be a safe
/// relative path; the product must be `aoostar-lcd`.
pub fn parse_manifest(json: &str) -> Result<InstallManifest, String> {
    let mut manifest: InstallManifest =
        serde_json::from_str(json).map_err(|err| format!("manifest JSON is invalid: {err}"))?;
    if manifest.product != MANIFEST_PRODUCT {
        return Err(format!(
            "manifest product is {:?}, expected {MANIFEST_PRODUCT:?}",
            manifest.product
        ));
    }
    if manifest.manifest_version != MANIFEST_VERSION {
        return Err(format!(
            "unsupported manifest_version {}",
            manifest.manifest_version
        ));
    }
    if manifest.entries.is_empty() {
        return Err("manifest entries list is empty".to_string());
    }
    let mut validated = Vec::with_capacity(manifest.entries.len());
    for entry in &manifest.entries {
        let canonical = validate_relative_entry(entry)
            .map_err(|err| format!("manifest entry {entry:?} is unsafe: {err}"))?;
        validated.push(canonical);
    }
    manifest.entries = validated;
    Ok(manifest)
}

/// Reads and validates `<destination>\.aoastar-lcd-manifest.json` when it
/// exists. Missing manifest returns `Ok(None)`. Refuses reparse points.
pub fn read_manifest(destination: &Path) -> Result<Option<Vec<String>>, String> {
    let path = manifest_path(destination);
    let meta = match fs::symlink_metadata(&path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => {
            return Err(format!(
                "{}: cannot inspect manifest: {err}",
                path.display()
            ));
        }
    };
    if crate::fsutil::metadata_is_reparse(&meta) {
        return Err(format!(
            "Refusing to use {}: the install manifest is a reparse point",
            destination.display()
        ));
    }
    if meta.is_dir() {
        return Err(format!(
            "Refusing to use {}: the install manifest is a directory",
            destination.display()
        ));
    }
    let json = fs::read_to_string(&path).map_err(|err| {
        format!(
            "Refusing to modify/delete {}: the AOOSTAR install manifest is unreadable ({err}).",
            destination.display()
        )
    })?;
    let manifest = parse_manifest(&json).map_err(|err| {
        format!(
            "Refusing to modify/delete {}: the AOOSTAR install manifest is invalid ({err}).",
            destination.display()
        )
    })?;
    Ok(Some(manifest.entries))
}

/// Writes the manifest with deduplicated, sorted entries plus the manifest
/// file itself. Returns the sorted entries stored.
pub fn write_manifest(destination: &Path, entries: &[String]) -> Result<Vec<String>, String> {
    let mut list: Vec<String> = Vec::new();
    for entry in entries {
        let canonical = validate_relative_entry(entry)?;
        if !list.contains(&canonical) {
            list.push(canonical);
        }
    }
    if !list.iter().any(|entry| entry == MANIFEST_FILE_NAME) {
        list.push(MANIFEST_FILE_NAME.to_string());
    }
    list.sort();
    let manifest = InstallManifest {
        product: MANIFEST_PRODUCT.to_string(),
        manifest_version: MANIFEST_VERSION,
        entries: list.clone(),
    };
    let path = manifest_path(destination);
    if let Ok(meta) = fs::symlink_metadata(&path)
        && crate::fsutil::metadata_is_reparse(&meta)
    {
        return Err(format!(
            "Refusing to write manifest through reparse point: {}",
            path.display()
        ));
    }
    let mut json = serde_json::to_string_pretty(&manifest)
        .map_err(|err| format!("cannot serialize install manifest: {err}"))?;
    json.push('\n');
    fs::write(&path, json)
        .map_err(|err| format!("cannot write install manifest {}: {err}", path.display()))?;
    Ok(list)
}

/// Checks whether `path` has the legacy A1 layout footprint (all required
/// files as files and required dirs as dirs, without following reparse
/// points).
pub fn is_legacy_layout(path: &Path) -> bool {
    for rel in LEGACY_REQUIRED_FILES {
        let Ok(full) = crate::paths::resolve_relative(path, rel) else {
            return false;
        };
        match fs::symlink_metadata(&full) {
            Ok(meta) if !crate::fsutil::metadata_is_reparse(&meta) && meta.is_file() => {}
            _ => return false,
        }
    }
    for rel in LEGACY_REQUIRED_DIRS {
        let Ok(full) = crate::paths::resolve_relative(path, rel) else {
            return false;
        };
        match fs::symlink_metadata(&full) {
            Ok(meta) if !crate::fsutil::metadata_is_reparse(&meta) && meta.is_dir() => {}
            _ => return false,
        }
    }
    true
}

/// Recognizes the destination before any stop/migration/delete/copy:
/// missing or empty = allowed; non-empty = only our manifest or the legacy A1
/// footprint; anything else is refused.
pub fn recognize_destination(destination: &Path, action: &str) -> Result<DestinationState, String> {
    let meta = match fs::symlink_metadata(destination) {
        Ok(meta) => meta,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(DestinationState::New),
        Err(err) => {
            return Err(format!(
                "{}: cannot inspect destination: {err}",
                destination.display()
            ));
        }
    };
    if crate::fsutil::metadata_is_reparse(&meta) {
        return Err(format!(
            "Refusing to {action} {}: destination is a symlink, junction or other reparse point",
            destination.display()
        ));
    }
    if !meta.is_dir() {
        return Err(format!(
            "Destination exists and is not a folder: {}",
            destination.display()
        ));
    }
    let mut children = fs::read_dir(destination)
        .map_err(|err| format!("{}: cannot list destination: {err}", destination.display()))?;
    if children.next().is_none() {
        return Ok(DestinationState::Empty);
    }
    if let Some(entries) = read_manifest(destination)? {
        return Ok(DestinationState::Manifest(entries));
    }
    if is_legacy_layout(destination) {
        return Ok(DestinationState::Legacy);
    }
    Err(format!(
        "Refusing to {action} {}: not an AOOSTAR LCD installation folder (missing {MANIFEST_FILE_NAME} manifest/marker and legacy A1 layout footprint).",
        destination.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write(path: &Path, text: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, text).unwrap();
    }

    fn legacy_fixture(root: &Path) {
        write(&root.join("aster-launcher.exe"), "exe");
        write(&root.join("bin/asterctl.exe"), "ctl");
        write(&root.join("bin/aster-sysinfo.exe"), "sys");
        write(&root.join("cfg/Monitor3.json"), "{}");
        write(&root.join("fonts/DejaVuSans.ttf"), "font");
    }

    #[test]
    fn manifest_round_trip_matches_install_ps1_schema() {
        let temp = tempfile::tempdir().unwrap();
        let entries = vec![
            "bin\\asterctl.exe".to_string(),
            "aster-launcher.exe".to_string(),
        ];
        let stored = write_manifest(temp.path(), &entries).unwrap();
        assert_eq!(
            stored,
            vec![
                ".aoastar-lcd-manifest.json".to_string(),
                "aster-launcher.exe".to_string(),
                "bin/asterctl.exe".to_string()
            ]
        );
        let raw = fs::read_to_string(manifest_path(temp.path())).unwrap();
        let doc: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(doc["product"].as_str(), Some("aoostar-lcd"));
        assert_eq!(doc["manifest_version"], 1);
        let parsed = read_manifest(temp.path()).unwrap().unwrap();
        assert_eq!(parsed, stored);
    }

    #[test]
    fn rejects_wrong_product_and_unsafe_entries() {
        for bad in [
            r#"{"product":"other","manifest_version":1,"entries":["a"]}"#,
            r#"{"product":"aoostar-lcd","manifest_version":2,"entries":["a"]}"#,
            r#"{"product":"aoostar-lcd","manifest_version":1,"entries":["../a"]}"#,
            r#"{"product":"aoostar-lcd","manifest_version":1,"entries":["C:/x"]}"#,
            r#"{"product":"aoostar-lcd","manifest_version":1,"entries":[]}"#,
        ] {
            assert!(parse_manifest(bad).is_err(), "expected reject: {bad}");
        }
    }

    #[test]
    fn recognizes_new_empty_manifest_and_legacy() {
        let temp = tempfile::tempdir().unwrap();
        let dest = temp.path().join("AOOSTAR LCD");
        assert_eq!(
            recognize_destination(&dest, "install").unwrap(),
            DestinationState::New
        );
        fs::create_dir(&dest).unwrap();
        assert_eq!(
            recognize_destination(&dest, "install").unwrap(),
            DestinationState::Empty
        );
        write(&dest.join("unrelated.txt"), "keep");
        assert!(recognize_destination(&dest, "install").is_err());
        write_manifest(&dest, &["aster-launcher.exe".to_string()]).unwrap();
        assert!(matches!(
            recognize_destination(&dest, "install").unwrap(),
            DestinationState::Manifest(_)
        ));
        let legacy = temp.path().join("legacy");
        legacy_fixture(&legacy);
        assert_eq!(
            recognize_destination(&legacy, "uninstall").unwrap(),
            DestinationState::Legacy
        );
    }

    #[test]
    fn legacy_layout_requires_all_footprint_files() {
        let temp = tempfile::tempdir().unwrap();
        legacy_fixture(temp.path());
        assert!(is_legacy_layout(temp.path()));
        fs::remove_file(temp.path().join("fonts/DejaVuSans.ttf")).unwrap();
        assert!(!is_legacy_layout(temp.path()));
    }
}
