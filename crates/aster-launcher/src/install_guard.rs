// SPDX-License-Identifier: MIT OR Apache-2.0

//! Windows startup guard for the elevated launcher installation directory.
//!
//! `aster-launcher.exe` runs elevated (`requireAdministrator`), so it must not
//! load code or configuration from a directory that non-administrators can
//! modify. This module runs at the very start of `main()` — before WebView2
//! detection, Tauri, logging, or any config/file write — and refuses to start
//! (with a native message box, exit code 1) when the installation directory:
//!
//! - is or contains a symlink/junction/reparse point,
//! - is owned by anything other than Administrators, LocalSystem or
//!   TrustedInstaller (the owner can rewrite the DACL), or
//! - has a DACL that allows a non-trusted SID any write/delete/modify right,
//!   including generic rights and per-file ACEs on key files.
//!
//! The check is intentionally conservative (fail closed). Required
//! subdirectories/executables must exist. Unix builds skip the Win32 checks;
//! the pure helpers are compiled and unit-tested on all platforms.

#![cfg_attr(windows, allow(unsafe_code))]

use std::path::{Path, PathBuf};

/// Trusted owner SIDs: BUILTIN\Administrators, LocalSystem and TrustedInstaller.
pub const TRUSTED_SID_STRINGS: [&str; 3] = [
    "S-1-5-32-544",
    "S-1-5-18",
    "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464",
];

// Access-mask bits that permit modifying the installation.
pub const FILE_WRITE_DATA: u32 = 0x0000_0002;
pub const FILE_APPEND_DATA: u32 = 0x0000_0004;
pub const FILE_WRITE_EA: u32 = 0x0000_0010;
pub const FILE_DELETE_CHILD: u32 = 0x0000_0040;
pub const FILE_WRITE_ATTRIBUTES: u32 = 0x0000_0100;
pub const DELETE: u32 = 0x0001_0000;
pub const WRITE_DAC: u32 = 0x0004_0000;
pub const WRITE_OWNER: u32 = 0x0008_0000;
pub const ACCESS_SYSTEM_SECURITY: u32 = 0x0100_0000;
pub const GENERIC_ALL: u32 = 0x1000_0000;
pub const GENERIC_WRITE: u32 = 0x4000_0000;

/// Any of these bits granted to an untrusted SID is a refusal.
pub const DANGEROUS_ACCESS_MASK: u32 = FILE_WRITE_DATA
    | FILE_APPEND_DATA
    | FILE_WRITE_EA
    | FILE_WRITE_ATTRIBUTES
    | DELETE
    | FILE_DELETE_CHILD
    | WRITE_DAC
    | WRITE_OWNER
    | GENERIC_WRITE
    | GENERIC_ALL
    | ACCESS_SYSTEM_SECURITY;

pub const REFUSAL_TITLE: &str = "AOOSTAR LCD - unsafe installation folder";

/// Required subdirectories relative to the installation directory.
pub const REQUIRED_DIRS: &[&[&str]] = &[
    &["bin"],
    &["hwbridge"],
    &["hwbridge", "lib"],
    &["cfg"],
    &["fonts"],
];

/// Required executables relative to the installation directory (the running
/// executable itself is checked separately via `current_exe`).
pub const REQUIRED_FILES: &[&[&str]] = &[
    &["bin", "aster-sysinfo.exe"],
    &["bin", "asterctl.exe"],
    &["hwbridge", "HwBridge.exe"],
];

/// Returns true when an ACE mask contains any write/delete/modify right.
pub fn mask_grants_write_or_delete(mask: u32) -> bool {
    mask & DANGEROUS_ACCESS_MASK != 0
}

/// Trusted owner/trustee SID strings.
pub fn trusted_sid_strings() -> &'static [&'static str] {
    &TRUSTED_SID_STRINGS
}

pub fn join_parts(base: &Path, parts: &[&str]) -> PathBuf {
    parts
        .iter()
        .fold(base.to_path_buf(), |path, part| path.join(part))
}

