mod classifier;
mod dominant_color;
mod models;
mod platform;
mod storage;
mod updater;

use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicIsize, AtomicU64, Ordering};
use std::sync::OnceLock;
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
    /// Deadline (epoch ms) of the "copied, press Ctrl+V" hint; 0 = inactive.
    /// v1.2 V-F1: while this is active the panel stays visible but unfocused.
    pub hint_until_ms: Arc<AtomicI64>,
    /// Bumped whenever a hint starts or is cancelled so stale timers are inert.
    pub hint_token: Arc<AtomicU64>,
    /// V-F6: visible warning when no global hotkey could be registered.
    pub hotkey_warning: Arc<Mutex<Option<String>>>,
}

/// `get_hotkey_status()` payload (V-F6: never claims an unregistered shortcut).
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct HotkeyStatus {
    registered: Option<String>,
    warning: Option<String>,
    candidates: Vec<String>,
}

/// User-facing message when every hotkey candidate failed (V-F6).
fn hotkey_unavailable_message(tried: &[String]) -> String {
    if tried.is_empty() {
        "当前平台没有可用的全局快捷键，请到「设置 → 快捷键」里检查。".to_string()
    } else {
        format!(
            "全局快捷键注册失败：{} 均被其他程序占用，本次运行没有可用的呼出快捷键，请到「设置 → 快捷键」里换一个组合键。",
            tried.join("、")
        )
    }
}

/// How long the "copied, press Ctrl+V" hint keeps the panel visible (v1.2 V-F1).
/// The default path must stay exactly this value: the test hook below may only
/// *stretch* the grace window, never replace it.
const COPY_HINT_DURATION_MS: i64 = 900;

/// 仅用于手工测试：覆盖提示条宽限时长（正常运行时不要设置）。
const COPY_HINT_ENV: &str = "CLIPASTE_COPY_HINT_MS";

/// Parse the test-only override. Invalid / missing values keep the product
/// default, so `CLIPASTE_COPY_HINT_MS` can never change the normal path.
fn parse_copy_hint_ms(raw: Option<&str>) -> (i64, bool) {
    match raw.map(str::trim) {
        Some(value) => match value.parse::<i64>() {
            Ok(ms) if ms > 0 => (ms, true),
            _ => (COPY_HINT_DURATION_MS, false),
        },
        None => (COPY_HINT_DURATION_MS, false),
    }
}

/// 仅用于手工测试：`CLIPASTE_COPY_HINT_MS`（合法正整数）拉长宽限时长。
fn copy_hint_duration_ms() -> (i64, bool) {
    parse_copy_hint_ms(std::env::var(COPY_HINT_ENV).ok().as_deref())
}

/// Hint text of the auto-paste-disabled flow, per platform key symbol.
fn copy_hint_text() -> &'static str {
    if cfg!(target_os = "macos") {
        "已复制，请按 ⌘V 粘贴"
    } else {
        "已复制，请按 Ctrl+V 粘贴"
    }
}

fn hint_active(state: &AppState) -> bool {
    hint_key_should_hide(
        state.hint_until_ms.load(Ordering::SeqCst),
        Utc::now().timestamp_millis(),
    )
}

/// Whether a real key press during the "copied, press Ctrl+V" grace window has
/// to hide the panel (v1.2 V-F1).
///
/// Pure on purpose: it only compares the deadline against "now", both epoch
/// milliseconds. `0` means the hint was already cancelled (any hide path bumps
/// `hint_token` and zeroes the deadline), and a press at/after the deadline is a
/// normal key press belonging to the target application — the grace timer owns
/// that transition. Keeping the predicate here is what makes the online call
/// sites and the unit test the *same* judgement.
fn hint_key_should_hide(hint_until_ms: i64, now_ms: i64) -> bool {
    hint_until_ms != 0 && now_ms < hint_until_ms
}

/// Cancel a pending hint (any hide path, any new summon).
fn clear_copy_hint(state: &AppState) {
    state.hint_until_ms.store(0, Ordering::SeqCst);
    state.hint_token.fetch_add(1, Ordering::SeqCst);
    platform::stop_key_watcher();
}

