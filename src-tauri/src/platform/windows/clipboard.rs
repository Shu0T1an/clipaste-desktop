use std::fs;
use std::io::Cursor;
use std::path::Path;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use image::ImageFormat;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HGLOBAL, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, EmptyClipboard, GetClipboardData,
    GetClipboardOwner, GetClipboardSequenceNumber, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, RemoveClipboardFormatListener, SetClipboardData,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE,
};
use windows::Win32::System::Ole::{CF_DIB, CF_DIBV5, CF_HDROP, CF_UNICODETEXT};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL,
    MOD_NOREPEAT, MOD_SHIFT, VIRTUAL_KEY, VK_CONTROL, VK_MENU, VK_SHIFT,
};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetForegroundWindow, GetMessageW, KillTimer,
    PostMessageW, PostThreadMessageW, RegisterClassW, SetTimer, TranslateMessage, HWND_MESSAGE, MSG,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CLIPBOARDUPDATE, WM_HOTKEY, WM_QUIT, WM_TIMER,
    WNDCLASSW,
};

use crate::classifier::{classify_text, compute_hash, make_text_preview};
use crate::models::{ClipboardItem, ContentType, NewClipboardItem};
use crate::platform::hotkey_recovery::{HotkeyRecovery, HOTKEY_RETRY_INTERVAL_MS};
use crate::platform::types::{
    ErrorCode, ForegroundHandle, MonitorEvent, PlatformError, PlatformResult, WatchContext,
};

use super::app_icon::extract_source_app_info;

const HOTKEY_TOGGLE_ID: i32 = 1;
const WM_APP_REBIND_HOTKEY: u32 = WM_APP + 1;
/// `SetTimer` id of the self-heal tick (V-F6): fires only while every hotkey
/// candidate is occupied, i.e. when the app has no usable summon shortcut.
const HOTKEY_RETRY_TIMER_ID: usize = 2;

/// Shortcut used when the persisted setting is missing or unparseable.
const DEFAULT_HOTKEY: &str = "Ctrl+Shift+V";
/// Further combinations tried (in order) when the requested one cannot be
/// registered (V-F6). Every candidate is *really* registered before it is
/// accepted, and only a successful one may ever be reported as effective.
const FALLBACK_HOTKEYS: [&str; 2] = ["Ctrl+Alt+V", "Alt+Shift+V"];

static LAST_SELF_WRITE_SEQ: AtomicU32 = AtomicU32::new(0);
static LAST_PROCESSED_SEQ: AtomicU32 = AtomicU32::new(0);
static LISTENER_HWND: AtomicIsize = AtomicIsize::new(0);
static LISTENER_TID: AtomicU32 = AtomicU32::new(0);
/// The shortcut that should be active (persisted setting), independent of
/// whether the listener thread already exists.
static DESIRED_HOTKEY: OnceLock<Mutex<String>> = OnceLock::new();
/// The shortcut that is really registered on the listener thread. `None` means
/// nothing is registered (V-F6): a value only ever lands here after
/// `RegisterHotKey` succeeded, so `current_shortcut()` can never claim a
/// combination that does not work.
static EFFECTIVE_HOTKEY: OnceLock<Mutex<Option<String>>> = OnceLock::new();
/// The candidates the last `start` really tried, in order (for the UI hint).
static TRIED_HOTKEYS: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
/// The pending self-heal episode: armed only when every candidate was occupied
/// at startup, disarmed as soon as one really registers (V-F6).
static RETRY_STATE: OnceLock<Mutex<Option<HotkeyRecovery>>> = OnceLock::new();
/// Callback the app layer installs to learn about a self-healed shortcut
/// (`None` before `set_hotkey_recovery_hook` runs).
type RecoveryHook = Arc<dyn Fn(&str) + Send + Sync + 'static>;
static HOTKEY_RECOVERY_HOOK: OnceLock<Mutex<Option<RecoveryHook>>> = OnceLock::new();

fn retry_state() -> &'static Mutex<Option<HotkeyRecovery>> {
    RETRY_STATE.get_or_init(|| Mutex::new(None))
}

fn recovery_hook() -> &'static Mutex<Option<RecoveryHook>> {
    HOTKEY_RECOVERY_HOOK.get_or_init(|| Mutex::new(None))
}

/// Install the callback the listener thread calls when an occupied hotkey heals
/// itself (V-F6 self-heal). Called once from the app layer at startup.
pub fn set_hotkey_recovery_hook(hook: Box<dyn Fn(&str) + Send + Sync>) {
    let hook: RecoveryHook = Arc::from(hook);
    if let Ok(mut guard) = recovery_hook().lock() {
        *guard = Some(hook);
    }
}

fn notify_hotkey_recovered(shortcut: &str) {
    let hook = recovery_hook().lock().ok().and_then(|guard| guard.clone());
    if let Some(hook) = hook {
        hook(shortcut);
    }
}

fn desired_hotkey() -> &'static Mutex<String> {
    DESIRED_HOTKEY.get_or_init(|| Mutex::new(DEFAULT_HOTKEY.to_string()))
}

fn effective_hotkey() -> &'static Mutex<Option<String>> {
    EFFECTIVE_HOTKEY.get_or_init(|| Mutex::new(None))
}

fn tried_hotkeys() -> &'static Mutex<Vec<String>> {
    TRIED_HOTKEYS.get_or_init(|| Mutex::new(Vec::new()))
}

/// The candidate list the listener thread has to try, in order (V-F6).
///
/// The requested shortcut comes first, then the platform default, then the
/// fallbacks; duplicates and blanks are dropped, so the list always contains at
/// least three distinct candidates for the default settings.
fn hotkey_candidates(initial: Option<&str>, persisted: &str) -> Vec<String> {
    let mut candidates: Vec<String> = Vec::new();
    let mut push = |value: &str| {
        let value = value.trim();
        if !value.is_empty() && !candidates.iter().any(|existing| existing == value) {
            candidates.push(value.to_string());
        }
    };

    match initial {
        Some(value) => push(value),
        None => push(persisted),
    }
    push(DEFAULT_HOTKEY);
    for fallback in FALLBACK_HOTKEYS {
        push(fallback);
    }
    candidates
}

