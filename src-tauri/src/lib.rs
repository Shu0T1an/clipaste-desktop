mod classifier;
mod dominant_color;
mod models;
mod platform;
mod storage;

use std::fs;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicIsize, Ordering};
use std::sync::{Arc, Mutex};

use chrono::Utc;

use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};
use windows::core::w;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HWND, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE,
    INFINITE,
};

use crate::models::{AppSettings, ClipboardItem, PasteResult, QueryParams};
use crate::platform::clipboard::{
    capture_if_changed, read_current_clipboard, start_clipboard_and_hotkey_thread,
    write_item_to_clipboard, MonitorEvent,
};
use crate::platform::paste::hide_restore_and_paste;
use crate::platform::vibrancy::apply_acrylic;
use crate::platform::window_pos::{get_foreground_hwnd_raw, hide_panel_hwnd, show_bottom_panel};
use crate::storage::Storage;

pub struct AppState {
    pub storage: Arc<Storage>,
    pub settings: Mutex<AppSettings>,
    pub paused: Arc<AtomicBool>,
    pub pinned: Arc<AtomicBool>,
    pub panel_visible: Arc<AtomicBool>,
    pub last_shown_ms: Arc<AtomicI64>,
    pub previous_hwnd: Arc<AtomicIsize>,
    pub panel_hwnd: Arc<AtomicIsize>,
}

fn ensure_single_instance_or_activate() -> bool {
    unsafe {
        let handle = CreateMutexW(None, false, w!("Local\\ClipasteWindowsSingleInstanceMutex"));
        if handle.is_err() {
            return true;
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(evt) = OpenEventW(
                EVENT_MODIFY_STATE,
                false,
                w!("Local\\ClipasteWindowsActivateEvent"),
            ) {
                let _ = SetEvent(evt);
            }
            return false;
        }
        true
    }
}

fn spawn_activate_watcher(app: AppHandle) {
    std::thread::Builder::new()
        .name("clipaste-activate-watcher".to_string())
        .spawn(move || unsafe {
            let Ok(evt) = CreateEventW(None, false, false, w!("Local\\ClipasteWindowsActivateEvent"))
            else {
                return;
            };
            loop {
                if WaitForSingleObject(evt, INFINITE) == WAIT_OBJECT_0 {
                    let handle = app.clone();
                    let _ = app.run_on_main_thread(move || {
                        show_panel_internal(&handle, None);
                    });
                } else {
                    break;
                }
            }
        })
        .ok();
}

fn resolve_dark_mode(theme: &str) -> bool {
    theme == "dark"
}

fn show_panel_internal(app: &AppHandle, captured_fg: Option<isize>) {
    let state = app.state::<AppState>();
    let panel_raw = state.panel_hwnd.load(Ordering::SeqCst);
    let fg = captured_fg.unwrap_or_else(get_foreground_hwnd_raw);
    if fg != 0 && fg != panel_raw {
        state.previous_hwnd.store(fg, Ordering::SeqCst);
    }

    // Catch up any missed clipboard change right before showing
    if !state.paused.load(Ordering::Relaxed) {
        if let Some(new_item) = capture_if_changed(state.storage.icons_dir()) {
            if let Ok(saved) = state.storage.upsert_item(new_item) {
                let _ = app.emit("clipboard:new", saved);
            }
        }
    }

    if let Some(window) = app.get_webview_window("main") {
        if let Ok(hwnd) = window.hwnd() {
            let h = HWND(hwnd.0);
            state.panel_hwnd.store(hwnd.0 as isize, Ordering::SeqCst);
            let is_dark = state
                .settings
                .lock()
                .map(|s| resolve_dark_mode(&s.theme))
                .unwrap_or(false);
            let _ = window.show();
            apply_acrylic(h, is_dark);
            show_bottom_panel(h);
            let _ = window.set_focus();
            state.last_shown_ms.store(Utc::now().timestamp_millis(), Ordering::SeqCst);
            state.panel_visible.store(true, Ordering::SeqCst);
            let _ = window.emit("panel:shown", ());
        }
    }
}

fn hide_panel_internal(app: &AppHandle, force: bool) {
    let state = app.state::<AppState>();
    if !force && state.pinned.load(Ordering::Relaxed) {
        return;
    }
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
        if let Ok(hwnd) = window.hwnd() {
            hide_panel_hwnd(HWND(hwnd.0));
        }
        state.panel_visible.store(false, Ordering::SeqCst);
        let _ = window.emit("panel:hidden", ());
    }
}

fn toggle_panel_internal(app: &AppHandle, captured_fg: Option<isize>) {
    let state = app.state::<AppState>();
    if state.panel_visible.load(Ordering::SeqCst) {
        hide_panel_internal(app, true);
    } else {
        show_panel_internal(app, captured_fg);
    }
}

