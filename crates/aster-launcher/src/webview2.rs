// SPDX-License-Identifier: MIT OR Apache-2.0

//! Windows startup check for the Microsoft Edge WebView2 Evergreen Runtime.
//!
//! Tauri's WebView2 backend cannot create the window without the WebView2
//! runtime. Windows 11 and up-to-date Windows 10 normally have it, but a
//! missing runtime would otherwise fail deep inside WebView2 with an unclear
//! error. We do a tiny registry check before Tauri starts and, when missing,
//! show a native MessageBox with the download URL and exit non-zero.
//!
//! We intentionally do not bundle the fixed-version WebView2 runtime
//! (~150+ MB): the Evergreen runtime is shared, updated by Microsoft, and
//! already present on supported Windows installs.

#![allow(unsafe_code)]

use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MessageBoxW,
};

/// Product GUID of the WebView2 Evergreen Runtime under EdgeUpdate\Clients.
const WEBVIEW2_CLIENT_GUID: &str = "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";

const DOWNLOAD_URL: &str = "https://developer.microsoft.com/microsoft-edge/webview2/";

fn missing_message() -> String {
    format!(
        "AOOSTAR LCD Launcher requires the Microsoft Edge WebView2 Runtime, \
which is not installed on this system.\n\n\
Windows 11 and up-to-date Windows 10 usually include it. Install the Evergreen \
WebView2 Runtime from:\n{DOWNLOAD_URL}\n\n\
After installing it, start aster-launcher again."
    )
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Reads the `pv` version string under a WebView2 EdgeUpdate client key.
fn read_pv(hkey: HKEY, subkey: &str) -> Option<String> {
    let subkey_w = wide(subkey);
    let value_w = wide("pv");
    let mut buffer = [0u16; 128];
    let mut size = (buffer.len() * std::mem::size_of::<u16>()) as u32;
    // SAFETY: pointers are valid NUL-terminated UTF-16 buffers and `buffer`
    // has `size` bytes; `RegGetValueW` writes at most `size` bytes.
    let status = unsafe {
        RegGetValueW(
            hkey,
            subkey_w.as_ptr(),
            value_w.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if status != 0 {
        return None;
    }
    let chars = (size as usize / std::mem::size_of::<u16>()).min(buffer.len());
    let version = String::from_utf16_lossy(&buffer[..chars])
        .trim_matches('\0')
        .trim()
        .to_string();
    if version.is_empty() || version == "0.0.0.0" {
        None
    } else {
        Some(version)
    }
}

/// Returns the installed WebView2 Evergreen runtime version, if any.
/// Checks the per-machine 32-bit (WOW6432Node), per-machine 64-bit and
/// per-user EdgeUpdate client keys (the locations documented by Microsoft).
pub(crate) fn installed_version() -> Option<String> {
    let client_key = format!("Clients\\{WEBVIEW2_CLIENT_GUID}");
    let candidates = [
        (
            HKEY_LOCAL_MACHINE,
            format!("SOFTWARE\\WOW6432Node\\Microsoft\\EdgeUpdate\\{client_key}"),
        ),
        (
            HKEY_LOCAL_MACHINE,
            format!("SOFTWARE\\Microsoft\\EdgeUpdate\\{client_key}"),
        ),
        (
            HKEY_CURRENT_USER,
            format!("Software\\Microsoft\\EdgeUpdate\\{client_key}"),
        ),
    ];
    candidates
        .iter()
        .find_map(|(hkey, subkey)| read_pv(*hkey, subkey))
}

fn show_missing_dialog() {
    let text_w = wide(&missing_message());
    let caption_w = wide("AOOSTAR LCD Launcher");
    // SAFETY: both strings are valid NUL-terminated UTF-16; a null owner
    // window is allowed, and MB_OK/ICONERROR/SETFOREGROUND is a valid flag set.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text_w.as_ptr(),
            caption_w.as_ptr(),
            MB_OK | MB_ICONERROR | MB_SETFOREGROUND,
        );
    }
}

/// Checks for WebView2 before starting Tauri. Returns `true` when the runtime
/// is available; otherwise shows a clear native dialog and returns `false`
/// (the caller exits with a non-zero status).
pub fn ensure_available() -> bool {
    if installed_version().is_some() {
        return true;
    }
    show_missing_dialog();
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_message_contains_download_url() {
        assert!(missing_message().contains(DOWNLOAD_URL));
    }

    #[test]
    fn wide_strings_are_nul_terminated() {
        let w = wide("abc");
        assert_eq!(w, vec![b'a' as u16, b'b' as u16, b'c' as u16, 0]);
    }
}
