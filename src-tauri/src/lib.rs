mod classifier;
mod dominant_color;
mod models;
mod platform;
mod storage;

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicIsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use chrono::Utc;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};

use crate::models::{
    AppSettings, ClipboardItem, IgnoredApp, PasteResult, QueryParams, StorageStats,
};
use crate::platform::{
    Appearance, Autostart, CapabilitySet, ClipboardIo, ClipboardWatch, ForegroundHandle,
    HotkeyHost, MonitorEvent, PanelPlacement, PasteReason, Paster, Platform, SingleInstance,
    SourceApp, WatchContext,
};
use crate::storage::{DataDirMigration, Storage};

pub struct AppState {
    pub storage: Arc<Storage>,
    pub settings: Mutex<AppSettings>,
    pub paused: Arc<AtomicBool>,
    pub pinned: Arc<AtomicBool>,
    pub ignored_exes: Arc<RwLock<HashSet<String>>>,
    pub tray_icon: Mutex<Option<TrayIcon>>,
    pub panel_visible: Arc<AtomicBool>,
    pub last_shown_ms: Arc<AtomicI64>,
    /// Opaque handle of the window that had focus before the panel was shown.
    pub previous_handle: Arc<AtomicIsize>,
    /// Opaque handle of our own panel window (0 until it is first shown).
    pub panel_handle: Arc<AtomicIsize>,
}

fn build_ignored_set(apps: &[IgnoredApp]) -> HashSet<String> {
    let mut set = HashSet::new();
    for app in apps {
        let lower = app.exe_path.trim().to_ascii_lowercase();
        if !lower.is_empty() {
            set.insert(lower.clone());
            if let Some(file_name) = Path::new(&lower).file_name().and_then(|s| s.to_str()) {
                if !file_name.is_empty() {
                    set.insert(file_name.to_string());
                }
            }
        }
    }
    set
}

fn resolve_dark_mode(theme: &str) -> bool {
    match theme {
        "dark" => true,
        "light" => false,
        _ => Platform.appearance().system_is_dark(),
    }
}

fn window_handle_of(window: &tauri::WebviewWindow) -> Option<ForegroundHandle> {
    // Interface v1.1: the handle helper is a `PanelPlacement` method, paired
    // with `foreground()`, instead of a mod-level free function.
    Platform.placement().window_handle(window)
}

pub(crate) fn show_panel_internal(app: &AppHandle, captured_fg: Option<ForegroundHandle>) {
    let state = app.state::<AppState>();

    // Remember which app should receive the paste target. Validity is decided
    // here, not in the platform layer: the platform only reports the raw
    // foreground handle, the app knows its own panel handle and rejects it.
    let panel_handle = state.panel_handle.load(Ordering::SeqCst);
    if let Some(fg) = captured_fg.or_else(|| Platform.placement().foreground()) {
        if fg.0 != 0 && fg.0 != panel_handle {
            state.previous_handle.store(fg.0, Ordering::SeqCst);
        }
    }

    // Catch up any missed clipboard change right before showing
    if !state.paused.load(Ordering::Relaxed) {
        if let Some(new_item) = Platform.clipboard().capture_if_changed(state.storage.icons_dir()) {
            let (max_count, retention) = state
                .settings
                .lock()
                .map(|s| (s.max_history_count, s.retention_period.clone()))
                .unwrap_or((500, "1m".to_string()));
            if let Ok(saved) =
                state
                    .storage
                    .upsert_item_with_policy(new_item, max_count, &retention)
            {
                let _ = app.emit("clipboard:new", saved);
            }
        }
    }

    if let Some(window) = app.get_webview_window("main") {
        if let Some(handle) = window_handle_of(&window) {
            state.panel_handle.store(handle.0, Ordering::SeqCst);
        }
        let is_dark = state
            .settings
            .lock()
            .map(|s| resolve_dark_mode(&s.theme))
            .unwrap_or(false);
        let _ = window.show();
        // Material failures must never prevent the panel from showing.
        let _ = Platform
            .appearance()
            .apply_window_material(&window, is_dark);
        let rect = Platform.placement().panel_rect();
        let _ = Platform.placement().show_panel(&window, rect);
        let _ = window.set_focus();
        state
            .last_shown_ms
            .store(Utc::now().timestamp_millis(), Ordering::SeqCst);
        state.panel_visible.store(true, Ordering::SeqCst);
        let _ = window.emit("panel:shown", ());
    }
}

