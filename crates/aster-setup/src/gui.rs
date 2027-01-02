// SPDX-License-Identifier: MIT OR Apache-2.0

//! Native Win32 GUI for `aster-setup.exe` (install/update wizard) and
//! `<dest>\uninstall.exe` (small confirm/progress/result dialog).

use crate::install::{self, InstallOptions, InstallProgress, InstallSummary};
use crate::logging::LogSink;
use crate::shortcuts;
use crate::uninstall::{self, UninstallOptions, UninstallProgress, UninstallSummary};
use crate::win;

use std::ffi::c_void;
use std::mem::size_of;
use std::path::PathBuf;
use std::ptr;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use windows_sys::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CLEARTYPE_QUALITY, COLOR_GRAYTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT, DEFAULT_CHARSET,
    DeleteObject, FW_NORMAL, FW_SEMIBOLD, GetSysColor, GetSysColorBrush, HDC, HFONT, OPAQUE,
    SetBkColor, SetBkMode, SetTextColor, TRANSPARENT, UpdateWindow,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{
    BST_CHECKED, BST_UNCHECKED, ICC_PROGRESS_CLASS, ICC_STANDARD_CLASSES, INITCOMMONCONTROLSEX,
    InitCommonControlsEx,
};
use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForSystem, GetDpiForWindow};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, IsWindowEnabled, SetFocus, VK_ESCAPE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::CREATESTRUCTW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BM_GETCHECK, BM_SETCHECK, BN_CLICKED, BS_AUTOCHECKBOX, BS_DEFPUSHBUTTON, BS_PUSHBUTTON,
    CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow,
    DispatchMessageW, ES_AUTOHSCROLL, GetMessageW, GetWindowLongPtrW, GetWindowTextLengthW,
    GetWindowTextW, HMENU, IDC_ARROW, IDI_APPLICATION, IsDialogMessageW, KillTimer, LoadCursorW,
    LoadIconW, MSG, MessageBoxW, PostMessageW, PostQuitMessage, RegisterClassExW, SW_HIDE, SW_SHOW,
    SW_SHOWNORMAL, SendMessageW, SetTimer, SetWindowLongPtrW, SetWindowTextW, ShowWindow,
    TranslateMessage, WM_CLOSE, WM_COMMAND, WM_CREATE, WM_CTLCOLORBTN, WM_CTLCOLOREDIT,
    WM_CTLCOLORSTATIC, WM_DESTROY, WM_KEYDOWN, WM_NCCREATE, WM_TIMER, WNDCLASSEXW, WS_CAPTION,
    WS_CHILD, WS_CLIPCHILDREN, WS_EX_APPWINDOW, WS_EX_CLIENTEDGE, WS_EX_CONTROLPARENT, WS_SYSMENU,
    WS_TABSTOP, WS_VISIBLE,
};

const PBM_SETPOS: u32 = 1026;
const PBM_SETRANGE32: u32 = 1030;
const PROGRESS_CLASSW: *const u16 = windows_sys::w!("msctls_progress32");
const STATIC_CLASSW: *const u16 = windows_sys::w!("STATIC");
const EDIT_CLASSW: *const u16 = windows_sys::w!("EDIT");
const BUTTON_CLASSW: *const u16 = windows_sys::w!("BUTTON");
const TIMER_ID: usize = 1;
const TIMER_INTERVAL_MS: u32 = 50;

// Setup control IDs.
const ID_TITLE: i32 = 200;
const ID_SUBTITLE: i32 = 201;
const ID_DEST_EDIT: i32 = 101;
const ID_BROWSE: i32 = 102;
const ID_HELPER: i32 = 103;
const ID_DESKTOP: i32 = 104;
const ID_LAUNCH: i32 = 105;
const ID_INSTALL: i32 = 106;
const ID_CANCEL: i32 = 107;
const ID_STEP: i32 = 110;
const ID_PROGRESS: i32 = 111;
const ID_PROGRESS_NOTE: i32 = 112;
const ID_FINISH_PATH: i32 = 120;
const ID_FINISH_NOTE: i32 = 121;
const ID_FINISH_LAUNCH: i32 = 122;
const ID_FINISH_CLOSE: i32 = 123;
const ID_ERROR_TEXT: i32 = 130;
const ID_ERROR_LOG: i32 = 131;
const ID_ERROR_CLOSE: i32 = 132;

// Uninstaller control IDs.
const UID_TITLE: i32 = 300;
const UID_SUBTITLE: i32 = 301;
const UID_CONFIRM: i32 = 302;
const UID_REMOVE: i32 = 303;
const UID_CANCEL: i32 = 304;
const UID_STEP: i32 = 310;
const UID_PROGRESS: i32 = 311;
const UID_RESULT: i32 = 320;
const UID_RESULT_CLOSE: i32 = 321;
const UID_ERROR_TEXT: i32 = 330;
const UID_ERROR_LOG: i32 = 331;
const UID_ERROR_CLOSE: i32 = 332;

#[derive(Clone, Copy, PartialEq, Eq)]
enum SetupView {
    Install,
    Progress,
    Finish,
    Error,
}

struct Fonts {
    normal: HFONT,
    bold: HFONT,
    title: HFONT,
}

impl Fonts {
    unsafe fn create(dpi: u32) -> Fonts {
        let dpi = if dpi == 0 { 96 } else { dpi };
        let face = win::wide_str("Segoe UI");
        let make = |points: i32, weight: u32| -> HFONT {
            let height = -(points * dpi as i32 / 72);
            // SAFETY: valid font face string and standard GDI parameters.
            unsafe {
                windows_sys::Win32::Graphics::Gdi::CreateFontW(
                    height,
                    0,
                    0,
                    0,
                    weight as i32,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET as u32,
                    0,
                    0,
                    CLEARTYPE_QUALITY as u32,
                    0,
                    face.as_ptr(),
                )
            }
        };
        Fonts {
            normal: make(9, FW_NORMAL),
            bold: make(10, FW_SEMIBOLD),
            title: make(16, FW_SEMIBOLD),
        }
    }

    unsafe fn destroy(&self) {
        for font in [self.normal, self.bold, self.title] {
            if !font.is_null() {
                // SAFETY: font created by CreateFontW.
                unsafe {
                    DeleteObject(font);
                }
            }
        }
    }
}

unsafe fn append_text(target: &mut String, hwnd: HWND) {
    let len = unsafe { GetWindowTextLengthW(hwnd) };
    if len <= 0 {
        return;
    }
    let mut buffer = vec![0u16; len as usize + 1];
    // SAFETY: valid buffer sized from GetWindowTextLengthW.
    let copied = unsafe { GetWindowTextW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32) };
    if copied > 0 {
        target.push_str(&String::from_utf16_lossy(&buffer[..copied as usize]));
    }
}

fn get_window_text(hwnd: HWND) -> String {
    let mut text = String::new();
    // SAFETY: UI thread handle.
    unsafe {
        append_text(&mut text, hwnd);
    }
    text
}

fn set_window_text(hwnd: HWND, text: &str) {
    if hwnd.is_null() {
        return;
    }
    let wide = win::wide_str(text);
    // SAFETY: valid window handle and NUL-terminated string.
    unsafe {
        SetWindowTextW(hwnd, wide.as_ptr());
    }
}

fn set_checked(hwnd: HWND, checked: bool) {
    // SAFETY: checkbox control handle.
    unsafe {
        SendMessageW(
            hwnd,
            BM_SETCHECK,
            if checked {
                BST_CHECKED as usize
            } else {
                BST_UNCHECKED as usize
            },
            0,
        );
    }
}

