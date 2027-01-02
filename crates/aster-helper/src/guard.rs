// SPDX-License-Identifier: MIT OR Apache-2.0

//! Install-directory and log-path guard for the elevated Windows helper
//! service.
//!
//! `aster-helper.exe` runs as LocalSystem (and `--install-service` runs
//! elevated), so it must not load code or configuration from a directory that
//! non-administrators can modify, and it must not write logs into a directory
//! or file that an unprivileged user can redirect. The guard is called by
//! `--install-service` and at service startup before any HwBridge/sensor
//! action; the interactive `aster-launcher.exe` is `asInvoker` and uses
//! [`verify_install_dir_at`] as a pre-UAC check (defense-in-depth only — the
//! real boundary is a signed installer).
//!
//! For the installation directory (root, every subdirectory/file, and every
//! existing ancestor up to the drive root) it refuses when:
//!
//! - any path is or contains a symlink/junction/reparse point (ancestors are
//!   checked too),
//! - the owner is anything other than Administrators, LocalSystem or
//!   TrustedInstaller (the owner can rewrite the DACL), or
//! - an applicable allow ACE grants dangerous rights to a non-trusted SID.
//!   `INHERIT_ONLY_ACE` entries are skipped when evaluating an object itself
//!   (they apply to children, which are checked individually); ancestors use
//!   the narrow hijack mask (DELETE, FILE_DELETE_CHILD, WRITE_DAC,
//!   WRITE_OWNER, GENERIC_ALL, ACCESS_SYSTEM_SECURITY) so default `C:\` and
//!   `C:\Program Files` ACLs (which allow creating entries and contain
//!   inherit-only broad ACEs) are accepted, while the install root/subdirs/
//!   files use the full write/delete/ACL mask.
//!
//! For `%ProgramData%\aoostar-rs\logs` (helper/HwBridge logs) it verifies the
//! ProgramData ancestor chain, the locked log directories and existing log
//! files (no reparse points/hardlinks, trusted owner, no non-admin write/
//! delete/ACL rights), and opens log files with `FILE_FLAG_OPEN_REPARSE_POINT`
//! plus post-open handle checks. If verification fails the helper fails closed
//! for file logging (debugger output only) instead of writing to an untrusted
//! path.
//!
//! Unix builds skip the Win32 checks; the pure helpers (`install_root_from_exe`,
//! `evaluate_acl`, `DaclScope`, log name/path predicates) are compiled and
//! unit-tested on all platforms.

#![allow(unsafe_code)]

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

/// Any of these bits granted to an untrusted SID is a refusal for objects we
/// own/write (install root, subdirs/files, log dirs/files).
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

/// Narrow hijack mask for ancestor directories (e.g. `C:\`, `C:\Program
/// Files`, `C:\ProgramData`): users may create folders/entries under an
/// ancestor (FILE_WRITE_DATA/APPEND/ADD_SUBDIRECTORY), so those bits are not
/// treated as hijack rights there, but delete/replace/re-ACL rights are.
pub const ANCESTOR_HIJACK_MASK: u32 =
    DELETE | FILE_DELETE_CHILD | WRITE_DAC | WRITE_OWNER | GENERIC_ALL | ACCESS_SYSTEM_SECURITY;

/// Drive-root ancestors (e.g. `C:\`, `D:\`) cannot be renamed/deleted, so
/// the DELETE bit is ignored for them (owner correction from review #2);
/// all other hijack bits still apply.
pub const DRIVE_ROOT_ANCESTOR_MASK: u32 = ANCESTOR_HIJACK_MASK & !DELETE;

pub const INHERIT_ONLY_ACE: u8 = 0x08;

// ACE type values from WinNT.h (kept cross-platform for pure tests).
pub const ACE_TYPE_ACCESS_ALLOWED: u8 = 0;
pub const ACE_TYPE_ACCESS_DENIED: u8 = 1;
pub const ACE_TYPE_ACCESS_ALLOWED_COMPOUND: u8 = 4;
pub const ACE_TYPE_ACCESS_ALLOWED_OBJECT: u8 = 5;
pub const ACE_TYPE_ACCESS_ALLOWED_CALLBACK: u8 = 9;
pub const ACE_TYPE_ACCESS_ALLOWED_CALLBACK_OBJECT: u8 = 11;

/// `FILE_ATTRIBUTE_REPARSE_POINT` (symlinks, junctions, mount points, ...).
pub const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;

/// Refusal title shown by the elevated helper installer.
pub const REFUSAL_TITLE: &str = "AOOSTAR LCD - unsafe installation folder";

/// Required subdirectories relative to the installation directory.
pub const REQUIRED_DIRS: &[&[&str]] = &[
    &["bin"],
    &["hwbridge"],
    &["hwbridge", "lib"],
    &["cfg"],
    &["fonts"],
];

/// Required executables/config/data files relative to the installation
/// directory (the running helper executable itself is checked separately via
/// `current_exe`).
pub const REQUIRED_FILES: &[&[&str]] = &[
    &["aster-launcher.exe"],
    &["bin", "aster-helper.exe"],
    &["bin", "aster-sysinfo.exe"],
    &["bin", "asterctl.exe"],
    &["hwbridge", "HwBridge.exe"],
    &["hwbridge", "HwBridge.exe.config"],
    &["hwbridge", "lib", "LibreHardwareMonitorLib.dll"],
];

/// Returns true when an ACE mask contains any object write/delete/ACL right.
pub fn mask_grants_write_or_delete(mask: u32) -> bool {
    mask & DANGEROUS_ACCESS_MASK != 0
}

/// Returns true when an ancestor ACE mask contains a hijack right.
pub fn mask_grants_hijack_rights(mask: u32) -> bool {
    mask & ANCESTOR_HIJACK_MASK != 0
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

/// Whether a Win32 ACE header is inherit-only (`INHERIT_ONLY_ACE`).
pub fn ace_is_inherit_only(ace_flags: u8) -> bool {
    ace_flags & INHERIT_ONLY_ACE != 0
}

/// Whether file attributes mark a reparse point.
pub fn attributes_are_reparse(attributes: u32) -> bool {
    attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

/// Log files must not have additional hard links (a privileged append must not
/// target a file another path also points at).
pub fn hardlink_count_is_safe(link_count: u32) -> bool {
    link_count <= 1
}

/// Allowed helper log file names (the only filenames the service opens).
pub fn log_file_name_allowed(name: &str) -> bool {
    name.eq_ignore_ascii_case("aster-helper.log") || name.eq_ignore_ascii_case("hwbridge.log")
}

/// Pure Windows absolute/drive-qualified path check (`C:\...`, `C:/...`,
/// `\\server\share\...`); rejects relative paths and drive-relative
/// `C:foo` paths. Kept platform-independent so it is unit-testable on Linux.
pub fn is_windows_absolute_path_str(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
    {
        return true;
    }
    value.starts_with(r"\\") || value.starts_with("//")
}

/// True for a Windows drive root such as `C:\` or `D:/` (exactly three
/// characters: letter, colon, slash/backslash).
pub fn is_drive_root_path(path: &Path) -> bool {
    let value = path.to_string_lossy();
    let bytes = value.as_bytes();
    bytes.len() == 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
}

/// Validates the fixed `ProgramData\aoostar-rs\logs` path structure.
pub fn validate_logs_dir_structure(logs_dir: &Path) -> Result<(), String> {
    let logs_name = logs_dir
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("{} has no directory name", logs_dir.display()))?;
    if !logs_name.eq_ignore_ascii_case("logs") {
        return Err(format!(
            "{} is not the helper logs directory (expected name 'logs')",
            logs_dir.display()
        ));
    }
    let root = logs_dir
        .parent()
        .ok_or_else(|| format!("{} has no parent directory", logs_dir.display()))?;
    let root_name = root
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("{} has no directory name", root.display()))?;
    if !root_name.eq_ignore_ascii_case(crate::PROGRAM_DATA_SUBDIR) {
        return Err(format!(
            "{} is not under the expected '{}' ProgramData directory",
            logs_dir.display(),
            crate::PROGRAM_DATA_SUBDIR
        ));
    }
    let program_data = root
        .parent()
        .ok_or_else(|| format!("{} has no ProgramData parent", root.display()))?;
    if program_data.as_os_str().is_empty() {
        return Err(format!(
            "{} has no ProgramData base path",
            logs_dir.display()
        ));
    }
    Ok(())
}