/// Candidates tried by the last `start` (empty before the first start).
pub fn hotkey_candidates_tried() -> Vec<String> {
    tried_hotkeys()
        .lock()
        .map(|guard| guard.clone())
        .unwrap_or_default()
}

static CURRENT_HOTKEY: OnceLock<Mutex<(HOT_KEY_MODIFIERS, u32)>> = OnceLock::new();
static PENDING_REBIND_TX: OnceLock<Mutex<Option<mpsc::Sender<Result<(), String>>>>> =
    OnceLock::new();

static FMT_PNG: OnceLock<u32> = OnceLock::new();
static FMT_SELF_WRITE: OnceLock<u32> = OnceLock::new();
static FMT_EXCLUDE_MONITOR: OnceLock<u32> = OnceLock::new();
static FMT_CAN_INCLUDE_HISTORY: OnceLock<u32> = OnceLock::new();

fn fmt_png() -> u32 {
    *FMT_PNG.get_or_init(|| unsafe { RegisterClipboardFormatW(w!("PNG")) })
}

fn fmt_self_write() -> u32 {
    *FMT_SELF_WRITE
        .get_or_init(|| unsafe { RegisterClipboardFormatW(w!("ClipasteSelfWrite")) })
}

fn fmt_exclude_monitor() -> u32 {
    *FMT_EXCLUDE_MONITOR.get_or_init(|| unsafe {
        RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing"))
    })
}

fn fmt_can_include_history() -> u32 {
    *FMT_CAN_INCLUDE_HISTORY
        .get_or_init(|| unsafe { RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory")) })
}

static LISTENER_CTX: OnceLock<WatchContext> = OnceLock::new();

/// Parse a human shortcut like `"Ctrl+Shift+V"` into `(HOT_KEY_MODIFIERS, vk)`.
pub fn parse_hotkey(shortcut: &str) -> Result<(HOT_KEY_MODIFIERS, u32), String> {
    let mut mods = HOT_KEY_MODIFIERS(0);
    let mut vk: Option<u32> = None;

    for raw_part in shortcut.split('+') {
        let part = raw_part.trim();
        if part.is_empty() {
            continue;
        }
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => mods |= MOD_CONTROL,
            "shift" => mods |= MOD_SHIFT,
            "alt" | "option" => mods |= MOD_ALT,
            "win" | "super" | "meta" => {
                return Err("为避免与系统 Win+V 冲突，全局快捷键请使用 Ctrl / Alt / Shift 组合".to_string());
            }
            "space" => vk = Some(0x20),
            "enter" | "return" => vk = Some(0x0D),
            "tab" => vk = Some(0x09),
            "esc" | "escape" => vk = Some(0x1B),
            "backspace" => vk = Some(0x08),
            "delete" | "del" => vk = Some(0x2E),
            "insert" | "ins" => vk = Some(0x2D),
            "home" => vk = Some(0x24),
            "end" => vk = Some(0x23),
            "pageup" => vk = Some(0x21),
            "pagedown" => vk = Some(0x22),
            "up" | "arrowup" => vk = Some(0x26),
            "down" | "arrowdown" => vk = Some(0x28),
            "left" | "arrowleft" => vk = Some(0x25),
            "right" | "arrowright" => vk = Some(0x27),
            "[" | "bracketleft" => vk = Some(0xDB),
            "]" | "bracketright" => vk = Some(0xDD),
            "\\" | "backslash" => vk = Some(0xDC),
            ";" | "semicolon" => vk = Some(0xBA),
            "'" | "quote" => vk = Some(0xDE),
            "," | "comma" => vk = Some(0xBC),
            "." | "period" => vk = Some(0xBE),
            "/" | "slash" => vk = Some(0xBF),
            "`" | "backquote" => vk = Some(0xC0),
            "-" | "minus" => vk = Some(0xBD),
            "=" | "equal" => vk = Some(0xBB),
            other => {
                if let Some(fnum) = other.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()) {
                    if (1..=12).contains(&fnum) {
                        vk = Some(0x6F + fnum);
                        continue;
                    }
                }
                if other.len() == 1 {
                    let ch = other.chars().next().unwrap().to_ascii_uppercase();
                    if ch.is_ascii_alphanumeric() {
                        vk = Some(ch as u32);
                        continue;
                    }
                }
                return Err(format!("不支持的按键: {part}"));
            }
        }
    }

    let key = vk.ok_or_else(|| "快捷键缺少主键（例如 V）".to_string())?;
    if mods.0 == 0 {
        return Err("全局快捷键至少需要一个修饰键（Ctrl / Alt / Shift）".to_string());
    }
    Ok((mods, key))
}

/// Rebind the active global hotkey on the Win32 listener thread.
pub fn rebind_global_hotkey(shortcut: &str) -> Result<(), String> {
    let (mods, vk) = parse_hotkey(shortcut)?;
    let hwnd_raw = LISTENER_HWND.load(Ordering::SeqCst);
    if hwnd_raw == 0 {
        return Ok(());
    }

    let (tx, rx) = mpsc::channel();
    let pending = PENDING_REBIND_TX.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = pending.lock() {
        *guard = Some(tx);
    }

    let hwnd = HWND(hwnd_raw as *mut std::ffi::c_void);
    let posted = unsafe {
        PostMessageW(
            hwnd,
            WM_APP_REBIND_HOTKEY,
            WPARAM(mods.0 as usize),
            LPARAM(vk as isize),
        )
    };
    if posted.is_err() {
        return Err("发送热键重绑定消息失败".to_string());
    }

    rx.recv_timeout(Duration::from_millis(800))
        .unwrap_or_else(|_| Err("热键重绑定超时".to_string()))
}

/// The shortcut that is really registered right now (V-F6).
///
/// `None` when nothing is registered — before the listener thread ran, when all
/// candidates failed, or while a rebind is rolled back. A value is only ever
/// reported after `RegisterHotKey` actually succeeded, so it always matches
/// what the user experiences when pressing the keys.
pub fn current_global_hotkey() -> Option<String> {
    effective_hotkey()
        .lock()
        .ok()
        .and_then(|guard| guard.clone())
}

