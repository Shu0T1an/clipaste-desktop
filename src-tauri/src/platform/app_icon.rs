use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

use image::{ImageBuffer, Rgba};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HWND};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
};
use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, DrawIconEx, GetWindowThreadProcessId, DI_NORMAL, HICON,
};

use crate::classifier::compute_hash;
use crate::dominant_color::extract_dominant_color_hex;

#[derive(Debug, Clone)]
pub struct SourceAppInfo {
    pub app_name: Option<String>,
    pub exe_path: Option<String>,
    pub icon_file: Option<String>,
    pub dominant_color_hex: Option<String>,
}

static ICON_CACHE: OnceLock<Mutex<HashMap<String, (Option<String>, Option<String>)>>> =
    OnceLock::new();

fn friendly_app_name(exe_path: &str) -> String {
    let stem = Path::new(exe_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Unknown");
    match stem.to_ascii_lowercase().as_str() {
        "chrome" => "Chrome".to_string(),
        "msedge" => "Edge".to_string(),
        "firefox" => "Firefox".to_string(),
        "code" => "VS Code".to_string(),
        "notepad" => "记事本".to_string(),
        "windowsterminal" => "Terminal".to_string(),
        "powershell" | "pwsh" => "PowerShell".to_string(),
        "cmd" => "CMD".to_string(),
        "explorer" => "文件资源管理器".to_string(),
        "wechat" | "weixin" => "微信".to_string(),
        "qq" => "QQ".to_string(),
        "dingtalk" => "钉钉".to_string(),
        "feishu" | "lark" => "飞书".to_string(),
        "snippingtool" | "screenclippinghost" => "截图工具".to_string(),
        "wps" => "WPS".to_string(),
        "winword" => "Word".to_string(),
        "excel" => "Excel".to_string(),
        "powerpnt" => "PowerPoint".to_string(),
        "figma" => "Figma".to_string(),
        "cursor" => "Cursor".to_string(),
        "antigravity" => "Antigravity".to_string(),
        _ => {
            let mut chars = stem.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => "Unknown".to_string(),
            }
        }
    }
}

pub fn query_exe_path_from_hwnd(hwnd: HWND) -> Option<String> {
    if hwnd.0.is_null() {
        return None;
    }
    unsafe {
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return None;
        }
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = vec![0u16; 1024];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_FORMAT(0),
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut size,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        if ok && size > 0 {
            Some(String::from_utf16_lossy(&buf[..size as usize]))
        } else {
            None
        }
    }
}

/// Extract source app metadata, cache a 48x48 PNG icon in `icons_dir`, and compute its dominant brand color.
pub fn extract_source_app_info(hwnd: HWND, icons_dir: &Path) -> SourceAppInfo {
    let exe_path = match query_exe_path_from_hwnd(hwnd) {
        Some(p) => p,
        None => {
            return SourceAppInfo {
                app_name: None,
                exe_path: None,
                icon_file: None,
                dominant_color_hex: None,
            }
        }
    };

    let app_name = Some(friendly_app_name(&exe_path));
    let cache = ICON_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some((icon_file, color_hex)) = guard.get(&exe_path) {
            return SourceAppInfo {
                app_name,
                exe_path: Some(exe_path),
                icon_file: icon_file.clone(),
                dominant_color_hex: color_hex.clone(),
            };
        }
    }

    let (icon_file, dominant_color_hex) = match extract_icon_rgba(&exe_path, 48) {
        Some(rgba) => {
            let color_hex = extract_dominant_color_hex(&rgba);
            let hash = compute_hash("icon", exe_path.to_lowercase().as_bytes());
            let file_name = format!("{}.png", &hash[..16]);
            let full_path = icons_dir.join(&file_name);

            let saved_file = if full_path.exists() {
                Some(file_name)
            } else if let Some(img) = ImageBuffer::<Rgba<u8>, Vec<u8>>::from_raw(48, 48, rgba) {
                let mut png_buf = std::io::Cursor::new(Vec::new());
                if img.write_to(&mut png_buf, image::ImageFormat::Png).is_ok()
                    && fs::write(&full_path, png_buf.into_inner()).is_ok()
                {
                    Some(file_name)
                } else {
                    None
                }
            } else {
                None
            };
            (saved_file, color_hex)
        }
        None => (None, None),
    };

    if let Ok(mut guard) = cache.lock() {
        guard.insert(exe_path.clone(), (icon_file.clone(), dominant_color_hex.clone()));
    }

    SourceAppInfo {
        app_name,
        exe_path: Some(exe_path),
        icon_file,
        dominant_color_hex,
    }
}

fn extract_icon_rgba(exe_path: &str, size: i32) -> Option<Vec<u8>> {
    let wide: Vec<u16> = exe_path.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let mut shfi = SHFILEINFOW::default();
        let res = SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut shfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        );
        if res == 0 || shfi.hIcon.0.is_null() {
            return None;
        }
        let rgba = hicon_to_rgba(shfi.hIcon, size);
        let _ = DestroyIcon(shfi.hIcon);
        rgba
    }
}

unsafe fn hicon_to_rgba(hicon: HICON, size: i32) -> Option<Vec<u8>> {
    let screen_dc = GetDC(HWND::default());
    let mem_dc = CreateCompatibleDC(screen_dc);
    if mem_dc.is_invalid() {
        ReleaseDC(HWND::default(), screen_dc);
        return None;
    }

    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size,
            biHeight: -size, // top-down DIB
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };

    let mut bits_ptr: *mut std::ffi::c_void = std::ptr::null_mut();
    let hbm = match CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0) {
        Ok(b) => b,
        Err(_) => {
            let _ = DeleteDC(mem_dc);
            ReleaseDC(HWND::default(), screen_dc);
            return None;
        }
    };

    if hbm.is_invalid() || bits_ptr.is_null() {
        let _ = DeleteDC(mem_dc);
        ReleaseDC(HWND::default(), screen_dc);
        return None;
    }

    let byte_len = (size * size * 4) as usize;
    std::ptr::write_bytes(bits_ptr as *mut u8, 0, byte_len);

    let old_obj = SelectObject(mem_dc, hbm);
    let drew = DrawIconEx(mem_dc, 0, 0, hicon, size, size, 0, None, DI_NORMAL).is_ok();

    let mut rgba = Vec::with_capacity(byte_len);
    if drew {
        let bgra = std::slice::from_raw_parts(bits_ptr as *const u8, byte_len);
        let has_any_alpha = bgra.chunks_exact(4).any(|px| px[3] != 0);
        for px in bgra.chunks_exact(4) {
            let b = px[0];
            let g = px[1];
            let r = px[2];
            let a = if has_any_alpha {
                px[3]
            } else if r != 0 || g != 0 || b != 0 {
                255
            } else {
                0
            };
            rgba.extend_from_slice(&[r, g, b, a]);
        }
    }

    SelectObject(mem_dc, old_obj);
    let _ = DeleteObject(hbm);
    let _ = DeleteDC(mem_dc);
    ReleaseDC(HWND::default(), screen_dc);

    if drew && rgba.len() == byte_len {
        Some(rgba)
    } else {
        None
    }
}
