//! System-wide "any key" watcher used by the auto-paste-disabled hint (v1.2 V-F1).
//!
//! The hint keeps the panel visible for 900 ms after the content was copied and
//! the focus was handed back to the target app. While the panel is unfocused it
//! cannot see keyboard input, so a low level keyboard hook observes keys and
//! reports them; the hook never consumes a key (it always forwards with
//! `CallNextHookEx`), therefore the user's Ctrl+V still reaches the target
//! application. Any real key press dismisses the hint immediately.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, KBDLLHOOKSTRUCT, LLKHF_INJECTED, MSG,
    PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx, HC_ACTION, WH_KEYBOARD_LL,
    WM_KEYDOWN, WM_QUIT, WM_SYSKEYDOWN,
};

/// Called with the virtual key code of every non-injected key press.
type KeyCallback = Arc<dyn Fn(u32) + Send + Sync>;

static CALLBACK: OnceLock<Mutex<Option<KeyCallback>>> = OnceLock::new();
static RUNNING: AtomicBool = AtomicBool::new(false);
static THREAD_ID: AtomicU32 = AtomicU32::new(0);

fn callback_slot() -> &'static Mutex<Option<KeyCallback>> {
    CALLBACK.get_or_init(|| Mutex::new(None))
}

pub fn is_running() -> bool {
    RUNNING.load(Ordering::SeqCst)
}

/// Install the hook on a dedicated message-pumping thread.
///
/// Returns `false` (and logs why through the callback being dropped) when the
/// hook cannot be installed; the caller then simply relies on the grace timer.
pub fn start(callback: KeyCallback) -> bool {
    // Always refresh the callback first: a second hint within the first grace
    // window has to replace the (token-bound) callback of the previous one.
    if let Ok(mut guard) = callback_slot().lock() {
        *guard = Some(callback);
    }
    if RUNNING.load(Ordering::SeqCst) {
        return true;
    }

    let (tx, rx) = std::sync::mpsc::channel::<bool>();
    let spawned = thread::Builder::new()
        .name("clipaste-key-watcher".to_string())
        .spawn(move || unsafe {
            THREAD_ID.store(GetCurrentThreadId(), Ordering::SeqCst);
            let hook = match SetWindowsHookExW(
                WH_KEYBOARD_LL,
                Some(low_level_proc),
                HINSTANCE(std::ptr::null_mut()),
                0,
            ) {
                Ok(hook) => hook,
                Err(_) => {
                    THREAD_ID.store(0, Ordering::SeqCst);
                    let _ = tx.send(false);
                    return;
                }
            };

            RUNNING.store(true, Ordering::SeqCst);
            let _ = tx.send(true);

            // Low level hooks are delivered to the installing thread's queue.
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
                // No DispatchMessageW: the hook callback is invoked by the OS
                // while the queue is pumped, nothing needs dispatching.
            }

            let _ = UnhookWindowsHookEx(hook);
            RUNNING.store(false, Ordering::SeqCst);
            THREAD_ID.store(0, Ordering::SeqCst);
        });

    if spawned.is_err() {
        RUNNING.store(false, Ordering::SeqCst);
        return false;
    }

    rx.recv_timeout(std::time::Duration::from_millis(500))
        .unwrap_or(false)
}

/// Remove the hook again (idempotent).
pub fn stop() {
    if !RUNNING.load(Ordering::SeqCst) {
        return;
    }
    let tid = THREAD_ID.load(Ordering::SeqCst);
    if tid != 0 {
        let _ = unsafe { PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0)) };
    }
}

unsafe extern "system" fn low_level_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let message = wparam.0 as u32;
        if message == WM_KEYDOWN || message == WM_SYSKEYDOWN {
            let info = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
            // Ignore synthetic keys (our own SendInput, other automation) so a
            // run of the app never dismisses its own hint.
            if !info.flags.contains(LLKHF_INJECTED) {
                let callback = callback_slot().lock().ok().and_then(|slot| slot.clone());
                if let Some(callback) = callback {
                    callback(info.vkCode);
                }
            }
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}