/// Start the grace window *before* the focus is handed to the target window, so
/// the panel's own `Focused(false)` auto-hide stands down for the duration.
fn begin_copy_hint_grace(state: &AppState, grace_ms: i64) -> u64 {
    let token = state.hint_token.fetch_add(1, Ordering::SeqCst) + 1;
    let until = Utc::now().timestamp_millis() + grace_ms;
    state.hint_until_ms.store(until, Ordering::SeqCst);
    token
}

/// v1.2 V-F1: keep the panel visible for `COPY_HINT_DURATION_MS` while the
/// target app owns the keyboard. Any real key press, a click (which focuses the
/// panel) or a re-summon hides it immediately; the timer is only a safety net.
fn publish_copy_hint(app: &AppHandle, state: &AppState, token: u64, grace_ms: i64) {
    let _ = app.emit(
        "panel:copy-hint",
        serde_json::json!({
            "text": copy_hint_text(),
            "durationMs": grace_ms,
        }),
    );

    let key_token = Arc::clone(&state.hint_token);
    let key_app = app.clone();
    let watching = platform::start_key_watcher(Box::new(move || {
        if key_token.load(Ordering::SeqCst) == token {
            let handle = key_app.clone();
            let _ = key_app.run_on_main_thread(move || {
                let state = handle.state::<AppState>();
                if hint_key_should_hide(
                    state.hint_until_ms.load(Ordering::SeqCst),
                    Utc::now().timestamp_millis(),
                ) {
                    hide_panel_internal(&handle, true);
                }
            });
        }
    }));
    if !watching {
        eprintln!("[clipaste] 当前平台无法监听按键，复制提示将只等 900ms 自动隐藏");
    }

    let timer_token = Arc::clone(&state.hint_token);
    let timer_app = app.clone();
    std::thread::Builder::new()
        .name("clipaste-copy-hint".to_string())
        .spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(grace_ms as u64));
            if timer_token.load(Ordering::SeqCst) != token {
                return;
            }
            let handle = timer_app.clone();
            let _ = timer_app.run_on_main_thread(move || {
                if handle
                    .state::<AppState>()
                    .hint_until_ms
                    .load(Ordering::SeqCst)
                    != 0
                {
                    hide_panel_internal(&handle, true);
                }
            });
        })
        .ok();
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

/// v1.2 V-F2 + V-F6: which hotkey the persisted settings have to be rewritten to.
///
/// - a registered shortcut wins (the fallback case): persist it;
/// - nothing registered but candidates *were* tried (all occupied): persist an
///   empty value, so `get_settings` / the settings UI say "no shortcut" instead
///   of showing a combination that does not work (QA's ①② must not lie);
/// - no candidates at all (platform has no hotkey support): leave the setting.
fn hotkey_rewrite(
    persisted: &str,
    effective: Option<&str>,
    candidates: &[String],
) -> Option<String> {
    if let Some(effective) = effective {
        let effective = effective.trim();
        if effective.is_empty() || effective == persisted.trim() {
            return None;
        }
        return Some(effective.to_string());
    }
    if candidates.is_empty() || persisted.is_empty() {
        return None;
    }
    Some(String::new())
}

/// The one write-back line of a startup: the value that was rejected and the
/// value that took over, both in the same line (acceptance line 1).
///
/// Printed only where `hotkey_rewrite` actually rewrites the persisted value and
/// the save succeeded, so it is never emitted for a shortcut that is already
/// correct (acceptance line 2) and never more than once per startup (line 4).
fn hotkey_rewrite_log(persisted: &str, next: &str) -> String {
    if next.trim().is_empty() {
        format!(
            "[clipaste] 全局快捷键 {persisted} 无法解析或被占用，已回写为空值（本次运行没有可用热键）"
        )
    } else if persisted.trim().is_empty() {
        format!("[clipaste] 未持久化可用热键，已回写为生效值 {next}")
    } else {
        format!("[clipaste] 全局快捷键 {persisted} 无法解析或被占用，已回写为生效值 {next}")
    }
}

