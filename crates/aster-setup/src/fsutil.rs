// SPDX-License-Identifier: MIT OR Apache-2.0

//! Safe filesystem traversal/deletion helpers shared by install, uninstall and
//! tests. Never follows reparse points and never recursively deletes an
//! untrusted install root.

use crate::paths::{resolve_relative, validate_relative_entry};
use std::collections::VecDeque;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeItem {
    pub path: PathBuf,
    pub rel: String,
    pub is_dir: bool,
}

/// Returns true when metadata marks a symlink/junction/other reparse point.
pub fn metadata_is_reparse(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x0400 != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

/// Returns true when `path` itself is a reparse point. Missing paths are not
/// reparse points.
pub fn path_is_reparse(path: &Path) -> bool {
    match fs::symlink_metadata(path) {
        Ok(meta) => metadata_is_reparse(&meta),
        Err(_) => false,
    }
}

/// Checks that `path` and every existing ancestor has no reparse point.
pub fn assert_no_reparse_components(path: &Path) -> Result<(), String> {
    for component in path.ancestors() {
        if component.as_os_str().is_empty() {
            continue;
        }
        match fs::symlink_metadata(component) {
            Ok(meta) => {
                if metadata_is_reparse(&meta) {
                    return Err(format!(
                        "{} is a symlink, junction or other reparse point",
                        component.display()
                    ));
                }
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            Err(err) => {
                return Err(format!(
                    "{}: cannot inspect path: {err}",
                    component.display()
                ));
            }
        }
    }
    Ok(())
}

/// Safely ensures `root/<entry>` exists as a directory chain, creating any
/// missing components one at a time. Every existing component must be a real
/// directory (never a symlink, junction or other reparse point); a file or
/// reparse point at any component is rejected. `entry` must pass
/// `validate_relative_entry` and resolves strictly below `root`.
pub fn ensure_dir_below(root: &Path, entry: &str) -> Result<(), String> {
    let canonical = validate_relative_entry(entry)?;
    assert_no_reparse_components(root)?;
    let root_meta = fs::symlink_metadata(root)
        .map_err(|err| format!("{}: cannot inspect directory: {err}", root.display()))?;
    if metadata_is_reparse(&root_meta) {
        return Err(format!(
            "{} is a symlink, junction or other reparse point",
            root.display()
        ));
    }
    if !root_meta.is_dir() {
        return Err(format!("{} is not a directory", root.display()));
    }
    let mut current = root.to_path_buf();
    for segment in canonical.split('/') {
        current.push(segment);
        match fs::symlink_metadata(&current) {
            Ok(meta) => {
                if metadata_is_reparse(&meta) || !meta.is_dir() {
                    return Err(format!(
                        "{} conflicts with a directory path component",
                        current.display()
                    ));
                }
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                fs::create_dir(&current).map_err(|err| {
                    format!("cannot create directory {}: {err}", current.display())
                })?;
            }
            Err(err) => {
                return Err(format!("{}: cannot inspect: {err}", current.display()));
            }
        }
    }
    Ok(())
}

/// Returns the slash-separated path relative to `root`.
pub fn relative_slash(root: &Path, path: &Path) -> Result<String, String> {
    let rel = path
        .strip_prefix(root)
        .map_err(|_| format!("{} is not below {}", path.display(), root.display()))?;
    let mut parts = Vec::new();
    for component in rel.components() {
        let text = component
            .as_os_str()
            .to_str()
            .ok_or_else(|| format!("non-Unicode path entry: {}", path.display()))?;
        parts.push(text);
    }
    validate_relative_entry(&parts.join("/"))
}

/// Enumerates `root` and all descendants without following reparse points.
/// Returns the root first, then descendants breadth-first. Fails if any
/// reparse point is encountered anywhere in the tree.
pub fn inspect_tree(root: &Path) -> Result<Vec<TreeItem>, String> {
    let root_meta = fs::symlink_metadata(root)
        .map_err(|err| format!("{}: cannot inspect path: {err}", root.display()))?;
    if metadata_is_reparse(&root_meta) {
        return Err(format!(
            "Refusing to traverse reparse point: {}",
            root.display()
        ));
    }
    let root_is_dir = root_meta.is_dir();
    let mut items = vec![TreeItem {
        path: root.to_path_buf(),
        rel: String::new(),
        is_dir: root_is_dir,
    }];
    if !root_is_dir {
        return Ok(items);
    }
    let mut queue = VecDeque::new();
    queue.push_back(root.to_path_buf());
    while let Some(dir) = queue.pop_front() {
        let entries = fs::read_dir(&dir)
            .map_err(|err| format!("{}: cannot list directory: {err}", dir.display()))?;
        for entry in entries {
            let entry =
                entry.map_err(|err| format!("{}: cannot read entry: {err}", dir.display()))?;
            let path = entry.path();
            let meta = fs::symlink_metadata(&path)
                .map_err(|err| format!("{}: cannot inspect entry: {err}", path.display()))?;
            if metadata_is_reparse(&meta) {
                return Err(format!(
                    "Refusing to follow reparse point: {}",
                    path.display()
                ));
            }
            let rel = relative_slash(root, &path)?;
            let is_dir = meta.is_dir();
            if is_dir {
                queue.push_back(path.clone());
            }
            items.push(TreeItem { path, rel, is_dir });
        }
    }
    Ok(items)
}

/// Removes an empty directory; returns true when removed or already missing.
pub fn remove_dir_if_empty(path: &Path) -> Result<bool, String> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(true),
        Err(err) => return Err(format!("{}: cannot inspect: {err}", path.display())),
    };
    if metadata_is_reparse(&meta) {
        return Err(format!(
            "{} is a symlink, junction or other reparse point",
            path.display()
        ));
    }
    if !meta.is_dir() {
        return Ok(false);
    }
    let mut entries = fs::read_dir(path)
        .map_err(|err| format!("{}: cannot list directory: {err}", path.display()))?;
    if entries.next().is_some() {
        return Ok(false);
    }
    fs::remove_dir(path)
        .map_err(|err| format!("cannot remove empty directory {}: {err}", path.display()))?;
    Ok(true)
}

