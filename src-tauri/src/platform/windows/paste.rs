use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
    VIRTUAL_KEY, VK_CONTROL, VK_LMENU, VK_LSHIFT, VK_MENU, VK_RMENU, VK_RSHIFT, VK_SHIFT, VK_V,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, IsWindow, SetForegroundWindow, ShowWindow, SW_HIDE,
};

use crate::models::PasteResult;
use crate::platform::types::PasteReason;

fn is_key_down(vk: VIRTUAL_KEY) -> bool {
    unsafe { (GetAsyncKeyState(vk.0 as i32) as u16 & 0x8000) != 0 }
}

/// Wait until the user released Alt/Shift/Ctrl. Returns `true` when they were
/// released before the timeout expired (the injection still proceeds either
/// way, exactly as before).
fn wait_for_modifiers_released(timeout: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        let held = is_key_down(VK_MENU)
            || is_key_down(VK_LMENU)
            || is_key_down(VK_RMENU)
            || is_key_down(VK_SHIFT)
            || is_key_down(VK_LSHIFT)
            || is_key_down(VK_RSHIFT)
            || is_key_down(VK_CONTROL);
        if !held {
            return true;
        }
        thread::sleep(Duration::from_millis(12));
    }
    false
}

fn send_ctrl_v() -> bool {
    let inputs = [
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VK_CONTROL,
                    ..Default::default()
                },
            },
        },
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VK_V,
                    ..Default::default()
                },
            },
        },
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VK_V,
                    dwFlags: KEYEVENTF_KEYUP,
                    ..Default::default()
                },
            },
        },
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VK_CONTROL,
                    dwFlags: KEYEVENTF_KEYUP,
                    ..Default::default()
                },
            },
        },
    ];

    unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) == inputs.len() as u32 }
}

/// Hide our panel, restore foreground focus to `target_hwnd`, verify it actually received focus,
/// and synthesize `Ctrl+V`. If focus cannot be safely restored (e.g., elevated admin window),
/// leaves the content on the clipboard and returns a friendly fallback notice.
pub fn hide_restore_and_paste(panel_hwnd_raw: isize, target_hwnd_raw: isize) -> PasteResult {
    let panel_hwnd = HWND(panel_hwnd_raw as *mut std::ffi::c_void);
    let target_hwnd = HWND(target_hwnd_raw as *mut std::ffi::c_void);

    unsafe {
        if !panel_hwnd.0.is_null() {
            let _ = ShowWindow(panel_hwnd, SW_HIDE);
        }

        if target_hwnd.0.is_null() || !IsWindow(target_hwnd).as_bool() || target_hwnd == panel_hwnd {
            return PasteResult {
                pasted: false,
                copied: true,
                message: Some("已复制，请手动 Ctrl+V 粘贴".to_string()),
                reason: Some(PasteReason::TargetGone),
            };
        }

        // Request foreground focus back to the previous app
        let _ = SetForegroundWindow(target_hwnd);

        let deadline = Instant::now() + Duration::from_millis(220);
        let mut focused = false;
        while Instant::now() < deadline {
            if GetForegroundWindow() == target_hwnd {
                focused = true;
                break;
            }
            thread::sleep(Duration::from_millis(15));
            let _ = SetForegroundWindow(target_hwnd);
        }

        if !focused {
            return PasteResult {
                pasted: false,
                copied: true,
                message: Some("已复制（目标窗口受权限保护），请手动 Ctrl+V".to_string()),
                reason: Some(PasteReason::ElevatedTarget),
            };
        }

        // Avoid sending Alt+Ctrl+V or Shift+Ctrl+V while user is releasing shortcut keys
        let modifiers_released = wait_for_modifiers_released(Duration::from_millis(260));
        thread::sleep(Duration::from_millis(20));

        // Final safety check before injecting keystrokes
        if GetForegroundWindow() != target_hwnd {
            return PasteResult {
                pasted: false,
                copied: true,
                message: Some("已复制，请手动 Ctrl+V 粘贴".to_string()),
                reason: Some(if modifiers_released {
                    PasteReason::TargetGone
                } else {
                    PasteReason::ModifiersHeld
                }),
            };
        }

        if send_ctrl_v() {
            PasteResult {
                pasted: true,
                copied: true,
                message: None,
                reason: None,
            }
        } else {
            PasteResult {
                pasted: false,
                copied: true,
                message: Some("已复制，自动粘贴被系统拦截，请手动 Ctrl+V".to_string()),
                reason: Some(PasteReason::ElevatedTarget),
            }
        }
    }
}