fn hide_panel_internal(app: &AppHandle, force: bool) {
    let state = app.state::<AppState>();
    if !force && state.pinned.load(Ordering::Relaxed) {
        return;
    }
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
        Platform.placement().hide_panel(&window);
        state.panel_visible.store(false, Ordering::SeqCst);
        let _ = window.emit("panel:hidden", ());
    }
}

fn toggle_panel_internal(app: &AppHandle, captured_fg: Option<ForegroundHandle>) {
    let state = app.state::<AppState>();
    if state.panel_visible.load(Ordering::SeqCst) {
        hide_panel_internal(app, true);
    } else {
        show_panel_internal(app, captured_fg);
    }
}

fn open_settings_internal(app: &AppHandle) {
    hide_panel_internal(app, true);
    if let Some(win) = app.get_webview_window("settings") {
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
        let _ = win.emit("settings:opened", ());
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
    plain_text: Option<bool>,
) -> Result<PasteResult, String> {
    let mut item = state
        .storage
        .get_item(&id)?
        .ok_or_else(|| "记录不存在".to_string())?;

    let (auto_paste, move_to_top, default_plain) = state
        .settings
        .lock()
        .map(|s| {
            (
                s.auto_paste_on_activate,
                s.move_to_top_after_paste,
                s.default_paste_format == "plain",
            )
        })
        .unwrap_or((true, true, false));

    let force_plain = plain_text.unwrap_or(false) || default_plain;
    if force_plain && item.content_type == crate::models::ContentType::File && !item.file_paths.is_empty() {
        let paths_text = item.file_paths.join("\r\n");
        item.content_type = crate::models::ContentType::Text;
        item.plain_text = Some(paths_text);
    }

    Platform
        .clipboard()
        .write_item(&item, state.storage.attachments_dir())
        .map_err(|error| error.message)?;
    if move_to_top {
        if let Ok(Some(updated)) = state.storage.touch_item(&id) {
            let _ = app.emit("clipboard:updated", updated);
        }
    }

    let target = state.previous_handle.load(Ordering::SeqCst);
    let target = if target == 0 {
        None
    } else {
        Some(ForegroundHandle(target))
    };
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
    }
    state.panel_visible.store(false, Ordering::SeqCst);
    let _ = app.emit("panel:hidden", ());

    if !auto_paste {
        return Ok(PasteResult {
            pasted: false,
            copied: true,
            message: Some("已写入剪贴板（自动粘贴已关闭）".to_string()),
            // Contract v1.1: `pasted == false` always carries a reason.
            reason: Some(PasteReason::AutoPasteDisabled),
        });
    }

    Ok(Platform.paste().paste_to_focus(None, target))
}