/// Set the global toggle shortcut.
///
/// Before the listener thread exists this only records the desired shortcut
/// (`start_clipboard_and_hotkey_thread` applies it); afterwards it rebinds live
/// and rolls back to the previous working hotkey on conflict.
pub fn set_global_hotkey(shortcut: &str) -> PlatformResult<()> {
    parse_hotkey(shortcut).map_err(PlatformError::internal)?;

    let hwnd_raw = LISTENER_HWND.load(Ordering::SeqCst);
    if hwnd_raw == 0 {
        if let Ok(mut guard) = desired_hotkey().lock() {
            *guard = shortcut.trim().to_string();
        }
        return Ok(());
    }

    match rebind_global_hotkey(shortcut) {
        Ok(()) => {
            let applied = shortcut.trim().to_string();
            if let Ok(mut guard) = desired_hotkey().lock() {
                *guard = applied.clone();
            }
            if let Ok(mut guard) = effective_hotkey().lock() {
                *guard = Some(applied);
            }
            Ok(())
        }
        Err(message) => {
            let code = if message.contains("占用") {
                ErrorCode::Busy
            } else {
                ErrorCode::Internal
            };
            Err(PlatformError::new(code, message))
        }
    }
}

/// Whether a key-down belongs to the currently registered toggle shortcut.
///
/// The auto-paste-disabled hint (v1.2 V-F1) watches every key to dismiss itself,
/// but a re-summon must be handled by `WM_HOTKEY` (toggle) instead of being
/// treated as "the user typed something".
pub fn is_toggle_hotkey(vk: u32) -> bool {
    let Some(current) = CURRENT_HOTKEY.get() else {
        return false;
    };
    let Ok(guard) = current.lock() else {
        return false;
    };
    let (mods, current_vk) = *guard;
    if vk != current_vk {
        return false;
    }

    let is_down = |key: VIRTUAL_KEY| unsafe { (GetAsyncKeyState(key.0 as i32) as u16 & 0x8000) != 0 };
    let need_ctrl = (mods.0 & MOD_CONTROL.0) != 0;
    let need_shift = (mods.0 & MOD_SHIFT.0) != 0;
    let need_alt = (mods.0 & MOD_ALT.0) != 0;

    (!need_ctrl || is_down(VK_CONTROL))
        && (!need_shift || is_down(VK_SHIFT))
        && (!need_alt || is_down(VK_MENU))
}

/// Whether the message-only listener window (and therefore the hotkey) is live.
pub fn listener_is_running() -> bool {
    LISTENER_HWND.load(Ordering::SeqCst) != 0
}

/// Ask the listener thread to leave its message loop (idempotent).
pub fn stop_clipboard_and_hotkey_thread() {
    let tid = LISTENER_TID.load(Ordering::SeqCst);
    if tid != 0 {
        let _ = unsafe { PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0)) };
    }
    // V-F6: nothing is registered any more, so nothing may be reported.
    if let Ok(mut guard) = effective_hotkey().lock() {
        *guard = None;
    }
}

/// Start the dedicated Win32 message-only window thread that listens to:
/// 1. `WM_CLIPBOARDUPDATE` (event-driven system clipboard monitoring)
/// 2. `WM_HOTKEY` (global toggle shortcut)
pub fn start_clipboard_and_hotkey_thread(ctx: WatchContext) -> Result<(), String> {
    let persisted = desired_hotkey()
        .lock()
        .map(|guard| guard.clone())
        .unwrap_or_else(|_| DEFAULT_HOTKEY.to_string());
    let candidates = hotkey_candidates(ctx.initial_shortcut.as_deref(), &persisted);
    let initial_hotkey = candidates
        .first()
        .cloned()
        .unwrap_or_else(|| DEFAULT_HOTKEY.to_string());
    let (init_mods, init_vk) =
        parse_hotkey(&initial_hotkey).unwrap_or((MOD_CONTROL | MOD_SHIFT, b'V' as u32));
    if parse_hotkey(&initial_hotkey).is_err() {
        eprintln!("[clipaste] 请求的全局快捷键 {initial_hotkey} 无法解析，按候选列表继续尝试");
    }

    // Every candidate is tried for real; nothing is published as effective
    // before `RegisterHotKey` succeeded (V-F6).
    if let Ok(mut guard) = tried_hotkeys().lock() {
        *guard = candidates.clone();
    }
    if let Ok(mut guard) = effective_hotkey().lock() {
        *guard = None;
    }
    // A new start supersedes any self-heal episode of a previous one.
    if let Ok(mut guard) = retry_state().lock() {
        *guard = None;
    }
    let _ = LISTENER_CTX.set(ctx);

    let _ = CURRENT_HOTKEY.set(Mutex::new((init_mods, init_vk)));

    // Contract v1.2 (V-F2): the caller has to know which shortcut really won
    // right after `start` returns, so the persisted setting can be corrected.
    // `None` = nothing could be registered (V-F6).
    let (effective_tx, effective_rx) = mpsc::channel::<Option<String>>();

    // Initialize sequence baseline so we don't duplicate pre-existing noise on boot unless desired
    LAST_PROCESSED_SEQ.store(unsafe { GetClipboardSequenceNumber() }, Ordering::SeqCst);

    thread::Builder::new()
        .name("clipaste-win32-monitor".to_string())
        .spawn(move || unsafe {
            LISTENER_TID.store(GetCurrentThreadId(), Ordering::SeqCst);
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let hinstance = GetModuleHandleW(PCWSTR::null()).unwrap_or_default();
            let class_name = w!("ClipasteMessageWindow");

            let wc = WNDCLASSW {
                lpfnWndProc: Some(message_wnd_proc),
                hInstance: hinstance.into(),
                lpszClassName: class_name,
                ..Default::default()
            };
            RegisterClassW(&wc);

            let hwnd = match CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class_name,
                w!("ClipasteMessageSink"),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                None,
                hinstance,
                None,
            ) {
                Ok(h) => h,
                Err(_) => {
                    LISTENER_TID.store(0, Ordering::SeqCst);
                    CoUninitialize();
                    return;
                }
            };

            LISTENER_HWND.store(hwnd.0 as isize, Ordering::SeqCst);
            let _ = AddClipboardFormatListener(hwnd);

            // V-F6: try the candidates one by one with a real registration and
            // log each outcome. Only a successful candidate becomes effective.
            let mut registered: Option<String> = None;
            for candidate in &candidates {
                let parsed = parse_hotkey(candidate);
                let (mods, vk) = match parsed {
                    Ok(parsed) => parsed,
                    Err(error) => {
                        eprintln!(
                            "[clipaste] 全局快捷键候选 {candidate} 无法解析（{error}），尝试下一个候选"
                        );
                        continue;
                    }
                };
                if RegisterHotKey(hwnd, HOTKEY_TOGGLE_ID, mods | MOD_NOREPEAT, vk).is_ok() {
                    if let Some(current) = CURRENT_HOTKEY.get() {
                        if let Ok(mut guard) = current.lock() {
                            *guard = (mods, vk);
                        }
                    }
                    eprintln!("[clipaste] 全局快捷键候选 {candidate} 注册成功，正式生效");
                    registered = Some(candidate.clone());
                    break;
                }
                eprintln!(
                    "[clipaste] 全局快捷键候选 {candidate} 注册失败（可能被其他程序占用），尝试下一个候选"
                );
            }

            if registered.is_none() {
                eprintln!(
                    "[clipaste] 所有候选全局快捷键都注册失败，本次运行没有可用的呼出快捷键（请到设置里更换组合键）"
                );
                // V-F6 self-heal: a program that only *temporarily* occupies the
                // keys must not disable the app until the next restart. Arm the
                // same candidate table on a ~2s timer; the tick below registers
                // for real and only logs the state change (recovered), never the
                // individual failed attempts.
                if let Ok(mut guard) = retry_state().lock() {
                    *guard = Some(HotkeyRecovery::new(candidates.clone()));
                }
                if SetTimer(
                    hwnd,
                    HOTKEY_RETRY_TIMER_ID,
                    HOTKEY_RETRY_INTERVAL_MS as u32,
                    None,
                ) != 0
                {
                    eprintln!(
                        "[clipaste] 无可用热键：每 {}s 按同一候选表重试一次，占用解除后会自动恢复（无需重启）",
                        HOTKEY_RETRY_INTERVAL_MS / 1000
                    );
                }
            }
            if let Ok(mut guard) = effective_hotkey().lock() {
                *guard = registered.clone();
            }
            let _ = effective_tx.send(registered);

            let mut msg = MSG::default();
            while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            let _ = UnregisterHotKey(hwnd, HOTKEY_TOGGLE_ID);
            stop_hotkey_retry(hwnd);
            let _ = RemoveClipboardFormatListener(hwnd);
            LISTENER_HWND.store(0, Ordering::SeqCst);
            LISTENER_TID.store(0, Ordering::SeqCst);
            // V-F6: the hotkey dies with the message window.
            if let Ok(mut guard) = effective_hotkey().lock() {
                *guard = None;
            }
            CoUninitialize();
        })
        .map_err(|e| format!("spawn clipboard thread: {e}"))?;

    // Wait (bounded) until the thread published the shortcut it really
    // registered; ignoring the timeout only means `current_shortcut()` answers
    // with the desired value for a moment.
    let _ = effective_rx.recv_timeout(Duration::from_millis(800));

    Ok(())
}

