use std::path::Path;
use std::process::Command;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_DWORD, REG_SAM_FLAGS, REG_SZ,
};
use windows::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};

/// Detect Windows system app dark mode via `AppsUseLightTheme`.
pub fn is_windows_dark_theme() -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            0,
            KEY_QUERY_VALUE,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }
        let mut val: u32 = 1;
        let mut size = std::mem::size_of::<u32>() as u32;
        let mut reg_type = REG_DWORD;
        let ok = RegQueryValueExW(
            hkey,
            w!("AppsUseLightTheme"),
            None,
            Some(&mut reg_type),
            Some(&mut val as *mut u32 as *mut u8),
            Some(&mut size),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        ok && val == 0
    }
}

/// Whether the OS "transparency effects" personalization toggle is on.
///
/// When it is off the acrylic material degrades to a flat color; the platform
/// layer only *reports* that (see `Appearance::material_support`), the actual
/// fallback palette stays in the UI layer.
pub fn transparency_enabled() -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            0,
            KEY_QUERY_VALUE,
            &mut hkey,
        )
        .is_err()
        {
            return true;
        }
        let mut val: u32 = 1;
        let mut size = std::mem::size_of::<u32>() as u32;
        let mut reg_type = REG_DWORD;
        let ok = RegQueryValueExW(
            hkey,
            w!("EnableTransparency"),
            None,
            Some(&mut reg_type),
            Some(&mut val as *mut u32 as *mut u8),
            Some(&mut size),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        !ok || val != 0
    }
}

/// Autostart value name written by this build (matches the product name).
const AUTOSTART_VALUE: &str = "Clipaste";
/// Autostart value names written by earlier builds, newest first:
/// `ClipasteDesktop` (temporary directory name) and `ClipasteWindows` (pre-rename).
const LEGACY_AUTOSTART_VALUES: [&str; 2] = ["ClipasteDesktop", "ClipasteWindows"];

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn open_run_key(access: REG_SAM_FLAGS) -> Result<HKEY, String> {
    let mut hkey = HKEY::default();
    unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run"),
            0,
            access,
            &mut hkey,
        )
        .ok()
        .map_err(|e| format!("打开注册表 Run 项失败: {e}"))?;
    }
    Ok(hkey)
}

fn write_run_value(hkey: HKEY, value_name: &str) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("获取当前程序路径失败: {e}"))?;
    let quoted = format!("\"{}\"", exe.to_string_lossy());
    let value = wide(&quoted);
    let name = wide(value_name);
    let byte_slice =
        unsafe { std::slice::from_raw_parts(value.as_ptr() as *const u8, value.len() * 2) };
    unsafe {
        RegSetValueExW(hkey, PCWSTR(name.as_ptr()), 0, REG_SZ, Some(byte_slice))
            .ok()
            .map_err(|e| format!("写入开机自启注册表失败: {e}"))
    }
}

fn delete_run_value(hkey: HKEY, value_name: &str) {
    let name = wide(value_name);
    unsafe {
        let _ = RegDeleteValueW(hkey, PCWSTR(name.as_ptr()));
    }
}

/// Enable or disable Launch at Login under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
pub fn set_launch_at_login(enabled: bool) -> Result<(), String> {
    let hkey = open_run_key(KEY_SET_VALUE)?;
    let res = if enabled {
        write_run_value(hkey, AUTOSTART_VALUE)
    } else {
        delete_run_value(hkey, AUTOSTART_VALUE);
        Ok(())
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    res
}

/// After a data-directory migration, drop the legacy `ClipasteWindows` / `ClipasteDesktop`
/// Run values and rebuild `Clipaste` from the persisted setting, so autostart never points
/// at a value name this build no longer reads.
pub fn migrate_legacy_launch_at_login(enabled: bool) -> Result<(), String> {
    let hkey = open_run_key(KEY_SET_VALUE)?;
    for legacy in LEGACY_AUTOSTART_VALUES {
        delete_run_value(hkey, legacy);
    }
    let res = if enabled {
        write_run_value(hkey, AUTOSTART_VALUE)
    } else {
        delete_run_value(hkey, AUTOSTART_VALUE);
        Ok(())
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    res
}

/// Read whether this build's autostart value currently exists in `HKCU\...\Run`,
/// i.e. the real Windows state rather than the persisted setting.
pub fn is_launch_at_login_enabled() -> bool {
    let Ok(hkey) = open_run_key(KEY_QUERY_VALUE) else {
        return false;
    };
    let name = wide(AUTOSTART_VALUE);
    let mut reg_type = REG_SZ;
    let mut size: u32 = 0;
    let exists = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(name.as_ptr()),
            None,
            Some(&mut reg_type),
            None,
            Some(&mut size),
        )
        .is_ok()
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    exists
}

pub fn open_directory_in_explorer(path: &Path) -> Result<(), String> {
    Command::new("explorer.exe")
        .arg(path)
        .spawn()
        .map_err(|e| format!("打开目录失败: {e}"))?;
    Ok(())
}

/// Open a native Windows file picker for `.exe` applications and return `(friendlyName, exePath)`.
pub fn pick_executable_dialog(owner_hwnd_raw: isize) -> Option<(String, String)> {
    let mut file_buf = vec![0u16; 1024];
    // Filter string must be double-NUL terminated
    let filter: Vec<u16> = "应用程序 (*.exe)\0*.exe\0所有文件 (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let title: Vec<u16> = "选择要忽略的应用程序\0".encode_utf16().collect();

    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: HWND(owner_hwnd_raw as *mut std::ffi::c_void),
        lpstrFilter: PCWSTR(filter.as_ptr()),
        nFilterIndex: 1,
        lpstrFile: windows::core::PWSTR(file_buf.as_mut_ptr()),
        nMaxFile: file_buf.len() as u32,
        lpstrTitle: PCWSTR(title.as_ptr()),
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };

    unsafe {
        if GetOpenFileNameW(&mut ofn).as_bool() {
            let end = file_buf
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(file_buf.len());
            let path_str = String::from_utf16_lossy(&file_buf[..end]);
            if path_str.is_empty() {
                return None;
            }
            let stem = Path::new(&path_str)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("App")
                .to_string();
            return Some((stem, path_str));
        }
    }
    None
}