#[tauri::command]
fn copy_item(app: AppHandle, state: State<'_, AppState>, id: String) -> Result<bool, String> {
    let item = state
        .storage
        .get_item(&id)?
        .ok_or_else(|| "记录不存在".to_string())?;
    Platform
        .clipboard()
        .write_item(&item, state.storage.attachments_dir())
        .map_err(|error| error.message)?;
    let move_to_top = state
        .settings
        .lock()
        .map(|s| s.move_to_top_after_paste)
        .unwrap_or(true);
    if move_to_top {
        if let Ok(Some(updated)) = state.storage.touch_item(&id) {
            let _ = app.emit("clipboard:updated", updated);
        }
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
fn get_resolved_theme(state: State<'_, AppState>) -> String {
    let theme = state
        .settings
        .lock()
        .map(|s| s.theme.clone())
        .unwrap_or_else(|_| "system".to_string());
    if resolve_dark_mode(&theme) {
        "dark".to_string()
    } else {
        "light".to_string()
    }
}

#[tauri::command]
fn update_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    settings: AppSettings,
) -> Result<AppSettings, String> {
    let prev = state
        .settings
        .lock()
        .map(|s| s.clone())
        .unwrap_or_default();

    // 1. Rebind global hotkey if changed
    if prev.hotkey != settings.hotkey {
        Platform
            .hotkey()
            .set_shortcut(&settings.hotkey)
            .map_err(|error| error.message)?;
    }

    // 2. Apply Launch at Login in the OS if changed
    if prev.launch_at_login != settings.launch_at_login {
        Platform
            .autostart()
            .set_launch_at_login(settings.launch_at_login)
            .map_err(|error| error.message)?;
    }

    // 3. Persist settings to SQLite
    state.storage.save_settings(&settings)?;
    state.paused.store(settings.is_paused, Ordering::SeqCst);
    state.pinned.store(settings.is_pinned, Ordering::SeqCst);

    // 4. Update ignored executables filter
    if let Ok(mut guard) = state.ignored_exes.write() {
        *guard = build_ignored_set(&settings.ignored_apps);
    }

    // 5. Update tray visibility if changed
    if prev.hide_tray_icon != settings.hide_tray_icon {
        if let Ok(guard) = state.tray_icon.lock() {
            if let Some(ref tray) = *guard {
                let _ = tray.set_visible(!settings.hide_tray_icon);
            }
        }
    }

    // 6. Enforce updated history retention limits immediately if tightened
    if prev.max_history_count != settings.max_history_count
        || prev.retention_period != settings.retention_period
    {
        if let Ok(removed) = state
            .storage
            .apply_retention_policy(settings.max_history_count, &settings.retention_period)
        {
            if removed > 0 {
                let _ = app.emit("clipboard:cleared", removed);
            }
        }
    }

    if let Ok(mut guard) = state.settings.lock() {
        *guard = settings.clone();
    }

    // Re-apply the material only once the panel window has been shown at least.
    if state.panel_handle.load(Ordering::SeqCst) != 0 {
        if let Some(window) = app.get_webview_window("main") {
            let _ = Platform
                .appearance()
                .apply_window_material(&window, resolve_dark_mode(&settings.theme));
        }
    }

    let _ = app.emit("settings:changed", settings.clone());
    Ok(settings)
}

#[tauri::command]
fn get_storage_stats(state: State<'_, AppState>) -> Result<StorageStats, String> {
    state.storage.get_stats()
}

#[tauri::command]
fn get_platform_capabilities() -> CapabilitySet {
    platform::capabilities()
}

#[tauri::command]
fn open_data_dir(state: State<'_, AppState>) -> Result<(), String> {
    Platform
        .source_app()
        .reveal_in_file_manager(state.storage.data_dir())
        .map_err(|error| error.message)
}

#[tauri::command]
fn pick_ignored_app(app: AppHandle) -> Option<IgnoredApp> {
    let owner = app
        .get_webview_window("settings")
        .and_then(|window| window_handle_of(&window));
    Platform
        .source_app()
        .pick_app(owner)
        .map(|(name, exe_path)| IgnoredApp { name, exe_path })
}

#[tauri::command]
fn open_settings(app: AppHandle) {
    open_settings_internal(&app);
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
    let storage = Arc::new(Storage::open_default().expect("failed to initialize Clipaste storage"));
    let mut initial_settings = storage.get_settings();

    // The legacy `ClipasteWindows` Run value must not survive a data migration, otherwise
    // autostart keeps pointing at a value name this build never reads.
    if matches!(
        storage.data_dir_migration(),
        DataDirMigration::Migrated { .. }
    ) {
        if let Err(e) = platform::migrate_legacy_autostart(initial_settings.launch_at_login) {
            eprintln!("[clipaste] 更新开机自启注册表失败: {e}");
        }
    }
    if initial_settings.is_paused {
        initial_settings.is_paused = false;
        let _ = storage.save_settings(&initial_settings);
    }

    // Apply initial retention cleanup
    let _ = storage.apply_retention_policy(
        initial_settings.max_history_count,
        &initial_settings.retention_period,
    );

    let paused = Arc::new(AtomicBool::new(false));
    let pinned = Arc::new(AtomicBool::new(initial_settings.is_pinned));
    let ignored_exes = Arc::new(RwLock::new(build_ignored_set(&initial_settings.ignored_apps)));
    let initial_hotkey = initial_settings.hotkey.clone();
    let initial_hide_tray = initial_settings.hide_tray_icon;

    let media_storage = Arc::clone(&storage);
    let setup_storage = Arc::clone(&storage);
    let setup_paused = Arc::clone(&paused);
    let setup_ignored = Arc::clone(&ignored_exes);

    tauri::Builder::default()
        .manage(AppState {
            storage,
            settings: Mutex::new(initial_settings),
            paused,
            pinned,
            ignored_exes,
            tray_icon: Mutex::new(None),
            panel_visible: Arc::new(AtomicBool::new(false)),
            last_shown_ms: Arc::new(AtomicI64::new(0)),
            previous_handle: Arc::new(AtomicIsize::new(0)),
            panel_handle: Arc::new(AtomicIsize::new(0)),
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
            get_resolved_theme,
            update_settings,
            get_storage_stats,
            get_platform_capabilities,
            open_data_dir,
            pick_ignored_app,
            open_settings,
            hide_panel,
            quit_app,
        ])
        .on_window_event(|window, event| match window.label() {
            "main" => match event {
                WindowEvent::Focused(false) => {
                    let app = window.app_handle();
                    let state = app.state::<AppState>();
                    let elapsed =
                        Utc::now().timestamp_millis() - state.last_shown_ms.load(Ordering::SeqCst);
                    if elapsed > 300 {
                        hide_panel_internal(app, false);
                    }
                }
                WindowEvent::CloseRequested { api, .. } => {
                    api.prevent_close();
                    hide_panel_internal(window.app_handle(), true);
                }
                _ => {}
            },
            "settings" => {
                if let WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
            _ => {}
        })
        .setup(move |app| {
            let app_handle = app.handle().clone();

            // Single instance first: a secondary launch asks this process to
            // show the panel and exits before any UI (tray/panel) is created.
            Platform.single_instance().attach(app);

            // Capture current clipboard item on startup if available
            if let Ok(Some(initial_item)) =
                Platform.clipboard().read_current(setup_storage.icons_dir())
            {
                let state = app.state::<AppState>();
                let (max_count, retention) = state
                    .settings
                    .lock()
                    .map(|s| (s.max_history_count, s.retention_period.clone()))
                    .unwrap_or((500, "1m".to_string()));
                let _ = setup_storage.upsert_item_with_policy(initial_item, max_count, &retention);
            }

            // Build system tray
            let show_item =
                MenuItem::with_id(app, "toggle", "显示 / 隐藏面板", true, None::<&str>)?;
            let settings_item =
                MenuItem::with_id(app, "settings", "设置…", true, None::<&str>)?;
            let pause_item =
                MenuItem::with_id(app, "pause", "暂停剪贴板监听", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "quit", "退出 Clipaste", true, None::<&str>)?;
            let tray_menu =
                Menu::with_items(app, &[&show_item, &settings_item, &pause_item, &quit_item])?;

            let pause_item_handle = pause_item.clone();
            let mut tray_builder = TrayIconBuilder::new()
                .menu(&tray_menu)
                .tooltip("Clipaste")
                .on_menu_event(move |app, event| match event.id().as_ref() {
                    "toggle" => toggle_panel_internal(app, None),
                    "settings" => open_settings_internal(app),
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
            let tray = tray_builder.build(app)?;
            if initial_hide_tray {
                let _ = tray.set_visible(false);
            }
            if let Ok(mut guard) = app.state::<AppState>().tray_icon.lock() {
                *guard = Some(tray);
            }

            // Start the platform clipboard + global hotkey listener
            let listener_storage = Arc::clone(&setup_storage);
            let listener_app = app_handle.clone();
            Platform
                .watch()
                .start(WatchContext {
                    paused: setup_paused,
                    ignored_apps: setup_ignored,
                    icons_dir: setup_storage.icons_dir().to_path_buf(),
                    // Contract v1.1: the persisted shortcut travels with the
                    // context instead of relying on `set_shortcut()` running
                    // first. `set_shortcut` stays legal before and after start.
                    initial_shortcut: Some(initial_hotkey.clone()),
                    on_event: Box::new(move |event| match event {
                        MonitorEvent::NewItem(new_item) => {
                            let state = listener_app.state::<AppState>();
                            let (max_count, retention) = state
                                .settings
                                .lock()
                                .map(|s| (s.max_history_count, s.retention_period.clone()))
                                .unwrap_or((500, "1m".to_string()));
                            if let Ok(saved) = listener_storage.upsert_item_with_policy(
                                new_item,
                                max_count,
                                &retention,
                            ) {
                                let _ = listener_app.emit("clipboard:new", saved);
                            }
                        }
                        MonitorEvent::HotkeyPressed { foreground } => {
                            let handle = listener_app.clone();
                            let _ = listener_app.run_on_main_thread(move || {
                                toggle_panel_internal(&handle, foreground);
                            });
                        }
                    }),
                })
                .map_err(|error| error.message)?;

            show_panel_internal(&app_handle, None);

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running Clipaste");
}