unsafe extern "system" fn message_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CLIPBOARDUPDATE => {
            handle_clipboard_update();
            LRESULT(0)
        }
        WM_HOTKEY => {
            if wparam.0 as i32 == HOTKEY_TOGGLE_ID {
                let fg = GetForegroundWindow().0 as isize;
                let foreground = if fg == 0 {
                    None
                } else {
                    Some(ForegroundHandle(fg))
                };
                if let Some(ctx) = LISTENER_CTX.get() {
                    (ctx.on_event)(MonitorEvent::HotkeyPressed { foreground });
                }
            }
            LRESULT(0)
        }
        WM_TIMER => {
            // V-F6 self-heal tick: still no usable shortcut after every
            // candidate was occupied -> try the same table again.
            if wparam.0 == HOTKEY_RETRY_TIMER_ID {
                retry_occupied_hotkeys(hwnd);
            }
            LRESULT(0)
        }
        WM_APP_REBIND_HOTKEY => {
            let new_mods = HOT_KEY_MODIFIERS(wparam.0 as u32);
            let new_vk = lparam.0 as u32;
            let _ = UnregisterHotKey(hwnd, HOTKEY_TOGGLE_ID);
            let result = if RegisterHotKey(hwnd, HOTKEY_TOGGLE_ID, new_mods | MOD_NOREPEAT, new_vk)
                .is_ok()
            {
                if let Some(cur) = CURRENT_HOTKEY.get() {
                    if let Ok(mut guard) = cur.lock() {
                        *guard = (new_mods, new_vk);
                    }
                }
                // A working shortcut makes any self-heal episode moot.
                stop_hotkey_retry(hwnd);
                Ok(())
            } else {
                // Restore previous working hotkey if new one conflicts
                if let Some(cur) = CURRENT_HOTKEY.get() {
                    if let Ok(guard) = cur.lock() {
                        let _ = RegisterHotKey(
                            hwnd,
                            HOTKEY_TOGGLE_ID,
                            guard.0 | MOD_NOREPEAT,
                            guard.1,
                        );
                    }
                }
                Err("快捷键已被其他程序占用，请更换组合键".to_string())
            };

            if let Some(pending) = PENDING_REBIND_TX.get() {
                if let Ok(mut guard) = pending.lock() {
                    if let Some(tx) = guard.take() {
                        let _ = tx.send(result);
                    }
                }
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// One self-heal round while every candidate is (or was) occupied.
///
/// Runs on the listener thread, so `RegisterHotKey` targets the same message
/// window and `HOTKEY_TOGGLE_ID` as the startup path — the shortcut that wins
/// here behaves exactly like one registered at startup. Only a *real* success is
/// published as effective; failed rounds are silent (the startup line already
/// says the app has no usable hotkey) and only the state change is logged.
unsafe fn retry_occupied_hotkeys(hwnd: HWND) {
    // Something works again (a rebind or an earlier tick): stop healing.
    if effective_hotkey()
        .lock()
        .map(|guard| guard.is_some())
        .unwrap_or(false)
    {
        let _ = KillTimer(hwnd, HOTKEY_RETRY_TIMER_ID);
        return;
    }

    // Take the episode out of the mutex instead of holding the lock across
    // `RegisterHotKey`, so the tick can never block a status query.
    let Some(state_lock) = RETRY_STATE.get() else {
        return;
    };
    let mut state = match state_lock.lock().map(|mut guard| guard.take()) {
        Ok(Some(state)) => state,
        Ok(None) => return,
        Err(_) => return,
    };

    let mut winner: Option<(String, HOT_KEY_MODIFIERS, u32)> = None;
    let _ = state.retry_round(&mut |candidate: &str| {
        let Ok((mods, vk)) = parse_hotkey(candidate) else {
            return false;
        };
        if RegisterHotKey(hwnd, HOTKEY_TOGGLE_ID, mods | MOD_NOREPEAT, vk).is_ok() {
            winner = Some((candidate.to_string(), mods, vk));
            true
        } else {
            false
        }
    });

    if let Some((shortcut, mods, vk)) = winner {
        if let Some(current) = CURRENT_HOTKEY.get() {
            if let Ok(mut guard) = current.lock() {
                *guard = (mods, vk);
            }
        }
        if let Ok(mut guard) = effective_hotkey().lock() {
            *guard = Some(shortcut.clone());
        }
        let _ = KillTimer(hwnd, HOTKEY_RETRY_TIMER_ID);
        eprintln!(
            "[clipaste] 全局快捷键 {shortcut} 已自愈：占用已解除，正式生效（第 {} 次重试成功）",
            state.rounds()
        );
        notify_hotkey_recovered(&shortcut);
        return;
    }

    // Still occupied: keep the episode armed for the next tick (silently).
    if let Ok(mut guard) = state_lock.lock() {
        *guard = Some(state);
    }
}

/// Stop the self-heal timer and forget the pending episode.
unsafe fn stop_hotkey_retry(hwnd: HWND) {
    let _ = KillTimer(hwnd, HOTKEY_RETRY_TIMER_ID);
    if let Some(lock) = RETRY_STATE.get() {
        if let Ok(mut guard) = lock.lock() {
            *guard = None;
        }
    }
}

fn handle_clipboard_update() {
    let Some(ctx) = LISTENER_CTX.get() else {
        return;
    };
    if ctx.paused.load(Ordering::Relaxed) {
        return;
    }

    let seq = unsafe { GetClipboardSequenceNumber() };
    if seq == 0 {
        return;
    }
    if seq == LAST_SELF_WRITE_SEQ.load(Ordering::SeqCst) {
        LAST_PROCESSED_SEQ.store(seq, Ordering::SeqCst);
        return;
    }
    if seq == LAST_PROCESSED_SEQ.load(Ordering::SeqCst) {
        return;
    }

    // Retry briefly if source application still holds the clipboard lock
    for attempt in 0..10 {
        if attempt > 0 {
            thread::sleep(Duration::from_millis(25));
        }
        match read_current_clipboard(&ctx.icons_dir) {
            Ok(Some(item)) => {
                LAST_PROCESSED_SEQ.store(seq, Ordering::SeqCst);
                (ctx.on_event)(MonitorEvent::NewItem(item));
                return;
            }
            Ok(None) => {
                LAST_PROCESSED_SEQ.store(seq, Ordering::SeqCst);
                return;
            }
            Err(_) => continue,
        }
    }
}

/// Catch-up check when panel is summoned: if clipboard sequence changed and was missed, capture now.
pub fn capture_if_changed(icons_dir: &Path) -> Option<NewClipboardItem> {
    let seq = unsafe { GetClipboardSequenceNumber() };
    if seq == 0
        || seq == LAST_SELF_WRITE_SEQ.load(Ordering::SeqCst)
        || seq == LAST_PROCESSED_SEQ.load(Ordering::SeqCst)
    {
        return None;
    }
    match read_current_clipboard(icons_dir) {
        Ok(Some(item)) => {
            LAST_PROCESSED_SEQ.store(seq, Ordering::SeqCst);
            Some(item)
        }
        Ok(None) => {
            LAST_PROCESSED_SEQ.store(seq, Ordering::SeqCst);
            None
        }
        Err(_) => None,
    }
}

/// Capture whatever is currently on the Windows clipboard (used on startup, catch-up, or update).
pub fn read_current_clipboard(icons_dir: &Path) -> Result<Option<NewClipboardItem>, String> {
    unsafe {
        let mut opened = false;
        for attempt in 0..8 {
            if attempt > 0 {
                thread::sleep(Duration::from_millis(15));
            }
            if OpenClipboard(HWND::default()).is_ok() {
                opened = true;
                break;
            }
        }
        if !opened {
            return Err("OpenClipboard busy".to_string());
        }

        let result = read_clipboard_locked(icons_dir);
        let _ = CloseClipboard();
        result
    }
}

unsafe fn read_clipboard_locked(icons_dir: &Path) -> Result<Option<NewClipboardItem>, String> {
    // 1. Self-write guard
    if IsClipboardFormatAvailable(fmt_self_write()).is_ok() {
        return Ok(None);
    }

    // 2. Respect Windows privacy / password-manager exclusion markers
    if IsClipboardFormatAvailable(fmt_exclude_monitor()).is_ok() {
        return Ok(None);
    }
    if IsClipboardFormatAvailable(fmt_can_include_history()).is_ok() {
        if let Some(bytes) = read_format_bytes(fmt_can_include_history()) {
            if bytes.len() >= 4 && u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) == 0
            {
                return Ok(None);
            }
        }
    }

    // Determine source app (clipboard owner preferred, fallback foreground window)
    let owner = GetClipboardOwner().unwrap_or_default();
    let source_hwnd = if !owner.0.is_null() {
        owner
    } else {
        GetForegroundWindow()
    };
    let source_info = extract_source_app_info(source_hwnd, icons_dir);

    // 2.5 Check user-configured Ignored Apps list
    if let (Some(exe), Some(ctx)) = (source_info.app_id.as_deref(), LISTENER_CTX.get()) {
        if let Ok(ignored) = ctx.ignored_apps.read() {
            if !ignored.is_empty() {
                let exe_lower = exe.to_ascii_lowercase();
                let name_lower = Path::new(&exe_lower)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_string();
                if ignored.contains(&exe_lower) || (!name_lower.is_empty() && ignored.contains(&name_lower)) {
                    return Ok(None);
                }
            }
        }
    }

    // 3. Priority A: File list (CF_HDROP)
    if IsClipboardFormatAvailable(CF_HDROP.0 as u32).is_ok() {
        if let Some(paths) = read_hdrop_paths() {
            if !paths.is_empty() {
                let joined = paths.join("\n");
                let hash = compute_hash("file", joined.as_bytes());
                let preview = if paths.len() == 1 {
                    paths[0].clone()
                } else {
                    format!("{} 等 {} 个文件", paths[0], paths.len())
                };
                return Ok(Some(NewClipboardItem {
                    content_hash: hash,
                    content_type: ContentType::File,
                    plain_text: Some(joined),
                    text_preview: preview,
                    image_png_bytes: None,
                    image_width: None,
                    image_height: None,
                    file_paths: paths,
                    source_app_name: source_info.app_name,
                    source_exe_path: source_info.app_id,
                    source_icon_file: source_info.icon_file,
                    dominant_color_hex: source_info.dominant_color_hex,
                }));
            }
        }
    }

    // 4. Priority B: Image (PNG preferred for alpha preservation, then CF_DIBV5 / CF_DIB)
    if let Some((png_bytes, width, height)) = read_clipboard_image() {
        let hash = compute_hash("image", &png_bytes);
        return Ok(Some(NewClipboardItem {
            content_hash: hash,
            content_type: ContentType::Image,
            plain_text: None,
            text_preview: format!("图片 {}×{}", width, height),
            image_png_bytes: Some(png_bytes),
            image_width: Some(width),
            image_height: Some(height),
            file_paths: vec![],
            source_app_name: source_info.app_name,
            source_exe_path: source_info.app_id,
            source_icon_file: source_info.icon_file,
            dominant_color_hex: source_info.dominant_color_hex,
        }));
    }

    // 5. Priority C: Unicode text (CF_UNICODETEXT)
    if IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32).is_ok() {
        if let Some(text) = read_unicode_text() {
            if !text.trim().is_empty() {
                let content_type = classify_text(&text);
                let hash = compute_hash("text", text.as_bytes());
                let preview = make_text_preview(&text);
                return Ok(Some(NewClipboardItem {
                    content_hash: hash,
                    content_type,
                    plain_text: Some(text),
                    text_preview: preview,
                    image_png_bytes: None,
                    image_width: None,
                    image_height: None,
                    file_paths: vec![],
                    source_app_name: source_info.app_name,
                    source_exe_path: source_info.app_id,
                    source_icon_file: source_info.icon_file,
                    dominant_color_hex: source_info.dominant_color_hex,
                }));
            }
        }
    }

    Ok(None)
}