pub fn refusal_message(reason: &str) -> String {
    format!(
        "AOOSTAR LCD refused to start because this installation folder is not protected from \
non-administrators.\n\n{reason}\n\nAOOSTAR LCD runs elevated and must be installed in an \
administrator-only folder such as C:\\Program Files\\AOOSTAR LCD. Run install.ps1 from the \
extracted zip instead of starting the launcher from Downloads, Desktop or another \
user-writable folder."
    )
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::ffi::OsStr;
    use std::mem::size_of;
    use std::os::windows::ffi::OsStrExt;

    use windows_sys::Win32::Foundation::{ERROR_SUCCESS, HLOCAL, LocalFree};
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSidToSidW, GetNamedSecurityInfoW, SE_FILE_OBJECT,
    };
    use windows_sys::Win32::Security::{
        ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, ACL_SIZE_INFORMATION, AclSizeInformation,
        DACL_SECURITY_INFORMATION, EqualSid, GetAce, GetAclInformation, IsValidSid,
        OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, GetFileAttributesW,
        INVALID_FILE_ATTRIBUTES,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MessageBoxW,
    };

    const ACCESS_ALLOWED_ACE_TYPE: u8 = 0;
    const ACCESS_DENIED_ACE_TYPE: u8 = 1;
    // Object/callback allow ACEs whose mask/SID layout we do not parse here:
    // fail closed rather than risk missing an untrusted write grant.
    const ACCESS_ALLOWED_COMPOUND_ACE_TYPE: u8 = 4;
    const ACCESS_ALLOWED_OBJECT_ACE_TYPE: u8 = 5;
    const ACCESS_ALLOWED_CALLBACK_ACE_TYPE: u8 = 9;
    const ACCESS_ALLOWED_CALLBACK_OBJECT_ACE_TYPE: u8 = 11;
    const MAX_REPARSE_WALK_DEPTH: u32 = 32;

    fn wide(value: &OsStr) -> Vec<u16> {
        value.encode_wide().chain(std::iter::once(0)).collect()
    }

    fn wide_str(value: &str) -> Vec<u16> {
        wide(OsStr::new(value))
    }

    fn file_attributes(path: &Path) -> Result<u32, String> {
        let wide_path = wide(path.as_os_str());
        // SAFETY: `wide_path` is a valid NUL-terminated UTF-16 path.
        let attrs = unsafe { GetFileAttributesW(wide_path.as_ptr()) };
        if attrs == INVALID_FILE_ATTRIBUTES {
            return Err(format!(
                "{} is missing or its attributes cannot be read",
                path.display()
            ));
        }
        Ok(attrs)
    }

    /// Rejects reparse points on the path itself and on every ancestor, then
    /// returns the path's file attributes.
    fn attributes_without_reparse(path: &Path) -> Result<u32, String> {
        let mut target_attrs = None;
        for ancestor in path.ancestors() {
            if ancestor.as_os_str().is_empty() {
                continue;
            }
            let attrs = file_attributes(ancestor)?;
            if attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return Err(format!(
                    "{} is a symlink, junction or other reparse point",
                    ancestor.display()
                ));
            }
            if ancestor == path {
                target_attrs = Some(attrs);
            }
        }
        target_attrs.ok_or_else(|| format!("{} has no path components", path.display()))
    }

    struct TrustedSids {
        sids: Vec<PSID>,
    }

    impl TrustedSids {
        fn load() -> Result<Self, String> {
            let mut sids = Vec::with_capacity(TRUSTED_SID_STRINGS.len());
            for sid_text in trusted_sid_strings().iter().copied() {
                let wide_sid = wide_str(sid_text);
                let mut sid: PSID = std::ptr::null_mut();
                // SAFETY: `wide_sid` is NUL-terminated UTF-16 and `sid` is a
                // valid out pointer; on success the allocated SID is freed in
                // `Drop`.
                let ok = unsafe { ConvertStringSidToSidW(wide_sid.as_ptr(), &mut sid) };
                if ok == 0 || sid.is_null() {
                    for existing in sids {
                        // SAFETY: allocated by ConvertStringSidToSidW.
                        unsafe {
                            LocalFree(existing as HLOCAL);
                        }
                    }
                    return Err(format!("failed to parse trusted SID {sid_text}"));
                }
                sids.push(sid);
            }
            Ok(Self { sids })
        }

        fn is_trusted(&self, sid: PSID) -> bool {
            self.sids.iter().any(|trusted| {
                // SAFETY: all pointers are valid SIDs (converted above or
                // validated by the caller).
                unsafe { EqualSid(sid, *trusted) != 0 }
            })
        }
    }

    impl Drop for TrustedSids {
        fn drop(&mut self) {
            for sid in self.sids.drain(..) {
                // SAFETY: allocated by ConvertStringSidToSidW.
                unsafe {
                    LocalFree(sid as HLOCAL);
                }
            }
        }
    }

    struct SecurityInfo {
        descriptor: PSECURITY_DESCRIPTOR,
        owner: PSID,
        dacl: *mut ACL,
    }

    impl SecurityInfo {
        fn query(path: &Path) -> Result<Self, String> {
            let wide_path = wide(path.as_os_str());
            let mut owner: PSID = std::ptr::null_mut();
            let mut dacl: *mut ACL = std::ptr::null_mut();
            let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
            // SAFETY: `wide_path` is NUL-terminated UTF-16; all out pointers
            // are valid for the duration of the call. The returned descriptor
            // owns the owner/DACL memory and is freed in Drop.
            let status = unsafe {
                GetNamedSecurityInfoW(
                    wide_path.as_ptr(),
                    SE_FILE_OBJECT,
                    OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                    &mut owner,
                    std::ptr::null_mut(),
                    &mut dacl,
                    std::ptr::null_mut(),
                    &mut descriptor,
                )
            };
            if status != ERROR_SUCCESS {
                return Err(format!(
                    "{}: cannot read owner/DACL (Windows error {status})",
                    path.display()
                ));
            }
            if owner.is_null() {
                // SAFETY: descriptor came from GetNamedSecurityInfoW.
                unsafe {
                    LocalFree(descriptor as HLOCAL);
                }
                return Err(format!(
                    "{}: no owner in security descriptor",
                    path.display()
                ));
            }
            if dacl.is_null() {
                // A NULL DACL grants everyone full access; fail closed.
                // SAFETY: descriptor came from GetNamedSecurityInfoW.
                unsafe {
                    LocalFree(descriptor as HLOCAL);
                }
                return Err(format!(
                    "{}: has a NULL DACL (allows everyone full access)",
                    path.display()
                ));
            }
            Ok(Self {
                descriptor,
                owner,
                dacl,
            })
        }
    }

    impl Drop for SecurityInfo {
        fn drop(&mut self) {
            // SAFETY: descriptor came from GetNamedSecurityInfoW.
            unsafe {
                LocalFree(self.descriptor as HLOCAL);
            }
        }
    }

    fn check_dacl(path: &Path, info: &SecurityInfo, trusted: &TrustedSids) -> Result<(), String> {
        if !trusted.is_trusted(info.owner) {
            return Err(format!(
                "{} is owned by a non-administrator account (an owner can rewrite permissions)",
                path.display()
            ));
        }

        let mut size_info = ACL_SIZE_INFORMATION::default();
        // SAFETY: `dacl` is a valid ACL from GetNamedSecurityInfoW; the output
        // buffer has the requested size.
        let ok = unsafe {
            GetAclInformation(
                info.dacl,
                (&mut size_info as *mut ACL_SIZE_INFORMATION).cast(),
                size_of::<ACL_SIZE_INFORMATION>() as u32,
                AclSizeInformation,
            )
        };
        if ok == 0 {
            return Err(format!("{}: GetAclInformation failed", path.display()));
        }

        for index in 0..size_info.AceCount {
            let mut ace_ptr: *mut core::ffi::c_void = std::ptr::null_mut();
            // SAFETY: index is below AceCount; `ace_ptr` is a valid out pointer.
            let ok = unsafe { GetAce(info.dacl, index, &mut ace_ptr) };
            if ok == 0 || ace_ptr.is_null() {
                return Err(format!("{}: GetAce failed for ACE {index}", path.display()));
            }
            // SAFETY: every ACE starts with ACE_HEADER and is valid while the
            // owning security descriptor lives.
            let header = unsafe { *(ace_ptr as *const ACE_HEADER) };
            match header.AceType {
                ACCESS_ALLOWED_ACE_TYPE => {
                    if (header.AceSize as usize) < size_of::<ACCESS_ALLOWED_ACE>() {
                        return Err(format!("{}: malformed allow ACE", path.display()));
                    }
                    // SAFETY: checked AceType and AceSize above; pointer is
                    // aligned for ACCESS_ALLOWED_ACE per Win32 ACL layout.
                    let ace = unsafe { &*(ace_ptr as *const ACCESS_ALLOWED_ACE) };
                    let mask = ace.Mask;
                    if mask_grants_write_or_delete(mask) {
                        // SAFETY: SidStart is the first DWORD of the embedded
                        // SID in an ACCESS_ALLOWED_ACE.
                        let sid = std::ptr::addr_of!(ace.SidStart)
                            .cast_mut()
                            .cast::<core::ffi::c_void>() as PSID;
                        // SAFETY: `sid` points into the ACE; IsValidSid only
                        // reads the SID header/sub-authorities.
                        if unsafe { IsValidSid(sid) } == 0 {
                            return Err(format!(
                                "{}: allow ACE {index} has an invalid trustee SID",
                                path.display()
                            ));
                        }
                        if !trusted.is_trusted(sid) {
                            return Err(format!(
                                "{}: grants write/delete/ACL rights (mask 0x{mask:08X}) to a non-administrator account",
                                path.display()
                            ));
                        }
                    }
                }
                ACCESS_DENIED_ACE_TYPE => {
                    // Deny ACEs cannot grant access.
                }
                ACCESS_ALLOWED_COMPOUND_ACE_TYPE
                | ACCESS_ALLOWED_OBJECT_ACE_TYPE
                | ACCESS_ALLOWED_CALLBACK_ACE_TYPE
                | ACCESS_ALLOWED_CALLBACK_OBJECT_ACE_TYPE => {
                    return Err(format!(
                        "{}: contains an unsupported allow ACE type {} (failing closed)",
                        path.display(),
                        header.AceType
                    ));
                }
                _ => {
                    // Audit/alarm/mandatory-label/resource-attribute ACEs do
                    // not grant file access.
                }
            }
        }
        Ok(())
    }

    fn check_object(path: &Path, trusted: &TrustedSids) -> Result<(), String> {
        let info = SecurityInfo::query(path)?;
        check_dacl(path, &info, trusted)
    }

    fn walk_tree(dir: &Path, trusted: &TrustedSids, depth: u32) -> Result<(), String> {
        if depth > MAX_REPARSE_WALK_DEPTH {
            return Err(format!(
                "{}: directory tree is too deep to verify",
                dir.display()
            ));
        }
        let entries = std::fs::read_dir(dir)
            .map_err(|err| format!("{}: cannot list directory: {err}", dir.display()))?;
        for entry in entries {
            let entry =
                entry.map_err(|err| format!("{}: cannot read entry: {err}", dir.display()))?;
            let path = entry.path();
            let attrs = attributes_without_reparse(&path)?;
            check_object(&path, trusted)?;
            if attrs & FILE_ATTRIBUTE_DIRECTORY != 0 {
                walk_tree(&path, trusted, depth + 1)?;
            }
        }
        Ok(())
    }

    fn check_install_dir() -> Result<(), String> {
        let exe = std::env::current_exe()
            .map_err(|err| format!("cannot determine the running executable path: {err}"))?;
        let base_dir = exe
            .parent()
            .ok_or_else(|| format!("{} has no parent directory", exe.display()))?;

        let trusted = TrustedSids::load()?;

        // Base directory itself must not be/contain a reparse point and must
        // be owned by a trusted SID with a safe DACL.
        let base_attrs = attributes_without_reparse(base_dir)?;
        if base_attrs & FILE_ATTRIBUTE_DIRECTORY == 0 {
            return Err(format!(
                "{} is not the installation directory",
                base_dir.display()
            ));
        }
        check_object(base_dir, &trusted)?;

        for parts in REQUIRED_DIRS {
            let dir = join_parts(base_dir, parts);
            let attrs = attributes_without_reparse(&dir)?;
            if attrs & FILE_ATTRIBUTE_DIRECTORY == 0 || attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return Err(format!(
                    "{}: required installation directory is missing or invalid",
                    dir.display()
                ));
            }
            check_object(&dir, &trusted)?;
        }

        for parts in REQUIRED_FILES {
            let file = join_parts(base_dir, parts);
            let attrs = attributes_without_reparse(&file)?;
            if attrs & FILE_ATTRIBUTE_DIRECTORY != 0 {
                return Err(format!(
                    "{}: expected an executable file, found a directory",
                    file.display()
                ));
            }
            check_object(&file, &trusted)?;
        }

        // The running executable itself is one of the key files too.
        let exe_attrs = attributes_without_reparse(&exe)?;
        if exe_attrs & FILE_ATTRIBUTE_DIRECTORY != 0 {
            return Err(format!("{} is not an executable file", exe.display()));
        }
        check_object(&exe, &trusted)?;

        // Check every existing entry under the install directory as well so a
        // per-file ACE (including on hwbridge\lib\*.dll, launcher.toml, ...)
        // cannot slip through.
        walk_tree(base_dir, &trusted, 0)?;
        Ok(())
    }

    fn show_refusal_dialog(reason: &str) {
        let text_w = wide_str(&refusal_message(reason));
        let caption_w = wide_str(REFUSAL_TITLE);
        // SAFETY: both strings are valid NUL-terminated UTF-16; a null owner
        // window is allowed and MB_OK/ICONERROR/SETFOREGROUND is valid.
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                text_w.as_ptr(),
                caption_w.as_ptr(),
                MB_OK | MB_ICONERROR | MB_SETFOREGROUND,
            );
        }
    }

    pub fn verify_install_dir() -> bool {
        match check_install_dir() {
            Ok(()) => true,
            Err(reason) => {
                show_refusal_dialog(&reason);
                false
            }
        }
    }
}