/// The startup write-back decision point: the value to persist plus the one log
/// line to print, or `None` = "touch neither the DB nor the log".
///
/// Both the save and the log sit behind this single `Option`, so:
/// - a start whose persisted value already is the effective one does nothing
///   (acceptance line 2: idempotent, no second write, no write-back line);
/// - the line always carries the rejected value *and* the value that took over
///   (acceptance line 1);
/// - the startup body calls this exactly once, outside every retry, and the
///   self-heal path writes only on the round that really registered
///   (acceptance line 4).
fn hotkey_write_back(
    persisted: &str,
    effective: Option<&str>,
    candidates: &[String],
) -> Option<(String, String)> {
    let next = hotkey_rewrite(persisted, effective, candidates)?;
    let line = hotkey_rewrite_log(persisted, &next);
    Some((next, line))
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
    // A new summon always starts clean: no stacked copy hints.
    clear_copy_hint(&state);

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
    // v1.2 V-F1: every hide path cancels the pending copy hint.
    clear_copy_hint(&state);
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
        Platform.placement().hide_panel(&window);
        state.panel_visible.store(false, Ordering::SeqCst);
        let _ = window.emit("panel:hidden", ());
    }
}

fn toggle_panel_internal(app: &AppHandle, captured_fg: Option<ForegroundHandle>) {
    let state = app.state::<AppState>();
    if state.panel_visible.load(Ordering::SeqCst) || hint_active(&state) {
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

    if !auto_paste {
        // v1.2 V-F1: instead of hiding at once, hand the keyboard back to the
        // target app, keep the panel visible for 900ms and show the copy hint.
        // Falls back to the old immediate hide when there is no target window
        // to give the focus to (nothing could receive the user's Ctrl+V).
        let (grace_ms, grace_from_env) = copy_hint_duration_ms();
        eprintln!(
            "[clipaste] hint grace = {grace_ms}ms ({})",
            if grace_from_env {
                "env CLIPASTE_COPY_HINT_MS"
            } else {
                "default"
            }
        );
        let grace_state = app.state::<AppState>();
        let hint_token = begin_copy_hint_grace(&grace_state, grace_ms);
        if platform::restore_focus(target) {
            publish_copy_hint(&app, &grace_state, hint_token, grace_ms);
        } else {
            eprintln!("[clipaste] 无法把焦点交还目标窗口，复制提示改为直接隐藏面板");
            clear_copy_hint(&grace_state);
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.hide();
            }
            state.panel_visible.store(false, Ordering::SeqCst);
            let _ = app.emit("panel:hidden", ());
        }
        return Ok(PasteResult {
            pasted: false,
            copied: true,
            message: Some("已写入剪贴板（自动粘贴已关闭）".to_string()),
            // Contract v1.1: `pasted == false` always carries a reason.
            reason: Some(PasteReason::AutoPasteDisabled),
        });
    }

    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
    }
    state.panel_visible.store(false, Ordering::SeqCst);
    let _ = app.emit("panel:hidden", ());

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
        // V-F6: after a successful (rollback-protected) rebind the status has to
        // reflect what is really registered.
        let registered = Platform.hotkey().current_shortcut();
        if let Ok(mut guard) = state.hotkey_warning.lock() {
            *guard = if registered.is_none() {
                Some(hotkey_unavailable_message(&platform::hotkey_candidates_tried()))
            } else {
                None
            };
        }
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