/// Pure path helper: `(root, logs_dir, helper_log, hwbridge_log)` under a
/// supplied ProgramData base.
pub fn log_paths_from_program_data(program_data: &Path) -> (PathBuf, PathBuf, PathBuf, PathBuf) {
    let root = program_data.join(crate::PROGRAM_DATA_SUBDIR);
    let logs = root.join("logs");
    let helper = logs.join("aster-helper.log");
    let hwbridge = logs.join("hwbridge.log");
    (root, logs, helper, hwbridge)
}

/// SDDL applied atomically when the helper/installer creates ProgramData log
/// directories: owner Administrators, protected DACL, SYSTEM + Administrators
/// Full control, Users Read+Execute (no write/delete/ACL/owner rights and no
/// inherit-only grants).
pub const PROGRAM_DATA_LOGS_SDDL: &str =
    "O:BAG:SYD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1200A9;;;BU)";

/// Pure decision for preparing a ProgramData log directory entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnsureDirDecision {
    /// Missing -> create with creation-time restrictive ACL.
    Create,
    /// Existing and passes strict owner/DACL/reparse check -> keep.
    Keep,
    /// Existing but unsafe/wrong type/reparse -> quarantine by rename and
    /// create a fresh restricted directory.
    QuarantineAndCreate,
}

pub fn ensure_dir_decision(exists: bool, safe: bool) -> EnsureDirDecision {
    if !exists {
        EnsureDirDecision::Create
    } else if safe {
        EnsureDirDecision::Keep
    } else {
        EnsureDirDecision::QuarantineAndCreate
    }
}

/// Pure quarantine leaf name: `<leaf>.insecure-<timestamp>-<suffix>`.
pub fn quarantine_leaf_name(leaf: &str, timestamp: &str, suffix: &str) -> String {
    format!("{leaf}.insecure-{timestamp}-{suffix}")
}

/// DACL evaluation scope: object itself (full write/delete/ACL mask) or an
/// existing ancestor (narrow hijack mask).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DaclScope {
    Object,
    Ancestor,
    DriveRootAncestor,
}

impl DaclScope {
    pub fn dangerous_mask(self) -> u32 {
        match self {
            DaclScope::Object => DANGEROUS_ACCESS_MASK,
            DaclScope::Ancestor => ANCESTOR_HIJACK_MASK,
            DaclScope::DriveRootAncestor => DRIVE_ROOT_ANCESTOR_MASK,
        }
    }

    pub fn for_ancestor(path: &Path) -> Self {
        if is_drive_root_path(path) {
            DaclScope::DriveRootAncestor
        } else {
            DaclScope::Ancestor
        }
    }
}

/// One ACE expressed in platform-independent form for [`evaluate_acl`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AclAce {
    pub ace_type: u8,
    pub ace_flags: u8,
    pub mask: u32,
    pub trustee_trusted: bool,
    pub sid_valid: bool,
}

impl AclAce {
    /// Convenience constructor for an allow ACE (tests and pure fixtures).
    pub fn allow(mask: u32, trustee_trusted: bool) -> Self {
        Self {
            ace_type: ACE_TYPE_ACCESS_ALLOWED,
            ace_flags: 0,
            mask,
            trustee_trusted,
            sid_valid: true,
        }
    }

    pub fn allow_with_flags(mask: u32, ace_flags: u8, trustee_trusted: bool) -> Self {
        Self {
            ace_type: ACE_TYPE_ACCESS_ALLOWED,
            ace_flags,
            mask,
            trustee_trusted,
            sid_valid: true,
        }
    }
}

/// Evaluates an owner-trusted flag plus an ACL's ACEs for the object itself
/// (not its children): inherit-only ACEs are skipped, deny/audit ACEs are
/// ignored, unsupported applicable allow ACEs fail closed, and applicable
/// allow ACEs that grant bits in the scope's mask to a non-trusted/invalid
/// trustee are refused.
pub fn evaluate_acl(
    scope: DaclScope,
    path: &Path,
    owner_trusted: bool,
    aces: &[AclAce],
) -> Result<(), String> {
    if !owner_trusted {
        return Err(format!(
            "{} is owned by a non-administrator account (an owner can rewrite permissions)",
            path.display()
        ));
    }
    let mask_to_check = scope.dangerous_mask();
    for (index, ace) in aces.iter().enumerate() {
        if ace_is_inherit_only(ace.ace_flags) {
            // Inherit-only ACEs apply to children only; each child is checked
            // separately with its own effective non-inherit-only ACEs.
            continue;
        }
        match ace.ace_type {
            ACE_TYPE_ACCESS_ALLOWED => {
                if ace.mask & mask_to_check != 0 {
                    if !ace.sid_valid {
                        return Err(format!(
                            "{}: allow ACE {index} has an invalid trustee SID",
                            path.display()
                        ));
                    }
                    if !ace.trustee_trusted {
                        let rights = match scope {
                            DaclScope::Object => "write/delete/ACL rights",
                            DaclScope::Ancestor | DaclScope::DriveRootAncestor => "hijack rights",
                        };
                        return Err(format!(
                            "{}: grants {rights} (mask 0x{:08X}) to a non-administrator account",
                            path.display(),
                            ace.mask
                        ));
                    }
                }
            }
            ACE_TYPE_ACCESS_DENIED => {
                // Deny ACEs cannot grant access.
            }
            ACE_TYPE_ACCESS_ALLOWED_COMPOUND
            | ACE_TYPE_ACCESS_ALLOWED_OBJECT
            | ACE_TYPE_ACCESS_ALLOWED_CALLBACK
            | ACE_TYPE_ACCESS_ALLOWED_CALLBACK_OBJECT => {
                return Err(format!(
                    "{}: contains an unsupported allow ACE type {} (failing closed)",
                    path.display(),
                    ace.ace_type
                ));
            }
            _ => {
                // Audit/alarm/mandatory-label/resource-attribute ACEs do not
                // grant file access.
            }
        }
    }
    Ok(())
}