unsafe fn read_format_bytes(format: u32) -> Option<Vec<u8>> {
    let handle = GetClipboardData(format).ok()?;
    let hglobal = HGLOBAL(handle.0);
    let size = GlobalSize(hglobal);
    if size == 0 {
        return None;
    }
    let ptr = GlobalLock(hglobal);
    if ptr.is_null() {
        return None;
    }
    let slice = std::slice::from_raw_parts(ptr as *const u8, size);
    let out = slice.to_vec();
    let _ = GlobalUnlock(hglobal);
    Some(out)
}

unsafe fn read_unicode_text() -> Option<String> {
    let handle = GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?;
    let hglobal = HGLOBAL(handle.0);
    let byte_size = GlobalSize(hglobal);
    if byte_size < 2 {
        return None;
    }
    let ptr = GlobalLock(hglobal);
    if ptr.is_null() {
        return None;
    }
    let wide_slice = std::slice::from_raw_parts(ptr as *const u16, byte_size / 2);
    let len = wide_slice.iter().position(|&c| c == 0).unwrap_or(wide_slice.len());
    let text = String::from_utf16_lossy(&wide_slice[..len]);
    let _ = GlobalUnlock(hglobal);
    Some(text)
}

unsafe fn read_hdrop_paths() -> Option<Vec<String>> {
    let handle = GetClipboardData(CF_HDROP.0 as u32).ok()?;
    let hdrop = HDROP(handle.0);
    let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, None);
    if count == 0 {
        return None;
    }
    let mut paths = Vec::with_capacity(count as usize);
    for i in 0..count {
        let len = DragQueryFileW(hdrop, i, None);
        if len == 0 {
            continue;
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        DragQueryFileW(hdrop, i, Some(&mut buf));
        paths.push(String::from_utf16_lossy(&buf[..len as usize]));
    }
    Some(paths)
}