fn is_checked(hwnd: HWND) -> bool {
    // SAFETY: checkbox control handle.
    unsafe { SendMessageW(hwnd, BM_GETCHECK, 0, 0) as u32 == BST_CHECKED }
}

fn show_control(hwnd: HWND, show: bool) {
    if hwnd.is_null() {
        return;
    }
    // SAFETY: valid window handle.
    unsafe {
        ShowWindow(hwnd, if show { SW_SHOW } else { SW_HIDE });
    }
}

fn enable_control(hwnd: HWND, enabled: bool) {
    if hwnd.is_null() {
        return;
    }
    // SAFETY: valid window handle.
    unsafe {
        EnableWindow(hwnd, if enabled { 1 } else { 0 });
    }
}

/// Wraps long text for a static control, preserving existing newlines.
fn wrap_text(text: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for paragraph in text.lines() {
        if paragraph.is_empty() {
            out.push_str("\r\n");
            continue;
        }
        let mut line_len = 0usize;
        for word in paragraph.split_whitespace() {
            let word_len = word.chars().count();
            if line_len > 0 && line_len + 1 + word_len > max_chars {
                out.push_str("\r\n");
                line_len = 0;
            }
            if line_len > 0 {
                out.push(' ');
                line_len += 1;
            }
            if word_len > max_chars {
                // Break very long tokens (e.g. paths) by characters.
                let mut chunk = 0usize;
                for ch in word.chars() {
                    if chunk == max_chars {
                        out.push_str("\r\n");
                        chunk = 0;
                    }
                    out.push(ch);
                    chunk += 1;
                }
                line_len = chunk;
            } else {
                out.push_str(word);
                line_len += word_len;
            }
        }
        out.push_str("\r\n");
    }
    while out.ends_with("\r\n\r\n") {
        out.truncate(out.len() - 2);
    }
    out
}

#[derive(Default)]
struct Controls {
    title: HWND,
    subtitle: HWND,
    dest_edit: HWND,
    browse: HWND,
    install_label: HWND,
    helper: HWND,
    helper_note: HWND,
    desktop: HWND,
    launch: HWND,
    admin_note: HWND,
    install_btn: HWND,
    cancel_btn: HWND,
    step: HWND,
    progress: HWND,
    progress_note: HWND,
    finish_path: HWND,
    finish_note: HWND,
    finish_launch_btn: HWND,
    finish_close_btn: HWND,
    error_text: HWND,
    error_log: HWND,
    error_close_btn: HWND,
}

impl Controls {
    fn install_controls(&self) -> [HWND; 10] {
        [
            self.install_label,
            self.dest_edit,
            self.browse,
            self.helper,
            self.helper_note,
            self.desktop,
            self.launch,
            self.admin_note,
            self.install_btn,
            self.cancel_btn,
        ]
    }
    fn progress_controls(&self) -> [HWND; 3] {
        [self.step, self.progress, self.progress_note]
    }
    fn finish_controls(&self) -> [HWND; 4] {
        [
            self.finish_path,
            self.finish_note,
            self.finish_launch_btn,
            self.finish_close_btn,
        ]
    }
    fn error_controls(&self) -> [HWND; 3] {
        [self.error_text, self.error_log, self.error_close_btn]
    }
}

struct SetupUi {
    hinst: HINSTANCE,
    dpi: u32,
    fonts: Option<Fonts>,
    controls: Controls,
    view: SetupView,
    busy: bool,
    initial_destination: String,
    worker_rx: Option<Receiver<SetupWorkerMsg>>,
    summary: Option<InstallSummary>,
    log_path: String,
}

enum SetupWorkerMsg {
    Progress(InstallProgress),
    Done {
        result: Result<InstallSummary, String>,
        log_path: String,
    },
}

struct UninstallUi {
    hinst: HINSTANCE,
    dpi: u32,
    fonts: Option<Fonts>,
    title: HWND,
    subtitle: HWND,
    confirm: HWND,
    remove_btn: HWND,
    cancel_btn: HWND,
    step: HWND,
    progress: HWND,
    result_text: HWND,
    result_close: HWND,
    error_text: HWND,
    error_log: HWND,
    error_close: HWND,
    destination: PathBuf,
    view: UninstallView,
    busy: bool,
    worker_rx: Option<Receiver<UninstallWorkerMsg>>,
    log_path: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum UninstallView {
    Confirm,
    Progress,
    Result,
    Error,
}

enum UninstallWorkerMsg {
    Progress(UninstallProgress),
    Done {
        result: Result<UninstallSummary, String>,
        log_path: String,
    },
}

unsafe fn scale(dpi: u32, value: i32) -> i32 {
    // Round to nearest pixel at the given DPI.
    (value * dpi as i32 + 48) / 96
}

unsafe fn create_control(
    hinst: HINSTANCE,
    parent: HWND,
    exstyle: u32,
    class: *const u16,
    text: &str,
    style: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: i32,
    font: HFONT,
) -> Result<HWND, String> {
    let text_w = win::wide_str(text);
    // SAFETY: valid parent/class/text and standard Win32 control creation.
    let hwnd = unsafe {
        CreateWindowExW(
            exstyle,
            class,
            text_w.as_ptr(),
            style,
            x,
            y,
            w,
            h,
            parent,
            id as usize as HMENU,
            hinst,
            ptr::null(),
        )
    };
    if hwnd.is_null() {
        return Err(format!(
            "CreateWindowExW failed for control {text:?}: {}",
            win::last_error()
        ));
    }
    if !font.is_null() {
        // SAFETY: valid control handle and font.
        unsafe {
            SendMessageW(hwnd, 0x0030 /* WM_SETFONT */, font as usize, 1);
        }
    }
    Ok(hwnd)
}

unsafe fn load_app_icon(hinst: HINSTANCE) -> windows_sys::Win32::UI::WindowsAndMessaging::HICON {
    // Resource ID 1 from winresource's default icon group.
    // SAFETY: LoadIconW accepts integer resource identifiers cast to PCWSTR.
    let icon = unsafe { LoadIconW(hinst, 1usize as *const u16) };
    if !icon.is_null() {
        return icon;
    }
    unsafe { LoadIconW(ptr::null_mut(), IDI_APPLICATION) }
}

unsafe fn register_window_class(
    hinst: HINSTANCE,
    class_name: &[u16],
    wndproc: windows_sys::Win32::UI::WindowsAndMessaging::WNDPROC,
) -> Result<(), String> {
    let icon = unsafe { load_app_icon(hinst) };
    let wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: wndproc,
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: icon,
        hCursor: unsafe { LoadCursorW(ptr::null_mut(), IDC_ARROW) },
        hbrBackground: unsafe { GetSysColorBrush(COLOR_WINDOW) },
        lpszMenuName: ptr::null(),
        lpszClassName: class_name.as_ptr(),
        hIconSm: icon,
    };
    // SAFETY: valid WNDCLASSEXW.
    let atom = unsafe { RegisterClassExW(&wc) };
    if atom == 0 {
        let err = win::last_error();
        // ERROR_CLASS_ALREADY_EXISTS (1410) is fine if called twice.
        if err.raw_os_error() != Some(1410) {
            return Err(format!("RegisterClassExW failed: {err}"));
        }
    }
    Ok(())
}

