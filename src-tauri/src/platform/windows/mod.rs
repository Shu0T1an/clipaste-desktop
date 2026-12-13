//! Windows implementation of the platform layer (interface contract v1.1).
//!
//! Every trait method is a thin adapter over the existing Win32 code (kept in
//! the sibling modules) so that Windows behaviour is byte-for-byte unchanged.
//! v1.1: `window_handle()` moved into `PanelPlacement`, `data_dir()` renamed,
//! `initial_shortcut` handled by `ClipboardWatch::start` with a logged
//! fallback to the default shortcut.

mod app_icon;
mod clipboard;
mod dialog;
mod key_watcher;
mod paste;
mod system;
mod vibrancy;
mod window_pos;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use tauri::WebviewWindow;
use windows::Win32::Foundation::HWND;

use crate::models::{ClipboardItem, NewClipboardItem, PasteResult};
use crate::platform::traits::{
    Appearance, Autostart, ClipboardIo, ClipboardWatch, HotkeyHost, PanelPlacement, Paster,
    SingleInstance, SourceApp,
};
use crate::platform::types::{
    AppearanceImpl, AutostartImpl, CapabilitySet, ForegroundHandle, HotkeyImpl, IoHost, PanelRect,
    PasteHost, PlatformError, PlatformResult, PlacementImpl, SingleInstanceImpl, SourceAppImpl,
    SourceAppInfo, Support, WatchContext, WatchHost,
};

fn hwnd_from(handle: ForegroundHandle) -> HWND {
    HWND(handle.0 as *mut std::ffi::c_void)
}

fn internal_error(message: impl Into<String>) -> PlatformError {
    PlatformError::internal(message)
}

/// Directory the per-user data lives under (`%LOCALAPPDATA%`, temp dir fallback).
///
/// v1.1 name: contract §1 reserves `data_dir()` as the single data-directory
/// entry point. Windows keeps resolving the same `%LOCALAPPDATA%` base as
/// before; the `Clipaste` sub-directory and its migration stay in storage.rs.
pub fn data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir())
}

/// Drop autostart values written by earlier builds after a data migration.
pub fn migrate_legacy_autostart(enabled: bool) -> PlatformResult<()> {
    system::migrate_legacy_launch_at_login(enabled).map_err(internal_error)
}

/// Opaque handle for a Tauri window (used for the panel and dialog ownership).
fn window_handle(window: &WebviewWindow) -> Option<ForegroundHandle> {
    window
        .hwnd()
        .ok()
        .map(|hwnd| ForegroundHandle(hwnd.0 as isize))
}

/// Hand the keyboard back to `target` while the panel stays visible (V-F1).
pub fn restore_focus(target: Option<ForegroundHandle>) -> bool {
    paste::restore_foreground(target.map(|handle| handle.0).unwrap_or(0))
}

/// Observe real (non-injected) key presses while the copy hint is visible (V-F1).
///
/// The hook never consumes the key, so the user's Ctrl+V still reaches the
/// target application. Returns `false` when the hook could not be installed.
pub fn start_key_watcher(on_key: Box<dyn Fn() + Send + Sync>) -> bool {
    let callback: Arc<dyn Fn() + Send + Sync> = Arc::from(on_key);
    key_watcher::start(Arc::new(move |vk: u32| {
        if clipboard::is_toggle_hotkey(vk) {
            // Re-summoning the panel is a toggle, handled by WM_HOTKEY.
            return;
        }
        callback();
    }))
}

pub fn stop_key_watcher() {
    key_watcher::stop();
}

/// Candidates the last hotkey registration really tried, in order (V-F6).
pub fn hotkey_candidates_tried() -> Vec<String> {
    clipboard::hotkey_candidates_tried()
}

/// Install the callback the listener thread calls when an occupied hotkey heals
/// itself (V-F6 self-heal). Called once from the app layer at startup.
pub fn set_hotkey_recovery_hook(hook: Box<dyn Fn(&str) + Send + Sync>) {
    clipboard::set_hotkey_recovery_hook(hook);
}

/// Show a fatal startup error in a native dialog (V-F4).
pub fn fatal_error_dialog(title: &str, message: &str) {
    dialog::fatal_error_dialog(title, message);
}

pub fn capabilities() -> CapabilitySet {
    CapabilitySet {
        clipboard_watch: Support::Full,
        image_types: Support::Full,
        file_types: Support::Full,
        auto_paste: Support::Full,
        hotkey: Support::Full,
        autostart: Support::Full,
        material: Support::Full,
        single_instance: Support::Full,
        source_app: Support::Full,
        panel_anchor: Support::Full,
    }
}

impl ClipboardWatch for WatchHost {
    fn start(&self, ctx: WatchContext) -> PlatformResult<()> {
        if self.is_running() {
            return Err(PlatformError::new(
                crate::platform::types::ErrorCode::Busy,
                "剪贴板监听线程已在运行",
            ));
        }
        clipboard::start_clipboard_and_hotkey_thread(ctx).map_err(internal_error)
    }

    fn stop(&self) {
        clipboard::stop_clipboard_and_hotkey_thread();
    }

    fn is_running(&self) -> bool {
        clipboard::listener_is_running()
    }
}

impl ClipboardIo for IoHost {
    fn read_current(&self, icons_dir: &Path) -> PlatformResult<Option<NewClipboardItem>> {
        clipboard::read_current_clipboard(icons_dir).map_err(|message| {
            PlatformError::new(crate::platform::types::ErrorCode::NotAvailable, message)
        })
    }

