//! Linux skeleton implementation (M0).
//!
//! Every capability is reported as unsupported: this module only proves the
//! interface compiles and that the app can start on Linux without Win32 code.
//! The real X11/Wayland implementations land in M1/M3.
//!
//! Interface contract v1.1: `data_dir()`, `PanelPlacement::window_handle()`,
//! `WatchContext.initial_shortcut`; the `#[cfg(test)]` block at the bottom is
//! the acceptance evidence that `ClipboardWatch::start` fails with
//! `ErrorCode::Unsupported` instead of panicking, and that `paste_to_focus`
//! degrades to `{pasted:false, copied:true, reason:unsupported}`.

use std::path::{Path, PathBuf};

use tauri::WebviewWindow;

use crate::models::{ClipboardItem, NewClipboardItem, PasteResult};
use crate::platform::traits::{
    Appearance, Autostart, ClipboardIo, ClipboardWatch, HotkeyHost, PanelPlacement, Paster,
    SingleInstance, SourceApp,
};
use crate::platform::types::{
    AppearanceImpl, AutostartImpl, CapabilitySet, ErrorCode, ForegroundHandle, HotkeyImpl, IoHost,
    PanelRect, PasteHost, PasteReason, PlatformError, PlatformResult, PlacementImpl,
    SingleInstanceImpl, SourceAppImpl, SourceAppInfo, Support, WatchContext, WatchHost,
};

const UNSUPPORTED_WATCH: &str = "Linux 骨架版本暂不支持后台剪贴板监听（M1 接入 X11/Wayland）";
const UNSUPPORTED_MATERIAL: &str = "Linux 骨架版本暂不支持毛玻璃材质";

/// `$XDG_DATA_HOME`, else `~/.local/share`, else the temp dir (contract v1.1
/// `data_dir()` entry point).
pub fn data_dir() -> PathBuf {
    if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").filter(|value| !value.is_empty()) {
        return PathBuf::from(xdg);
    }
    if let Some(home) = std::env::var_os("HOME").filter(|value| !value.is_empty()) {
        return PathBuf::from(home).join(".local").join("share");
    }
    std::env::temp_dir()
}

/// Nothing to migrate on Linux in M0.
pub fn migrate_legacy_autostart(_enabled: bool) -> PlatformResult<()> {
    Ok(())
}

/// Skeleton: there is no way to hand focus to an arbitrary window yet (M1).
pub fn restore_focus(_target: Option<ForegroundHandle>) -> bool {
    false
}

/// Skeleton: no low level key hook yet, the hint simply expires on its timer.
pub fn start_key_watcher(_on_key: Box<dyn Fn() + Send + Sync>) -> bool {
    false
}

pub fn stop_key_watcher() {}

/// Skeleton: no hotkey is ever registered, so nothing was tried (V-F6).
pub fn hotkey_candidates_tried() -> Vec<String> {
    Vec::new()
}

/// Skeleton: nothing is ever registered, so there is nothing to heal either.
pub fn set_hotkey_recovery_hook(_hook: Box<dyn Fn(&str) + Send + Sync>) {}

/// Skeleton: no native dialog, stderr is all we have.
pub fn fatal_error_dialog(_title: &str, message: &str) {
    eprintln!("{message}");
}

pub fn capabilities() -> CapabilitySet {
    CapabilitySet {
        clipboard_watch: Support::None {
            note: UNSUPPORTED_WATCH,
        },
        image_types: Support::None {
            note: "Linux 骨架版本暂不支持图片剪贴板",
        },
        file_types: Support::None {
            note: "Linux 骨架版本暂不支持文件列表剪贴板",
        },
        auto_paste: Support::None {
            note: "Linux 骨架版本暂不支持自动粘贴",
        },
        hotkey: Support::None {
            note: "Linux 骨架版本暂不支持全局热键",
        },
        autostart: Support::None {
            note: "Linux 骨架版本暂不支持开机自启",
        },
        material: Support::None {
            note: UNSUPPORTED_MATERIAL,
        },
        single_instance: Support::None {
            note: "Linux 骨架版本暂未装配单实例插件",
        },
        source_app: Support::None {
            note: "Linux 骨架版本暂不支持来源应用识别",
        },
        panel_anchor: Support::None {
            note: "无全局定位 API，M0 只能居中浮层",
        },
    }
}

impl ClipboardWatch for WatchHost {
    fn start(&self, ctx: WatchContext) -> PlatformResult<()> {
        let _ = ctx;
        Err(PlatformError::unsupported(UNSUPPORTED_WATCH))
    }

    fn stop(&self) {}

    fn is_running(&self) -> bool {
        false
    }
}

impl ClipboardIo for IoHost {
    fn read_current(&self, icons_dir: &Path) -> PlatformResult<Option<NewClipboardItem>> {
        let _ = icons_dir;
        Err(PlatformError::unsupported("Linux 骨架版本暂不支持读取剪贴板"))
    }

    fn capture_if_changed(&self, icons_dir: &Path) -> Option<NewClipboardItem> {
        let _ = icons_dir;
        None
    }

    fn write_item(&self, item: &ClipboardItem, attachments_dir: &Path) -> PlatformResult<()> {
        let _ = (item, attachments_dir);
        Err(PlatformError::unsupported("Linux 骨架版本暂不支持写入剪贴板"))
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
        let _ = (panel, target);
        PasteResult {
            pasted: false,
            copied: true,
            message: Some("已准备好内容，请手动粘贴".to_string()),
            reason: Some(PasteReason::Unsupported),
        }
    }

    fn can_paste(&self) -> Support {
        Support::None {
            note: "Linux 骨架版本暂不支持自动粘贴",
        }
    }
}

