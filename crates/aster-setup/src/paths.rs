// SPDX-License-Identifier: MIT OR Apache-2.0

//! Pure relative-path validation and Windows path comparison helpers shared by
//! payload extraction, manifest handling and deletion.

use std::path::{Path, PathBuf};

/// Validates a relative payload/manifest entry and returns its canonical
/// forward-slash form. Rejects rooted/drive-prefixed paths, `.`/`..`
/// traversal, empty segments, Windows-invalid characters and aliases that
/// Windows would trim (segments ending in `.` or space).
pub fn validate_relative_entry(entry: &str) -> Result<String, String> {
    if entry.trim().is_empty() {
        return Err("relative entry must not be empty".to_string());
    }
    if entry != entry.trim() {
        return Err(format!(
            "relative entry must not have leading/trailing whitespace: {entry:?}"
        ));
    }
    let normalized = entry.replace('\\', "/");
    if normalized.starts_with('/') {
        return Err(format!("relative entry must not be rooted: {entry}"));
    }
    let bytes = normalized.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(format!(
            "relative entry must not contain a drive prefix: {entry}"
        ));
    }
    if normalized.contains("//") || normalized.ends_with('/') {
        return Err(format!(
            "relative entry contains an empty path segment: {entry}"
        ));
    }
    let mut segments = Vec::new();
    for segment in normalized.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(format!("unsafe relative entry {entry:?}"));
        }
        if segment.contains(':')
            || segment
                .chars()
                .any(|ch| ch.is_control() || matches!(ch, '*' | '?' | '"' | '<' | '>' | '|'))
        {
            return Err(format!(
                "unsafe relative entry {entry:?}: invalid character"
            ));
        }
        if segment.ends_with('.') || segment.ends_with(' ') {
            return Err(format!(
                "unsafe relative entry {entry:?}: segment ends with dot or space"
            ));
        }
        segments.push(segment);
    }
    Ok(segments.join("/"))
}

/// Resolves a validated relative entry below `root` without ever leaving it.
pub fn resolve_relative(root: &Path, entry: &str) -> Result<PathBuf, String> {
    let canonical = validate_relative_entry(entry)?;
    let mut full = root.to_path_buf();
    for segment in canonical.split('/') {
        full.push(segment);
    }
    if full == root || !full.starts_with(root) {
        return Err(format!(
            "entry {entry:?} resolves outside {}",
            root.display()
        ));
    }
    Ok(full)
}

/// Normalizes a Windows path string for case-insensitive prefix comparison
/// (forward slashes to backslashes, collapsed separators, trailing separator
/// removed except for drive roots/UNC roots).
pub fn normalize_win_path(value: &str) -> String {
    let replaced = value.trim().replace('/', "\\");
    let unc = replaced.starts_with("\\\\");
    let mut collapsed = String::with_capacity(replaced.len());
    if unc {
        collapsed.push_str("\\\\");
    }
    let mut previous_sep = unc;
    for ch in replaced.chars().skip(if unc { 2 } else { 0 }) {
        if ch == '\\' {
            if !previous_sep {
                collapsed.push(ch);
            }
            previous_sep = true;
        } else {
            collapsed.push(ch);
            previous_sep = false;
        }
    }
    let trimmed = collapsed.trim_end_matches('\\');
    let bytes = collapsed.as_bytes();
    if bytes.len() == 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\' {
        return collapsed.to_ascii_lowercase();
    }
    if trimmed.is_empty() {
        return collapsed.to_ascii_lowercase();
    }
    trimmed.to_ascii_lowercase()
}

/// True when `child` equals `parent` or is inside it (case-insensitive
/// Windows semantics).
pub fn path_inside_or_equal(child: &str, parent: &str) -> bool {
    let child_n = normalize_win_path(child);
    let parent_n = normalize_win_path(parent);
    if child_n == parent_n {
        return true;
    }
    let parent_prefix = if parent_n.ends_with('\\') {
        parent_n
    } else {
        format!("{parent_n}\\")
    };
    child_n.starts_with(&parent_prefix)
}

/// True when `child` is strictly inside `parent` (not equal).
pub fn path_strictly_inside(child: &str, parent: &str) -> bool {
    path_inside_or_equal(child, parent) && normalize_win_path(child) != normalize_win_path(parent)
}

/// Returns true when a Windows path string is drive-qualified or UNC absolute
/// (mirrors `aster_helper::guard::is_windows_absolute_path_str`).
pub fn is_absolute_windows_path(value: &str) -> bool {
    let bytes = value.as_bytes();
    (bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/'))
        || value.starts_with(r"\\")
        || value.starts_with("//")
}

/// True for a drive root such as `C:\` or `D:/`.
pub fn is_drive_root(value: &str) -> bool {
    let normalized = normalize_win_path(value);
    normalized.len() == 3
        && normalized.as_bytes()[0].is_ascii_alphabetic()
        && normalized.as_bytes()[1] == b':'
        && normalized.as_bytes()[2] == b'\\'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_normal_relative_entries() {
        assert_eq!(
            validate_relative_entry("bin/asterctl.exe").unwrap(),
            "bin/asterctl.exe"
        );
        assert_eq!(
            validate_relative_entry(r"bin\asterctl.exe").unwrap(),
            "bin/asterctl.exe"
        );
        assert_eq!(
            validate_relative_entry("cfg/sensors").unwrap(),
            "cfg/sensors"
        );
    }

    #[test]
    fn rejects_traversal_rooted_drive_and_bad_chars() {
        for bad in [
            "",
            "../x",
            "a/../b",
            "a/./b",
            "/abs",
            r"\abs",
            "C:/Windows/x",
            "C:x",
            "a//b",
            "a/",
            "a/b:c",
            "a/b*c",
            "a/b?",
            "a/..",
            "a/foo.",
            "a/foo ",
            " a/b",
            "a/b ",
        ] {
            assert!(
                validate_relative_entry(bad).is_err(),
                "expected reject: {bad:?}"
            );
        }
    }

    #[test]
    fn resolve_stays_below_root() {
        let root = Path::new("/tmp/root");
        assert_eq!(
            resolve_relative(root, "bin/x.exe").unwrap(),
            PathBuf::from("/tmp/root/bin/x.exe")
        );
        assert!(resolve_relative(root, "../escape").is_err());
    }

    #[test]
    fn windows_path_comparisons_are_case_insensitive() {
        assert!(path_inside_or_equal(
            r"C:\Program Files\AOOSTAR LCD",
            r"c:/program files/aoostar lcd/"
        ));
        assert!(path_inside_or_equal(
            r"C:\Program Files\AOOSTAR LCD\bin",
            r"C:\Program Files\AOOSTAR LCD"
        ));
        assert!(!path_inside_or_equal(
            r"C:\Program Files\AOOSTAR LCD2",
            r"C:\Program Files\AOOSTAR LCD"
        ));
        assert!(path_strictly_inside(
            r"C:\Program Files\AOOSTAR LCD\bin",
            r"C:\Program Files\AOOSTAR LCD"
        ));
        assert!(!path_strictly_inside(
            r"C:\Program Files\AOOSTAR LCD",
            r"C:\Program Files\AOOSTAR LCD"
        ));
    }

    #[test]
    fn drive_root_detection() {
        assert!(is_drive_root("C:\\"));
        assert!(is_drive_root("d:/"));
        assert!(!is_drive_root("C:\\Program Files"));
        assert!(is_absolute_windows_path("C:\\Program Files\\AOOSTAR LCD"));
        assert!(!is_absolute_windows_path("relative\\dir"));
    }
}