#[tauri::command]
fn list_items(state: State<'_, AppState>, query: QueryParams) -> Result<Vec<ClipboardItem>, String> {
    state.storage.list_items(&query)
}

#[tauri::command]
fn paste_item(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<PasteResult, String> {
    let item = state
        .storage
        .get_item(&id)?
        .ok_or_else(|| "记录不存在".to_string())?;

    write_item_to_clipboard(&item, state.storage.attachments_dir())?;
    if let Ok(Some(updated)) = state.storage.touch_item(&id) {
        let _ = app.emit("clipboard:updated", updated);
    }

    let panel_raw = state.panel_hwnd.load(Ordering::SeqCst);
    let target_raw = state.previous_hwnd.load(Ordering::SeqCst);
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
    }
    state.panel_visible.store(false, Ordering::SeqCst);
    let _ = app.emit("panel:hidden", ());

    let result = hide_restore_and_paste(panel_raw, target_raw);
    Ok(result)
}

#[tauri::command]
fn copy_item(app: AppHandle, state: State<'_, AppState>, id: String) -> Result<bool, String> {
    let item = state
        .storage
        .get_item(&id)?
        .ok_or_else(|| "记录不存在".to_string())?;
    write_item_to_clipboard(&item, state.storage.attachments_dir())?;
    if let Ok(Some(updated)) = state.storage.touch_item(&id) {
        let _ = app.emit("clipboard:updated", updated);
    }
    hide_panel_internal(&app, false);
    Ok(true)
}

#[tauri::command]
fn toggle_favorite(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<Option<ClipboardItem>, String> {
    let updated = state.storage.toggle_favorite(&id)?;
    if let Some(ref item) = updated {
        let _ = app.emit("clipboard:updated", item.clone());
    }
    Ok(updated)
}

#[tauri::command]
fn delete_item(app: AppHandle, state: State<'_, AppState>, id: String) -> Result<bool, String> {
    let deleted = state.storage.delete_item(&id)?;
    if deleted {
        let _ = app.emit("clipboard:deleted", id);
    }
    Ok(deleted)
}

#[tauri::command]
fn clear_unpinned(app: AppHandle, state: State<'_, AppState>) -> Result<usize, String> {
    let count = state.storage.clear_unpinned()?;
    let _ = app.emit("clipboard:cleared", count);
    Ok(count)
}

#[tauri::command]
fn get_settings(state: State<'_, AppState>) -> AppSettings {
    state
        .settings
        .lock()
        .map(|s| s.clone())
        .unwrap_or_default()
}

#[tauri::command]
fn update_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    settings: AppSettings,
) -> Result<AppSettings, String> {
    state.storage.save_settings(&settings)?;
    state.paused.store(settings.is_paused, Ordering::SeqCst);
    state.pinned.store(settings.is_pinned, Ordering::SeqCst);

    if let Ok(mut guard) = state.settings.lock() {
        *guard = settings.clone();
    }

    let panel_raw = state.panel_hwnd.load(Ordering::SeqCst);
    if panel_raw != 0 {
        apply_acrylic(
            HWND(panel_raw as *mut std::ffi::c_void),
            resolve_dark_mode(&settings.theme),
        );
    }

    let _ = app.emit("settings:changed", settings.clone());
    Ok(settings)
}

#[tauri::command]
fn hide_panel(app: AppHandle, force: Option<bool>) {
    hide_panel_internal(&app, force.unwrap_or(false));
}

