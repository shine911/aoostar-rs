// SPDX-License-Identifier: MIT OR Apache-2.0

//! Pure destination preflight decisions with injected environment signals.
//! Filesystem/ACL trust is additionally checked by
//! `aster_helper::guard::check_destination_path` in the Windows engine.

use crate::paths::{
    is_absolute_windows_path, is_drive_root, normalize_win_path, path_inside_or_equal,
    path_strictly_inside,
};

#[derive(Debug, Clone)]
pub struct PreflightContext {
    pub system_root: Option<String>,
    pub program_files: Option<String>,
    pub program_files_x86: Option<String>,
    pub program_data: Option<String>,
    pub user_writable_roots: Vec<String>,
    pub source_dir: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreflightRequest {
    pub destination: String,
    pub for_uninstall: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreflightDecision {
    pub destination: String,
}

/// Trims the destination and normalizes separators/trailing slash. Does not
/// resolve `.`/`..`; the Windows engine passes the result of
/// `GetFullPathNameW` before calling [`evaluate_destination`].
pub fn normalize_destination(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Install folder must not be empty.".to_string());
    }
    if trimmed.contains('"') || trimmed.chars().any(|ch| ch.is_control()) {
        return Err(format!("Install folder contains invalid characters: {raw}"));
    }
    if !is_absolute_windows_path(trimmed) {
        return Err(format!(
            "Install folder must be an absolute path such as C:\\Program Files\\AOOSTAR LCD: {raw}"
        ));
    }
    if is_drive_root(trimmed) {
        return Err(format!(
            "Refusing to use a drive root as the install folder: {raw}"
        ));
    }
    let mut normalized = trimmed.replace('/', "\\");
    if !is_drive_root(&normalized) {
        while normalized.len() > 3 && normalized.ends_with('\\') {
            normalized.pop();
        }
    }
    // Collapse repeated separators (except a leading UNC prefix).
    let unc = normalized.starts_with("\\\\");
    let body_start = if unc { 2 } else { 0 };
    let mut fixed = String::with_capacity(normalized.len());
    fixed.push_str(&normalized[..body_start]);
    let mut previous_sep = unc;
    for ch in normalized[body_start..].chars() {
        if ch == '\\' {
            if !previous_sep {
                fixed.push(ch);
            }
            previous_sep = true;
        } else {
            fixed.push(ch);
            previous_sep = false;
        }
    }
    if fixed.len() > 3 {
        while fixed.ends_with('\\') {
            fixed.pop();
        }
    }
    for component in fixed.split('\\').skip(1) {
        if component == "." || component == ".." {
            return Err(format!(
                "Install folder must not contain '.' or '..' segments: {raw}"
            ));
        }
        if component.is_empty() && !fixed.starts_with("\\\\") {
            return Err(format!("Install folder contains an empty segment: {raw}"));
        }
    }
    Ok(fixed)
}

/// Evaluates destination rules (syntax, protected folders, overlap with the
/// source folder, user-writable roots). No filesystem access.
pub fn evaluate_destination(
    request: &PreflightRequest,
    context: &PreflightContext,
) -> Result<PreflightDecision, String> {
    let destination = normalize_destination(&request.destination)?;

    if normalize_win_path(&destination).starts_with("\\\\") {
        return Err(format!(
            "Refusing to install to a network/UNC path: {destination}"
        ));
    }

    let protected_candidates: Vec<(&str, Option<&str>)> = vec![
        ("Windows", context.system_root.as_deref()),
        ("Program Files", context.program_files.as_deref()),
        ("Program Files (x86)", context.program_files_x86.as_deref()),
        ("ProgramData", context.program_data.as_deref()),
    ];
    for (label, candidate) in protected_candidates {
        let Some(candidate) = candidate else { continue };
        let candidate_norm = normalize_win_path(candidate);
        if candidate_norm.is_empty() {
            continue;
        }
        let dest_norm = normalize_win_path(&destination);
        if dest_norm == candidate_norm {
            return Err(format!(
                "Refusing to use the protected {label} folder as the install folder: {destination}"
            ));
        }
        if label == "Windows" && path_strictly_inside(&dest_norm, &candidate_norm) {
            return Err(format!(
                "Refusing to install into a protected Windows system folder: {destination}"
            ));
        }
        if label == "Windows"
            && let Some(win_dir) = context.system_root.as_deref()
        {
            let system32 = format!("{}\\System32", normalize_win_path(win_dir));
            if path_inside_or_equal(&dest_norm, &system32) {
                return Err(format!(
                    "Refusing to install into a protected Windows system folder: {destination}"
                ));
            }
        }
    }

    let dest_norm = normalize_win_path(&destination);
    for root in &context.user_writable_roots {
        let root_norm = normalize_win_path(root);
        if root_norm.is_empty() || root_norm == "\\" {
            continue;
        }
        if path_inside_or_equal(&dest_norm, &root_norm) {
            return Err(format!(
                "Refusing to install to a user-writable folder ({destination}). Choose an administrator-only folder such as C:\\Program Files\\AOOSTAR LCD."
            ));
        }
    }

    if !request.for_uninstall
        && let Some(source) = context.source_dir.as_deref()
    {
        let source_norm = normalize_win_path(source);
        if !source_norm.is_empty() {
            if dest_norm == source_norm {
                return Err(format!(
                    "Install folder must differ from the source folder: {destination}"
                ));
            }
            if path_strictly_inside(&dest_norm, &source_norm) {
                return Err(format!(
                    "Install folder must not be inside the source folder: {destination}"
                ));
            }
            if path_strictly_inside(&source_norm, &dest_norm) {
                return Err(format!(
                    "Source folder must not be inside the install folder: {destination}"
                ));
            }
        }
    }

    Ok(PreflightDecision { destination })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context() -> PreflightContext {
        PreflightContext {
            system_root: Some(r"C:\Windows".to_string()),
            program_files: Some(r"C:\Program Files".to_string()),
            program_files_x86: Some(r"C:\Program Files (x86)".to_string()),
            program_data: Some(r"C:\ProgramData".to_string()),
            user_writable_roots: vec![
                r"C:\Users\huynh".to_string(),
                r"C:\Users\huynh\AppData\Local\Temp".to_string(),
                r"C:\Users\Public".to_string(),
            ],
            source_dir: Some(r"C:\Users\huynh\Downloads\setup".to_string()),
        }
    }

    #[test]
    fn accepts_default_program_files_destination() {
        let decision = evaluate_destination(
            &PreflightRequest {
                destination: r"C:/Program Files/AOOSTAR LCD/".to_string(),
                for_uninstall: false,
            },
            &context(),
        )
        .unwrap();
        assert_eq!(decision.destination, r"C:\Program Files\AOOSTAR LCD");
        assert_eq!(
            normalize_destination("  ").unwrap_err(),
            "Install folder must not be empty."
        );
    }

    #[test]
    fn rejects_empty_relative_drive_root_and_bad_segments() {
        for bad in [
            "",
            "   ",
            "AOOSTAR LCD",
            "C:relative",
            "C:\\",
            "D:/",
            r"C:\Program Files\..\Windows",
            r"C:\Program Files\.",
            "C:\\bad\"quote",
        ] {
            assert!(
                evaluate_destination(
                    &PreflightRequest {
                        destination: bad.to_string(),
                        for_uninstall: false,
                    },
                    &context()
                )
                .is_err(),
                "expected rejection for {bad:?}"
            );
        }
    }

    #[test]
    fn rejects_protected_folders_and_windows_subfolders() {
        for bad in [
            r"C:\Windows",
            r"C:\Windows\System32",
            r"C:\Windows\Temp",
            r"C:\Program Files",
            r"C:\Program Files (x86)",
            r"C:\ProgramData",
            r"C:\Program Files\AOOSTAR LCD", // inside source? no; source is Downloads
        ] {
            let result = evaluate_destination(
                &PreflightRequest {
                    destination: bad.to_string(),
                    for_uninstall: false,
                },
                &context(),
            );
            if bad == r"C:\Program Files\AOOSTAR LCD" {
                assert!(result.is_ok());
            } else {
                assert!(result.is_err(), "expected rejection for {bad}");
            }
        }
    }

    #[test]
    fn rejects_user_writable_roots_with_clear_message() {
        for bad in [
            r"C:\Users\huynh\Downloads\AOOSTAR-Test",
            r"C:\Users\huynh\Desktop\AOOSTAR",
            r"C:\Users\huynh\AppData\Local\Programs\AOOSTAR",
            r"C:\Users\huynh\AppData\Local\Temp\AOOSTAR",
            r"C:\Users\Public\AOOSTAR",
        ] {
            let err = evaluate_destination(
                &PreflightRequest {
                    destination: bad.to_string(),
                    for_uninstall: false,
                },
                &context(),
            )
            .unwrap_err();
            assert!(err.contains("user-writable"), "{err}");
        }
    }

    #[test]
    fn rejects_source_overlap_only_for_install() {
        for bad in [
            r"C:\Users\huynh\Downloads\setup",
            r"C:\Users\huynh\Downloads\setup\sub",
        ] {
            assert!(
                evaluate_destination(
                    &PreflightRequest {
                        destination: bad.to_string(),
                        for_uninstall: false,
                    },
                    &context()
                )
                .is_err()
            );
        }
        let mut ctx = context();
        ctx.source_dir = Some(r"C:\Program Files\AOOSTAR LCD\dist".to_string());
        assert!(
            evaluate_destination(
                &PreflightRequest {
                    destination: r"C:\Program Files\AOOSTAR LCD".to_string(),
                    for_uninstall: false,
                },
                &ctx
            )
            .is_err()
        );
        // Source inside destination is allowed for uninstall (same folder).
        assert!(
            evaluate_destination(
                &PreflightRequest {
                    destination: r"C:\Program Files\AOOSTAR LCD".to_string(),
                    for_uninstall: true,
                },
                &ctx
            )
            .is_ok()
        );
    }

    #[test]
    fn rejects_unc_paths() {
        assert!(
            evaluate_destination(
                &PreflightRequest {
                    destination: r"\\server\share\AOOSTAR".to_string(),
                    for_uninstall: false,
                },
                &context()
            )
            .is_err()
        );
    }
}