unsafe fn create_main_window(
    hinst: HINSTANCE,
    class_name: &[u16],
    title: &str,
    client_width: i32,
    client_height: i32,
    params: *mut c_void,
) -> Result<HWND, String> {
    let dpi = unsafe { GetDpiForSystem() };
    let dpi = if dpi == 0 { 96 } else { dpi };
    let scale_factor = dpi as f64 / 96.0;
    let style = WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN;
    let exstyle = WS_EX_CONTROLPARENT | WS_EX_APPWINDOW;
    let mut rect = windows_sys::Win32::Foundation::RECT {
        left: 0,
        top: 0,
        right: (client_width as f64 * scale_factor).round() as i32,
        bottom: (client_height as f64 * scale_factor).round() as i32,
    };
    // SAFETY: valid RECT and style/exstyle.
    unsafe {
        AdjustWindowRectExForDpi(&mut rect, style, 0, exstyle, dpi);
    }
    let w = rect.right - rect.left;
    let h = rect.bottom - rect.top;
    let title_w = win::wide_str(title);
    // SAFETY: valid class/title and parameter pointer.
    let hwnd = unsafe {
        CreateWindowExW(
            exstyle,
            class_name.as_ptr(),
            title_w.as_ptr(),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            w,
            h,
            ptr::null_mut(),
            ptr::null_mut(),
            hinst,
            params,
        )
    };
    if hwnd.is_null() {
        return Err(format!("CreateWindowExW failed: {}", win::last_error()));
    }
    // SAFETY: valid window handle.
    unsafe {
        ShowWindow(hwnd, SW_SHOWNORMAL);
        UpdateWindow(hwnd);
    }
    Ok(hwnd)
}

/// Answers the control color messages so static labels, checkbox captions and
/// buttons paint on the same light `COLOR_WINDOW` background as the parent
/// window instead of the classic grey `COLOR_BTNFACE` boxes. Edit controls keep
/// the standard white editing surface.
unsafe fn handle_ctlcolor(msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let hdc = wparam as HDC;
    let control = lparam as HWND;
    let enabled = control.is_null() || unsafe { IsWindowEnabled(control) } != 0;
    match msg {
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
            if !hdc.is_null() {
                let text_color = unsafe {
                    GetSysColor(if enabled {
                        COLOR_WINDOWTEXT
                    } else {
                        COLOR_GRAYTEXT
                    })
                };
                // SAFETY: hdc is the valid device context passed by the control.
                unsafe {
                    SetBkMode(hdc, TRANSPARENT as i32);
                    SetBkColor(hdc, GetSysColor(COLOR_WINDOW));
                    SetTextColor(hdc, text_color);
                }
            }
            // SAFETY: system brush for COLOR_WINDOW is a shared GDI object.
            unsafe { GetSysColorBrush(COLOR_WINDOW) as isize as LRESULT }
        }
        WM_CTLCOLOREDIT => {
            if !hdc.is_null() {
                let text_color = unsafe {
                    GetSysColor(if enabled {
                        COLOR_WINDOWTEXT
                    } else {
                        COLOR_GRAYTEXT
                    })
                };
                // SAFETY: hdc is the valid device context passed by the edit control.
                unsafe {
                    SetBkMode(hdc, OPAQUE as i32);
                    SetBkColor(hdc, GetSysColor(COLOR_WINDOW));
                    SetTextColor(hdc, text_color);
                }
            }
            // SAFETY: system brush for COLOR_WINDOW is a shared GDI object.
            unsafe { GetSysColorBrush(COLOR_WINDOW) as isize as LRESULT }
        }
        _ => 0,
    }
}

fn show_message_error(owner: HWND, text: &str, title: &str) {
    let text_w = win::wide_str(text);
    let title_w = win::wide_str(title);
    // SAFETY: valid NUL-terminated strings.
    unsafe {
        MessageBoxW(
            owner,
            text_w.as_ptr(),
            title_w.as_ptr(),
            0x10, /* MB_ICONERROR */
        );
    }
}

// ---------------------------------------------------------------------------
// Setup wizard window
// ---------------------------------------------------------------------------

fn set_setup_view(ui: &mut SetupUi, view: SetupView) {
    ui.view = view;
    let install = ui.controls.install_controls();
    let progress = ui.controls.progress_controls();
    let finish = ui.controls.finish_controls();
    let error = ui.controls.error_controls();
    for hwnd in install {
        show_control(hwnd, view == SetupView::Install);
    }
    for hwnd in progress {
        show_control(hwnd, view == SetupView::Progress);
    }
    for hwnd in finish {
        show_control(hwnd, view == SetupView::Finish);
    }
    for hwnd in error {
        show_control(hwnd, view == SetupView::Error);
    }
}