pub fn refusal_message(reason: &str) -> String {
    format!(
        "AOOSTAR LCD refused to run the privileged helper from an installation folder that is not \
protected from non-administrators.\n\n{reason}\n\nThe helper service runs as LocalSystem and must be installed in an \
administrator-only folder such as C:\\Program Files\\AOOSTAR LCD. Run install.ps1 from the \
extracted zip; do not run the helper from Downloads, Desktop or another user-writable folder."
    )
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::ffi::OsStr;
    use std::mem::size_of;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use std::os::windows::io::AsRawHandle;

    use windows_sys::Win32::Foundation::{ERROR_SUCCESS, HLOCAL, LocalFree};
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, ConvertStringSidToSidW,
        GetNamedSecurityInfoW, SE_FILE_OBJECT,
    };
    use windows_sys::Win32::Security::{
        ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, ACL_SIZE_INFORMATION, AclSizeInformation,
        DACL_SECURITY_INFORMATION, EqualSid, GetAce, GetAclInformation, IsValidSid,
        OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, CreateDirectoryW, FILE_ATTRIBUTE_DIRECTORY,
        FILE_FLAG_OPEN_REPARSE_POINT, GetFileAttributesW, GetFileInformationByHandle,
        GetFinalPathNameByHandleW, INVALID_FILE_ATTRIBUTES,
    };
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::System::Diagnostics::Debug::OutputDebugStringW;
    use windows_sys::Win32::UI::Shell::{FOLDERID_ProgramData, SHGetKnownFolderPath};

    use crate::helper_executable_path;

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
            if attributes_are_reparse(attrs) {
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

    fn check_dacl(
        path: &Path,
        info: &SecurityInfo,
        trusted: &TrustedSids,
        scope: DaclScope,
    ) -> Result<(), String> {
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

        let mut aces = Vec::with_capacity(size_info.AceCount as usize);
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
                ACE_TYPE_ACCESS_ALLOWED => {
                    if (header.AceSize as usize) < size_of::<ACCESS_ALLOWED_ACE>() {
                        return Err(format!("{}: malformed allow ACE", path.display()));
                    }
                    // SAFETY: checked AceType and AceSize above; pointer is
                    // aligned for ACCESS_ALLOWED_ACE per Win32 ACL layout.
                    let ace = unsafe { &*(ace_ptr as *const ACCESS_ALLOWED_ACE) };
                    // SAFETY: SidStart is the first DWORD of the embedded SID
                    // in an ACCESS_ALLOWED_ACE.
                    let sid = std::ptr::addr_of!(ace.SidStart)
                        .cast_mut()
                        .cast::<core::ffi::c_void>() as PSID;
                    // SAFETY: `sid` points into the ACE; IsValidSid only
                    // reads the SID header/sub-authorities.
                    let sid_valid = unsafe { IsValidSid(sid) } != 0;
                    let trustee_trusted = sid_valid && trusted.is_trusted(sid);
                    aces.push(AclAce {
                        ace_type: header.AceType,
                        ace_flags: header.AceFlags,
                        mask: ace.Mask,
                        trustee_trusted,
                        sid_valid,
                    });
                }
                other => {
                    aces.push(AclAce {
                        ace_type: other,
                        ace_flags: header.AceFlags,
                        mask: 0,
                        trustee_trusted: false,
                        sid_valid: false,
                    });
                }
            }
        }
        evaluate_acl(scope, path, trusted.is_trusted(info.owner), &aces)
    }

    fn check_object(path: &Path, trusted: &TrustedSids, scope: DaclScope) -> Result<(), String> {
        let info = SecurityInfo::query(path)?;
        check_dacl(path, &info, trusted, scope)
    }

    fn check_ancestors(base_dir: &Path, trusted: &TrustedSids) -> Result<(), String> {
        for ancestor in base_dir.ancestors().skip(1) {
            if ancestor.as_os_str().is_empty() {
                continue;
            }
            // Validate every *existing* ancestor (a path that does not exist
            // yet may have not-yet-created parent components; the installer
            // still requires the parent to exist when creating directories).
            let meta = match std::fs::symlink_metadata(ancestor) {
                Ok(meta) => meta,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
                Err(err) => {
                    return Err(format!(
                        "{}: cannot inspect ancestor: {err}",
                        ancestor.display()
                    ));
                }
            };
            if attributes_are_reparse(meta.file_attributes()) {
                return Err(format!(
                    "{} is a symlink, junction or other reparse point",
                    ancestor.display()
                ));
            }
            if !meta.is_dir() {
                return Err(format!(
                    "{}: expected an ancestor directory",
                    ancestor.display()
                ));
            }
            // Check the ancestor's own parent chain for reparse points too
            // (the loop visits them, but this also rejects reparse path
            // components above an existing ancestor immediately).
            let _ = attributes_without_reparse(ancestor)?;
            check_object(ancestor, trusted, DaclScope::for_ancestor(ancestor))?;
        }
        Ok(())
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
            check_object(&path, trusted, DaclScope::Object)?;
            if attrs & FILE_ATTRIBUTE_DIRECTORY != 0 {
                walk_tree(&path, trusted, depth + 1)?;
            }
        }
        Ok(())
    }

    fn check_install_dir_at(base_dir: &Path) -> Result<(), String> {
        if base_dir.as_os_str().is_empty() {
            return Err("installation directory must not be empty".to_string());
        }
        let trusted = TrustedSids::load()?;

        // Base directory itself must not be/contain a reparse point and must
        // be owned by a trusted SID with a safe object DACL.
        let base_attrs = attributes_without_reparse(base_dir)?;
        if base_attrs & FILE_ATTRIBUTE_DIRECTORY == 0 {
            return Err(format!(
                "{} is not the installation directory",
                base_dir.display()
            ));
        }
        check_object(base_dir, &trusted, DaclScope::Object)?;
        check_ancestors(base_dir, &trusted)?;

        for parts in REQUIRED_DIRS {
            let dir = join_parts(base_dir, parts);
            let attrs = attributes_without_reparse(&dir)?;
            if attrs & FILE_ATTRIBUTE_DIRECTORY == 0 || attributes_are_reparse(attrs) {
                return Err(format!(
                    "{}: required installation directory is missing or invalid",
                    dir.display()
                ));
            }
            check_object(&dir, &trusted, DaclScope::Object)?;
        }

        for parts in REQUIRED_FILES {
            let file = join_parts(base_dir, parts);
            let attrs = attributes_without_reparse(&file)?;
            if attrs & FILE_ATTRIBUTE_DIRECTORY != 0 {
                return Err(format!(
                    "{}: expected a file, found a directory",
                    file.display()
                ));
            }
            check_object(&file, &trusted, DaclScope::Object)?;
        }

        // Check every existing entry under the install directory as well so a
        // per-file ACE (including on hwbridge\lib\*.dll, launcher.toml, ...)
        // cannot slip through.
        walk_tree(base_dir, &trusted, 0)?;
        Ok(())
    }

    fn normalize_win_path(path: &Path) -> String {
        let raw = path.to_string_lossy().replace('/', "\\");
        if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
            format!(r"\\{rest}")
        } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
            rest.to_string()
        } else {
            raw
        }
    }

    fn windows_paths_equal(left: &Path, right: &Path) -> bool {
        normalize_win_path(left).eq_ignore_ascii_case(&normalize_win_path(right))
    }

    fn verify_open_file_handle(file: &std::fs::File, path: &Path) -> Result<(), String> {
        let meta = file
            .metadata()
            .map_err(|err| format!("{}: cannot read metadata: {err}", path.display()))?;
        if attributes_are_reparse(meta.file_attributes()) {
            return Err(format!(
                "{} is a reparse point (refusing to write through it)",
                path.display()
            ));
        }
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        let handle = file.as_raw_handle() as windows_sys::Win32::Foundation::HANDLE;
        // SAFETY: `handle` is a valid file handle; `info` is a valid out pointer.
        if unsafe { GetFileInformationByHandle(handle, &mut info) } == 0 {
            return Err(format!(
                "{}: GetFileInformationByHandle failed: {}",
                path.display(),
                std::io::Error::last_os_error()
            ));
        }
        if !hardlink_count_is_safe(info.nNumberOfLinks) {
            return Err(format!(
                "{} has {} hard links (refusing to write to a multiply-linked file)",
                path.display(),
                info.nNumberOfLinks
            ));
        }
        let mut buffer = vec![0u16; 1024];
        let len = loop {
            // SAFETY: valid handle and writable UTF-16 buffer.
            let len = unsafe {
                GetFinalPathNameByHandleW(handle, buffer.as_mut_ptr(), buffer.len() as u32, 0)
            };
            if len == 0 {
                return Err(format!(
                    "{}: GetFinalPathNameByHandleW failed: {}",
                    path.display(),
                    std::io::Error::last_os_error()
                ));
            }
            let len = len as usize;
            if len < buffer.len() {
                break len;
            }
            buffer.resize(len + 1, 0);
        };
        let actual = PathBuf::from(std::ffi::OsString::from_wide(&buffer[..len]));
        let expected = std::fs::canonicalize(path)
            .map_err(|err| format!("{}: cannot canonicalize: {err}", path.display()))?;
        if !windows_paths_equal(&actual, &expected) {
            return Err(format!(
                "{}: opened handle resolves to {} instead of {}",
                path.display(),
                actual.display(),
                expected.display()
            ));
        }
        Ok(())
    }

    fn verify_existing_log_file(path: &Path, trusted: &TrustedSids) -> Result<(), String> {
        let meta = match std::fs::symlink_metadata(path) {
            Ok(meta) => meta,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(err) => {
                return Err(format!(
                    "{}: cannot inspect log file path: {err}",
                    path.display()
                ));
            }
        };
        if attributes_are_reparse(meta.file_attributes()) {
            return Err(format!(
                "{} is a symlink, junction or other reparse point",
                path.display()
            ));
        }
        if meta.is_dir() {
            return Err(format!(
                "{}: expected a log file, found a directory",
                path.display()
            ));
        }
        let _ = attributes_without_reparse(path)?;
        check_object(path, trusted, DaclScope::Object)?;
        let mut options = std::fs::OpenOptions::new();
        options
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
        let file = options.open(path).map_err(|err| {
            format!(
                "{}: cannot open log file for verification: {err}",
                path.display()
            )
        })?;
        verify_open_file_handle(&file, path)?;
        Ok(())
    }

    fn rotated_log_path(path: &Path) -> PathBuf {
        let mut name = path.as_os_str().to_os_string();
        name.push(".1");
        PathBuf::from(name)
    }

    fn check_program_data_base(program_data: &Path, trusted: &TrustedSids) -> Result<(), String> {
        let pd_attrs = attributes_without_reparse(program_data)?;
        if pd_attrs & FILE_ATTRIBUTE_DIRECTORY == 0 {
            return Err(format!(
                "{}: ProgramData base is not a directory",
                program_data.display()
            ));
        }
        check_object(program_data, trusted, DaclScope::Ancestor)?;
        check_ancestors(program_data, trusted)?;
        Ok(())
    }

    fn check_logs_dir(logs_dir: &Path) -> Result<(), String> {
        validate_logs_dir_structure(logs_dir)?;
        let root = logs_dir
            .parent()
            .ok_or_else(|| format!("{} has no parent", logs_dir.display()))?;
        let program_data = root
            .parent()
            .ok_or_else(|| format!("{} has no ProgramData parent", logs_dir.display()))?;
        let trusted = TrustedSids::load()?;

        // ProgramData itself is treated as an ancestor (narrow hijack mask)
        // along with its ancestors up to the drive root.
        check_program_data_base(program_data, &trusted)?;

        // The installer/helper prepare both aoostar-rs and logs with the full
        // object mask; they must exist and pass the strict checks.
        for dir in [root, logs_dir] {
            let attrs = attributes_without_reparse(dir)?;
            if attrs & FILE_ATTRIBUTE_DIRECTORY == 0 {
                return Err(format!(
                    "{}: log directory is missing or not a directory",
                    dir.display()
                ));
            }
            check_object(dir, &trusted, DaclScope::Object)?;
        }

        // Validate every existing entry in the logs directory (reparse points,
        // owner, DACL) so pre-created log files cannot redirect writes.
        walk_tree(logs_dir, &trusted, 0)?;
        Ok(())
    }

    /// Resolves `%ProgramData%` via the Win32 Known Folder API
    /// (`FOLDERID_ProgramData`) rather than a user-overridable environment
    /// variable.
    pub fn resolve_program_data_base() -> Result<PathBuf, String> {
        let mut raw_path: windows_sys::core::PWSTR = std::ptr::null_mut();
        // SAFETY: valid known-folder GUID and out pointer; no token needed for
        // the machine ProgramData folder.
        let hr = unsafe {
            SHGetKnownFolderPath(
                &FOLDERID_ProgramData,
                0,
                std::ptr::null_mut(),
                &mut raw_path,
            )
        };
        if hr < 0 || raw_path.is_null() {
            if !raw_path.is_null() {
                // SAFETY: allocated by SHGetKnownFolderPath.
                unsafe {
                    CoTaskMemFree(raw_path as *const core::ffi::c_void);
                }
            }
            return Err(format!(
                "SHGetKnownFolderPath(FOLDERID_ProgramData) failed (HRESULT 0x{:08X})",
                hr as u32
            ));
        }
        let mut len = 0usize;
        // SAFETY: SHGetKnownFolderPath returns a NUL-terminated string.
        while unsafe { *raw_path.add(len) } != 0 {
            len += 1;
        }
        // SAFETY: `raw_path` is valid for `len` UTF-16 units.
        let slice = unsafe { std::slice::from_raw_parts(raw_path, len) };
        let path = PathBuf::from(std::ffi::OsString::from_wide(slice));
        // SAFETY: allocated by SHGetKnownFolderPath.
        unsafe {
            CoTaskMemFree(raw_path as *const core::ffi::c_void);
        }
        if path.as_os_str().is_empty() {
            return Err("FOLDERID_ProgramData resolved to an empty path".to_string());
        }
        Ok(path)
    }

    pub fn create_protected_directory(path: &Path) -> Result<(), String> {
        create_restricted_directory(path)
    }

    fn create_restricted_directory(path: &Path) -> Result<(), String> {
        if std::fs::symlink_metadata(path).is_ok() {
            return Err(format!(
                "{} already exists; refusing to create it again",
                path.display()
            ));
        }
        let sddl_w = wide_str(PROGRAM_DATA_LOGS_SDDL);
        let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        let mut descriptor_size = 0u32;
        // SAFETY: valid SDDL and out pointers.
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl_w.as_ptr(),
                1, // SDDL_REVISION_1
                &mut descriptor,
                &mut descriptor_size,
            )
        };
        if ok == 0 {
            return Err(format!(
                "cannot build ProgramData logs DACL: {}",
                std::io::Error::last_os_error()
            ));
        }
        let sa = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor,
            bInheritHandle: 0,
        };
        let path_w = wide(path.as_os_str());
        // SAFETY: valid NUL-terminated path, SECURITY_ATTRIBUTES, and SDDL
        // descriptor; CreateDirectoryW applies the owner/DACL atomically.
        let created = unsafe { CreateDirectoryW(path_w.as_ptr(), &sa) };
        let create_err = if created == 0 {
            Some(std::io::Error::last_os_error())
        } else {
            None
        };
        // SAFETY: descriptor from ConvertStringSecurityDescriptor... owned here.
        unsafe {
            LocalFree(descriptor as HLOCAL);
        }
        if let Some(err) = create_err {
            return Err(format!(
                "cannot create restricted directory {}: {err}",
                path.display()
            ));
        }
        // Verify the created directory immediately (owner/DACL/no reparse).
        let trusted = TrustedSids::load()?;
        let attrs = attributes_without_reparse(path)?;
        if attrs & FILE_ATTRIBUTE_DIRECTORY == 0 {
            return Err(format!(
                "{}: created path is not a directory",
                path.display()
            ));
        }
        check_object(path, &trusted, DaclScope::Object)?;
        Ok(())
    }

    fn quarantine_programdata_entry(
        source: &Path,
        quarantine_parent: &Path,
        leaf: &str,
    ) -> Result<PathBuf, String> {
        let timestamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(0);
        let base_suffix = format!("{:08x}", (nanos ^ std::process::id()) & 0xFFFF_FFFF);
        for attempt in 0..32u32 {
            let suffix = if attempt == 0 {
                base_suffix.clone()
            } else {
                format!("{base_suffix}-{attempt}")
            };
            let target = quarantine_parent.join(quarantine_leaf_name(leaf, &timestamp, &suffix));
            if std::fs::symlink_metadata(&target).is_ok() {
                continue;
            }
            // Rename moves the directory/file entry itself (never follows a
            // symlink/junction target and never recursively deletes).
            std::fs::rename(source, &target).map_err(|err| {
                format!(
                    "cannot quarantine unsafe {} -> {}: {err}",
                    source.display(),
                    target.display()
                )
            })?;
            debug_output(&format!(
                "AOOSTAR helper moved unsafe ProgramData path {} to {}",
                source.display(),
                target.display()
            ));
            return Ok(target);
        }
        Err(format!(
            "cannot choose a unique quarantine name for {} in {}",
            source.display(),
            quarantine_parent.display()
        ))
    }

    fn directory_exists(path: &Path) -> Result<bool, String> {
        match std::fs::symlink_metadata(path) {
            Ok(_) => Ok(true),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(err) => Err(format!("{}: cannot inspect path: {err}", path.display())),
        }
    }

    fn existing_root_is_safe(root: &Path, trusted: &TrustedSids) -> bool {
        let meta = match std::fs::symlink_metadata(root) {
            Ok(meta) => meta,
            Err(_) => return false,
        };
        if attributes_are_reparse(meta.file_attributes()) || !meta.is_dir() {
            return false;
        }
        attributes_without_reparse(root)
            .ok()
            .is_some_and(|attrs| attrs & FILE_ATTRIBUTE_DIRECTORY != 0)
            && check_object(root, trusted, DaclScope::Object).is_ok()
    }

    fn existing_logs_dir_is_safe(logs: &Path, trusted: &TrustedSids) -> bool {
        if !existing_root_is_safe(logs, trusted) {
            return false;
        }
        // Also reject reparse/unsafe pre-existing entries inside logs; if any
        // exist, quarantine the whole logs directory rather than writing into
        // it or touching entries.
        walk_tree(logs, trusted, 0).is_ok()
    }

    /// Prepares `%ProgramData%\aoostar-rs\logs` safely for the LocalSystem
    /// helper: validates the ProgramData ancestor chain (trusted owner/narrow
    /// mask/no reparse), quarantines unsafe existing `aoostar-rs` or `logs`
    /// entries by rename (never deleting/following them), and creates missing
    /// dirs with [`PROGRAM_DATA_LOGS_SDDL`] applied atomically at creation.
    /// Used by both `--install-service` (elevated) and service startup before
    /// any log write/HwBridge spawn. Any failure returns a clear error (fail
    /// closed).
    pub fn ensure_program_data_logs() -> Result<(), String> {
        let program_data = resolve_program_data_base()?;
        let trusted = TrustedSids::load()?;
        check_program_data_base(&program_data, &trusted)?;
        let (root, logs, _, _) = log_paths_from_program_data(&program_data);

        let root_exists = directory_exists(&root)?;
        let root_safe = root_exists && existing_root_is_safe(&root, &trusted);
        match ensure_dir_decision(root_exists, root_safe) {
            EnsureDirDecision::Keep => {}
            EnsureDirDecision::Create => create_restricted_directory(&root)?,
            EnsureDirDecision::QuarantineAndCreate => {
                quarantine_programdata_entry(&root, &program_data, crate::PROGRAM_DATA_SUBDIR)?;
                create_restricted_directory(&root)?;
            }
        }

        let logs_exists = directory_exists(&logs)?;
        let logs_safe = logs_exists && existing_logs_dir_is_safe(&logs, &trusted);
        match ensure_dir_decision(logs_exists, logs_safe) {
            EnsureDirDecision::Keep => {}
            EnsureDirDecision::Create => create_restricted_directory(&logs)?,
            EnsureDirDecision::QuarantineAndCreate => {
                quarantine_programdata_entry(
                    &logs,
                    &program_data,
                    &format!("{}.logs", crate::PROGRAM_DATA_SUBDIR),
                )?;
                create_restricted_directory(&logs)?;
            }
        }

        // Final verification: the safe logger must now pass its strict check.
        check_logs_dir(&logs).map_err(|err| {
            format!("ProgramData logs directory verification failed after preparation: {err}")
        })?;
        Ok(())
    }

    fn open_verified_log_file(path: &Path, max_bytes: u64) -> Result<std::fs::File, String> {
        let logs_dir = path
            .parent()
            .ok_or_else(|| format!("{} has no parent directory", path.display()))?;
        let name = path
            .file_name()
            .and_then(|value| value.to_str())
            .ok_or_else(|| format!("{} has no valid file name", path.display()))?;
        if !log_file_name_allowed(name) {
            return Err(format!(
                "{} is not an allowed helper log file name",
                path.display()
            ));
        }
        check_logs_dir(logs_dir)?;
        let trusted = TrustedSids::load()?;
        verify_existing_log_file(path, &trusted)?;
        let rotated = rotated_log_path(path);
        verify_existing_log_file(&rotated, &trusted)?;

        if let Ok(meta) = std::fs::symlink_metadata(path)
            && !meta.is_dir()
            && meta.len() > max_bytes
        {
            // Re-verify right before rotation and never follow reparse points.
            check_logs_dir(logs_dir)?;
            verify_existing_log_file(path, &trusted)?;
            verify_existing_log_file(&rotated, &trusted)?;
            if std::fs::symlink_metadata(&rotated).is_ok() {
                std::fs::remove_file(&rotated).map_err(|err| {
                    format!("cannot remove rotated log {}: {err}", rotated.display())
                })?;
            }
            std::fs::rename(path, &rotated).map_err(|err| {
                format!(
                    "cannot rotate log {} -> {}: {err}",
                    path.display(),
                    rotated.display()
                )
            })?;
        }

        // Prefer atomic CREATE_NEW so a pre-existing file (possibly swapped
        // in by a user) is never opened/truncated implicitly; if it already
        // exists, verify it again and append to the verified handle.
        let exists = std::fs::symlink_metadata(path).is_ok();
        let file = if !exists {
            let mut options = std::fs::OpenOptions::new();
            options
                .create_new(true)
                .append(true)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
            match options.open(path) {
                Ok(file) => file,
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                    verify_existing_log_file(path, &trusted)?;
                    let mut existing = std::fs::OpenOptions::new();
                    existing
                        .append(true)
                        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
                    existing.open(path).map_err(|err| {
                        format!("cannot open verified log file {}: {err}", path.display())
                    })?
                }
                Err(err) => {
                    return Err(format!(
                        "cannot create verified log file {}: {err}",
                        path.display()
                    ));
                }
            }
        } else {
            verify_existing_log_file(path, &trusted)?;
            let mut existing = std::fs::OpenOptions::new();
            existing
                .append(true)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
            existing
                .open(path)
                .map_err(|err| format!("cannot open verified log file {}: {err}", path.display()))?
        };
        verify_open_file_handle(&file, path)?;
        Ok(file)
    }

    pub fn append_verified_log_line(path: &Path, max_bytes: u64, line: &str) -> Result<(), String> {
        use std::io::Write;
        let mut file = open_verified_log_file(path, max_bytes)?;
        file.write_all(line.as_bytes())
            .and_then(|_| file.write_all(b"\n"))
            .and_then(|_| file.flush())
            .map_err(|err| format!("cannot write verified log file {}: {err}", path.display()))
    }

    fn debug_output(message: &str) {
        let text = wide_str(message);
        // SAFETY: `text` is a valid NUL-terminated UTF-16 string.
        unsafe {
            OutputDebugStringW(text.as_ptr());
        }
    }

    pub fn check_destination(path: &Path) -> Result<(), String> {
        if !is_windows_absolute_path_str(&path.to_string_lossy()) {
            return Err(format!(
                "{} is not an absolute drive-qualified Windows path",
                path.display()
            ));
        }
        let trusted = TrustedSids::load()?;
        match std::fs::symlink_metadata(path) {
            Ok(meta) => {
                if attributes_are_reparse(meta.file_attributes()) {
                    return Err(format!(
                        "{} is a symlink, junction or other reparse point",
                        path.display()
                    ));
                }
                if !meta.is_dir() {
                    return Err(format!("{} exists and is not a directory", path.display()));
                }
                let attrs = attributes_without_reparse(path)?;
                if attrs & FILE_ATTRIBUTE_DIRECTORY == 0 {
                    return Err(format!("{} is not a directory", path.display()));
                }
                check_object(path, &trusted, DaclScope::Object)?;
                check_ancestors(path, &trusted)?;
                Ok(())
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                // Path does not exist yet: validate the existing ancestor
                // chain (missing parent/ancestor => error from file attrs).
                check_ancestors(path, &trusted)
            }
            Err(err) => Err(format!("{}: cannot inspect path: {err}", path.display())),
        }
    }

    pub fn verify_install_dir() -> Result<(), String> {
        let exe = std::env::current_exe()
            .map_err(|err| format!("cannot determine the running executable path: {err}"))?;
        let root = crate::install_root_from_exe(&exe)?;
        let expected = helper_executable_path(&root);
        let exe_canon = std::fs::canonicalize(&exe)
            .map_err(|err| format!("cannot canonicalize {}: {err}", exe.display()))?;
        let expected_canon = std::fs::canonicalize(&expected)
            .map_err(|err| format!("cannot canonicalize {}: {err}", expected.display()))?;
        if !windows_paths_equal(&exe_canon, &expected_canon) {
            return Err(format!(
                "running executable {} does not match the installed helper path {}",
                exe_canon.display(),
                expected_canon.display()
            ));
        }
        check_install_dir_at(&root)
    }

    pub fn verify_install_dir_at(install_dir: &Path) -> Result<(), String> {
        check_install_dir_at(install_dir)
    }

    pub fn append_verified_log_line_best_effort(path: &Path, max_bytes: u64, line: &str) {
        if let Err(err) = append_verified_log_line(path, max_bytes, line) {
            debug_output(&format!(
                "{line}\nAOOSTAR helper refused unsafe log write to {}: {err}\n",
                path.display()
            ));
        }
    }

    pub fn open_verified_hwbridge_log(
        path: &Path,
        max_bytes: u64,
    ) -> Result<std::fs::File, String> {
        open_verified_log_file(path, max_bytes)
    }

    pub fn debug_output_line(message: &str) {
        debug_output(&format!("{message}\n"));
    }
}

