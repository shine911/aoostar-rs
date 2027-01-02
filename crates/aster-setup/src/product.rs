// SPDX-License-Identifier: MIT OR Apache-2.0

//! Pure product/registry/shortcut data shared by the Windows engine and tests.

use std::path::Path;

pub const APP_VERSION: &str = "0.7.1";
pub const PRODUCT_NAME: &str = "AOOSTAR LCD";
pub const PUBLISHER: &str = "AOOSTAR contributors";
pub const UNINSTALL_REG_SUBKEY: &str =
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\AOOSTAR LCD";
pub const START_MENU_SHORTCUT_NAME: &str = "AOOSTAR LCD.lnk";
pub const DESKTOP_SHORTCUT_NAME: &str = "AOOSTAR LCD.lnk";
pub const INSTALL_DIR_NAME: &str = "AOOSTAR LCD";

/// String values written under `HKLM\<UNINSTALL_REG_SUBKEY>`.
pub fn uninstall_registry_values(destination: &Path, version: &str) -> Vec<(&'static str, String)> {
    let launcher = destination.join("aster-launcher.exe");
    let uninstaller = destination.join("uninstall.exe");
    vec![
        ("DisplayName", PRODUCT_NAME.to_string()),
        ("DisplayVersion", version.to_string()),
        ("Publisher", PUBLISHER.to_string()),
        ("InstallLocation", destination.display().to_string()),
        ("DisplayIcon", format!("{},0", launcher.display())),
        ("UninstallString", format!("\"{}\"", uninstaller.display())),
    ]
}

/// EstimatedSize registry value in KiB (minimum 1).
pub fn estimated_size_kb(total_bytes: u64) -> u32 {
    let kb = total_bytes.div_ceil(1024).max(1);
    u32::try_from(kb).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn registry_entry_matches_apps_and_features_contract() {
        assert_eq!(
            UNINSTALL_REG_SUBKEY,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\AOOSTAR LCD"
        );
        let dest = PathBuf::from(r"C:\Program Files\AOOSTAR LCD");
        let values = uninstall_registry_values(&dest, APP_VERSION);
        let get = |name: &str| {
            values
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.as_str())
        };
        assert_eq!(get("DisplayName"), Some("AOOSTAR LCD"));
        assert_eq!(get("DisplayVersion"), Some("0.7.1"));
        assert_eq!(get("Publisher"), Some("AOOSTAR contributors"));
        assert_eq!(
            get("InstallLocation"),
            Some(dest.display().to_string().as_str())
        );
        let launcher = dest.join("aster-launcher.exe");
        let uninstaller = dest.join("uninstall.exe");
        assert_eq!(
            get("DisplayIcon"),
            Some(format!("{},0", launcher.display()).as_str())
        );
        assert_eq!(
            get("UninstallString"),
            Some(format!("\"{}\"", uninstaller.display()).as_str())
        );
    }

    #[test]
    fn shortcut_names_and_size_rounding() {
        assert_eq!(START_MENU_SHORTCUT_NAME, "AOOSTAR LCD.lnk");
        assert_eq!(DESKTOP_SHORTCUT_NAME, "AOOSTAR LCD.lnk");
        assert_eq!(estimated_size_kb(0), 1);
        assert_eq!(estimated_size_kb(1), 1);
        assert_eq!(estimated_size_kb(1025), 2);
        assert_eq!(estimated_size_kb(10 * 1024 * 1024), 10 * 1024);
    }
}
