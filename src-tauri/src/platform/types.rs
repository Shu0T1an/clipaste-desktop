//! Platform-agnostic value types shared by every platform implementation.
//!
//! These are the public shapes of the M0 interface contract
//! (`platform-interface-contract-v1.md`, v1.1) §2: the upper layers (commands,
//! listeners, storage) only ever touch these types, never a Win32/macOS/X11
//! symbol.
//!
//! v1.1 delta (product ruling): `PasteReason` gained `AutoPasteDisabled`, and
//! `WatchContext` gained `initial_shortcut` so that `watch().start()` no longer
//! depends on `set_shortcut()` being called first.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};

use crate::models::NewClipboardItem;

pub type PlatformResult<T> = Result<T, PlatformError>;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlatformError {
    pub code: ErrorCode,
    pub message: String,
}

impl PlatformError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn unsupported(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Unsupported, message)
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Internal, message)
    }
}

impl std::fmt::Display for PlatformError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ErrorCode {
    /// This platform does not have the capability at all.
    Unsupported,
    /// The OS permission was not granted (e.g. macOS accessibility).
    PermissionDenied,
    /// The resource is taken (hotkey conflict, clipboard locked).
    Busy,
    /// The capability exists but is not usable right now (secure input, target window gone).
    NotAvailable,
    Internal,
}

