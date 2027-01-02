// SPDX-License-Identifier: MIT OR Apache-2.0

//! Native COM `IShellLinkW` / `IPersistFile` shortcut creation and removal
//! (no PowerShell dependency) plus the folder picker dialog.

use crate::fsutil;
use crate::win;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize,
};
use windows_sys::Win32::UI::Shell::{
    BFFM_INITIALIZED, BFFM_SETSELECTIONW, BIF_EDITBOX, BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS,
    BROWSEINFOW, SHBrowseForFolderW, SHGetPathFromIDListW, ShellLink,
};
use windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW;
use windows_sys::core::{GUID, HRESULT};

const IID_ISHELLLINKW: GUID = GUID::from_u128(0x000214f9_0000_0000_c000_000000000046);
const IID_IPERSISTFILE: GUID = GUID::from_u128(0x0000010b_0000_0000_c000_000000000046);

const VTABLE_RELEASE: usize = 2;
const VTABLE_ISHELLLINK_SET_DESCRIPTION: usize = 7;
const VTABLE_ISHELLLINK_SET_WORKING_DIRECTORY: usize = 9;
const VTABLE_ISHELLLINK_SET_ARGUMENTS: usize = 11;
const VTABLE_ISHELLLINK_SET_ICON_LOCATION: usize = 17;
const VTABLE_ISHELLLINK_SET_PATH: usize = 20;
const VTABLE_IPERSISTFILE_SAVE: usize = 6;

struct ComInit {
    should_uninit: bool,
}

impl ComInit {
    fn new() -> Self {
        // SAFETY: standard OLE initialization; null reserved pointer.
        let hr = unsafe { CoInitializeEx(ptr::null(), COINIT_APARTMENTTHREADED as u32) };
        // RPC_E_CHANGED_MODE (0x80010106) means COM is already initialized on
        // this thread in another apartment; still usable for in-proc COM.
        let should_uninit = hr >= 0;
        Self { should_uninit }
    }
}

impl Drop for ComInit {
    fn drop(&mut self) {
        if self.should_uninit {
            // SAFETY: matches CoInitializeEx on this thread.
            unsafe {
                CoUninitialize();
            }
        }
    }
}

fn release(interface: *mut c_void) {
    if interface.is_null() {
        return;
    }
    // SAFETY: COM interface pointer with a valid vtable.
    unsafe {
        let vtable = *(interface as *mut *const *const c_void);
        let release_fn: unsafe extern "system" fn(*mut c_void) -> u32 =
            std::mem::transmute(*vtable.add(VTABLE_RELEASE));
        release_fn(interface);
    }
}

fn call_shell_link_string(link: *mut c_void, index: usize, value: &str) -> HRESULT {
    let value_w = win::wide_str(value);
    // SAFETY: link is a valid IShellLinkW, vtable index verified below.
    unsafe {
        let vtable = *(link as *mut *const *const c_void);
        let method: unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT =
            std::mem::transmute(*vtable.add(index));
        method(link, value_w.as_ptr())
    }
}