/// V-F6: the shortcut that is really registered plus a visible warning when
/// nothing could be registered.
#[tauri::command]
fn get_hotkey_status(state: State<'_, AppState>) -> HotkeyStatus {
    HotkeyStatus {
        registered: Platform.hotkey().current_shortcut(),
        warning: state.hotkey_warning.lock().ok().and_then(|guard| guard.clone()),
        candidates: platform::hotkey_candidates_tried(),
    }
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

    // Kept for the startup-failure log (V-F4): the storage itself moves into
    // the managed state below.
    let data_dir_for_log = storage.data_dir().to_path_buf();
    install_panic_hook(&data_dir_for_log);

    // v1.2 V-F4: Tauri panics internally when WebView2 cannot be created
    // (`WebView2 error: WindowsError(HRESULT(0x8007139F))`). Catch it so the
    // user gets a readable message plus a log path instead of a backtrace.
    let run_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(updater::UpdaterState::default())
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
            hint_until_ms: Arc::new(AtomicI64::new(0)),
            hint_token: Arc::new(AtomicU64::new(0)),
            hotkey_warning: Arc::new(Mutex::new(None)),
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
            get_hotkey_status,
            open_data_dir,
            pick_ignored_app,
            open_settings,
            hide_panel,
            quit_app,
            updater::updater_status,
            updater::updater_check,
            updater::updater_download_and_install,
        ])
        .on_window_event(|window, event| match window.label() {
            "main" => match event {
                WindowEvent::Focused(true) => {
                    // v1.2 V-F1: clicking the panel during the copy hint
                    // dismisses it immediately.
                    let app = window.app_handle();
                    let state = app.state::<AppState>();
                    if hint_active(&state) {
                        hide_panel_internal(app, true);
                    }
                }
                WindowEvent::Focused(false) => {
                    let app = window.app_handle();
                    let state = app.state::<AppState>();
                    // The hint hands the focus to the target app on purpose;
                    // its own timer owns the hide in that case.
                    if hint_active(&state) {
                        return;
                    }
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

            // v1.2 V-F2: when the platform had to fall back to the default
            // shortcut (invalid or conflicting persisted value), write the
            // effective value back so `get_settings` and the settings window
            // never show a shortcut that is not the one in use.
            let state = app.state::<AppState>();
            let persisted_hotkey = state
                .settings
                .lock()
                .map(|current| current.hotkey.clone())
                .unwrap_or_default();
            let effective_hotkey = Platform.hotkey().current_shortcut();
            let tried_hotkeys = platform::hotkey_candidates_tried();
            if effective_hotkey.is_none() {
                // V-F6: nothing is registered, so nothing may be claimed. Tell
                // the user instead of leaving a dead shortcut behind.
                let message = hotkey_unavailable_message(&tried_hotkeys);
                eprintln!("[clipaste] {message}");
                if let Ok(mut guard) = state.hotkey_warning.lock() {
                    *guard = Some(message.clone());
                }
                let _ = app_handle.emit("hotkey:unavailable", serde_json::json!({
                    "message": message,
                    "candidates": tried_hotkeys,
                }));
            }
            if let Some((next_hotkey, rewrite_log)) =
                hotkey_write_back(&persisted_hotkey, effective_hotkey.as_deref(), &tried_hotkeys)
            {
                // Acceptance line 1: one line carrying both the rejected value and
                // the value that takes over. Emitted only when the write-back
                // happens and the save worked, i.e. not on a restart whose persisted
                // value is already the effective one (line 2) and not more than once
                // per start (line 4).
                let snapshot = state
                    .settings
                    .lock()
                    .map(|mut current| {
                        current.hotkey = next_hotkey;
                        current.clone()
                    })
                    .unwrap_or_default();
                match setup_storage.save_settings(&snapshot) {
                    Ok(()) => eprintln!("{rewrite_log}"),
                    Err(error) => eprintln!("[clipaste] 保存回退后的快捷键失败: {error}"),
                }
                if let Ok(mut guard) = state.settings.lock() {
                    *guard = snapshot.clone();
                }
                let _ = app_handle.emit("settings:changed", snapshot);
            }

            // v1.2 V-F6 self-heal: when every candidate was occupied the listener
            // keeps retrying the same table every ~2s. As soon as one really
            // registers, adopt it here: drop the visible warning, rewrite the
            // persisted value to the shortcut that works, and reuse the existing
            // `settings:changed` event so the panel and the settings page show the
            // truth without a restart. No new UI.
            let recovery_app = app_handle.clone();
            platform::set_hotkey_recovery_hook(Box::new(move |shortcut: &str| {
                let shortcut = shortcut.trim().to_string();
                if shortcut.is_empty() {
                    return;
                }
                let app = recovery_app.clone();
                let _ = std::thread::Builder::new()
                    .name("clipaste-hotkey-heal".to_string())
                    .spawn(move || {
                        let state = app.state::<AppState>();
                        if let Ok(mut guard) = state.hotkey_warning.lock() {
                            *guard = None;
                        }
                        let Ok(mut snapshot) = state.settings.lock().map(|s| s.clone()) else {
                            return;
                        };
                        if snapshot.hotkey.trim().is_empty() {
                            // The V-F6 "no usable shortcut" marker is exactly what
                            // has to be rewritten to the combination that works now.
                            snapshot.hotkey = shortcut.clone();
                        } else if snapshot.hotkey != shortcut {
                            // A combination the user picked meanwhile wins; it is
                            // already persisted, only the registration changed.
                            eprintln!(
                                "[clipaste] 全局快捷键 {shortcut} 已自愈，但设置里是 {}，保留用户设置",
                                snapshot.hotkey
                            );
                        }
                        if let Err(error) = state.storage.save_settings(&snapshot) {
                            eprintln!("[clipaste] 自愈后保存快捷键失败: {error}");
                        }
                        if let Ok(mut guard) = state.settings.lock() {
                            *guard = snapshot.clone();
                        }
                        let _ = app.emit("settings:changed", snapshot);
                    });
            }));

            // Silent, delayed update check: never blocks the panel or the tray.
            updater::spawn_startup_check(app_handle.clone());
            show_panel_internal(&app_handle, None);

            Ok(())
        })
        .run(tauri::generate_context!())
    }));

    let failure = match run_result {
        Ok(Ok(())) => None,
        Ok(Err(error)) => Some(format!("{error}")),
        Err(payload) => Some(panic_payload_message(payload.as_ref())),
    };

    if let Some(detail) = failure {
        report_startup_failure(&detail, &data_dir_for_log);
        std::process::exit(1);
    }
}

