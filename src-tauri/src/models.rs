use serde::{Deserialize, Serialize};

use crate::platform::types::PasteReason;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ContentType {
    Text,
    Link,
    Image,
    Code,
    Color,
    File,
}

impl ContentType {
    pub fn as_str(&self) -> &'static str {
        match self {
            ContentType::Text => "text",
            ContentType::Link => "link",
            ContentType::Image => "image",
            ContentType::Code => "code",
            ContentType::Color => "color",
            ContentType::File => "file",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "link" => ContentType::Link,
            "image" => ContentType::Image,
            "code" => ContentType::Code,
            "color" => ContentType::Color,
            "file" => ContentType::File,
            _ => ContentType::Text,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardItem {
    pub id: String,
    pub content_hash: String,
    pub content_type: ContentType,
    pub plain_text: Option<String>,
    pub text_preview: String,
    pub image_file: Option<String>,
    pub image_width: Option<u32>,
    pub image_height: Option<u32>,
    pub image_byte_count: Option<u64>,
    pub file_paths: Vec<String>,
    pub source_app_name: Option<String>,
    pub source_exe_path: Option<String>,
    pub source_icon_file: Option<String>,
    pub dominant_color_hex: Option<String>,
    pub is_favorite: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone)]
pub struct NewClipboardItem {
    pub content_hash: String,
    pub content_type: ContentType,
    pub plain_text: Option<String>,
    pub text_preview: String,
    pub image_png_bytes: Option<Vec<u8>>,
    pub image_width: Option<u32>,
    pub image_height: Option<u32>,
    pub file_paths: Vec<String>,
    pub source_app_name: Option<String>,
    pub source_exe_path: Option<String>,
    pub source_icon_file: Option<String>,
    pub dominant_color_hex: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryParams {
    pub filter: Option<String>,
    pub search: Option<String>,
    pub limit: Option<usize>,
    pub offset: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct IgnoredApp {
    pub name: String,
    pub exe_path: String,
}

impl Default for IgnoredApp {
    fn default() -> Self {
        Self {
            name: String::new(),
            exe_path: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppSettings {
    pub theme: String,                // "system" | "light" | "dark"
    pub accent_color: String,         // hex e.g. "#4D80E8"
    pub is_pinned: bool,
    pub is_paused: bool,
    pub hotkey: String,               // e.g. "Ctrl+Shift+V"
    pub quick_paste_modifier: String, // "Alt" | "Ctrl"
    pub plain_text_modifier: String,  // "Shift" | "Ctrl" | "Alt"
    pub launch_at_login: bool,
    pub hide_tray_icon: bool,
    pub language: String,             // "zh-CN" | "en-US"
    pub copy_sound: bool,
    pub single_click_paste: bool,
    pub retention_period: String,     // "1d" | "3d" | "1w" | "1m" | "6m" | "1y" | "unlimited"
    pub max_history_count: usize,     // 100 | 300 | 500 | 1000 | 2000 | 0 (unlimited)
    pub shortcut_toggle_favorite: String,
    pub shortcut_clear_history: String,
    pub ignored_apps: Vec<IgnoredApp>,
    pub auto_paste_on_activate: bool,
    pub move_to_top_after_paste: bool,
    pub clear_search_on_open: bool,
    pub auto_focus_first_on_open: bool,
    pub require_ctrl_to_delete: bool,
    pub default_paste_format: String, // "original" | "plain"
    pub show_smart_filters: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: "system".to_string(),
            accent_color: "#4D80E8".to_string(),
            is_pinned: false,
            is_paused: false,
            hotkey: "Ctrl+Shift+V".to_string(),
            quick_paste_modifier: "Alt".to_string(),
            plain_text_modifier: "Shift".to_string(),
            launch_at_login: false,
            hide_tray_icon: false,
            language: "zh-CN".to_string(),
            copy_sound: true,
            single_click_paste: false,
            retention_period: "1m".to_string(),
            max_history_count: 500,
            shortcut_toggle_favorite: "Ctrl+D".to_string(),
            shortcut_clear_history: "Ctrl+Shift+Delete".to_string(),
            ignored_apps: Vec::new(),
            auto_paste_on_activate: true,
            move_to_top_after_paste: true,
            clear_search_on_open: false,
            auto_focus_first_on_open: true,
            require_ctrl_to_delete: false,
            default_paste_format: "original".to_string(),
            show_smart_filters: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageStats {
    pub total_count: usize,
    pub favorite_count: usize,
    pub attachment_bytes: u64,
    pub data_dir: String,
    /// Present when the legacy data directory was migrated (or could not be migrated).
    pub data_dir_notice: Option<DataDirNotice>,
}

/// One-off hint shown in the Settings window after a data-directory migration attempt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DataDirNotice {
    /// "migrated" | "fallback"
    pub kind: String,
    pub message: String,
    pub legacy_dir: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PasteResult {
    pub pasted: bool,
    pub copied: bool,
    pub message: Option<String>,
    /// Why the paste did not happen. Only added by M0, never present on success,
    /// so existing frontend code keeps working unchanged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<PasteReason>,
}
