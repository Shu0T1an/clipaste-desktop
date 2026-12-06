use serde::{Deserialize, Serialize};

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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub theme: String,        // "light" | "dark" | "system"
    pub accent_color: String, // hex e.g. "#4D80E8"
    pub is_pinned: bool,
    pub is_paused: bool,
    pub hotkey: String,
    pub quick_paste_modifier: String, // "Alt" | "Ctrl"
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: "light".to_string(),
            accent_color: "#4D80E8".to_string(),
            is_pinned: false,
            is_paused: false,
            hotkey: "Ctrl+Shift+V".to_string(),
            quick_paste_modifier: "Alt".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PasteResult {
    pub pasted: bool,
    pub copied: bool,
    pub message: Option<String>,
}
