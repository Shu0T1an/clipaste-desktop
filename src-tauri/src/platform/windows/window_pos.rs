use std::sync::atomic::{AtomicIsize, Ordering};

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetForegroundWindow, SetForegroundWindow, SetWindowPos, ShowWindow,
    HWND_TOPMOST, SWP_SHOWWINDOW, SW_HIDE, SW_SHOW,
};

use crate::platform::types::{ForegroundHandle, PanelRect};

const HORIZONTAL_PANEL_HEIGHT_DIP: f64 = 320.0;

/// Handle of our own panel, remembered when it is shown so that
/// `foreground()` can never report the panel itself as the paste target.
static PANEL_HANDLE: AtomicIsize = AtomicIsize::new(0);

/// Compute bottom-docked work-area rect on the monitor containing the mouse cursor (DPI-aware).
pub fn compute_horizontal_panel_rect() -> PanelRect {
    unsafe {
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);

        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let mut dpi_x: u32 = 96;
        let mut dpi_y: u32 = 96;
        let _ = GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
        let scale = (dpi_y as f64) / 96.0;
        let height = (HORIZONTAL_PANEL_HEIGHT_DIP * scale).round() as i32;

        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            let work = mi.rcWork;
            let width = (work.right - work.left).max(640);
            let h = height.min((work.bottom - work.top).max(200));
            return PanelRect {
                x: work.left,
                y: work.bottom - h,
                width,
                height: h,
            };
        }

        PanelRect {
            x: 0,
            y: 720,
            width: 1280,
            height,
        }
    }
}

/// Remember the panel handle (set right before positioning the window).
pub fn set_panel_handle(hwnd: isize) {
    PANEL_HANDLE.store(hwnd, Ordering::SeqCst);
}

/// Foreground window, `None` when there is none or when it is our own panel.
pub fn foreground_handle() -> Option<ForegroundHandle> {
    let raw = unsafe { GetForegroundWindow().0 as isize };
    let panel = PANEL_HANDLE.load(Ordering::SeqCst);
    if raw == 0 || raw == panel {
        None
    } else {
        Some(ForegroundHandle(raw))
    }
}

/// Position the panel flush at the bottom of the cursor's screen, show it, and give it focus.
pub fn show_panel_at(hwnd: HWND, rect: PanelRect) {
    set_panel_handle(hwnd.0 as isize);
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            rect.x,
            rect.y,
            rect.width,
            rect.height,
            SWP_SHOWWINDOW,
        );
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
}

pub fn hide_panel_hwnd(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}