#[tauri::command]
fn quit_app(app: AppHandle) {
    app.exit(0);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    if !ensure_single_instance_or_activate() {
        return;
    }

    let storage = Arc::new(Storage::open_default().expect("failed to initialize Clipaste storage"));
    let mut initial_settings = storage.get_settings();
    // Never keep monitoring silently paused across cold restarts
    if initial_settings.is_paused {
        initial_settings.is_paused = false;
        let _ = storage.save_settings(&initial_settings);
    }
    let paused = Arc::new(AtomicBool::new(false));
    let pinned = Arc::new(AtomicBool::new(initial_settings.is_pinned));

    let media_storage = Arc::clone(&storage);
    let setup_storage = Arc::clone(&storage);
    let setup_paused = Arc::clone(&paused);

    tauri::Builder::default()
        .manage(AppState {
            storage,
            settings: Mutex::new(initial_settings),
            paused,
            pinned,
            panel_visible: Arc::new(AtomicBool::new(false)),
            last_shown_ms: Arc::new(AtomicI64::new(0)),
            previous_hwnd: Arc::new(AtomicIsize::new(0)),
            panel_hwnd: Arc::new(AtomicIsize::new(0)),
        })
        .register_uri_scheme_protocol("clipaste", move |_ctx, request| {
            let path = request.uri().path().trim_start_matches('/');
            let mut parts = path.splitn(2, '/');
            let category = parts.next().unwrap_or("");
            let file_name = parts.next().unwrap_or("");

            if let Some(full_path) = media_storage.resolve_media_file(category, file_name) {
                if let Ok(bytes) = fs::read(full_path) {
                    return tauri::http::Response::builder()
                        .status(200)
                        .header("Content-Type", "image/png")
                        .header("Cache-Control", "public, max-age=31536000")
                        .body(bytes)
                        .unwrap();
                }
            }

            tauri::http::Response::builder()
                .status(404)
                .body(Vec::new())
                .unwrap()
        })
        .invoke_handler(tauri::generate_handler![
            list_items,
            paste_item,
            copy_item,
            toggle_favorite,
            delete_item,
            clear_unpinned,
            get_settings,
            update_settings,
            hide_panel,
            quit_app,
        ])
        .on_window_event(|window, event| {
            if window.label() == "main" {
                match event {
                    WindowEvent::Focused(false) => {
                        let app = window.app_handle();
                        let state = app.state::<AppState>();
                        let elapsed = Utc::now().timestamp_millis()
                            - state.last_shown_ms.load(Ordering::SeqCst);
                        if elapsed > 300 {
                            hide_panel_internal(app, false);
                        }
                    }
                    WindowEvent::CloseRequested { api, .. } => {
                        api.prevent_close();
                        hide_panel_internal(window.app_handle(), true);
                    }
                    _ => {}
                }
            }
        })
        .setup(move |app| {
            let app_handle = app.handle().clone();

            // Capture current clipboard item on startup if available
            if let Ok(Some(initial_item)) = read_current_clipboard(setup_storage.icons_dir()) {
                let _ = setup_storage.upsert_item(initial_item);
            }

            // Build system tray
            let show_item = MenuItem::with_id(app, "toggle", "显示 / 隐藏面板 (Ctrl+Shift+V)", true, None::<&str>)?;
            let pause_item = MenuItem::with_id(app, "pause", "暂停剪贴板监听", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "quit", "退出 Clipaste", true, None::<&str>)?;
            let tray_menu = Menu::with_items(app, &[&show_item, &pause_item, &quit_item])?;

            let pause_item_handle = pause_item.clone();
            let mut tray_builder = TrayIconBuilder::new()
                .menu(&tray_menu)
                .tooltip("Clipaste Windows (Ctrl+Shift+V)")
                .on_menu_event(move |app, event| match event.id().as_ref() {
                    "toggle" => toggle_panel_internal(app, None),
                    "pause" => {
                        let state = app.state::<AppState>();
                        let mut s = state.settings.lock().map(|g| g.clone()).unwrap_or_default();
                        s.is_paused = !s.is_paused;
                        state.paused.store(s.is_paused, Ordering::SeqCst);
                        let _ = state.storage.save_settings(&s);
                        if let Ok(mut guard) = state.settings.lock() {
                            *guard = s.clone();
                        }
                        let _ = pause_item_handle.set_text(if s.is_paused {
                            "恢复剪贴板监听（当前已暂停）"
                        } else {
                            "暂停剪贴板监听"
                        });
                        let _ = app.emit("settings:changed", s);
                    }
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        toggle_panel_internal(tray.app_handle(), None);
                    }
                });

            if let Some(icon) = app.default_window_icon() {
                tray_builder = tray_builder.icon(icon.clone());
            }
            let _tray = tray_builder.build(app)?;

            // Start dedicated Win32 clipboard + global hotkey listener
            let listener_storage = Arc::clone(&setup_storage);
            let listener_app = app_handle.clone();
            start_clipboard_and_hotkey_thread(
                setup_paused,
                setup_storage.icons_dir().to_path_buf(),
                move |event| match event {
                    MonitorEvent::NewItem(new_item) => {
                        if let Ok(saved) = listener_storage.upsert_item(new_item) {
                            let _ = listener_app.emit("clipboard:new", saved);
                        }
                    }
                    MonitorEvent::HotkeyPressed { foreground_hwnd } => {
                        let handle = listener_app.clone();
                        let _ = listener_app.run_on_main_thread(move || {
                            toggle_panel_internal(&handle, Some(foreground_hwnd));
                        });
                    }
                },
            )?;

            spawn_activate_watcher(app_handle.clone());

            // Position and present the bottom panel on launch so user immediately gets feedback
            show_panel_internal(&app_handle, None);

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running Clipaste Windows");
}