/// Safe deletion outcome for manifest/legacy removal. Unknown or skipped
/// entries are preserved and reported in `warnings`.
#[derive(Debug, Default)]
pub struct RemovalReport {
    pub removed_files: usize,
    pub removed_dirs: usize,
    pub warnings: Vec<String>,
}

/// Deletes only manifest-listed files and (empty) directories. Entries that
/// are unsafe, contain a reparse point, or resolve to `skip_abs` are skipped
/// and reported. Directories are only removed when empty.
pub fn remove_manifest_entries(
    root: &Path,
    entries: &[String],
    skip_abs: Option<&Path>,
) -> RemovalReport {
    let mut report = RemovalReport::default();
    let root_clean = root.to_path_buf();
    if let Err(err) = assert_no_reparse_components(&root_clean) {
        report
            .warnings
            .push(format!("Skipping manifest cleanup: {err}"));
        return report;
    }
    let mut files: Vec<PathBuf> = Vec::new();
    let mut dirs: Vec<PathBuf> = Vec::new();
    for entry in entries {
        let canonical = match validate_relative_entry(entry) {
            Ok(value) => value,
            Err(err) => {
                report
                    .warnings
                    .push(format!("Skipping unsafe manifest entry {entry:?}: {err}"));
                continue;
            }
        };
        let full = match resolve_relative(root, &canonical) {
            Ok(path) => path,
            Err(err) => {
                report
                    .warnings
                    .push(format!("Skipping unsafe manifest entry {entry:?}: {err}"));
                continue;
            }
        };
        if let Some(skip) = skip_abs
            && path_equals(&full, skip)
        {
            // The running uninstaller cannot be deleted/moved; the caller
            // schedules it for deletion on reboot and reports the deferred
            // cleanup.
            continue;
        }
        // Validate every component below root is not a reparse point.
        if let Err(err) = assert_relative_components_no_reparse(root, &canonical) {
            report
                .warnings
                .push(format!("Skipping manifest entry {entry:?}: {err}"));
            continue;
        }
        let meta = match fs::symlink_metadata(&full) {
            Ok(meta) => meta,
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            Err(err) => {
                report
                    .warnings
                    .push(format!("Cannot inspect {}: {err}", full.display()));
                continue;
            }
        };
        if metadata_is_reparse(&meta) {
            report
                .warnings
                .push(format!("Skipping reparse point {}", full.display()));
            continue;
        }
        if meta.is_dir() {
            dirs.push(full);
        } else {
            files.push(full);
        }
    }
    files.sort_by_key(|path| std::cmp::Reverse(path.components().count()));
    for file in files {
        if let Some(skip) = skip_abs
            && path_equals(&file, skip)
        {
            continue;
        }
        match fs::remove_file(&file) {
            Ok(()) => report.removed_files += 1,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => report
                .warnings
                .push(format!("Could not remove file {}: {err}", file.display())),
        }
    }
    dirs.sort_by_key(|path| std::cmp::Reverse(path.components().count()));
    for dir in dirs {
        match remove_dir_if_empty(&dir) {
            Ok(true) => report.removed_dirs += 1,
            Ok(false) => {}
            Err(err) => report.warnings.push(err),
        }
    }
    report
}

