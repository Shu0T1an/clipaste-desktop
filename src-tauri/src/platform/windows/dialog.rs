//! Fatal startup error surfacing (v1.2 V-F4).
//!
//! A windowed Tauri app has no visible stderr, so a startup failure (for
//! example a broken WebView2 runtime) has to be shown in a native message box
//! instead of panicking with a backtrace.

use windows::core::PCWSTR;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK, MESSAGEBOX_STYLE};

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Show a blocking, readable error dialog. Never panics and never fails the
/// caller: if the dialog cannot be shown the message already went to stderr.
pub fn fatal_error_dialog(title: &str, message: &str) {
    let title = wide(title);
    let message = wide(message);
    unsafe {
        let _ = MessageBoxW(
            HWND::default(),
            PCWSTR(message.as_ptr()),
            PCWSTR(title.as_ptr()),
            MESSAGEBOX_STYLE(MB_OK.0 | MB_ICONERROR.0),
        );
    }
}