unsafe fn create_setup_controls(hwnd: HWND, ui: &mut SetupUi) -> Result<(), String> {
    let hinst = ui.hinst;
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    let dpi = if dpi == 0 { ui.dpi } else { dpi };
    ui.dpi = dpi;
    let fonts = unsafe { Fonts::create(dpi) };
    let normal = fonts.normal;
    let bold = fonts.bold;
    let title = fonts.title;
    ui.fonts = Some(fonts);
    let s = |v: i32| unsafe { scale(dpi, v) };
    let mut c = Controls::default();
    let static_style = WS_CHILD | WS_VISIBLE;
    let label_style = WS_CHILD | WS_VISIBLE;
    let button_style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | (BS_PUSHBUTTON as u32);
    let default_button_style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | (BS_DEFPUSHBUTTON as u32);
    let checkbox_style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | (BS_AUTOCHECKBOX as u32);
    let edit_style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | (ES_AUTOHSCROLL as u32);

    c.title = unsafe {
        create_control(
            hinst,
            hwnd,
            0,
            STATIC_CLASSW,
            "Install AOOSTAR LCD",
            static_style,
            s(24),
            s(18),
            s(572),
            s(34),
            ID_TITLE,
            title,
        )?
    };
    c.subtitle = unsafe {
        create_control(
            hinst,
            hwnd,
            0,
            STATIC_CLASSW,
            &format!("Version {}", install::APP_VERSION),
            static_style,
            s(24),
            s(54),
            s(572),
            s(22),
            ID_SUBTITLE,
            normal,
        )?
    };
    c.install_label = unsafe {
        create_control(
            hinst,
            hwnd,
            0,
            STATIC_CLASSW,
            "Install folder:",
            label_style,
            s(24),
            s(92),
            s(572),
            s(20),
            0,
            normal,
        )?
    };
    c.dest_edit = unsafe {
        create_control(
            hinst,
            hwnd,
            WS_EX_CLIENTEDGE,
            EDIT_CLASSW,
            &ui.initial_destination,
            edit_style,
            s(24),
            s(114),
            s(486),
            s(26),
            ID_DEST_EDIT,
            normal,
        )?
    };
    c.browse = unsafe {
        create_control(
            hinst,
            hwnd,
            0,
            BUTTON_CLASSW,
            "Browse...",
            button_style,
            s(518),
            s(113),
            s(78),
            s(28),
            ID_BROWSE,
            normal,
        )?
    };
    c.helper = unsafe {
        create_control(
            hinst,
            hwnd,
            0,
            BUTTON_CLASSW,
            "Install helper service (recommended)",
            checkbox_style,
            s(24),
            s(158),
            s(572),
            s(22),
            ID_HELPER,
            normal,
        )?
    };
    set_checked(c.helper, true);
    c.helper_note = unsafe {
        create_control(
            hinst,
            hwnd,
            0,
            STATIC_CLASSW,
            "Enables hardware sensors (HwBridge/PawnIO) and sleep/UART recovery through the LocalSystem helper service.",
            static_style,
            s(44),
            s(182),
            s(548),
            s(36),
            0,
            normal,
        )?
    };
    c.desktop = unsafe {
        create_control(
            hinst,
            hwnd,
            0,
            BUTTON_CLASSW,
            "Create a desktop shortcut",
            checkbox_style,
            s(24),
            s(228),
            s(572),
            s(22),
            ID_DESKTOP,
            normal,
        )?
    };
    set_checked(c.desktop, false);
    c.launch = unsafe {
        create_control(
            hinst,
            hwnd,
            0,
            BUTTON_CLASSW,
            "Launch AOOSTAR LCD when finished",
            checkbox_style,
            s(24),
            s(258),
            s(572),
            s(22),
            ID_LAUNCH,
            normal,
        )?
    };
    set_checked(c.launch, true);
    c.admin_note = unsafe {
        create_control(
            hinst,
            hwnd,
            0,
            STATIC_CLASSW,
            "Installed files are locked to Administrators/SYSTEM (Users read+execute). User settings stay in %LOCALAPPDATA%\\aoostar-rs; ProgramData logs are kept on uninstall.",
            static_style,
            s(24),
            s(296),
            s(572),
            s(48),
            0,
            normal,
        )?
    };
    c.install_btn = unsafe {
        create_control(
            hinst,
            hwnd,
            0,
            BUTTON_CLASSW,
            "Install",
            default_button_style,
            s(388),
            s(370),
            s(100),
            s(32),
            ID_INSTALL,
            normal,
        )?
    };
    c.cancel_btn = unsafe {
        create_control(
            hinst,
            hwnd,
            0,
            BUTTON_CLASSW,
            "Cancel",
            button_style,
            s(496),
            s(370),
            s(100),
            s(32),
            ID_CANCEL,
            normal,
        )?
    };

    // Progress view controls (hidden initially).
    c.step = unsafe {
        create_control(
            hinst,
            hwnd,
            0,
            STATIC_CLASSW,
            "Starting...",
            static_style,
            s(24),
            s(110),
            s(572),
            s(44),
            ID_STEP,
            bold,
        )?
    };
    show_control(c.step, false);
    c.progress = unsafe {
        create_control(
            hinst,
            hwnd,
            0,
            PROGRESS_CLASSW,
            "",
            WS_CHILD | WS_VISIBLE,
            s(24),
            s(170),
            s(572),
            s(24),
            ID_PROGRESS,
            normal,
        )?
    };
    show_control(c.progress, false);
    unsafe {
        SendMessageW(c.progress, PBM_SETRANGE32, 0, 100);
        SendMessageW(c.progress, PBM_SETPOS, 0, 0);
    }
    c.progress_note = unsafe {
        create_control(
            hinst,
            hwnd,
            0,
            STATIC_CLASSW,
            "Setup is copying files, locking permissions and configuring the helper service. This can take a minute.",
            static_style,
            s(24),
            s(210),
            s(572),
            s(44),
            ID_PROGRESS_NOTE,
            normal,
        )?
    };
    show_control(c.progress_note, false);

    // Finish view controls.
    c.finish_path = unsafe {
        create_control(
            hinst,
            hwnd,
            0,
            STATIC_CLASSW,
            "",
            static_style,
            s(24),
            s(98),
            s(572),
            s(48),
            ID_FINISH_PATH,
            bold,
        )?
    };
    show_control(c.finish_path, false);
    c.finish_note = unsafe {
        create_control(
            hinst,
            hwnd,
            0,
            STATIC_CLASSW,
            "",
            static_style,
            s(24),
            s(156),
            s(572),
            s(180),
            ID_FINISH_NOTE,
            normal,
        )?
    };
    show_control(c.finish_note, false);
    c.finish_launch_btn = unsafe {
        create_control(
            hinst,
            hwnd,
            0,
            BUTTON_CLASSW,
            "Launch AOOSTAR LCD",
            button_style,
            s(350),
            s(370),
            s(140),
            s(32),
            ID_FINISH_LAUNCH,
            normal,
        )?
    };
    show_control(c.finish_launch_btn, false);
    c.finish_close_btn = unsafe {
        create_control(
            hinst,
            hwnd,
            0,
            BUTTON_CLASSW,
            "Close",
            default_button_style,
            s(500),
            s(370),
            s(96),
            s(32),
            ID_FINISH_CLOSE,
            normal,
        )?
    };
    show_control(c.finish_close_btn, false);

    // Error view controls.
    c.error_text = unsafe {
        create_control(
            hinst,
            hwnd,
            0,
            STATIC_CLASSW,
            "",
            static_style,
            s(24),
            s(98),
            s(572),
            s(150),
            ID_ERROR_TEXT,
            normal,
        )?
    };
    show_control(c.error_text, false);
    c.error_log = unsafe {
        create_control(
            hinst,
            hwnd,
            0,
            STATIC_CLASSW,
            "",
            static_style,
            s(24),
            s(258),
            s(572),
            s(48),
            ID_ERROR_LOG,
            normal,
        )?
    };
    show_control(c.error_log, false);
    c.error_close_btn = unsafe {
        create_control(
            hinst,
            hwnd,
            0,
            BUTTON_CLASSW,
            "Close",
            default_button_style,
            s(500),
            s(370),
            s(96),
            s(32),
            ID_ERROR_CLOSE,
            normal,
        )?
    };
    show_control(c.error_close_btn, false);

    ui.controls = c;
    Ok(())
}

unsafe fn start_setup_install(hwnd: HWND, ui: *mut SetupUi) {
    let ui = unsafe { &mut *ui };
    if ui.busy {
        return;
    }
    let c = &ui.controls;
    let destination_text = get_window_text(c.dest_edit);
    let options = InstallOptions {
        destination: PathBuf::from(destination_text),
        install_helper: is_checked(c.helper),
        desktop_shortcut: is_checked(c.desktop),
        launch: is_checked(c.launch),
        installer_exe_dir: install::default_installer_exe_dir(),
    };
    ui.busy = true;
    ui.log_path.clear();
    ui.worker_rx = None;
    ui.summary = None;
    set_window_text(ui.controls.title, "Installing AOOSTAR LCD");
    set_window_text(
        ui.controls.subtitle,
        &format!(
            "Version {} - please wait while setup finishes.",
            install::APP_VERSION
        ),
    );
    set_window_text(ui.controls.step, "Starting installation...");
    // SAFETY: valid progress control handle.
    unsafe {
        SendMessageW(ui.controls.progress, PBM_SETPOS, 0, 0);
    }
    set_setup_view(ui, SetupView::Progress);
    for ctrl in [
        ui.controls.dest_edit,
        ui.controls.browse,
        ui.controls.helper,
        ui.controls.desktop,
        ui.controls.launch,
        ui.controls.install_btn,
        ui.controls.cancel_btn,
    ] {
        enable_control(ctrl, false);
    }
    let (tx, rx) = mpsc::channel::<SetupWorkerMsg>();
    ui.worker_rx = Some(rx);
    let progress_tx = tx.clone();
    std::thread::spawn(move || {
        let mut log = LogSink::for_setup();
        let log_path = log.path_display();
        let mut progress = |event: InstallProgress| {
            let _ = progress_tx.send(SetupWorkerMsg::Progress(event));
        };
        let result = install::run_install(&options, &mut progress, &mut log);
        let _ = tx.send(SetupWorkerMsg::Done { result, log_path });
    });
    // SAFETY: valid window handle.
    unsafe {
        SetTimer(hwnd, TIMER_ID, TIMER_INTERVAL_MS, None);
    }
}