/// Directory the fatal-startup log is written under (known to the panic hook).
static PANIC_LOG_DIR: OnceLock<std::path::PathBuf> = OnceLock::new();

fn panic_payload_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(text) = payload.downcast_ref::<&str>() {
        (*text).to_string()
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else {
        "未知内部错误".to_string()
    }
}

/// v1.2 V-F4: replace the default panic output (backtrace soup, invisible in a
/// windowed build) with one readable line that also lands in `logs/panic.log`.
fn install_panic_hook(data_dir: &Path) {
    let _ = PANIC_LOG_DIR.set(data_dir.to_path_buf());
    std::panic::set_hook(Box::new(|info| {
        let location = info
            .location()
            .map(|location| location.to_string())
            .unwrap_or_else(|| "<unknown>".to_string());
        let line = format!(
            "[clipaste] 内部错误：{}（位置 {location}）",
            panic_payload_message(info.payload())
        );
        eprintln!("{line}");
        if let Some(dir) = PANIC_LOG_DIR.get() {
            let log_dir = dir.join("logs");
            let _ = fs::create_dir_all(&log_dir);
            if let Ok(mut file) = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(log_dir.join("panic.log"))
            {
                let _ = writeln!(file, "[{}] {line}", Utc::now().to_rfc3339());
            }
        }
    }));
}