impl HotkeyHost for HotkeyImpl {
    fn set_shortcut(&self, shortcut: &str) -> PlatformResult<()> {
        let _ = shortcut;
        Err(PlatformError::unsupported("Linux 骨架版本暂不支持全局热键"))
    }

    fn current_shortcut(&self) -> Option<String> {
        None
    }

    fn support(&self) -> Support {
        Support::None {
            note: "Linux 骨架版本暂不支持全局热键",
        }
    }
}

impl Autostart for AutostartImpl {
    fn set_launch_at_login(&self, enabled: bool) -> PlatformResult<()> {
        let _ = enabled;
        Err(PlatformError::unsupported("Linux 骨架版本暂不支持开机自启"))
    }

    fn is_enabled(&self) -> bool {
        false
    }

    fn support(&self) -> Support {
        Support::None {
            note: "Linux 骨架版本暂不支持开机自启",
        }
    }
}

impl Appearance for AppearanceImpl {
    fn apply_window_material(&self, window: &WebviewWindow, dark: bool) -> PlatformResult<()> {
        let _ = (window, dark);
        Err(PlatformError::unsupported(UNSUPPORTED_MATERIAL))
    }

    fn system_is_dark(&self) -> bool {
        false
    }

    fn material_support(&self) -> Support {
        Support::None {
            note: UNSUPPORTED_MATERIAL,
        }
    }
}

impl PanelPlacement for PlacementImpl {
    fn window_handle(&self, window: &WebviewWindow) -> Option<ForegroundHandle> {
        let _ = window;
        None
    }

    fn panel_rect(&self) -> PanelRect {
        // Centered overlay fallback: no global positioning API in the skeleton.
        PanelRect {
            x: 0,
            y: 0,
            width: 1280,
            height: 320,
        }
    }

    fn show_panel(&self, window: &WebviewWindow, rect: PanelRect) -> PlatformResult<()> {
        let _ = (window, rect);
        Err(PlatformError::unsupported(
            "Linux 骨架版本暂不支持贴底横跨全宽定位",
        ))
    }

    fn hide_panel(&self, window: &WebviewWindow) {
        let _ = window;
    }

    fn foreground(&self) -> Option<ForegroundHandle> {
        None
    }
}

impl SourceApp for SourceAppImpl {
    fn describe(&self, target: Option<ForegroundHandle>, icons_dir: &Path) -> SourceAppInfo {
        let _ = (target, icons_dir);
        SourceAppInfo::empty()
    }

    fn ignored_key(&self, target: Option<ForegroundHandle>) -> Option<String> {
        let _ = target;
        None
    }

    fn pick_app(&self, owner: Option<ForegroundHandle>) -> Option<(String, String)> {
        let _ = owner;
        None
    }

    fn reveal_in_file_manager(&self, path: &Path) -> PlatformResult<()> {
        let _ = path;
        Err(PlatformError::unsupported(
            "Linux 骨架版本暂不支持打开文件管理器",
        ))
    }

    fn support(&self) -> Support {
        Support::None {
            note: "Linux 骨架版本暂不支持来源应用识别",
        }
    }
}

impl SingleInstance for SingleInstanceImpl {
    fn attach(&self, app: &tauri::App) {
        let _ = app;
    }

    fn support(&self) -> Support {
        Support::None {
            note: "Linux 骨架版本暂未装配单实例插件",
        }
    }
}


// ---------------------------------------------------------------------------
// Contract v1.1 acceptance evidence (no Win32/macOS/X11 API needed):
// a skeleton `start()` must return `Unsupported`, never panic, and a skeleton
// paste must report `{pasted:false, copied:true, reason:unsupported}`.
// ---------------------------------------------------------------------------
#[cfg(test)]
mod skeleton_tests {
    use super::*;
    use std::collections::HashSet;
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, RwLock};

    fn ctx() -> WatchContext {
        WatchContext {
            paused: Arc::new(AtomicBool::new(false)),
            ignored_apps: Arc::new(RwLock::new(HashSet::new())),
            icons_dir: std::env::temp_dir(),
            initial_shortcut: Some("Ctrl+Shift+V".to_string()),
            on_event: Box::new(|_event| {}),
        }
    }

    #[test]
    fn clipboard_watch_start_is_unsupported_and_does_not_panic() {
        let host = WatchHost;
        let result = host.start(ctx());
        let error = result.expect_err("skeleton ClipboardWatch::start must fail");
        assert_eq!(error.code, ErrorCode::Unsupported, "error = {error:?}");
        assert!(!host.is_running());
        host.stop();
    }

    #[test]
    fn paste_degrades_to_unsupported_with_copied_true() {
        let result = PasteHost.paste_to_focus(None, None);
        assert!(!result.pasted);
        assert!(result.copied, "content must stay available for manual paste");
        assert_eq!(result.reason, Some(PasteReason::Unsupported));
        assert!(result.message.is_some(), "user-facing message must exist");
    }

    #[test]
    fn every_capability_is_none_on_the_skeleton() {
        let caps = capabilities();
        for (name, support) in [
            ("clipboard_watch", caps.clipboard_watch),
            ("image_types", caps.image_types),
            ("file_types", caps.file_types),
            ("auto_paste", caps.auto_paste),
            ("hotkey", caps.hotkey),
            ("autostart", caps.autostart),
            ("material", caps.material),
            ("single_instance", caps.single_instance),
            ("source_app", caps.source_app),
            ("panel_anchor", caps.panel_anchor),
        ] {
            assert!(
                !matches!(support, Support::Full),
                "{name} must not be Full on the skeleton"
            );
        }
    }
}