unsafe fn read_clipboard_image() -> Option<(Vec<u8>, u32, u32)> {
    // 1. Registered "PNG" format
    let png_fmt = fmt_png();
    if png_fmt != 0 && IsClipboardFormatAvailable(png_fmt).is_ok() {
        if let Some(bytes) = read_format_bytes(png_fmt) {
            if let Ok(img) = image::load_from_memory_with_format(&bytes, ImageFormat::Png) {
                return Some((bytes, img.width(), img.height()));
            }
        }
    }

    // 2. CF_DIBV5 or CF_DIB -> wrap with BITMAPFILEHEADER and decode via `image`
    for fmt in [CF_DIBV5.0 as u32, CF_DIB.0 as u32] {
        if IsClipboardFormatAvailable(fmt).is_ok() {
            if let Some(dib) = read_format_bytes(fmt) {
                if let Some((png, w, h)) = dib_to_png(&dib) {
                    return Some((png, w, h));
                }
            }
        }
    }

    None
}

fn dib_to_png(dib: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    if dib.len() < 40 {
        return None;
    }
    let header_size = u32::from_le_bytes(dib[0..4].try_into().ok()?);
    let bit_count = u16::from_le_bytes(dib[14..16].try_into().ok()?);
    let compression = u32::from_le_bytes(dib[16..20].try_into().ok()?);
    let clr_used = u32::from_le_bytes(dib[32..36].try_into().ok()?);

    let extra_masks = if header_size == 40 && compression == 3 {
        12u32
    } else {
        0u32
    };
    let palette_entries = if clr_used > 0 {
        clr_used
    } else if bit_count <= 8 {
        1u32 << bit_count
    } else {
        0u32
    };

    let pixel_offset = 14u32
        .checked_add(header_size)?
        .checked_add(extra_masks)?
        .checked_add(palette_entries.checked_mul(4)?)?;
    let total_size = 14u32.checked_add(dib.len() as u32)?;

    let mut bmp = Vec::with_capacity(total_size as usize);
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&total_size.to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&pixel_offset.to_le_bytes());
    bmp.extend_from_slice(dib);

    let img = image::load_from_memory_with_format(&bmp, ImageFormat::Bmp).ok()?;
    let w = img.width();
    let h = img.height();
    let mut png_cursor = Cursor::new(Vec::new());
    img.write_to(&mut png_cursor, ImageFormat::Png).ok()?;
    Some((png_cursor.into_inner(), w, h))
}

