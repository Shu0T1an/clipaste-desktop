//! The nine M0 platform traits (`platform-interface-contract-v1.md`, v1.1 §3).
//!
//! Semantics and return types are frozen by the contract. Implementations live
//! in `platform/{windows,macos,linux}`.
//!
//! v1.1 delta: `PanelPlacement` gained `window_handle()`, which pairs with
//! `foreground()` so the app layer can compare handles without a mod-level
//! helper (no `0`/`isize` sentinels).

use std::path::Path;

use tauri::WebviewWindow;

use crate::models::{ClipboardItem, NewClipboardItem, PasteResult};

use super::types::{
    ForegroundHandle, PanelRect, PlatformResult, SourceAppInfo, Support, WatchContext,
};

/// Background clipboard monitoring (plus, on Windows, the global hotkey thread).
pub trait ClipboardWatch {
    fn start(&self, ctx: WatchContext) -> PlatformResult<()>;
    /// Idempotent.
    fn stop(&self);
    fn is_running(&self) -> bool;
}

/// Reading, writing and catch-up capture of the system clipboard.
pub trait ClipboardIo {
    /// `Ok(None)` = "nothing worth storing" (exclusion marker, blank, own write,
    /// unreadable type) — not an error. `Err(NotAvailable)` = clipboard locked.
    fn read_current(&self, icons_dir: &Path) -> PlatformResult<Option<NewClipboardItem>>;
    /// Catch-up capture before the panel is summoned; must track the last
    /// processed position itself so repeated calls never duplicate an item.
    fn capture_if_changed(&self, icons_dir: &Path) -> Option<NewClipboardItem>;
    /// Write an item back, with self-write loop protection.
    fn write_item(&self, item: &ClipboardItem, attachments_dir: &Path) -> PlatformResult<()>;
    /// File extension used when persisting images ("png" on Windows and macOS).
    fn image_ext(&self) -> &'static str;
}

/// Paste back into the previously focused window. Must never return an error.
pub trait Paster {
    fn paste_to_focus(
        &self,
        panel: Option<ForegroundHandle>,
        target: Option<ForegroundHandle>,
    ) -> PasteResult;
    fn can_paste(&self) -> Support;
}

/// Global hotkey registration.
pub trait HotkeyHost {
    fn set_shortcut(&self, shortcut: &str) -> PlatformResult<()>;
    fn current_shortcut(&self) -> Option<String>;
    fn support(&self) -> Support;
}

/// Launch at login.
pub trait Autostart {
    fn set_launch_at_login(&self, enabled: bool) -> PlatformResult<()>;
    /// Reads the real OS state, not the persisted setting.
    fn is_enabled(&self) -> bool;
    fn support(&self) -> Support;
}

/// Window material / system appearance.
pub trait Appearance {
    fn apply_window_material(&self, window: &WebviewWindow, dark: bool) -> PlatformResult<()>;
    fn system_is_dark(&self) -> bool;
    fn material_support(&self) -> Support;
}

/// Panel geometry, showing/hiding and the captured foreground target.
pub trait PanelPlacement {
    /// Work area of the screen under the mouse cursor, DIP. Side-effect free.
    fn panel_rect(&self) -> PanelRect;
    fn show_panel(&self, window: &WebviewWindow, rect: PanelRect) -> PlatformResult<()>;
    fn hide_panel(&self, window: &WebviewWindow);
    /// Raw foreground window handle, `None` only when the OS reports none
    /// (v1.1: the platform answers a fact, the app layer decides validity).
    fn foreground(&self) -> Option<ForegroundHandle>;
    /// Handle of a given window, used to identify our own panel and to parent
    /// dialogs. `None` when the platform cannot expose a handle for it.
    fn window_handle(&self, window: &WebviewWindow) -> Option<ForegroundHandle>;
}

/// Source application metadata, icons and executable picking.
pub trait SourceApp {
    fn describe(&self, target: Option<ForegroundHandle>, icons_dir: &Path) -> SourceAppInfo;
    /// Key used by the ignore list (exe path / bundle id / executable name).
    fn ignored_key(&self, target: Option<ForegroundHandle>) -> Option<String>;
    /// `(name, key)` chosen by the user in the platform file picker.
    fn pick_app(&self, owner: Option<ForegroundHandle>) -> Option<(String, String)>;
    fn reveal_in_file_manager(&self, path: &Path) -> PlatformResult<()>;
    fn support(&self) -> Support;
}

/// Single instance enforcement.
pub trait SingleInstance {
    fn attach(&self, app: &tauri::App);
    fn support(&self) -> Support;
}