/// Opaque foreground target handle: on Windows the `HWND` bit pattern, on macOS
/// a pid, on X11 a window id. Only the platform layer may interpret it; upper
/// layers only store it and compare it for equality.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ForegroundHandle(pub isize);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// How well the current platform supports one capability. The UI must be able
/// to explain "why is this unavailable", so silence is never allowed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase", tag = "kind")]
pub enum Support {
    Full,
    /// Approximate implementation (e.g. Linux translucency instead of vibrancy).
    Approx {
        note: &'static str,
    },
    /// Capability exists but needs an OS permission grant (macOS accessibility).
    NeedsPermission {
        note: &'static str,
        request_hint: &'static str,
    },
    /// This platform does not have the capability.
    None {
        note: &'static str,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CapabilitySet {
    /// Background clipboard monitoring.
    pub clipboard_watch: Support,
    /// Image clipboard content (PNG/TIFF/DIB, any of them).
    pub image_types: Support,
    /// File-list clipboard content.
    pub file_types: Support,
    /// Automatic paste back into the previously focused window.
    pub auto_paste: Support,
    /// Global hotkey.
    pub hotkey: Support,
    /// Launch at login.
    pub autostart: Support,
    /// Frosted-glass window material.
    pub material: Support,
    pub single_instance: Support,
    /// Source app identification + icon + dominant color.
    pub source_app: Support,
    /// Bottom-docked full-width panel anchoring (`None` means centered overlay only).
    pub panel_anchor: Support,
}

/// Everything the watcher thread needs. Built by the app layer, consumed by the
/// platform implementation; it owns the event callback for the process lifetime.
pub struct WatchContext {
    pub paused: Arc<AtomicBool>,
    /// Platform-agnostic ignore keys (exe path / bundle id / executable name).
    pub ignored_apps: Arc<RwLock<HashSet<String>>>,
    pub icons_dir: PathBuf,
    /// Shortcut to register when the watcher starts (v1.1).
    ///
    /// `Some(shortcut)` = register exactly this (unparseable/conflicting values
    /// fall back to the platform default, and the fallback is logged).
    /// `None` = do not pre-register; use the persisted/platform default value.
    /// Either way `HotkeyHost::current_shortcut()` afterwards reports the value
    /// that is really registered, never `None`.
    pub initial_shortcut: Option<String>,
    pub on_event: Box<dyn Fn(MonitorEvent) + Send + Sync + 'static>,
}

pub enum MonitorEvent {
    NewItem(NewClipboardItem),
    HotkeyPressed {
        foreground: Option<ForegroundHandle>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PasteReason {
    /// Wayland and other platforms that cannot inject input.
    Unsupported,
    /// macOS accessibility permission missing.
    PermissionDenied,
    /// macOS secure input is enabled.
    SecureInput,
    /// Windows UIPI blocked the target (elevated window).
    ElevatedTarget,
    /// The original window is gone.
    TargetGone,
    /// Modifier keys were still held when the injection timeout expired.
    ModifiersHeld,
    /// Writing the clipboard itself failed.
    WriteFailed,
    /// The app decided not to paste (auto-paste disabled) while the content is
    /// already on the clipboard. v1.1 addition so that `pasted = false` always
    /// carries a reason, per contract §2.
    AutoPasteDisabled,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceAppInfo {
    pub app_name: Option<String>,
    /// Windows = full exe path, macOS = bundle id, X11 = executable name.
    pub app_id: Option<String>,
    /// 48×48 transparent PNG, stored in `icons_dir`.
    pub icon_file: Option<String>,
    pub dominant_color_hex: Option<String>,
}

impl SourceAppInfo {
    pub fn empty() -> Self {
        Self {
            app_name: None,
            app_id: None,
            icon_file: None,
            dominant_color_hex: None,
        }
    }
}

/// Zero-sized entry point of the selected platform implementation.
///
/// The trait implementations themselves live in `platform/{windows,macos,linux}`
/// (one zero-sized host type per trait, so that identically named methods such
/// as `support()` never collide). The accessors below are the only layer the
/// rest of the app talks to.
#[derive(Debug, Clone, Copy, Default)]
pub struct Platform;

impl Platform {
    pub const fn new() -> Self {
        Self
    }

    pub const fn watch(&self) -> WatchHost {
        WatchHost
    }

    pub const fn clipboard(&self) -> IoHost {
        IoHost
    }

    pub const fn paste(&self) -> PasteHost {
        PasteHost
    }

    pub const fn hotkey(&self) -> HotkeyImpl {
        HotkeyImpl
    }

    pub const fn autostart(&self) -> AutostartImpl {
        AutostartImpl
    }

    pub const fn appearance(&self) -> AppearanceImpl {
        AppearanceImpl
    }

    pub const fn placement(&self) -> PlacementImpl {
        PlacementImpl
    }

    pub const fn source_app(&self) -> SourceAppImpl {
        SourceAppImpl
    }

    pub const fn single_instance(&self) -> SingleInstanceImpl {
        SingleInstanceImpl
    }
}

#[derive(Debug, Clone, Copy)]
pub struct WatchHost;
#[derive(Debug, Clone, Copy)]
pub struct IoHost;
#[derive(Debug, Clone, Copy)]
pub struct PasteHost;
#[derive(Debug, Clone, Copy)]
pub struct HotkeyImpl;
#[derive(Debug, Clone, Copy)]
pub struct AutostartImpl;
#[derive(Debug, Clone, Copy)]
pub struct AppearanceImpl;
#[derive(Debug, Clone, Copy)]
pub struct PlacementImpl;
#[derive(Debug, Clone, Copy)]
pub struct SourceAppImpl;
#[derive(Debug, Clone, Copy)]
pub struct SingleInstanceImpl;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::PasteResult;

    #[test]
    fn support_serializes_with_kind_tag() {
        assert_eq!(
            serde_json::to_string(&Support::Full).unwrap(),
            r#"{"kind":"full"}"#
        );
        assert_eq!(
            serde_json::to_string(&Support::None { note: "n/a" }).unwrap(),
            r#"{"kind":"none","note":"n/a"}"#
        );
        assert_eq!(
            serde_json::to_string(&Support::Approx { note: "blur" }).unwrap(),
            r#"{"kind":"approx","note":"blur"}"#
        );
        assert_eq!(
            serde_json::to_string(&Support::NeedsPermission {
                note: "perm",
                request_hint: "hint"
            })
            .unwrap(),
            r#"{"kind":"needsPermission","note":"perm","requestHint":"hint"}"#
        );
    }

    #[test]
    fn paste_reason_is_camel_case_and_optional() {
        assert_eq!(
            serde_json::to_string(&PasteReason::PermissionDenied).unwrap(),
            r#""permissionDenied""#
        );
        assert_eq!(
            serde_json::to_string(&PasteReason::SecureInput).unwrap(),
            r#""secureInput""#
        );
        assert_eq!(
            serde_json::to_string(&PasteReason::ElevatedTarget).unwrap(),
            r#""elevatedTarget""#
        );
        assert_eq!(
            serde_json::to_string(&PasteReason::TargetGone).unwrap(),
            r#""targetGone""#
        );
        assert_eq!(
            serde_json::to_string(&PasteReason::ModifiersHeld).unwrap(),
            r#""modifiersHeld""#
        );
        assert_eq!(
            serde_json::to_string(&PasteReason::WriteFailed).unwrap(),
            r#""writeFailed""#
        );
        assert_eq!(
            serde_json::to_string(&PasteReason::Unsupported).unwrap(),
            r#""unsupported""#
        );
        assert_eq!(
            serde_json::to_string(&PasteReason::AutoPasteDisabled).unwrap(),
            r#""autoPasteDisabled""#
        );

        // Existing keys stay untouched; `reason` only appears when it is set.
        let ok = PasteResult {
            pasted: true,
            copied: true,
            message: None,
            reason: None,
        };
        assert_eq!(
            serde_json::to_string(&ok).unwrap(),
            r#"{"pasted":true,"copied":true,"message":null}"#
        );
        let failed = PasteResult {
            pasted: false,
            copied: true,
            message: Some("m".into()),
            reason: Some(PasteReason::TargetGone),
        };
        assert_eq!(
            serde_json::to_string(&failed).unwrap(),
            r#"{"pasted":false,"copied":true,"message":"m","reason":"targetGone"}"#
        );
    }

    #[test]
    fn capability_set_uses_camel_case_keys() {
        let json = serde_json::to_string(&CapabilitySet {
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
        })
        .unwrap();
        for key in [
            "clipboardWatch",
            "imageTypes",
            "fileTypes",
            "autoPaste",
            "hotkey",
            "autostart",
            "material",
            "singleInstance",
            "sourceApp",
            "panelAnchor",
        ] {
            assert!(json.contains(&format!(r#""{key}":"#)), "missing {key} in {json}");
        }
    }
}