unsafe fn show_setup_finish(ui: &mut SetupUi, summary: InstallSummary) {
    set_window_text(ui.controls.title, "AOOSTAR LCD is installed");
    set_window_text(
        ui.controls.subtitle,
        &format!(
            "Version {} - setup completed successfully.",
            install::APP_VERSION
        ),
    );
    set_window_text(
        ui.controls.finish_path,
        &format!("Installed to:\r\n{}", summary.destination.display()),
    );
    let mut note = summary.service_note.clone();
    if summary.launched {
        note.push_str("\r\n\r\nAOOSTAR LCD was launched through explorer.exe as your normal user.");
    }
    if summary.unknown_files_left > 0 {
        note.push_str(&format!(
            "\r\n\r\n{} existing unrecognized entries were left untouched in the install folder.",
            summary.unknown_files_left
        ));
    }
    if !summary.warnings.is_empty() {
        note.push_str("\r\n\r\nWarnings:");
        for warning in &summary.warnings {
            note.push_str("\r\n- ");
            note.push_str(warning);
        }
    }
    note.push_str("\r\n\r\nUser settings live in %LOCALAPPDATA%\\aoostar-rs. ProgramData logs stay in %ProgramData%\\aoostar-rs\\logs.");
    set_window_text(ui.controls.finish_note, &wrap_text(&note, 84));
    ui.summary = Some(summary);
    set_setup_view(ui, SetupView::Finish);
    enable_control(ui.controls.finish_launch_btn, true);
    enable_control(ui.controls.finish_close_btn, true);
    // SAFETY: valid control handle.
    unsafe {
        SetFocus(ui.controls.finish_launch_btn);
    }
}

unsafe fn show_setup_error(ui: &mut SetupUi, error: &str) {
    set_window_text(ui.controls.title, "Setup could not complete");
    set_window_text(
        ui.controls.subtitle,
        "AOOSTAR LCD was not installed or updated completely.",
    );
    set_window_text(ui.controls.error_text, &wrap_text(error, 84));
    let log = if ui.log_path.is_empty() {
        "unavailable".to_string()
    } else {
        ui.log_path.clone()
    };
    set_window_text(
        ui.controls.error_log,
        &wrap_text(&format!("Log file: {log}"), 84),
    );
    set_setup_view(ui, SetupView::Error);
    enable_control(ui.controls.error_close_btn, true);
    // SAFETY: valid control handle.
    unsafe {
        SetFocus(ui.controls.error_close_btn);
    }
}

unsafe fn poll_setup_worker(hwnd: HWND, ui: &mut SetupUi) {
    let mut done: Option<(Result<InstallSummary, String>, String)> = None;
    let mut disconnected = false;
    if let Some(rx) = ui.worker_rx.as_ref() {
        loop {
            match rx.try_recv() {
                Ok(SetupWorkerMsg::Progress(event)) => {
                    set_window_text(ui.controls.step, &event.step);
                    // SAFETY: valid progress control handle.
                    unsafe {
                        SendMessageW(ui.controls.progress, PBM_SETPOS, event.percent as usize, 0);
                    }
                }
                Ok(SetupWorkerMsg::Done { result, log_path }) => {
                    done = Some((result, log_path));
                    break;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    disconnected = true;
                    break;
                }
            }
        }
    }
    if let Some((result, log_path)) = done {
        // SAFETY: valid window handle.
        unsafe {
            KillTimer(hwnd, TIMER_ID);
        }
        ui.busy = false;
        ui.worker_rx = None;
        ui.log_path = log_path;
        match result {
            Ok(summary) => unsafe { show_setup_finish(ui, summary) },
            Err(err) => unsafe { show_setup_error(ui, &err) },
        }
    } else if disconnected && ui.busy {
        // SAFETY: valid window handle.
        unsafe {
            KillTimer(hwnd, TIMER_ID);
        }
        ui.busy = false;
        ui.worker_rx = None;
        unsafe {
            show_setup_error(
                ui,
                "The installer worker stopped unexpectedly before completing. Check the log file and retry.",
            );
        }
    }
}