    fn capture_if_changed(&self, icons_dir: &Path) -> Option<NewClipboardItem> {
        clipboard::capture_if_changed(icons_dir)
    }

    fn write_item(&self, item: &ClipboardItem, attachments_dir: &Path) -> PlatformResult<()> {
        clipboard::write_item_to_clipboard(item, attachments_dir).map_err(|message| {
            let code = if message.contains("无法打开系统剪贴板") {
                crate::platform::types::ErrorCode::Busy
            } else {
                crate::platform::types::ErrorCode::Internal
            };
            PlatformError::new(code, message)
        })
    }

    fn image_ext(&self) -> &'static str {
        "png"
    }
}

impl Paster for PasteHost {
    fn paste_to_focus(
        &self,
        panel: Option<ForegroundHandle>,
        target: Option<ForegroundHandle>,
    ) -> PasteResult {
        paste::hide_restore_and_paste(
            panel.map(|handle| handle.0).unwrap_or(0),
            target.map(|handle| handle.0).unwrap_or(0),
        )
    }

    fn can_paste(&self) -> Support {
        Support::Full
    }
}

impl HotkeyHost for HotkeyImpl {
    fn set_shortcut(&self, shortcut: &str) -> PlatformResult<()> {
        clipboard::set_global_hotkey(shortcut)
    }

    fn current_shortcut(&self) -> Option<String> {
        clipboard::current_global_hotkey()
    }

    fn support(&self) -> Support {
        Support::Full
    }
}

impl Autostart for AutostartImpl {
    fn set_launch_at_login(&self, enabled: bool) -> PlatformResult<()> {
        system::set_launch_at_login(enabled).map_err(internal_error)
    }

    fn is_enabled(&self) -> bool {
        system::is_launch_at_login_enabled()
    }

    fn support(&self) -> Support {
        Support::Full
    }
}

impl Appearance for AppearanceImpl {
    fn apply_window_material(&self, window: &WebviewWindow, dark: bool) -> PlatformResult<()> {
        let Some(handle) = window_handle(window) else {
            return Err(PlatformError::new(
                crate::platform::types::ErrorCode::NotAvailable,
                "无法取得窗口句柄",
            ));
        };
        if vibrancy::apply_acrylic(hwnd_from(handle), dark) {
            Ok(())
        } else {
            Err(PlatformError::new(
                crate::platform::types::ErrorCode::NotAvailable,
                "当前 Windows 版本不支持 Acrylic 毛玻璃材质",
            ))
        }
    }

    fn system_is_dark(&self) -> bool {
        system::is_windows_dark_theme()
    }

    fn material_support(&self) -> Support {
        // Full = native acrylic. The only degraded case the platform reports is
        // the OS transparency toggle being off; the solid fallback color itself
        // is chosen by the UI layer, never here.
        if system::transparency_enabled() {
            Support::Full
        } else {
            Support::Approx {
                note: "系统「透明效果」已关闭，毛玻璃会退化为纯色",
            }
        }
    }
}

impl PanelPlacement for PlacementImpl {
    fn window_handle(&self, window: &WebviewWindow) -> Option<ForegroundHandle> {
        window_handle(window)
    }

    fn panel_rect(&self) -> PanelRect {
        window_pos::compute_horizontal_panel_rect()
    }

    fn show_panel(&self, window: &WebviewWindow, rect: PanelRect) -> PlatformResult<()> {
        let Some(handle) = window_handle(window) else {
            return Err(PlatformError::new(
                crate::platform::types::ErrorCode::NotAvailable,
                "无法取得面板窗口句柄",
            ));
        };
        window_pos::show_panel_at(hwnd_from(handle), rect);
        Ok(())
    }

    fn hide_panel(&self, window: &WebviewWindow) {
        if let Some(handle) = window_handle(window) {
            window_pos::hide_panel_hwnd(hwnd_from(handle));
        }
    }

    fn foreground(&self) -> Option<ForegroundHandle> {
        window_pos::foreground_handle()
    }
}

impl SourceApp for SourceAppImpl {
    fn describe(&self, target: Option<ForegroundHandle>, icons_dir: &Path) -> SourceAppInfo {
        let hwnd = target.map(hwnd_from).unwrap_or_default();
        app_icon::extract_source_app_info(hwnd, icons_dir)
    }

    fn ignored_key(&self, target: Option<ForegroundHandle>) -> Option<String> {
        let hwnd = target.map(hwnd_from)?;
        app_icon::query_exe_path_from_hwnd(hwnd).map(|exe| exe.to_ascii_lowercase())
    }

    fn pick_app(&self, owner: Option<ForegroundHandle>) -> Option<(String, String)> {
        system::pick_executable_dialog(owner.map(|handle| handle.0).unwrap_or(0))
    }

    fn reveal_in_file_manager(&self, path: &Path) -> PlatformResult<()> {
        system::open_directory_in_explorer(path).map_err(internal_error)
    }

    fn support(&self) -> Support {
        Support::Full
    }
}

impl SingleInstance for SingleInstanceImpl {
    fn attach(&self, app: &tauri::App) {
        // The plugin has to be registered as early as possible; it reports a
        // second instance to this one and exits that process itself.
        let result = app.handle().plugin(tauri_plugin_single_instance::init(
            |app, _argv, _cwd| {
                let handle = app.clone();
                let _ = app.run_on_main_thread(move || {
                    crate::show_panel_internal(&handle, None);
                });
            },
        ));
        if let Err(error) = result {
            eprintln!("[clipaste] 单实例插件注册失败: {error}");
        }
    }

    fn support(&self) -> Support {
        Support::Full
    }
}