/// Creates/overwrites a `.lnk` shortcut via COM `IShellLinkW` + `IPersistFile`.
pub fn create_shortcut(
    shortcut_path: &Path,
    target: &Path,
    working_dir: &Path,
    description: &str,
    icon: Option<&Path>,
) -> Result<(), String> {
    if let Some(parent) = shortcut_path.parent() {
        std::fs::create_dir_all(parent).map_err(|err| {
            format!(
                "cannot create shortcut directory {}: {err}",
                parent.display()
            )
        })?;
    }
    if let Ok(meta) = std::fs::symlink_metadata(shortcut_path)
        && (fsutil::metadata_is_reparse(&meta) || meta.is_dir())
    {
        return Err(format!(
            "refusing to overwrite unsafe shortcut path {}",
            shortcut_path.display()
        ));
    }
    let _com = ComInit::new();
    let mut link_ptr: *mut c_void = ptr::null_mut();
    // SAFETY: valid CLSID/IID pointers and out pointer.
    let hr = unsafe {
        CoCreateInstance(
            &ShellLink,
            ptr::null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_ISHELLLINKW,
            &mut link_ptr,
        )
    };
    if hr < 0 || link_ptr.is_null() {
        return Err(format!(
            "CoCreateInstance(ShellLink) failed (HRESULT 0x{:08X})",
            hr as u32
        ));
    }
    struct LinkGuard(*mut c_void);
    impl Drop for LinkGuard {
        fn drop(&mut self) {
            release(self.0);
        }
    }
    let link = LinkGuard(link_ptr);

    let hr = call_shell_link_string(link.0, VTABLE_ISHELLLINK_SET_DESCRIPTION, description);
    if hr < 0 {
        return Err(format!(
            "IShellLinkW::SetDescription failed: 0x{:08X}",
            hr as u32
        ));
    }
    let hr = call_shell_link_string(
        link.0,
        VTABLE_ISHELLLINK_SET_WORKING_DIRECTORY,
        &working_dir.display().to_string(),
    );
    if hr < 0 {
        return Err(format!(
            "IShellLinkW::SetWorkingDirectory failed: 0x{:08X}",
            hr as u32
        ));
    }
    let hr = call_shell_link_string(link.0, VTABLE_ISHELLLINK_SET_ARGUMENTS, "");
    if hr < 0 {
        return Err(format!(
            "IShellLinkW::SetArguments failed: 0x{:08X}",
            hr as u32
        ));
    }
    let target_string = target.display().to_string();
    let hr = call_shell_link_string(link.0, VTABLE_ISHELLLINK_SET_PATH, &target_string);
    if hr < 0 {
        return Err(format!(
            "IShellLinkW::SetPath({target_string}) failed: 0x{:08X}",
            hr as u32
        ));
    }
    let icon_source = icon.unwrap_or(target);
    let icon_w = win::wide_str(&icon_source.display().to_string());
    // SAFETY: valid IShellLinkW and NUL-terminated icon path string.
    let hr: HRESULT = unsafe {
        let vtable = *(link.0 as *mut *const *const c_void);
        let method: unsafe extern "system" fn(*mut c_void, *const u16, i32) -> HRESULT =
            std::mem::transmute(*vtable.add(VTABLE_ISHELLLINK_SET_ICON_LOCATION));
        method(link.0, icon_w.as_ptr(), 0)
    };
    if hr < 0 {
        return Err(format!(
            "IShellLinkW::SetIconLocation failed: 0x{:08X}",
            hr as u32
        ));
    }

    let mut persist_ptr: *mut c_void = ptr::null_mut();
    // SAFETY: QueryInterface via vtable index 0.
    let hr = unsafe {
        let vtable = *(link.0 as *mut *const *const c_void);
        let query: unsafe extern "system" fn(
            *mut c_void,
            *const GUID,
            *mut *mut c_void,
        ) -> HRESULT = std::mem::transmute(*vtable);
        query(link.0, &IID_IPERSISTFILE, &mut persist_ptr)
    };
    if hr < 0 || persist_ptr.is_null() {
        return Err(format!(
            "QueryInterface(IPersistFile) failed: 0x{:08X}",
            hr as u32
        ));
    }
    struct PersistGuard(*mut c_void);
    impl Drop for PersistGuard {
        fn drop(&mut self) {
            release(self.0);
        }
    }
    let persist = PersistGuard(persist_ptr);
    let shortcut_w = win::wide(&shortcut_path.as_os_str());
    // SAFETY: IPersistFile vtable Save method index 6.
    let hr: HRESULT = unsafe {
        let vtable = *(persist.0 as *mut *const *const c_void);
        let save: unsafe extern "system" fn(*mut c_void, *const u16, i32) -> HRESULT =
            std::mem::transmute(*vtable.add(VTABLE_IPERSISTFILE_SAVE));
        save(persist.0, shortcut_w.as_ptr(), 1)
    };
    if hr < 0 {
        return Err(format!(
            "IPersistFile::Save({}) failed: 0x{:08X}",
            shortcut_path.display(),
            hr as u32
        ));
    }
    Ok(())
}

/// Removes an existing app-owned shortcut (refuses reparse points/dirs).
pub fn remove_shortcut(path: &Path) -> Result<bool, String> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) => {
            if fsutil::metadata_is_reparse(&meta) || meta.is_dir() {
                return Err(format!(
                    "refusing to remove unsafe shortcut path {}",
                    path.display()
                ));
            }
            std::fs::remove_file(path)
                .map_err(|err| format!("cannot remove shortcut {}: {err}", path.display()))?;
            Ok(true)
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(format!("cannot inspect shortcut {}: {err}", path.display())),
    }
}

unsafe extern "system" fn browse_callback(
    hwnd: HWND,
    msg: u32,
    _lparam: isize,
    data: isize,
) -> i32 {
    if msg == BFFM_INITIALIZED && data != 0 {
        // SAFETY: lParam points to the NUL-terminated initial path string that
        // lives for the duration of the SHBrowseForFolderW call.
        unsafe {
            SendMessageW(hwnd, BFFM_SETSELECTIONW, 1, data);
        }
    }
    0
}

/// Native folder picker (`SHBrowseForFolderW`), pre-selecting `initial`.
pub fn pick_folder(owner: HWND, initial: &str) -> Option<PathBuf> {
    let _com = ComInit::new();
    let initial_w = win::wide_str(initial);
    let title_w = win::wide_str("Select the AOOSTAR LCD install folder");
    let mut display = [0u16; 260];
    let browse = BROWSEINFOW {
        hwndOwner: owner,
        pidlRoot: ptr::null_mut(),
        pszDisplayName: display.as_mut_ptr(),
        lpszTitle: title_w.as_ptr(),
        ulFlags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE | BIF_EDITBOX,
        lpfn: Some(browse_callback),
        lParam: if initial.is_empty() {
            0
        } else {
            initial_w.as_ptr() as isize
        },
        iImage: 0,
    };
    // SAFETY: valid BROWSEINFOW with live strings for the duration of the call.
    let pidl = unsafe { SHBrowseForFolderW(&browse) };
    if pidl.is_null() {
        return None;
    }
    let mut path_buffer = [0u16; 260];
    // SAFETY: valid pidl and output buffer.
    let ok = unsafe { SHGetPathFromIDListW(pidl, path_buffer.as_mut_ptr()) };
    // SAFETY: pidl allocated by shell, freed with CoTaskMemFree.
    unsafe {
        CoTaskMemFree(pidl as *const c_void);
    }
    if ok == 0 {
        return None;
    }
    let text = win::from_wide(&path_buffer);
    if text.is_empty() {
        None
    } else {
        Some(PathBuf::from(text))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn shortcut_names_are_stable() {
        assert_eq!(crate::product::START_MENU_SHORTCUT_NAME, "AOOSTAR LCD.lnk");
        assert_eq!(crate::product::DESKTOP_SHORTCUT_NAME, "AOOSTAR LCD.lnk");
    }
}