#[cfg(windows)]
pub use win::verify_install_dir;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trusted_sids_are_exactly_administrators_system_and_trustedinstaller() {
        assert_eq!(
            trusted_sid_strings(),
            [
                "S-1-5-32-544",
                "S-1-5-18",
                "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464",
            ]
        );
    }

    #[test]
    fn dangerous_mask_includes_write_delete_acl_owner_generic_and_sacl_rights() {
        let each = [
            FILE_WRITE_DATA,
            FILE_APPEND_DATA,
            FILE_WRITE_EA,
            FILE_WRITE_ATTRIBUTES,
            DELETE,
            FILE_DELETE_CHILD,
            WRITE_DAC,
            WRITE_OWNER,
            GENERIC_WRITE,
            GENERIC_ALL,
            ACCESS_SYSTEM_SECURITY,
        ];
        for bit in each {
            assert!(mask_grants_write_or_delete(bit), "mask bit {bit:#x}");
        }
        assert!(mask_grants_write_or_delete(
            each.iter().fold(0, |acc, bit| acc | bit)
        ));
        assert!(!mask_grants_write_or_delete(0));
        // Standard read/execute mask (FILE_GENERIC_READ | FILE_GENERIC_EXECUTE)
        // must not trip the guard.
        assert!(!mask_grants_write_or_delete(0x0012_0089));
        assert!(!mask_grants_write_or_delete(0x0012_00A0));
    }

    #[test]
    fn required_paths_cover_key_dirs_and_executables() {
        let base = Path::new("C:\\Program Files\\AOOSTAR LCD");
        let dirs: Vec<PathBuf> = REQUIRED_DIRS
            .iter()
            .map(|parts| join_parts(base, parts))
            .collect();
        for parts in [
            &["bin"][..],
            &["hwbridge"][..],
            &["hwbridge", "lib"][..],
            &["cfg"][..],
            &["fonts"][..],
        ] {
            let expected = join_parts(base, parts);
            assert!(dirs.contains(&expected), "missing {expected:?} in {dirs:?}");
        }
        let files: Vec<PathBuf> = REQUIRED_FILES
            .iter()
            .map(|parts| join_parts(base, parts))
            .collect();
        for parts in [
            &["bin", "aster-sysinfo.exe"][..],
            &["bin", "asterctl.exe"][..],
            &["hwbridge", "HwBridge.exe"][..],
        ] {
            let expected = join_parts(base, parts);
            assert!(
                files.contains(&expected),
                "missing {expected:?} in {files:?}"
            );
        }
    }

    #[test]
    fn refusal_message_explains_elevated_install_requirement() {
        let message = refusal_message("example reason");
        assert!(message.contains("example reason"));
        assert!(message.contains("C:\\Program Files\\AOOSTAR LCD"));
        assert!(message.contains("install.ps1"));
        assert!(message.contains("user-writable"));
        assert_eq!(REFUSAL_TITLE, "AOOSTAR LCD - unsafe installation folder");
    }
}