#[cfg(windows)]
pub use win::{
    append_verified_log_line, append_verified_log_line_best_effort, create_protected_directory,
    debug_output_line, ensure_program_data_logs, open_verified_hwbridge_log,
    resolve_program_data_base, verify_install_dir, verify_install_dir_at,
};

/// Resolves the Win32 ProgramData Known Folder on Windows; on non-Windows
/// falls back to the `ProgramData` environment variable / `C:\\ProgramData`
/// (only used by cross-platform helpers/tests).
#[cfg(not(windows))]
pub fn resolve_program_data_base() -> Result<PathBuf, String> {
    Ok(std::env::var_os("ProgramData")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData")))
}

#[cfg(not(windows))]
pub fn ensure_program_data_logs() -> Result<(), String> {
    Err("ProgramData log preparation is only available on Windows".to_string())
}

/// Creates a new directory with the restrictive owner/DACL applied atomically
/// at creation on Windows (same `PROGRAM_DATA_LOGS_SDDL` policy); on
/// non-Windows creates a plain directory for cross-platform tests.
#[cfg(not(windows))]
pub fn create_protected_directory(path: &Path) -> Result<(), String> {
    if std::fs::symlink_metadata(path).is_ok() {
        return Err(format!(
            "{} already exists; refusing to create it again",
            path.display()
        ));
    }
    let parent = path
        .parent()
        .ok_or_else(|| format!("{} has no parent", path.display()))?;
    if !parent.is_dir() {
        return Err(format!(
            "parent folder does not exist: {}",
            parent.display()
        ));
    }
    std::fs::create_dir(path).map_err(|err| format!("cannot create {}: {err}", path.display()))
}

/// Read-only preflight used by `aster-helper --check-destination <path>` and
/// by the launcher's installability check. Validates syntax, ancestors and
/// (when present) the directory object itself; never writes anything.
pub fn check_destination_path(path: &Path) -> Result<(), String> {
    if !is_windows_absolute_path_str(&path.to_string_lossy()) {
        return Err(format!(
            "{} is not an absolute drive-qualified Windows path",
            path.display()
        ));
    }
    #[cfg(windows)]
    {
        win::check_destination(path)
    }
    #[cfg(not(windows))]
    {
        Err("destination path checks are only available on Windows".to_string())
    }
}

#[cfg(not(windows))]
pub fn verify_install_dir() -> Result<(), String> {
    Err("the AOOSTAR LCD helper install-directory guard is Windows-only".to_string())
}

#[cfg(not(windows))]
pub fn verify_install_dir_at(_install_dir: &Path) -> Result<(), String> {
    Err("the AOOSTAR LCD helper install-directory guard is Windows-only".to_string())
}

#[cfg(not(windows))]
pub fn append_verified_log_line(_path: &Path, _max_bytes: u64, _line: &str) -> Result<(), String> {
    Err("helper log verification is only available on Windows".to_string())
}

#[cfg(not(windows))]
pub fn append_verified_log_line_best_effort(_path: &Path, _max_bytes: u64, _line: &str) {
    // Non-Windows builds have no LocalSystem service; log to stderr for tests.
    eprintln!("{_line}");
}

#[cfg(not(windows))]
pub fn debug_output_line(message: &str) {
    eprintln!("{message}");
}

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
    fn ancestor_mask_is_narrow_and_allows_create_folder_rights() {
        assert!(mask_grants_hijack_rights(DELETE));
        assert!(mask_grants_hijack_rights(FILE_DELETE_CHILD));
        assert!(mask_grants_hijack_rights(WRITE_DAC));
        assert!(mask_grants_hijack_rights(WRITE_OWNER));
        assert!(mask_grants_hijack_rights(GENERIC_ALL));
        assert!(mask_grants_hijack_rights(ACCESS_SYSTEM_SECURITY));
        // C:\ default grants Authenticated Users AppendData (0x4) and
        // C:\ProgramData grants Users Write (0x116): both are allowed on
        // ancestors because they only allow creating entries.
        for mask in [0u32, FILE_APPEND_DATA, 0x116, 0x0012_00A9] {
            assert!(!mask_grants_hijack_rights(mask), "mask {mask:#x}");
        }
        // The write/create masks remain dangerous on the object itself, while
        // read/execute (0x0012_00A9) stays safe.
        assert!(mask_grants_write_or_delete(FILE_APPEND_DATA));
        assert!(mask_grants_write_or_delete(0x116));
        assert!(!mask_grants_write_or_delete(0x0012_00A9));
    }

    #[test]
    fn install_root_from_exe_requires_bin_and_helper_executable() {
        assert_eq!(
            crate::install_root_from_exe(Path::new("/opt/AOOSTAR/bin/aster-helper.exe")).unwrap(),
            PathBuf::from("/opt/AOOSTAR")
        );
        assert_eq!(
            crate::install_root_from_exe(Path::new("/opt/AOOSTAR/BIN/Aster-Helper.EXE")).unwrap(),
            PathBuf::from("/opt/AOOSTAR")
        );
        for bad in [
            Path::new("/opt/AOOSTAR/aster-helper.exe"),
            Path::new("/opt/AOOSTAR/bin/launcher.exe"),
            Path::new("/opt/AOOSTAR/bin/sub/aster-helper.exe"),
            Path::new("/opt/AOOSTAR/notbin/aster-helper.exe"),
            Path::new("aster-helper.exe"),
        ] {
            assert!(
                crate::install_root_from_exe(bad).is_err(),
                "expected rejection for {bad:?}"
            );
        }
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
            &["aster-launcher.exe"][..],
            &["bin", "aster-helper.exe"][..],
            &["bin", "aster-sysinfo.exe"][..],
            &["bin", "asterctl.exe"][..],
            &["hwbridge", "HwBridge.exe"][..],
            &["hwbridge", "HwBridge.exe.config"][..],
            &["hwbridge", "lib", "LibreHardwareMonitorLib.dll"][..],
        ] {
            let expected = join_parts(base, parts);
            assert!(
                files.contains(&expected),
                "missing {expected:?} in {files:?}"
            );
        }
    }

    #[test]
    fn inherit_only_aces_are_skipped_on_objects_and_ancestors() {
        let path = Path::new("C:\\Program Files");
        // C:\Program Files default has inherit-only broad ACLs (CREATOR OWNER,
        // Users write/generic bits, etc.); they must be ignored for the object
        // itself.
        let aces = [
            AclAce::allow_with_flags(GENERIC_ALL | WRITE_DAC | DELETE, INHERIT_ONLY_ACE, false),
            AclAce {
                ace_type: ACE_TYPE_ACCESS_ALLOWED_CALLBACK_OBJECT,
                ace_flags: INHERIT_ONLY_ACE,
                mask: GENERIC_ALL,
                trustee_trusted: false,
                sid_valid: true,
            },
            AclAce {
                ace_type: ACE_TYPE_ACCESS_ALLOWED_OBJECT,
                ace_flags: INHERIT_ONLY_ACE,
                mask: WRITE_DAC,
                trustee_trusted: false,
                sid_valid: false,
            },
        ];
        // All are inherit-only => skipped in both scopes.
        assert!(evaluate_acl(DaclScope::Object, path, true, &aces).is_ok());
        assert!(evaluate_acl(DaclScope::Ancestor, path, true, &aces).is_ok());

        // Without the inherit-only flag, the same broad ACE is refused.
        let applicable = [AclAce::allow(GENERIC_ALL, false)];
        assert!(evaluate_acl(DaclScope::Object, path, true, &applicable).is_err());
        assert!(evaluate_acl(DaclScope::Ancestor, path, true, &applicable).is_err());

        // Trusted SIDs may hold any rights.
        let trusted = [AclAce::allow(GENERIC_ALL, true)];
        assert!(evaluate_acl(DaclScope::Object, path, true, &trusted).is_ok());
        assert!(evaluate_acl(DaclScope::Ancestor, path, true, &trusted).is_ok());

        // Untrusted owner is always refused.
        assert!(evaluate_acl(DaclScope::Object, path, false, &[]).is_err());
        assert!(evaluate_acl(DaclScope::Ancestor, path, false, &[]).is_err());
    }

    #[test]
    fn ancestor_scope_allows_create_folder_rights_but_object_scope_refuses_them() {
        let path = Path::new("C:\\ProgramData");
        for mask in [FILE_APPEND_DATA, 0x116] {
            let aces = [AclAce::allow(mask, false)];
            assert!(
                evaluate_acl(DaclScope::Ancestor, path, true, &aces).is_ok(),
                "ancestor should accept mask {mask:#x}"
            );
            assert!(
                evaluate_acl(DaclScope::Object, path, true, &aces).is_err(),
                "object should reject mask {mask:#x}"
            );
        }
        // Read/execute is allowed everywhere.
        let read_exec = [AclAce::allow(0x0012_00A9, false)];
        assert!(evaluate_acl(DaclScope::Ancestor, path, true, &read_exec).is_ok());
        assert!(evaluate_acl(DaclScope::Object, path, true, &read_exec).is_ok());
        for mask in [
            DELETE,
            FILE_DELETE_CHILD,
            WRITE_DAC,
            WRITE_OWNER,
            GENERIC_ALL,
            ACCESS_SYSTEM_SECURITY,
        ] {
            let aces = [AclAce::allow(mask, false)];
            assert!(
                evaluate_acl(DaclScope::Ancestor, path, true, &aces).is_err(),
                "ancestor should reject hijack mask {mask:#x}"
            );
        }
    }

    #[test]
    fn default_program_files_and_programdata_chains_are_accepted_logically() {
        // Synthetic ACLs matching the observed default Windows 10/11 ACLs:
        // C:\: Authenticated Users AppendData (0x4) is allowed on ancestors;
        // Authenticated Users inherit-only modify is skipped; SYSTEM/Admins
        // full/trusted; Users RX allowed.
        let c_root = Path::new("C:\\");
        let c_root_aces = [
            AclAce::allow(FILE_APPEND_DATA, false),
            AclAce {
                ace_type: ACE_TYPE_ACCESS_ALLOWED,
                ace_flags: INHERIT_ONLY_ACE,
                mask: 0xE001_0000,
                trustee_trusted: false,
                sid_valid: true,
            },
            AclAce::allow(GENERIC_ALL, true),
            AclAce::allow(0x0012_00A9 | DELETE, true),
            AclAce::allow(0x0012_00A9, false),
        ];
        assert!(evaluate_acl(DaclScope::Ancestor, c_root, true, &c_root_aces).is_ok());

        // C:\Program Files: CREATOR OWNER inherit-only skipped; SYSTEM/Admins
        // modify/full trusted; Users RX; AppContainer RX allowed.
        let program_files = Path::new("C:\\Program Files");
        let program_files_aces = [
            AclAce {
                ace_type: ACE_TYPE_ACCESS_ALLOWED,
                ace_flags: INHERIT_ONLY_ACE,
                mask: GENERIC_ALL,
                trustee_trusted: false,
                sid_valid: true,
            },
            AclAce {
                ace_type: ACE_TYPE_ACCESS_ALLOWED,
                ace_flags: INHERIT_ONLY_ACE,
                mask: GENERIC_ALL,
                trustee_trusted: true,
                sid_valid: true,
            },
            AclAce::allow(0x0013_01BF, true), // Modify for SYSTEM/Admins
            AclAce::allow(0x0012_00A9, false), // Users/AppContainer RX
        ];
        assert!(
            evaluate_acl(
                DaclScope::Ancestor,
                program_files,
                true,
                &program_files_aces
            )
            .is_ok()
        );

        // C:\ProgramData: Users Write (0x116) is allowed on the ancestor;
        // CREATOR OWNER inherit-only broad ACE skipped.
        let program_data = Path::new("C:\\ProgramData");
        let program_data_aces = [
            AclAce {
                ace_type: ACE_TYPE_ACCESS_ALLOWED,
                ace_flags: INHERIT_ONLY_ACE,
                mask: GENERIC_ALL,
                trustee_trusted: false,
                sid_valid: true,
            },
            AclAce::allow(GENERIC_ALL, true),
            AclAce::allow(0x0012_00A9, false),
            AclAce::allow(0x116, false),
        ];
        assert!(evaluate_acl(DaclScope::Ancestor, program_data, true, &program_data_aces).is_ok());

        // Install root itself uses the full object mask and accepts the
        // installer's exact ACL (SYSTEM/Admins full + Users RX, owner Admins).
        let install_root = Path::new("C:\\Program Files\\AOOSTAR LCD");
        let install_aces = [
            AclAce::allow_with_flags(GENERIC_ALL | 0x001F_01FF, INHERIT_ONLY_ACE, true),
            AclAce::allow(GENERIC_ALL | 0x001F_01FF, true),
            AclAce::allow(0x0012_00A9, false),
        ];
        assert!(evaluate_acl(DaclScope::Object, install_root, true, &install_aces).is_ok());
        // A user-writable install root (e.g. extracted under Downloads) grants
        // non-admin write/delete => refused by the object scope.
        let user_writable_aces = [
            AclAce::allow(GENERIC_ALL, true),
            AclAce::allow(GENERIC_ALL | DELETE | WRITE_DAC, false),
        ];
        assert!(evaluate_acl(DaclScope::Object, install_root, true, &user_writable_aces).is_err());
    }

    #[test]
    fn unsupported_allow_ace_types_fail_closed_unless_inherit_only() {
        let path = Path::new("C:\\Program Files\\AOOSTAR LCD");
        let unsupported = [
            AclAce {
                ace_type: ACE_TYPE_ACCESS_ALLOWED_OBJECT,
                ace_flags: 0,
                mask: 0,
                trustee_trusted: true,
                sid_valid: true,
            },
            AclAce {
                ace_type: ACE_TYPE_ACCESS_ALLOWED_CALLBACK,
                ace_flags: 0,
                mask: 0,
                trustee_trusted: true,
                sid_valid: true,
            },
        ];
        assert!(evaluate_acl(DaclScope::Object, path, true, &unsupported).is_err());
        let inherit_only = [
            AclAce {
                ace_type: ACE_TYPE_ACCESS_ALLOWED_OBJECT,
                ace_flags: INHERIT_ONLY_ACE,
                mask: WRITE_DAC,
                trustee_trusted: false,
                sid_valid: false,
            },
            AclAce {
                ace_type: ACE_TYPE_ACCESS_ALLOWED_CALLBACK_OBJECT,
                ace_flags: INHERIT_ONLY_ACE,
                mask: 0,
                trustee_trusted: false,
                sid_valid: false,
            },
        ];
        assert!(evaluate_acl(DaclScope::Object, path, true, &inherit_only).is_ok());
        // Deny and audit ACEs are ignored.
        let denied = [
            AclAce {
                ace_type: ACE_TYPE_ACCESS_DENIED,
                ace_flags: 0,
                mask: GENERIC_ALL,
                trustee_trusted: false,
                sid_valid: true,
            },
            AclAce {
                ace_type: 2, // audit ACE
                ace_flags: 0,
                mask: GENERIC_ALL,
                trustee_trusted: false,
                sid_valid: true,
            },
        ];
        assert!(evaluate_acl(DaclScope::Object, path, true, &denied).is_ok());
    }

    #[test]
    fn log_path_helpers_and_predicates() {
        let base = Path::new("C:\\ProgramData");
        let (root, logs, helper, hwbridge) = log_paths_from_program_data(base);
        assert_eq!(root, Path::new("C:\\ProgramData").join("aoostar-rs"));
        assert_eq!(logs, root.join("logs"));
        assert_eq!(helper, logs.join("aster-helper.log"));
        assert_eq!(hwbridge, logs.join("hwbridge.log"));
        assert!(validate_logs_dir_structure(&logs).is_ok());
        assert!(validate_logs_dir_structure(&root).is_err());
        assert!(validate_logs_dir_structure(&logs.join("nested")).is_err());

        assert!(log_file_name_allowed("aster-helper.log"));
        assert!(log_file_name_allowed("HWBRIDGE.LOG"));
        assert!(!log_file_name_allowed("hwbridge.log.1"));
        assert!(!log_file_name_allowed("launcher.log"));
        assert!(!log_file_name_allowed("../aster-helper.log"));

        assert!(attributes_are_reparse(FILE_ATTRIBUTE_REPARSE_POINT));
        assert!(attributes_are_reparse(FILE_ATTRIBUTE_REPARSE_POINT | 0x10));
        assert!(!attributes_are_reparse(0x10));

        assert!(hardlink_count_is_safe(0));
        assert!(hardlink_count_is_safe(1));
        assert!(!hardlink_count_is_safe(2));

        // Log dirs/files use the object mask: Users read/execute is allowed,
        // non-admin write/delete/ACL rights are refused, inherit-only skipped.
        let logs_path = Path::new("C:\\ProgramData\\aoostar-rs\\logs");
        let safe_log_aces = [
            AclAce::allow(0x001F_01FF, true),
            AclAce::allow(0x0012_00A9, false),
        ];
        assert!(evaluate_acl(DaclScope::Object, logs_path, true, &safe_log_aces).is_ok());
        let unsafe_log_aces = [
            AclAce::allow(0x001F_01FF, true),
            AclAce::allow(FILE_APPEND_DATA, false),
        ];
        assert!(evaluate_acl(DaclScope::Object, logs_path, true, &unsafe_log_aces).is_err());
        let inherit_only_log_aces = [
            AclAce::allow(0x001F_01FF, true),
            AclAce::allow_with_flags(GENERIC_ALL, INHERIT_ONLY_ACE, false),
            AclAce::allow(0x0012_00A9, false),
        ];
        assert!(evaluate_acl(DaclScope::Object, logs_path, true, &inherit_only_log_aces).is_ok());
    }

    #[test]
    fn drive_root_ancestor_ignores_delete_bit_only_and_keeps_owner_check() {
        let root = Path::new("C:\\");
        assert!(is_drive_root_path(root));
        assert!(is_drive_root_path(Path::new("D:/")));
        assert!(!is_drive_root_path(Path::new("C:\\Program Files")));
        assert_eq!(DaclScope::for_ancestor(root), DaclScope::DriveRootAncestor);
        assert_eq!(
            DaclScope::for_ancestor(Path::new("D:\\Programs")),
            DaclScope::Ancestor
        );

        // Drive root: untrusted DELETE is tolerated; other hijack bits and
        // untrusted owner are still refused.
        let delete_only = [AclAce::allow(DELETE, false)];
        assert!(evaluate_acl(DaclScope::for_ancestor(root), root, true, &delete_only).is_ok());
        // A non-root ancestor still rejects DELETE.
        let sub = Path::new("D:\\Programs");
        assert!(evaluate_acl(DaclScope::for_ancestor(sub), sub, true, &delete_only).is_err());
        for bit in [
            FILE_DELETE_CHILD,
            WRITE_DAC,
            WRITE_OWNER,
            GENERIC_ALL,
            ACCESS_SYSTEM_SECURITY,
        ] {
            let aces = [AclAce::allow(bit, false)];
            assert!(
                evaluate_acl(DaclScope::for_ancestor(root), root, true, &aces).is_err(),
                "drive root must reject {bit:#x}"
            );
        }
        assert!(evaluate_acl(DaclScope::for_ancestor(root), root, false, &[]).is_err());
        // Inherit-only broad ACEs are still skipped at the drive root.
        let inherit_only = [AclAce::allow_with_flags(
            GENERIC_ALL | DELETE,
            INHERIT_ONLY_ACE,
            false,
        )];
        assert!(evaluate_acl(DaclScope::for_ancestor(root), root, true, &inherit_only).is_ok());
    }

    #[test]
    fn windows_absolute_path_predicate_requires_drive_or_unc_prefix() {
        for good in [
            "C:\\Program Files\\AOOSTAR LCD",
            "D:/Programs/AOOSTAR LCD",
            "c:\\x",
            "\\\\server\\share\\AOOSTAR LCD",
            "//server/share/x",
        ] {
            assert!(
                is_windows_absolute_path_str(good),
                "expected absolute: {good}"
            );
        }
        for bad in [
            "",
            "relative\\path",
            "C:relative",
            "C:",
            "/tmp/aoostar",
            "Program Files\\AOOSTAR",
        ] {
            assert!(
                !is_windows_absolute_path_str(bad),
                "expected relative: {bad}"
            );
        }
    }

    #[test]
    fn programdata_log_preparation_policy_and_quarantine_names() {
        assert_eq!(ensure_dir_decision(false, false), EnsureDirDecision::Create);
        assert_eq!(ensure_dir_decision(false, true), EnsureDirDecision::Create);
        assert_eq!(ensure_dir_decision(true, true), EnsureDirDecision::Keep);
        assert_eq!(
            ensure_dir_decision(true, false),
            EnsureDirDecision::QuarantineAndCreate
        );
        assert_eq!(
            quarantine_leaf_name("aoostar-rs", "20270102-120000", "abcd1234"),
            "aoostar-rs.insecure-20270102-120000-abcd1234"
        );
        assert_eq!(
            quarantine_leaf_name("aoostar-rs.logs", "20270102-120000", "abcd1234"),
            "aoostar-rs.logs.insecure-20270102-120000-abcd1234"
        );
        let base = Path::new("C:\\ProgramData");
        let (root, logs, helper, hwbridge) = log_paths_from_program_data(base);
        assert_eq!(root, base.join("aoostar-rs"));
        assert_eq!(logs, base.join("aoostar-rs").join("logs"));
        assert_eq!(helper, logs.join("aster-helper.log"));
        assert_eq!(hwbridge, logs.join("hwbridge.log"));
        assert!(validate_logs_dir_structure(&logs).is_ok());
        // SDDL: owner Administrators, protected DACL, no inherit-only flags,
        // SYSTEM/Admins Full, Users Read+Execute only (no WC/WD/WO/IU).
        assert!(PROGRAM_DATA_LOGS_SDDL.starts_with("O:BAG:SYD:P"));
        assert!(PROGRAM_DATA_LOGS_SDDL.contains("(A;OICI;FA;;;SY)"));
        assert!(PROGRAM_DATA_LOGS_SDDL.contains("(A;OICI;FA;;;BA)"));
        assert!(PROGRAM_DATA_LOGS_SDDL.contains("(A;OICI;0x1200A9;;;BU)"));
        assert!(!PROGRAM_DATA_LOGS_SDDL.contains(";IO"));
        assert!(!PROGRAM_DATA_LOGS_SDDL.contains(";IU"));
        assert!(!PROGRAM_DATA_LOGS_SDDL.contains(";;;WD"));
        assert!(!PROGRAM_DATA_LOGS_SDDL.contains(";;;WO"));
        // The same SDDL ACL is accepted by the strict object evaluator.
        let sd = PROGRAM_DATA_LOGS_SDDL;
        let _ = sd;
        let logs_path = Path::new("C:\\ProgramData\\aoostar-rs\\logs");
        let aces = [
            AclAce::allow_with_flags(0x001F_01FF, 0x03, true),
            AclAce::allow(0x0012_00A9, false),
        ];
        assert!(evaluate_acl(DaclScope::Object, logs_path, true, &aces).is_ok());
    }

    #[cfg(not(windows))]
    #[test]
    fn ensure_program_data_logs_is_windows_only_on_other_platforms() {
        let err = ensure_program_data_logs().unwrap_err();
        assert!(err.contains("only available on Windows"));
    }

    #[test]
    fn refusal_message_explains_elevated_install_requirement() {
        let message = refusal_message("example reason");
        assert!(message.contains("example reason"));
        assert!(message.contains("C:\\Program Files\\AOOSTAR LCD"));
        assert!(message.contains("install.ps1"));
        assert!(message.contains("user-writable"));
        assert!(message.contains("LocalSystem"));
        assert_eq!(REFUSAL_TITLE, "AOOSTAR LCD - unsafe installation folder");
    }
}