/// Surface a fatal startup failure readably and leave a log the user can send
/// us (v1.2 V-F4).
fn report_startup_failure(detail: &str, data_dir: &Path) {
    let log_dir = data_dir.join("logs");
    let log_path = log_dir.join("startup-error.log");
    let log_body = format!(
        "[{}] Clipaste 启动失败\n\
         error: {detail}\n\
         os: {}\n\
         exe: {}\n\
         webview2_additional_args: {:?}\n",
        Utc::now().to_rfc3339(),
        std::env::consts::OS,
        std::env::current_exe()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|_| "<unknown>".to_string()),
        std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").ok(),
    );
    if let Err(write_error) =
        fs::create_dir_all(&log_dir).and_then(|_| fs::write(&log_path, log_body))
    {
        eprintln!("[clipaste] 写入启动失败日志失败: {write_error}");
    }

    let log_path_display = log_path.display();
    let lower = detail.to_ascii_lowercase();
    let looks_like_webview = lower.contains("webview") || lower.contains("wry") || detail.contains("0x8007");
    let message = if looks_like_webview {
        format!(
            "无法启动内置浏览器组件（WebView2），请安装或修复 Microsoft Edge WebView2 Runtime。\n\n\
             错误详情：{detail}\n\n\
             日志文件（请把它贴给开发者）：{log_path_display}"
        )
    } else {
        format!(
            "Clipaste 启动失败，请重试或重新安装。\n\n\
             错误详情：{detail}\n\n\
             日志文件（请把它贴给开发者）：{log_path_display}"
        )
    };

    eprintln!("[clipaste] {message}");
    platform::fatal_error_dialog("Clipaste 启动失败", &message);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_hint_text_uses_the_platform_key_symbol() {
        let text = copy_hint_text();
        assert!(text.starts_with("已复制，请按 "), "unexpected copy hint: {text}");
        if cfg!(target_os = "macos") {
            assert!(text.contains('⌘'), "macOS hint must use ⌘V: {text}");
            assert!(!text.contains("Ctrl"), "macOS hint must not say Ctrl: {text}");
        } else {
            assert!(text.contains("Ctrl+V"), "Windows/Linux hint must use Ctrl+V: {text}");
        }
    }

    #[test]
    fn copy_hint_window_is_900ms_and_the_test_hook_cannot_change_the_default() {
        assert_eq!(COPY_HINT_DURATION_MS, 900);
        assert_eq!(parse_copy_hint_ms(None), (900, false));
        assert_eq!(parse_copy_hint_ms(Some("   ")), (900, false));
        assert_eq!(parse_copy_hint_ms(Some("abc")), (900, false));
        assert_eq!(parse_copy_hint_ms(Some("0")), (900, false));
        assert_eq!(parse_copy_hint_ms(Some("-5")), (900, false));
        assert_eq!(parse_copy_hint_ms(Some("3000")), (3000, true));
        assert_eq!(parse_copy_hint_ms(Some(" 10000 ")), (10000, true));
    }

    #[test]
    fn a_key_press_inside_the_grace_window_hides_the_panel() {
        // v1.2 V-F1: keeping the panel visible for the grace window is only half
        // of it — a real key press during that window must hide it immediately
        // (the global hook's LLKHF_INJECTED filter is untouched: injected keys
        // never reach this predicate at all).
        let until = 1_000_000i64;

        // 1. Inside the grace window -> hide.
        assert!(hint_key_should_hide(until, until - 1));
        assert!(hint_key_should_hide(until, until - 900));
        assert!(hint_key_should_hide(until, 1));

        // 2. Grace already over -> the deadline/timer path owns the hide, a key
        // press at or after it belongs to the target application.
        assert!(!hint_key_should_hide(until, until));
        assert!(!hint_key_should_hide(until, until + 1));
        assert!(!hint_key_should_hide(until, until + 5_000));

        // 3. Deadline cleared (cancelled / new summon / already hidden) -> there
        // is nothing to hide any more.
        assert!(!hint_key_should_hide(0, 0));
        assert!(!hint_key_should_hide(0, until - 1));
    }

    #[test]
    fn hotkey_rewrite_follows_the_effective_shortcut() {
        let tried = vec!["Ctrl+Shift+V".to_string(), "Ctrl+Alt+V".to_string()];
        // No fallback (persisted value is the one in use): nothing to write.
        assert_eq!(
            hotkey_rewrite("Ctrl+Shift+V", Some("Ctrl+Shift+V"), &tried),
            None
        );
        // Fallback happened: the persisted value must be corrected (V-F2).
        assert_eq!(
            hotkey_rewrite("Ctrl+Shift+NotAKey", Some("Ctrl+Shift+V"), &tried),
            Some("Ctrl+Shift+V".to_string())
        );
        // Blank effective value means "not registered".
        assert_eq!(hotkey_rewrite("Ctrl+Alt+P", Some("   "), &tried), None);
    }

    #[test]
    fn hotkey_rewrite_clears_a_shortcut_that_could_not_be_registered() {
        let tried = vec![
            "Ctrl+Shift+V".to_string(),
            "Ctrl+Alt+V".to_string(),
            "Alt+Shift+V".to_string(),
        ];
        // V-F6: all candidates failed -> settings must say "no shortcut",
        // never a combination that does not work (QA evidence ①②).
        assert_eq!(
            hotkey_rewrite("Ctrl+Shift+V", None, &tried),
            Some(String::new())
        );
        // Already empty: nothing to do.
        assert_eq!(hotkey_rewrite("", None, &tried), None);
        // Platform without hotkey support (skeleton): leave the setting alone.
        assert_eq!(hotkey_rewrite("Ctrl+Shift+V", None, &[]), None);
    }

    #[test]
    fn hotkey_write_back_is_idempotent_and_clears_an_unusable_persisted_value() {
        let tried = vec![
            "Ctrl+Shift+NotAKey".to_string(),
            "Ctrl+Shift+V".to_string(),
            "Ctrl+Alt+V".to_string(),
        ];

        // Start #1: the persisted value cannot be parsed, the default registers ->
        // one line that quotes the rejected value and the value that took over
        // (acceptance line 1).
        assert_eq!(
            hotkey_write_back("Ctrl+Shift+NotAKey", Some("Ctrl+Shift+V"), &tried),
            Some((
                "Ctrl+Shift+V".to_string(),
                "[clipaste] 全局快捷键 Ctrl+Shift+NotAKey 无法解析或被占用，已回写为生效值 Ctrl+Shift+V"
                    .to_string()
            ))
        );

        // The value start #1 persisted is idempotent by construction: feeding the
        // DB back in yields `None` = neither write nor line (acceptance line 2).
        let persisted_after_start1 =
            hotkey_rewrite("Ctrl+Shift+NotAKey", Some("Ctrl+Shift+V"), &tried)
                .expect("start #1 writes back");
        assert_eq!(
            hotkey_write_back(&persisted_after_start1, Some("Ctrl+Shift+V"), &tried),
            None,
            "a second start must not write the DB again nor print a write-back line"
        );
        assert_eq!(
            hotkey_write_back("Ctrl+Shift+V", Some("Ctrl+Shift+V"), &tried),
            None,
            "a correct persisted value must stay untouched"
        );

        // Unusable persisted value *and* every candidate occupied: the end state is
        // "no shortcut", never the illegal string, so the next start cannot read it
        // back and repeat the fallback (acceptance line 3).
        let (cleared_value, cleared_line) =
            hotkey_write_back("Ctrl+Shift+NotAKey", None, &tried)
                .expect("all occupied + unusable value clears the persisted value");
        assert_eq!(
            cleared_value, "",
            "the DB must end up empty, never with the illegal string"
        );
        assert_eq!(
            cleared_line,
            "[clipaste] 全局快捷键 Ctrl+Shift+NotAKey 无法解析或被占用，已回写为空值（本次运行没有可用热键）"
        );
        // The cleared value is stable: a further start with nothing registered
        // does not write again.
        assert_eq!(hotkey_write_back("", None, &tried), None);

        // Next start with that empty value: the candidate table no longer contains
        // the illegal string (see the candidate-table test), and once a candidate
        // registers it is written back once.
        assert_eq!(
            hotkey_write_back("", Some("Ctrl+Shift+V"), &["Ctrl+Shift+V".to_string()]),
            Some((
                "Ctrl+Shift+V".to_string(),
                "[clipaste] 未持久化可用热键，已回写为生效值 Ctrl+Shift+V".to_string()
            ))
        );
    }
}