fn path_equals(left: &Path, right: &Path) -> bool {
    let left_text = left.to_string_lossy().replace('/', "\\");
    let right_text = right.to_string_lossy().replace('/', "\\");
    left_text.eq_ignore_ascii_case(&right_text)
}

fn assert_relative_components_no_reparse(root: &Path, canonical: &str) -> Result<(), String> {
    let mut current = root.to_path_buf();
    for segment in canonical.split('/') {
        current.push(segment);
        match fs::symlink_metadata(&current) {
            Ok(meta) => {
                if metadata_is_reparse(&meta) {
                    return Err(format!(
                        "{} is a symlink, junction or other reparse point",
                        current.display()
                    ));
                }
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => break,
            Err(err) => return Err(format!("{}: cannot inspect: {err}", current.display())),
        }
    }
    Ok(())
}

/// Legacy A1 top-level files that the installer/uninstaller may remove.
pub const LEGACY_KNOWN_FILES: &[&str] = &[
    "aster-launcher.exe",
    "launcher.default.toml",
    "launcher.toml",
    "install.ps1",
    "bin/aster-helper.exe",
    "bin/aster-sysinfo.exe",
    "bin/asterctl.exe",
    "logs/launcher.log",
    "logs/launcher.log.1",
    "logs/asterctl.log",
    "logs/asterctl.log.1",
    "logs/aster-sysinfo.log",
    "logs/aster-sysinfo.log.1",
    "logs/hwbridge.log",
    "logs/hwbridge.log.1",
];

/// Legacy app-owned subdirectories removed by the legacy cleanup rules.
pub const LEGACY_KNOWN_DIRS: &[&str] = &["bin", "logs", "hwbridge", "cfg", "fonts"];

/// Conservative legacy A1 cleanup (same spirit as install.ps1):
/// - known top-level/legacy files are deleted;
/// - `bin`/`logs` are removed only when empty;
/// - `hwbridge`/`cfg`/`fonts` contents are removed only when the whole subtree
///   is reparse-free, then empty directories are removed bottom-up;
/// - unknown files in the destination root are preserved and reported.
pub fn remove_legacy_known_files(root: &Path) -> RemovalReport {
    let mut report = RemovalReport::default();
    if let Err(err) = assert_no_reparse_components(root) {
        report
            .warnings
            .push(format!("Skipping legacy cleanup: {err}"));
        return report;
    }
    for rel in LEGACY_KNOWN_FILES {
        let full = match resolve_relative(root, rel) {
            Ok(path) => path,
            Err(err) => {
                report
                    .warnings
                    .push(format!("Skipping legacy path {rel}: {err}"));
                continue;
            }
        };
        if let Err(err) = assert_relative_components_no_reparse(root, rel) {
            report
                .warnings
                .push(format!("Skipping legacy path {rel}: {err}"));
            continue;
        }
        match fs::symlink_metadata(&full) {
            Ok(meta) if !metadata_is_reparse(&meta) && !meta.is_dir() => {
                match fs::remove_file(&full) {
                    Ok(()) => report.removed_files += 1,
                    Err(err) => report.warnings.push(format!(
                        "Could not remove legacy file {}: {err}",
                        full.display()
                    )),
                }
            }
            _ => {}
        }
    }
    for rel_dir in LEGACY_KNOWN_DIRS {
        let dir = match resolve_relative(root, rel_dir) {
            Ok(path) => path,
            Err(err) => {
                report
                    .warnings
                    .push(format!("Skipping legacy directory {rel_dir}: {err}"));
                continue;
            }
        };
        if let Err(err) = assert_relative_components_no_reparse(root, rel_dir) {
            report
                .warnings
                .push(format!("Skipping legacy directory {rel_dir}: {err}"));
            continue;
        }
        let meta = match fs::symlink_metadata(&dir) {
            Ok(meta) => meta,
            Err(err) if err.kind() == io::ErrorKind::NotFound => continue,
            Err(err) => {
                report
                    .warnings
                    .push(format!("Cannot inspect {}: {err}", dir.display()));
                continue;
            }
        };
        if metadata_is_reparse(&meta) || !meta.is_dir() {
            report
                .warnings
                .push(format!("Skipping unexpected legacy path {}", dir.display()));
            continue;
        }
        if matches!(*rel_dir, "hwbridge" | "cfg" | "fonts") {
            match inspect_tree(&dir) {
                Ok(items) => {
                    let mut files: Vec<&TreeItem> =
                        items.iter().filter(|item| !item.is_dir).collect();
                    files.sort_by_key(|item| std::cmp::Reverse(item.path.components().count()));
                    for item in files {
                        match fs::remove_file(&item.path) {
                            Ok(()) => report.removed_files += 1,
                            Err(err) => report.warnings.push(format!(
                                "Could not remove legacy file {}: {err}",
                                item.path.display()
                            )),
                        }
                    }
                    let mut dirs: Vec<&TreeItem> = items
                        .iter()
                        .filter(|item| item.is_dir && !item.rel.is_empty())
                        .collect();
                    dirs.sort_by_key(|item| std::cmp::Reverse(item.path.components().count()));
                    for item in dirs {
                        match remove_dir_if_empty(&item.path) {
                            Ok(true) => report.removed_dirs += 1,
                            Ok(false) => {}
                            Err(err) => report.warnings.push(err),
                        }
                    }
                }
                Err(err) => report.warnings.push(format!(
                    "Skipping legacy directory {}: {err}",
                    dir.display()
                )),
            }
        }
        match remove_dir_if_empty(&dir) {
            Ok(true) => report.removed_dirs += 1,
            Ok(false) => {}
            Err(err) => report.warnings.push(err),
        }
    }
    report
}

/// Copies a validated relative tree from `source` to `dest` without following
/// reparse points. `exclude_top` names (lowercase) are skipped at the source
/// root (e.g. mutable launcher.toml/logs, manifest). Returns copied entries
/// as slash-separated relative paths.
pub fn copy_tree_entries(
    source: &Path,
    dest: &Path,
    exclude_top: &[&str],
) -> Result<Vec<String>, String> {
    let items = inspect_tree(source)?;
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    let mut entries = Vec::new();
    for item in items.iter().skip(1) {
        let top = item.rel.split('/').next().unwrap_or("");
        if exclude_top
            .iter()
            .any(|excluded| top.eq_ignore_ascii_case(excluded))
        {
            continue;
        }
        entries.push(item.rel.clone());
        if item.is_dir {
            dirs.push(item);
        } else {
            files.push(item);
        }
    }
    assert_no_reparse_components(dest)?;
    let dest_meta = fs::symlink_metadata(dest)
        .map_err(|err| format!("{}: cannot inspect directory: {err}", dest.display()))?;
    if metadata_is_reparse(&dest_meta) || !dest_meta.is_dir() {
        return Err(format!("{} is not a real directory", dest.display()));
    }
    dirs.sort_by_key(|item| item.path.components().count());
    for dir in dirs {
        ensure_dir_below(dest, &dir.rel)?;
    }
    for file in files {
        let target = resolve_relative(dest, &file.rel)?;
        if let Some((parent_rel, _)) = file.rel.rsplit_once('/') {
            ensure_dir_below(dest, parent_rel)?;
        }
        fs::copy(&file.path, &target).map_err(|err| {
            format!(
                "cannot copy {} to {}: {err}",
                file.path.display(),
                target.display()
            )
        })?;
    }
    Ok(entries)
}

/// Removes a staging tree we created ourselves (only safe non-reparse files
/// and directories).
pub fn cleanup_owned_tree(root: &Path) {
    if let Ok(items) = inspect_tree(root) {
        let mut files: Vec<&TreeItem> = items.iter().filter(|item| !item.is_dir).collect();
        files.sort_by_key(|item| std::cmp::Reverse(item.path.components().count()));
        for item in files {
            let _ = fs::remove_file(&item.path);
        }
        let mut dirs: Vec<&TreeItem> = items.iter().filter(|item| item.is_dir).collect();
        dirs.sort_by_key(|item| std::cmp::Reverse(item.path.components().count()));
        for item in dirs {
            let _ = fs::remove_dir(&item.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn write(path: &Path, content: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        let mut file = fs::File::create(path).unwrap();
        file.write_all(content.as_bytes()).unwrap();
    }

    #[test]
    fn inspect_tree_rejects_reparse_points() {
        let temp = tempfile::tempdir().unwrap();
        write(&temp.path().join("a.txt"), "x");
        assert_eq!(inspect_tree(temp.path()).unwrap().len(), 2);
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(temp.path().join("a.txt"), temp.path().join("link"))
                .unwrap();
            assert!(inspect_tree(temp.path()).is_err());
        }
    }

    #[test]
    fn manifest_removal_deletes_only_listed_and_preserves_unknown() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        write(&root.join("aster-launcher.exe"), "exe");
        write(&root.join("bin/asterctl.exe"), "ctl");
        write(&root.join("unknown.txt"), "keep");
        let entries = vec![
            "aster-launcher.exe".to_string(),
            "bin/asterctl.exe".to_string(),
            "bin".to_string(),
            ".aoastar-lcd-manifest.json".to_string(),
        ];
        let report = remove_manifest_entries(root, &entries, None);
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        assert!(!root.join("aster-launcher.exe").exists());
        assert!(!root.join("bin").exists());
        assert!(root.join("unknown.txt").exists());
    }

    #[test]
    fn manifest_removal_skips_running_uninstaller() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        write(&root.join("uninstall.exe"), "self");
        write(&root.join("other.txt"), "x");
        let skip = root.join("uninstall.exe");
        let entries = vec!["uninstall.exe".to_string(), "other.txt".to_string()];
        let report = remove_manifest_entries(root, &entries, Some(&skip));
        assert!(root.join("uninstall.exe").exists());
        assert!(!root.join("other.txt").exists());
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    }

    #[test]
    fn manifest_removal_rejects_traversal_and_keeps_unknown_dirs() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        write(&root.join("dir/known.txt"), "x");
        write(&root.join("dir/unknown.txt"), "keep");
        let entries = vec![
            "../outside".to_string(),
            "dir/known.txt".to_string(),
            "dir".to_string(),
        ];
        let report = remove_manifest_entries(root, &entries, None);
        assert!(!root.join("dir/known.txt").exists());
        assert!(root.join("dir/unknown.txt").exists());
        assert!(root.join("dir").exists());
        assert!(report.warnings.iter().any(|w| w.contains("unsafe")));
    }

    #[test]
    fn ensure_dir_below_creates_chain_and_rejects_conflicts() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("root");
        fs::create_dir(&root).unwrap();
        ensure_dir_below(&root, "cfg/sensors/nested").unwrap();
        assert!(root.join("cfg/sensors/nested").is_dir());
        // Existing directory is accepted.
        ensure_dir_below(&root, "cfg/sensors").unwrap();
        // Traversal/rooted entries are rejected.
        assert!(ensure_dir_below(&root, "../escape").is_err());
        // A file in the middle of the chain is a conflict.
        write(&root.join("blocker"), "file");
        assert!(ensure_dir_below(&root, "blocker/child").is_err());
        // A file where a directory already sits is a conflict too.
        assert!(ensure_dir_below(&root, "cfg/sensors/nested").is_ok());
        write(&root.join("other"), "file");
        assert!(ensure_dir_below(&root, "other/deep/dir").is_err());
        #[cfg(unix)]
        {
            let outside = temp.path().join("outside");
            fs::create_dir(&outside).unwrap();
            std::os::unix::fs::symlink(&outside, root.join("link")).unwrap();
            let err = ensure_dir_below(&root, "link/child").unwrap_err();
            assert!(
                err.contains("reparse") || err.contains("conflicts"),
                "{err}"
            );
            assert!(!outside.join("child").exists());
        }
    }

    #[test]
    fn legacy_cleanup_removes_known_files_and_keeps_unknown_root_files() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        write(&root.join("aster-launcher.exe"), "exe");
        write(&root.join("launcher.toml"), "cfg");
        write(&root.join("cs2.txt"), "user");
        write(&root.join("hwbridge/HwBridge.exe"), "hb");
        write(&root.join("cfg/Monitor3.json"), "{}");
        write(&root.join("fonts/DejaVuSans.ttf"), "font");
        let report = remove_legacy_known_files(root);
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        assert!(!root.join("aster-launcher.exe").exists());
        assert!(!root.join("hwbridge").exists());
        assert!(!root.join("cfg").exists());
        assert!(root.join("cs2.txt").exists());
    }
}
