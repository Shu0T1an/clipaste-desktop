use windows::core::s;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWM_WINDOW_CORNER_PREFERENCE,
    DWMWCP_DONOTROUND,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};

#[repr(C)]
struct AccentPolicy {
    accent_state: u32,
    accent_flags: u32,
    gradient_color: u32, // 0xAABBGGRR
    animation_id: u32,
}

#[repr(C)]
struct WindowCompositionAttribData {
    attrib: u32,
    pv_data: *mut std::ffi::c_void,
    cb_data: usize,
}

type SetWindowCompositionAttributeFn =
    unsafe extern "system" fn(HWND, *mut WindowCompositionAttribData) -> i32;

const WCA_ACCENT_POLICY: u32 = 19;
const ACCENT_ENABLE_ACRYLICBLURBEHIND: u32 = 4;

/// Apply native Windows Acrylic frosted glass + sharp edge-to-edge bottom dock corners.
///
/// Returns whether the acrylic accent policy was actually applied (Windows 10
/// without `SetWindowCompositionAttribute` falls back to a solid color).
pub fn apply_acrylic(hwnd: HWND, dark_mode: bool) -> bool {
    // 0xAABBGGRR
    // Light: translucent cool frost over wallpaper
    // Dark: deep charcoal translucent acrylic
    let gradient_color: u32 = if dark_mode {
        0xAA_20_1A_18 // A=0xAA, B=0x20, G=0x1A, R=0x18
    } else {
        0x55_FC_F8_F6 // A=0x55, B=0xFC, G=0xF8, R=0xF6
    };

    unsafe {
        // Disable Win11 rounded corners so the horizontal bottom dock sits flush edge-to-edge
        let pref: DWM_WINDOW_CORNER_PREFERENCE = DWMWCP_DONOTROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &pref as *const _ as *const std::ffi::c_void,
            std::mem::size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
        );

        if let Ok(user32) = GetModuleHandleA(s!("user32.dll")) {
            if let Some(proc) = GetProcAddress(user32, s!("SetWindowCompositionAttribute")) {
                let func: SetWindowCompositionAttributeFn = std::mem::transmute(proc);
                let mut policy = AccentPolicy {
                    accent_state: ACCENT_ENABLE_ACRYLICBLURBEHIND,
                    accent_flags: 2,
                    gradient_color,
                    animation_id: 0,
                };
                let mut data = WindowCompositionAttribData {
                    attrib: WCA_ACCENT_POLICY,
                    pv_data: &mut policy as *mut _ as *mut std::ffi::c_void,
                    cb_data: std::mem::size_of::<AccentPolicy>(),
                };
                let _ = func(hwnd, &mut data);
                return true;
            }
        }
    }

    false
}