unsafe fn alloc_and_set_clipboard_data(format: u32, bytes: &[u8]) -> Result<(), String> {
    let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes.len())
        .map_err(|e| format!("GlobalAlloc failed: {e}"))?;
    let ptr = GlobalLock(hmem);
    if ptr.is_null() {
        return Err("GlobalLock returned null".to_string());
    }
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr as *mut u8, bytes.len());
    let _ = GlobalUnlock(hmem);
    SetClipboardData(format, windows::Win32::Foundation::HANDLE(hmem.0))
        .map_err(|e| format!("SetClipboardData failed: {e}"))?;
    Ok(())
}

/// Write a `ClipboardItem` back to the Windows clipboard with self-write loop protection.
pub fn write_item_to_clipboard(item: &ClipboardItem, attachments_dir: &Path) -> Result<(), String> {
    // Prepare payload bytes outside clipboard lock
    enum Payload {
        Text(Vec<u8>),
        Image { png: Vec<u8>, dib: Option<Vec<u8>> },
        Files(Vec<u8>),
    }

    let payload = match item.content_type {
        ContentType::Image => {
            let file_name = item
                .image_file
                .as_deref()
                .ok_or_else(|| "image item missing attachment file".to_string())?;
            let png = fs::read(attachments_dir.join(file_name))
                .map_err(|e| format!("read image attachment: {e}"))?;
            let dib = image::load_from_memory_with_format(&png, ImageFormat::Png)
                .ok()
                .and_then(|img| {
                    let mut bmp = Cursor::new(Vec::new());
                    img.write_to(&mut bmp, ImageFormat::Bmp).ok()?;
                    let data = bmp.into_inner();
                    if data.len() > 14 {
                        Some(data[14..].to_vec())
                    } else {
                        None
                    }
                });
            Payload::Image { png, dib }
        }
        ContentType::File if !item.file_paths.is_empty() => {
            // DROPFILES header (20 bytes) + UTF-16LE paths + double NUL
            let mut buf = Vec::new();
            buf.extend_from_slice(&20u32.to_le_bytes()); // pFiles
            buf.extend_from_slice(&0i32.to_le_bytes()); // pt.x
            buf.extend_from_slice(&0i32.to_le_bytes()); // pt.y
            buf.extend_from_slice(&0i32.to_le_bytes()); // fNC
            buf.extend_from_slice(&1i32.to_le_bytes()); // fWide = TRUE
            for p in &item.file_paths {
                for u in p.encode_utf16() {
                    buf.extend_from_slice(&u.to_le_bytes());
                }
                buf.extend_from_slice(&0u16.to_le_bytes());
            }
            buf.extend_from_slice(&0u16.to_le_bytes()); // final double NUL
            Payload::Files(buf)
        }
        _ => {
            let text = item
                .plain_text
                .as_deref()
                .unwrap_or(item.text_preview.as_str());
            let mut bytes = Vec::with_capacity((text.len() + 1) * 2);
            for u in text.encode_utf16() {
                bytes.extend_from_slice(&u.to_le_bytes());
            }
            bytes.extend_from_slice(&0u16.to_le_bytes());
            Payload::Text(bytes)
        }
    };

    unsafe {
        let mut opened = false;
        for _ in 0..8 {
            if OpenClipboard(HWND::default()).is_ok() {
                opened = true;
                break;
            }
            thread::sleep(Duration::from_millis(15));
        }
        if !opened {
            return Err("无法打开系统剪贴板（被其他程序占用）".to_string());
        }

        let write_res = (|| -> Result<(), String> {
            EmptyClipboard().map_err(|e| format!("EmptyClipboard: {e}"))?;

            // Self-write marker format
            let self_fmt = fmt_self_write();
            if self_fmt != 0 {
                let _ = alloc_and_set_clipboard_data(self_fmt, &[1u8]);
            }

            match &payload {
                Payload::Text(utf16_bytes) => {
                    alloc_and_set_clipboard_data(CF_UNICODETEXT.0 as u32, utf16_bytes)?;
                }
                Payload::Image { png, dib } => {
                    let png_fmt = fmt_png();
                    if png_fmt != 0 {
                        alloc_and_set_clipboard_data(png_fmt, png)?;
                    }
                    if let Some(dib_bytes) = dib {
                        let _ = alloc_and_set_clipboard_data(CF_DIB.0 as u32, dib_bytes);
                    }
                }
                Payload::Files(drop_bytes) => {
                    alloc_and_set_clipboard_data(CF_HDROP.0 as u32, drop_bytes)?;
                }
            }
            Ok(())
        })();

        let _ = CloseClipboard();

        if write_res.is_ok() {
            let seq = GetClipboardSequenceNumber();
            LAST_SELF_WRITE_SEQ.store(seq, Ordering::SeqCst);
            LAST_PROCESSED_SEQ.store(seq, Ordering::SeqCst);
        }

        write_res
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_and_rejects_invalid_hotkeys() {
        let (m, vk) = parse_hotkey("Ctrl+Shift+V").unwrap();
        assert_eq!(m, MOD_CONTROL | MOD_SHIFT);
        assert_eq!(vk, b'V' as u32);

        let (m2, vk2) = parse_hotkey("Alt+Space").unwrap();
        assert_eq!(m2, MOD_ALT);
        assert_eq!(vk2, 0x20);

        assert!(parse_hotkey("Win+V").is_err());
        assert!(parse_hotkey("V").is_err());
    }

    #[test]
    fn hotkey_candidates_are_tried_in_order_without_duplicates() {
        // V-F6: the requested value first, then >= 2 more real fallbacks.
        let candidates = hotkey_candidates(Some("Alt+Shift+V"), "Ctrl+Shift+NotAKey");
        assert_eq!(candidates.first().map(String::as_str), Some("Alt+Shift+V"));
        assert!(candidates.len() >= 3, "need at least 3 candidates: {candidates:?}");
        assert!(candidates.contains(&DEFAULT_HOTKEY.to_string()));
        assert!(candidates.contains(&"Ctrl+Alt+V".to_string()));

        // An unparseable request is still tried first (so its failure is logged)
        // and never replaces the fallbacks.
        let invalid = hotkey_candidates(Some("Ctrl+Shift+NotAKey"), "Ctrl+Shift+NotAKey");
        assert_eq!(
            invalid.first().map(String::as_str),
            Some("Ctrl+Shift+NotAKey")
        );
        assert!(invalid.contains(&DEFAULT_HOTKEY.to_string()));

        // No duplicate candidates when the request already is the default.
        let same = hotkey_candidates(Some(DEFAULT_HOTKEY), DEFAULT_HOTKEY);
        assert_eq!(
            same.iter().filter(|value| value.as_str() == DEFAULT_HOTKEY).count(),
            1,
            "{same:?}"
        );

        // Blank / missing input still yields the full fallback chain.
        let blank = hotkey_candidates(None, "   ");
        assert!(blank.len() >= 3, "{blank:?}");
        assert_eq!(blank.first().map(String::as_str), Some(DEFAULT_HOTKEY));

        // Acceptance line 3: once an unusable persisted value was cleared (the
        // V-F6 end state is an empty value), the next start builds its table from
        // the same fixed candidates, so the string that could not be registered
        // cannot be read back and replayed.
        let cleared = hotkey_candidates(None, "");
        assert_eq!(cleared.first().map(String::as_str), Some(DEFAULT_HOTKEY));
        assert!(
            !cleared.iter().any(|value| value.contains("NotAKey")),
            "a cleared persisted value must not re-introduce the rejected string: {cleared:?}"
        );
        assert_eq!(
            cleared,
            vec![
                DEFAULT_HOTKEY.to_string(),
                FALLBACK_HOTKEYS[0].to_string(),
                FALLBACK_HOTKEYS[1].to_string()
            ],
            "a cleared persisted value must yield exactly the fixed candidate table"
        );
    }

    #[test]
    fn current_shortcut_only_reports_registered_hotkeys() {
        // V-F6: nothing registered -> None (no "looks available" lie) ...
        *effective_hotkey().lock().unwrap() = None;
        assert_eq!(current_global_hotkey(), None);

        // ... and a registered value is reported verbatim.
        *effective_hotkey().lock().unwrap() = Some("Ctrl+Shift+V".to_string());
        assert_eq!(current_global_hotkey(), Some("Ctrl+Shift+V".to_string()));

        *effective_hotkey().lock().unwrap() = None;
    }

    #[test]
    fn write_text_and_image_roundtrip_sets_self_write_guard() {
        let temp_dir =
            std::env::temp_dir().join(format!("clipaste_cb_test_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&temp_dir).unwrap();

        // 1. Write text item -> verify CF_UNICODETEXT + self-write marker
        let text_item = ClipboardItem {
            id: "t1".into(),
            content_hash: "h1".into(),
            content_type: ContentType::Text,
            plain_text: Some("Clipaste Windows Roundtrip 中文测试".into()),
            text_preview: "Clipaste Windows Roundtrip 中文测试".into(),
            image_file: None,
            image_width: None,
            image_height: None,
            image_byte_count: None,
            file_paths: vec![],
            source_app_name: None,
            source_exe_path: None,
            source_icon_file: None,
            dominant_color_hex: None,
            is_favorite: false,
            created_at: 0,
            updated_at: 0,
        };
        write_item_to_clipboard(&text_item, &temp_dir).unwrap();

        // read_current_clipboard MUST return Ok(None) because of self-write guard!
        assert!(read_current_clipboard(&temp_dir).unwrap().is_none());

        // Verify actual CF_UNICODETEXT content on Windows clipboard (retry briefly if OS history service is reading)
        unsafe {
            let mut opened = false;
            for _ in 0..10 {
                if OpenClipboard(HWND::default()).is_ok() {
                    opened = true;
                    break;
                }
                thread::sleep(Duration::from_millis(15));
            }
            assert!(opened, "OpenClipboard should succeed after brief retry");
            let read_back = read_unicode_text();
            let _ = CloseClipboard();
            assert_eq!(
                read_back.as_deref(),
                Some("Clipaste Windows Roundtrip 中文测试")
            );
        }

        // 2. Write real PNG image item -> verify both PNG and CF_DIB formats exist on clipboard
        let img = image::RgbaImage::from_pixel(16, 16, image::Rgba([77, 128, 232, 255]));
        let img_path = temp_dir.join("sample.png");
        img.save(&img_path).unwrap();

        let img_item = ClipboardItem {
            id: "i1".into(),
            content_hash: "h2".into(),
            content_type: ContentType::Image,
            plain_text: None,
            text_preview: "图片 16×16".into(),
            image_file: Some("sample.png".into()),
            image_width: Some(16),
            image_height: Some(16),
            image_byte_count: None,
            file_paths: vec![],
            source_app_name: None,
            source_exe_path: None,
            source_icon_file: None,
            dominant_color_hex: None,
            is_favorite: false,
            created_at: 0,
            updated_at: 0,
        };
        write_item_to_clipboard(&img_item, &temp_dir).unwrap();
        assert!(read_current_clipboard(&temp_dir).unwrap().is_none());

        unsafe {
            let mut opened = false;
            for _ in 0..10 {
                if OpenClipboard(HWND::default()).is_ok() {
                    opened = true;
                    break;
                }
                thread::sleep(Duration::from_millis(15));
            }
            assert!(opened, "OpenClipboard should succeed for image check");
            let has_png = IsClipboardFormatAvailable(fmt_png()).is_ok();
            let has_dib = IsClipboardFormatAvailable(CF_DIB.0 as u32).is_ok();
            let _ = CloseClipboard();
            assert!(has_png, "PNG format should be present on clipboard");
            assert!(has_dib, "CF_DIB format should be present on clipboard");
        }

        let _ = fs::remove_dir_all(temp_dir);
    }
}