unsafe extern "system" fn setup_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_NCCREATE => {
            // SAFETY: lParam is a CREATESTRUCTW for WM_NCCREATE.
            let create = unsafe { &*(lparam as *const CREATESTRUCTW) };
            // SAFETY: valid window handle; store UI pointer for later messages.
            unsafe {
                SetWindowLongPtrW(
                    hwnd,
                    -21, /* GWLP_USERDATA */
                    create.lpCreateParams as isize,
                );
            }
            1
        }
        WM_CREATE => {
            // SAFETY: UI pointer stored in WM_NCCREATE.
            let ptr = unsafe { GetWindowLongPtrW(hwnd, -21) } as *mut SetupUi;
            if ptr.is_null() {
                return -1;
            }
            let ui = unsafe { &mut *ptr };
            match unsafe { create_setup_controls(hwnd, ui) } {
                Ok(()) => {
                    set_setup_view(ui, SetupView::Install);
                    // SAFETY: valid edit control handle.
                    unsafe {
                        SetFocus(ui.controls.dest_edit);
                    }
                    0
                }
                Err(err) => {
                    if let Some(fonts) = ui.fonts.take() {
                        unsafe {
                            fonts.destroy();
                        }
                    }
                    show_message_error(hwnd, &err, install::WINDOW_TITLE);
                    -1
                }
            }
        }
        WM_TIMER => {
            if wparam == TIMER_ID {
                // SAFETY: valid UI pointer stored with window.
                let ptr = unsafe { GetWindowLongPtrW(hwnd, -21) } as *mut SetupUi;
                if !ptr.is_null() {
                    let ui = unsafe { &mut *ptr };
                    unsafe {
                        poll_setup_worker(hwnd, ui);
                    }
                }
                return 0;
            }
            // SAFETY: default handling for unknown timers.
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLOREDIT => unsafe {
            handle_ctlcolor(msg, wparam, lparam)
        },
        WM_COMMAND => {
            let id = (wparam & 0xFFFF) as i32;
            let code = ((wparam >> 16) & 0xFFFF) as u32;
            // SAFETY: UI pointer stored with window.
            let ptr = unsafe { GetWindowLongPtrW(hwnd, -21) } as *mut SetupUi;
            if ptr.is_null() {
                return 0;
            }
            let ui = unsafe { &mut *ptr };
            if code != BN_CLICKED && id != 2 {
                // Let edit notifications fall through.
                return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
            }
            match id {
                ID_CANCEL | 2 => {
                    if !ui.busy {
                        // SAFETY: valid window handle.
                        unsafe {
                            DestroyWindow(hwnd);
                        }
                    }
                    return 0;
                }
                ID_BROWSE => {
                    if !ui.busy {
                        let current = get_window_text(ui.controls.dest_edit);
                        if let Some(path) = shortcuts::pick_folder(hwnd, &current) {
                            let text = path.display().to_string();
                            set_window_text(ui.controls.dest_edit, &text);
                        }
                    }
                    return 0;
                }
                ID_INSTALL => {
                    if !ui.busy {
                        unsafe {
                            start_setup_install(hwnd, ptr);
                        }
                    }
                    return 0;
                }
                ID_FINISH_LAUNCH => {
                    if let Some(summary) = ui.summary.as_ref() {
                        let exe = summary.destination.join("aster-launcher.exe");
                        if let Err(err) = win::launch_via_explorer(&exe) {
                            show_message_error(
                                hwnd,
                                &format!("Could not launch AOOSTAR LCD: {err}"),
                                install::WINDOW_TITLE,
                            );
                        }
                    }
                    return 0;
                }
                ID_FINISH_CLOSE | ID_ERROR_CLOSE => {
                    // SAFETY: valid window handle.
                    unsafe {
                        DestroyWindow(hwnd);
                    }
                    return 0;
                }
                _ => {}
            }
            // SAFETY: default handling for other commands.
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_CLOSE => {
            // SAFETY: retrieve UI pointer to check busy state.
            let ptr = unsafe { GetWindowLongPtrW(hwnd, -21) } as *mut SetupUi;
            if !ptr.is_null() {
                let ui = unsafe { &mut *ptr };
                if ui.busy {
                    return 0;
                }
            }
            // SAFETY: valid window handle.
            unsafe {
                DestroyWindow(hwnd);
            }
            0
        }
        WM_DESTROY => {
            // SAFETY: retrieve and free boxed UI state.
            let ptr = unsafe { GetWindowLongPtrW(hwnd, -21) } as *mut SetupUi;
            if !ptr.is_null() {
                // SAFETY: pointer came from Box::into_raw in run_setup_gui.
                let mut ui = unsafe { Box::from_raw(ptr) };
                // SAFETY: pointer no longer valid; clear window storage.
                unsafe {
                    SetWindowLongPtrW(hwnd, -21, 0);
                }
                ui.worker_rx = None;
                if let Some(fonts) = ui.fonts.take() {
                    // SAFETY: fonts created by CreateFontW on this thread.
                    unsafe {
                        fonts.destroy();
                    }
                }
            }
            // SAFETY: standard quit message from the UI thread.
            unsafe {
                PostQuitMessage(0);
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

pub fn run_setup() -> i32 {
    // SAFETY: standard common-controls initialization.
    unsafe {
        let icc = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_STANDARD_CLASSES | ICC_PROGRESS_CLASS,
        };
        InitCommonControlsEx(&icc);
    }
    let initial_destination = win::default_install_dir()
        .map(|path| path.display().to_string())
        .unwrap_or_else(|_| r"C:\Program Files\AOOSTAR LCD".to_string());
    // SAFETY: GetModuleHandleW(null) returns the current module handle.
    let hinst = unsafe { GetModuleHandleW(ptr::null()) };
    let class_name = win::wide_str("AsterSetupWindowClass");
    if let Err(err) = unsafe { register_window_class(hinst, &class_name, Some(setup_wnd_proc)) } {
        show_message_error(ptr::null_mut(), &err, install::WINDOW_TITLE);
        return 1;
    }
    let dpi = unsafe { GetDpiForSystem() };
    let ui = Box::new(SetupUi {
        hinst,
        dpi: if dpi == 0 { 96 } else { dpi },
        fonts: None,
        controls: Controls::default(),
        view: SetupView::Install,
        busy: false,
        initial_destination,
        worker_rx: None,
        summary: None,
        log_path: String::new(),
    });
    let ui_ptr = Box::into_raw(ui);
    // SAFETY: passes the boxed UI pointer to WM_NCCREATE/WM_CREATE.
    let hwnd = match unsafe {
        create_main_window(
            hinst,
            &class_name,
            install::WINDOW_TITLE,
            620,
            424,
            ui_ptr as *mut c_void,
        )
    } {
        Ok(hwnd) => hwnd,
        Err(err) => {
            // SAFETY: window creation failed before ownership transferred.
            let ui = unsafe { Box::from_raw(ui_ptr) };
            drop(ui);
            show_message_error(ptr::null_mut(), &err, install::WINDOW_TITLE);
            return 1;
        }
    };
    // SAFETY: standard Win32 message loop with modeless-dialog tab/Enter handling.
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
            if IsDialogMessageW(hwnd, &msg) == 0 {
                if msg.message == WM_KEYDOWN && msg.wParam == VK_ESCAPE as usize {
                    PostMessageW(hwnd, WM_CLOSE, 0, 0);
                    continue;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
    0
}

// ---------------------------------------------------------------------------
// Uninstaller dialog
// ---------------------------------------------------------------------------

struct UninstallControls {
    title: HWND,
    subtitle: HWND,
    confirm: HWND,
    remove_btn: HWND,
    cancel_btn: HWND,
    step: HWND,
    progress: HWND,
    result_text: HWND,
    result_close: HWND,
    error_text: HWND,
    error_log: HWND,
    error_close: HWND,
}

fn empty_uninstall_controls() -> UninstallControls {
    UninstallControls {
        title: ptr::null_mut(),
        subtitle: ptr::null_mut(),
        confirm: ptr::null_mut(),
        remove_btn: ptr::null_mut(),
        cancel_btn: ptr::null_mut(),
        step: ptr::null_mut(),
        progress: ptr::null_mut(),
        result_text: ptr::null_mut(),
        result_close: ptr::null_mut(),
        error_text: ptr::null_mut(),
        error_log: ptr::null_mut(),
        error_close: ptr::null_mut(),
    }
}

fn set_uninstall_view(ui: &mut UninstallUi, view: UninstallView) {
    ui.view = view;
    let c = &ui;
    let confirm = [c.confirm, c.remove_btn, c.cancel_btn];
    let progress = [c.step, c.progress];
    let result = [c.result_text, c.result_close];
    let error = [c.error_text, c.error_log, c.error_close];
    for hwnd in confirm {
        show_control(hwnd, view == UninstallView::Confirm);
    }
    for hwnd in progress {
        show_control(hwnd, view == UninstallView::Progress);
    }
    for hwnd in result {
        show_control(hwnd, view == UninstallView::Result);
    }
    for hwnd in error {
        show_control(hwnd, view == UninstallView::Error);
    }
}

unsafe fn create_uninstall_controls(hwnd: HWND, ui: &mut UninstallUi) -> Result<(), String> {
    let hinst = ui.hinst;
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    let dpi = if dpi == 0 { ui.dpi } else { dpi };
    ui.dpi = dpi;
    let fonts = unsafe { Fonts::create(dpi) };
    let normal = fonts.normal;
    let bold = fonts.bold;
    let title_font = fonts.title;
    ui.fonts = Some(fonts);
    let s = |v: i32| unsafe { scale(dpi, v) };
    let static_style = WS_CHILD | WS_VISIBLE;
    let button_style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | (BS_PUSHBUTTON as u32);
    let default_button_style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | (BS_DEFPUSHBUTTON as u32);
    let mut tc = empty_uninstall_controls();
    tc.title = unsafe {
        create_control(
            hinst,
            hwnd,
            0,
            STATIC_CLASSW,
            "Uninstall AOOSTAR LCD",
            static_style,
            s(24),
            s(18),
            s(432),
            s(34),
            UID_TITLE,
            title_font,
        )?
    };
    tc.subtitle = unsafe {
        create_control(
            hinst,
            hwnd,
            0,
            STATIC_CLASSW,
            "Remove AOOSTAR LCD from this computer",
            static_style,
            s(24),
            s(54),
            s(432),
            s(22),
            UID_SUBTITLE,
            normal,
        )?
    };
    let confirm_text = format!(
        "Remove AOOSTAR LCD from:\r\n{}\r\n\r\nThis stops and removes the aoostar-helper service, removes the application files listed in the install manifest, and removes the Start Menu/desktop shortcuts and the Apps & Features entry.\r\n\r\nYour settings/logs in %LOCALAPPDATA%\\aoostar-rs and helper/HwBridge logs in %ProgramData%\\aoostar-rs\\logs are kept.",
        ui.destination.display()
    );
    tc.confirm = unsafe {
        create_control(
            hinst,
            hwnd,
            0,
            STATIC_CLASSW,
            &wrap_text(&confirm_text, 68),
            static_style,
            s(24),
            s(92),
            s(432),
            s(150),
            UID_CONFIRM,
            normal,
        )?
    };
    tc.remove_btn = unsafe {
        create_control(
            hinst,
            hwnd,
            0,
            BUTTON_CLASSW,
            "Remove",
            default_button_style,
            s(236),
            s(254),
            s(104),
            s(32),
            UID_REMOVE,
            normal,
        )?
    };
    tc.cancel_btn = unsafe {
        create_control(
            hinst,
            hwnd,
            0,
            BUTTON_CLASSW,
            "Cancel",
            button_style,
            s(352),
            s(254),
            s(104),
            s(32),
            UID_CANCEL,
            normal,
        )?
    };
    tc.step = unsafe {
        create_control(
            hinst,
            hwnd,
            0,
            STATIC_CLASSW,
            "Starting...",
            static_style,
            s(24),
            s(104),
            s(432),
            s(44),
            UID_STEP,
            bold,
        )?
    };
    show_control(tc.step, false);
    tc.progress = unsafe {
        create_control(
            hinst,
            hwnd,
            0,
            PROGRESS_CLASSW,
            "",
            WS_CHILD | WS_VISIBLE,
            s(24),
            s(162),
            s(432),
            s(24),
            UID_PROGRESS,
            normal,
        )?
    };
    show_control(tc.progress, false);
    unsafe {
        SendMessageW(tc.progress, PBM_SETRANGE32, 0, 100);
        SendMessageW(tc.progress, PBM_SETPOS, 0, 0);
    }
    tc.result_text = unsafe {
        create_control(
            hinst,
            hwnd,
            0,
            STATIC_CLASSW,
            "",
            static_style,
            s(24),
            s(94),
            s(432),
            s(172),
            UID_RESULT,
            normal,
        )?
    };
    show_control(tc.result_text, false);
    tc.result_close = unsafe {
        create_control(
            hinst,
            hwnd,
            0,
            BUTTON_CLASSW,
            "Close",
            default_button_style,
            s(352),
            s(254),
            s(104),
            s(32),
            UID_RESULT_CLOSE,
            normal,
        )?
    };
    show_control(tc.result_close, false);
    tc.error_text = unsafe {
        create_control(
            hinst,
            hwnd,
            0,
            STATIC_CLASSW,
            "",
            static_style,
            s(24),
            s(92),
            s(432),
            s(120),
            UID_ERROR_TEXT,
            normal,
        )?
    };
    show_control(tc.error_text, false);
    tc.error_log = unsafe {
        create_control(
            hinst,
            hwnd,
            0,
            STATIC_CLASSW,
            "",
            static_style,
            s(24),
            s(214),
            s(432),
            s(34),
            UID_ERROR_LOG,
            normal,
        )?
    };
    show_control(tc.error_log, false);
    tc.error_close = unsafe {
        create_control(
            hinst,
            hwnd,
            0,
            BUTTON_CLASSW,
            "Close",
            default_button_style,
            s(352),
            s(254),
            s(104),
            s(32),
            UID_ERROR_CLOSE,
            normal,
        )?
    };
    show_control(tc.error_close, false);
    ui.title = tc.title;
    ui.subtitle = tc.subtitle;
    ui.confirm = tc.confirm;
    ui.remove_btn = tc.remove_btn;
    ui.cancel_btn = tc.cancel_btn;
    ui.step = tc.step;
    ui.progress = tc.progress;
    ui.result_text = tc.result_text;
    ui.result_close = tc.result_close;
    ui.error_text = tc.error_text;
    ui.error_log = tc.error_log;
    ui.error_close = tc.error_close;
    Ok(())
}

unsafe fn start_uninstall(hwnd: HWND, ui: *mut UninstallUi) {
    let ui = unsafe { &mut *ui };
    if ui.busy {
        return;
    }
    let options = UninstallOptions {
        destination: ui.destination.clone(),
    };
    ui.busy = true;
    ui.log_path.clear();
    ui.worker_rx = None;
    set_window_text(ui.title, "Uninstalling AOOSTAR LCD");
    set_window_text(ui.subtitle, "Please wait while AOOSTAR LCD is removed.");
    set_window_text(ui.step, "Starting uninstall...");
    // SAFETY: valid progress control handle.
    unsafe {
        SendMessageW(ui.progress, PBM_SETPOS, 0, 0);
    }
    set_uninstall_view(ui, UninstallView::Progress);
    for ctrl in [ui.remove_btn, ui.cancel_btn] {
        enable_control(ctrl, false);
    }
    let (tx, rx) = mpsc::channel::<UninstallWorkerMsg>();
    ui.worker_rx = Some(rx);
    let progress_tx = tx.clone();
    std::thread::spawn(move || {
        let mut log = LogSink::for_uninstall();
        let log_path = log.path_display();
        let mut progress = |event: UninstallProgress| {
            let _ = progress_tx.send(UninstallWorkerMsg::Progress(event));
        };
        let result = uninstall::run_uninstall(&options, &mut progress, &mut log);
        let _ = tx.send(UninstallWorkerMsg::Done { result, log_path });
    });
    // SAFETY: valid window handle.
    unsafe {
        SetTimer(hwnd, TIMER_ID, TIMER_INTERVAL_MS, None);
    }
}

unsafe fn poll_uninstall_worker(hwnd: HWND, ui: &mut UninstallUi) {
    let mut done: Option<(Result<UninstallSummary, String>, String)> = None;
    let mut disconnected = false;
    if let Some(rx) = ui.worker_rx.as_ref() {
        loop {
            match rx.try_recv() {
                Ok(UninstallWorkerMsg::Progress(event)) => {
                    set_window_text(ui.step, &event.step);
                    // SAFETY: valid progress control handle.
                    unsafe {
                        SendMessageW(ui.progress, PBM_SETPOS, event.percent as usize, 0);
                    }
                }
                Ok(UninstallWorkerMsg::Done { result, log_path }) => {
                    done = Some((result, log_path));
                    break;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    disconnected = true;
                    break;
                }
            }
        }
    }
    if let Some((result, log_path)) = done {
        // SAFETY: valid window handle.
        unsafe {
            KillTimer(hwnd, TIMER_ID);
        }
        ui.busy = false;
        ui.worker_rx = None;
        ui.log_path = log_path;
        match result {
            Ok(summary) => unsafe { show_uninstall_result(ui, &summary) },
            Err(err) => unsafe { show_uninstall_error(ui, &err) },
        }
    } else if disconnected && ui.busy {
        // SAFETY: valid window handle.
        unsafe {
            KillTimer(hwnd, TIMER_ID);
        }
        ui.busy = false;
        ui.worker_rx = None;
        unsafe {
            show_uninstall_error(
                ui,
                "The uninstaller worker stopped unexpectedly before completing. Check the log file and retry.",
            );
        }
    }
}

unsafe fn show_uninstall_result(ui: &mut UninstallUi, summary: &UninstallSummary) {
    set_window_text(ui.title, "Uninstall complete");
    set_window_text(ui.subtitle, "AOOSTAR LCD was removed from this computer.");
    let mut text = format!(
        "Removed from:\r\n{}\r\n\r\nRemoved {} files and {} directories.",
        summary.destination.display(),
        summary.removed_files,
        summary.removed_dirs
    );
    if summary.deferred_cleanup {
        text.push_str(
            "\r\n\r\nThe running uninstall.exe will be deleted automatically on the next restart.",
        );
    }
    if summary.leftovers > 0 {
        text.push_str(&format!(
            "\r\n\r\n{} unrecognized entries were left in the folder.",
            summary.leftovers
        ));
    }
    text.push_str("\r\n\r\nUser settings/logs in %LOCALAPPDATA%\\aoostar-rs were kept.\r\nHelper/HwBridge logs in %ProgramData%\\aoostar-rs\\logs were kept.");
    if !summary.warnings.is_empty() {
        text.push_str("\r\n\r\nWarnings:");
        for warning in &summary.warnings {
            text.push_str("\r\n- ");
            text.push_str(warning);
        }
    }
    set_window_text(ui.result_text, &wrap_text(&text, 68));
    set_uninstall_view(ui, UninstallView::Result);
    enable_control(ui.result_close, true);
    // SAFETY: valid control handle.
    unsafe {
        SetFocus(ui.result_close);
    }
}

unsafe fn show_uninstall_error(ui: &mut UninstallUi, error: &str) {
    set_window_text(ui.title, "Uninstall could not complete");
    set_window_text(
        ui.subtitle,
        "AOOSTAR LCD may not have been removed completely.",
    );
    set_window_text(ui.error_text, &wrap_text(error, 68));
    let log = if ui.log_path.is_empty() {
        "unavailable".to_string()
    } else {
        ui.log_path.clone()
    };
    set_window_text(ui.error_log, &wrap_text(&format!("Log file: {log}"), 68));
    set_uninstall_view(ui, UninstallView::Error);
    enable_control(ui.error_close, true);
    // SAFETY: valid control handle.
    unsafe {
        SetFocus(ui.error_close);
    }
}

unsafe extern "system" fn uninstall_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_NCCREATE => {
            // SAFETY: lParam is CREATESTRUCTW.
            let create = unsafe { &*(lparam as *const CREATESTRUCTW) };
            // SAFETY: store UI pointer.
            unsafe {
                SetWindowLongPtrW(hwnd, -21, create.lpCreateParams as isize);
            }
            1
        }
        WM_CREATE => {
            // SAFETY: UI pointer stored in WM_NCCREATE.
            let ptr = unsafe { GetWindowLongPtrW(hwnd, -21) } as *mut UninstallUi;
            if ptr.is_null() {
                return -1;
            }
            let ui = unsafe { &mut *ptr };
            match unsafe { create_uninstall_controls(hwnd, ui) } {
                Ok(()) => {
                    set_uninstall_view(ui, UninstallView::Confirm);
                    // SAFETY: valid control handle.
                    unsafe {
                        SetFocus(ui.cancel_btn);
                    }
                    0
                }
                Err(err) => {
                    if let Some(fonts) = ui.fonts.take() {
                        unsafe {
                            fonts.destroy();
                        }
                    }
                    show_message_error(hwnd, &err, uninstall::UNINSTALL_WINDOW_TITLE);
                    -1
                }
            }
        }
        WM_TIMER => {
            if wparam == TIMER_ID {
                // SAFETY: retrieve UI pointer.
                let ptr = unsafe { GetWindowLongPtrW(hwnd, -21) } as *mut UninstallUi;
                if !ptr.is_null() {
                    let ui = unsafe { &mut *ptr };
                    unsafe {
                        poll_uninstall_worker(hwnd, ui);
                    }
                }
                return 0;
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLOREDIT => unsafe {
            handle_ctlcolor(msg, wparam, lparam)
        },
        WM_COMMAND => {
            let id = (wparam & 0xFFFF) as i32;
            let code = ((wparam >> 16) & 0xFFFF) as u32;
            // SAFETY: retrieve UI pointer.
            let ptr = unsafe { GetWindowLongPtrW(hwnd, -21) } as *mut UninstallUi;
            if ptr.is_null() {
                return 0;
            }
            let ui = unsafe { &mut *ptr };
            if code != BN_CLICKED && id != 2 {
                return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
            }
            match id {
                UID_CANCEL | 2 => {
                    if !ui.busy {
                        unsafe {
                            DestroyWindow(hwnd);
                        }
                    }
                    return 0;
                }
                UID_REMOVE => {
                    if !ui.busy {
                        unsafe {
                            start_uninstall(hwnd, ptr);
                        }
                    }
                    return 0;
                }
                UID_RESULT_CLOSE | UID_ERROR_CLOSE => {
                    unsafe {
                        DestroyWindow(hwnd);
                    }
                    return 0;
                }
                _ => {}
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_CLOSE => {
            // SAFETY: retrieve UI pointer to check busy state.
            let ptr = unsafe { GetWindowLongPtrW(hwnd, -21) } as *mut UninstallUi;
            if !ptr.is_null() {
                let ui = unsafe { &mut *ptr };
                if ui.busy {
                    return 0;
                }
            }
            // SAFETY: valid window handle.
            unsafe {
                DestroyWindow(hwnd);
            }
            0
        }
        WM_DESTROY => {
            // SAFETY: retrieve/free boxed UI state.
            let ptr = unsafe { GetWindowLongPtrW(hwnd, -21) } as *mut UninstallUi;
            if !ptr.is_null() {
                // SAFETY: pointer came from Box::into_raw in run_uninstall_gui.
                let mut ui = unsafe { Box::from_raw(ptr) };
                unsafe {
                    SetWindowLongPtrW(hwnd, -21, 0);
                }
                ui.worker_rx = None;
                if let Some(fonts) = ui.fonts.take() {
                    unsafe {
                        fonts.destroy();
                    }
                }
            }
            unsafe {
                PostQuitMessage(0);
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

pub fn run_uninstall() -> i32 {
    // SAFETY: standard common-controls initialization.
    unsafe {
        let icc = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_STANDARD_CLASSES | ICC_PROGRESS_CLASS,
        };
        InitCommonControlsEx(&icc);
    }
    let destination = match uninstall::detect_install_dir() {
        Ok(path) => path,
        Err(err) => {
            show_message_error(ptr::null_mut(), &err, uninstall::UNINSTALL_WINDOW_TITLE);
            return 1;
        }
    };
    // SAFETY: GetModuleHandleW(null) returns current module handle.
    let hinst = unsafe { GetModuleHandleW(ptr::null()) };
    let class_name = win::wide_str("AsterUninstallWindowClass");
    if let Err(err) = unsafe { register_window_class(hinst, &class_name, Some(uninstall_wnd_proc)) }
    {
        show_message_error(ptr::null_mut(), &err, uninstall::UNINSTALL_WINDOW_TITLE);
        return 1;
    }
    let dpi = unsafe { GetDpiForSystem() };
    let ui = Box::new(UninstallUi {
        hinst,
        dpi: if dpi == 0 { 96 } else { dpi },
        fonts: None,
        title: ptr::null_mut(),
        subtitle: ptr::null_mut(),
        confirm: ptr::null_mut(),
        remove_btn: ptr::null_mut(),
        cancel_btn: ptr::null_mut(),
        step: ptr::null_mut(),
        progress: ptr::null_mut(),
        result_text: ptr::null_mut(),
        result_close: ptr::null_mut(),
        error_text: ptr::null_mut(),
        error_log: ptr::null_mut(),
        error_close: ptr::null_mut(),
        destination,
        view: UninstallView::Confirm,
        busy: false,
        worker_rx: None,
        log_path: String::new(),
    });
    let ui_ptr = Box::into_raw(ui);
    // SAFETY: passes boxed UI pointer to WM_NCCREATE.
    let hwnd = match unsafe {
        create_main_window(
            hinst,
            &class_name,
            uninstall::UNINSTALL_WINDOW_TITLE,
            480,
            310,
            ui_ptr as *mut c_void,
        )
    } {
        Ok(hwnd) => hwnd,
        Err(err) => {
            // SAFETY: creation failed before ownership transferred.
            let ui = unsafe { Box::from_raw(ui_ptr) };
            drop(ui);
            show_message_error(ptr::null_mut(), &err, uninstall::UNINSTALL_WINDOW_TITLE);
            return 1;
        }
    };
    // SAFETY: standard Win32 message loop with dialog navigation.
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
            if IsDialogMessageW(hwnd, &msg) == 0 {
                if msg.message == WM_KEYDOWN && msg.wParam == VK_ESCAPE as usize {
                    PostMessageW(hwnd, WM_CLOSE, 0, 0);
                    continue;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_long_text_for_static_controls() {
        let wrapped = wrap_text("one two three four five six", 8);
        assert!(wrapped.contains("\r\n"));
        for line in wrapped.lines() {
            assert!(line.chars().count() <= 9, "line too long: {line:?}");
        }
        assert!(wrap_text("", 80).is_empty());
    }
}
