use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::Utc;
use rusqlite::{params, Connection};
use uuid::Uuid;

use crate::models::{
    AppSettings, ClipboardItem, ContentType, NewClipboardItem, QueryParams, StorageStats,
};

const DEFAULT_MAX_UNPINNED_ITEMS: usize = 500;

pub struct Storage {
    conn: Mutex<Connection>,
    data_dir: PathBuf,
    attachments_dir: PathBuf,
    icons_dir: PathBuf,
}

impl Storage {
    pub fn open_default() -> Result<Self, String> {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir());
        let data_dir = base.join("ClipasteWindows");
        Self::open_at(data_dir)
    }

    pub fn open_at(data_dir: PathBuf) -> Result<Self, String> {
        let attachments_dir = data_dir.join("attachments");
        let icons_dir = data_dir.join("icons");
        fs::create_dir_all(&attachments_dir).map_err(|e| format!("create attachments dir: {e}"))?;
        fs::create_dir_all(&icons_dir).map_err(|e| format!("create icons dir: {e}"))?;

        let db_path = data_dir.join("clipaste.db");
        let conn = Connection::open(&db_path).map_err(|e| format!("open sqlite: {e}"))?;
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA foreign_keys = ON;
            CREATE TABLE IF NOT EXISTS clipboard_items (
                id TEXT PRIMARY KEY,
                content_hash TEXT NOT NULL UNIQUE,
                content_type TEXT NOT NULL,
                plain_text TEXT,
                text_preview TEXT NOT NULL,
                image_file TEXT,
                image_width INTEGER,
                image_height INTEGER,
                image_byte_count INTEGER,
                file_paths_json TEXT NOT NULL DEFAULT '[]',
                source_app_name TEXT,
                source_exe_path TEXT,
                source_icon_file TEXT,
                dominant_color_hex TEXT,
                is_favorite INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_items_updated ON clipboard_items(updated_at DESC);
            CREATE INDEX IF NOT EXISTS idx_items_type ON clipboard_items(content_type);
            CREATE INDEX IF NOT EXISTS idx_items_fav ON clipboard_items(is_favorite);

            CREATE TABLE IF NOT EXISTS app_settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            ",
        )
        .map_err(|e| format!("init schema: {e}"))?;

        Ok(Self {
            conn: Mutex::new(conn),
            data_dir,
            attachments_dir,
            icons_dir,
        })
    }

    pub fn attachments_dir(&self) -> &Path {
        &self.attachments_dir
    }

    pub fn icons_dir(&self) -> &Path {
        &self.icons_dir
    }

    #[allow(dead_code)]
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// Resolve a safe media path inside `attachments/` or `icons/`.
    pub fn resolve_media_file(&self, category: &str, file_name: &str) -> Option<PathBuf> {
        // Strictly reject path traversal characters
        if file_name.is_empty()
            || file_name.contains('/')
            || file_name.contains('\\')
            || file_name.contains("..")
        {
            return None;
        }
        let dir = match category {
            "attachments" => &self.attachments_dir,
            "icons" => &self.icons_dir,
            _ => return None,
        };
        let path = dir.join(file_name);
        if path.is_file() {
            Some(path)
        } else {
            None
        }
    }

    /// Insert a new clipboard item or bump existing item with the same `content_hash`.
    pub fn upsert_item(&self, new_item: NewClipboardItem) -> Result<ClipboardItem, String> {
        self.upsert_item_with_policy(new_item, DEFAULT_MAX_UNPINNED_ITEMS, "unlimited")
    }

    pub fn upsert_item_with_policy(
        &self,
        new_item: NewClipboardItem,
        max_unpinned_count: usize,
        retention_period: &str,
    ) -> Result<ClipboardItem, String> {
        let now = Utc::now().timestamp_millis();
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;

        // Check duplicate by content_hash
        let existing_id: Option<String> = conn
            .query_row(
                "SELECT id FROM clipboard_items WHERE content_hash = ?1",
                params![new_item.content_hash],
                |row| row.get(0),
            )
            .ok();

        if let Some(id) = existing_id {
            conn.execute(
                "UPDATE clipboard_items
                 SET updated_at = ?1,
                     source_app_name = COALESCE(?2, source_app_name),
                     source_exe_path = COALESCE(?3, source_exe_path),
                     source_icon_file = COALESCE(?4, source_icon_file),
                     dominant_color_hex = COALESCE(?5, dominant_color_hex)
                 WHERE id = ?6",
                params![
                    now,
                    new_item.source_app_name,
                    new_item.source_exe_path,
                    new_item.source_icon_file,
                    new_item.dominant_color_hex,
                    id
                ],
            )
            .map_err(|e| format!("update duplicate: {e}"))?;

            return Self::fetch_by_id_locked(&conn, &id)?
                .ok_or_else(|| "updated item disappeared".to_string());
        }

        let id = Uuid::new_v4().to_string();
        let (image_file, image_byte_count) = if let Some(png_bytes) = new_item.image_png_bytes {
            let file_name = format!("{id}.png");
            let file_path = self.attachments_dir.join(&file_name);
            fs::write(&file_path, &png_bytes).map_err(|e| format!("write image attachment: {e}"))?;
            (Some(file_name), Some(png_bytes.len() as u64))
        } else {
            (None, None)
        };

        let file_paths_json =
            serde_json::to_string(&new_item.file_paths).unwrap_or_else(|_| "[]".to_string());

        conn.execute(
            "INSERT INTO clipboard_items (
                id, content_hash, content_type, plain_text, text_preview,
                image_file, image_width, image_height, image_byte_count,
                file_paths_json, source_app_name, source_exe_path,
                source_icon_file, dominant_color_hex, is_favorite, created_at, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, 0, ?15, ?15)",
            params![
                id,
                new_item.content_hash,
                new_item.content_type.as_str(),
                new_item.plain_text,
                new_item.text_preview,
                image_file,
                new_item.image_width.map(|v| v as i64),
                new_item.image_height.map(|v| v as i64),
                image_byte_count.map(|v| v as i64),
                file_paths_json,
                new_item.source_app_name,
                new_item.source_exe_path,
                new_item.source_icon_file,
                new_item.dominant_color_hex,
                now,
            ],
        )
        .map_err(|e| format!("insert item: {e}"))?;

        self.enforce_retention_locked(&conn, max_unpinned_count, retention_period)?;

        Self::fetch_by_id_locked(&conn, &id)?
            .ok_or_else(|| "inserted item disappeared".to_string())
    }

    pub fn apply_retention_policy(
        &self,
        max_unpinned_count: usize,
        retention_period: &str,
    ) -> Result<usize, String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        self.enforce_retention_locked(&conn, max_unpinned_count, retention_period)
    }

    pub fn get_stats(&self) -> Result<StorageStats, String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        let total_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM clipboard_items", [], |r| r.get(0))
            .unwrap_or(0);
        let favorite_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM clipboard_items WHERE is_favorite = 1",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);

        let mut attachment_bytes = 0u64;
        if let Ok(entries) = fs::read_dir(&self.attachments_dir) {
            for entry in entries.flatten() {
                if let Ok(meta) = entry.metadata() {
                    if meta.is_file() {
                        attachment_bytes += meta.len();
                    }
                }
            }
        }

        Ok(StorageStats {
            total_count: total_count.max(0) as usize,
            favorite_count: favorite_count.max(0) as usize,
            attachment_bytes,
            data_dir: self.data_dir.to_string_lossy().to_string(),
        })
    }

    pub fn list_items(&self, query: &QueryParams) -> Result<Vec<ClipboardItem>, String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        let limit = query.limit.unwrap_or(100).min(500) as i64;
        let offset = query.offset.unwrap_or(0) as i64;

        let filter = query.filter.as_deref().unwrap_or("all");
        let search = query
            .search
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());

        let mut sql = String::from(
            "SELECT id, content_hash, content_type, plain_text, text_preview,
                    image_file, image_width, image_height, image_byte_count,
                    file_paths_json, source_app_name, source_exe_path,
                    source_icon_file, dominant_color_hex, is_favorite, created_at, updated_at
             FROM clipboard_items WHERE 1=1",
        );

        let mut bind_values: Vec<rusqlite::types::Value> = Vec::new();

        match filter {
            "favorites" => sql.push_str(" AND is_favorite = 1"),
            "text" | "link" | "image" | "code" | "color" | "file" => {
                sql.push_str(" AND content_type = ?");
                bind_values.push(rusqlite::types::Value::Text(filter.to_string()));
            }
            _ => {}
        }

        if let Some(q) = search {
            let pattern = format!("%{}%", q.to_lowercase());
            sql.push_str(
                " AND (
                    LOWER(COALESCE(plain_text, '')) LIKE ?
                    OR LOWER(text_preview) LIKE ?
                    OR LOWER(COALESCE(source_app_name, '')) LIKE ?
                    OR LOWER(file_paths_json) LIKE ?
                )",
            );
            bind_values.push(rusqlite::types::Value::Text(pattern.clone()));
            bind_values.push(rusqlite::types::Value::Text(pattern.clone()));
            bind_values.push(rusqlite::types::Value::Text(pattern.clone()));
            bind_values.push(rusqlite::types::Value::Text(pattern));
        }

        sql.push_str(" ORDER BY updated_at DESC LIMIT ? OFFSET ?");
        bind_values.push(rusqlite::types::Value::Integer(limit));
        bind_values.push(rusqlite::types::Value::Integer(offset));

        let mut stmt = conn.prepare(&sql).map_err(|e| format!("prepare list: {e}"))?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(bind_values), Self::row_to_item)
            .map_err(|e| format!("query list: {e}"))?;

        let mut items = Vec::new();
        for row in rows {
            items.push(row.map_err(|e| format!("read row: {e}"))?);
        }
        Ok(items)
    }

    pub fn get_item(&self, id: &str) -> Result<Option<ClipboardItem>, String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        Self::fetch_by_id_locked(&conn, id)
    }

    pub fn touch_item(&self, id: &str) -> Result<Option<ClipboardItem>, String> {
        let now = Utc::now().timestamp_millis();
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        conn.execute(
            "UPDATE clipboard_items SET updated_at = ?1 WHERE id = ?2",
            params![now, id],
        )
        .map_err(|e| format!("touch item: {e}"))?;
        Self::fetch_by_id_locked(&conn, id)
    }

    pub fn toggle_favorite(&self, id: &str) -> Result<Option<ClipboardItem>, String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        conn.execute(
            "UPDATE clipboard_items SET is_favorite = CASE WHEN is_favorite = 1 THEN 0 ELSE 1 END WHERE id = ?1",
            params![id],
        )
        .map_err(|e| format!("toggle favorite: {e}"))?;
        Self::fetch_by_id_locked(&conn, id)
    }

    pub fn delete_item(&self, id: &str) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        let image_file: Option<String> = conn
            .query_row(
                "SELECT image_file FROM clipboard_items WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .ok()
            .flatten();

        let deleted = conn
            .execute("DELETE FROM clipboard_items WHERE id = ?1", params![id])
            .map_err(|e| format!("delete item: {e}"))?;

        if let Some(file_name) = image_file {
            let _ = fs::remove_file(self.attachments_dir.join(file_name));
        }

        Ok(deleted > 0)
    }

    pub fn clear_unpinned(&self) -> Result<usize, String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        let mut stmt = conn
            .prepare("SELECT image_file FROM clipboard_items WHERE is_favorite = 0 AND image_file IS NOT NULL")
            .map_err(|e| format!("prepare clear images: {e}"))?;
        let files: Vec<String> = stmt
            .query_map([], |row| row.get(0))
            .map_err(|e| format!("query clear images: {e}"))?
            .filter_map(Result::ok)
            .collect();

        let count = conn
            .execute("DELETE FROM clipboard_items WHERE is_favorite = 0", [])
            .map_err(|e| format!("clear unpinned: {e}"))?;

        for f in files {
            let _ = fs::remove_file(self.attachments_dir.join(f));
        }
        Ok(count)
    }

    pub fn get_settings(&self) -> AppSettings {
        let conn = match self.conn.lock() {
            Ok(c) => c,
            Err(_) => return AppSettings::default(),
        };
        let raw: Option<String> = conn
            .query_row(
                "SELECT value FROM app_settings WHERE key = 'settings'",
                [],
                |row| row.get(0),
            )
            .ok();
        raw.and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save_settings(&self, settings: &AppSettings) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        let json = serde_json::to_string(settings).map_err(|e| format!("serialize settings: {e}"))?;
        conn.execute(
            "INSERT INTO app_settings (key, value) VALUES ('settings', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![json],
        )
        .map_err(|e| format!("save settings: {e}"))?;
        Ok(())
    }

    fn retention_cutoff_ms(retention_period: &str, now_ms: i64) -> Option<i64> {
        const DAY_MS: i64 = 86_400_000;
        let days = match retention_period {
            "1d" => 1,
            "3d" => 3,
            "1w" => 7,
            "1m" => 30,
            "6m" => 180,
            "1y" => 365,
            _ => return None,
        };
        Some(now_ms - days * DAY_MS)
    }

    fn enforce_retention_locked(
        &self,
        conn: &Connection,
        max_unpinned_count: usize,
        retention_period: &str,
    ) -> Result<usize, String> {
        let mut deleted_total = 0usize;
        let now_ms = Utc::now().timestamp_millis();

        // 1. Time-based expiration (unpinned only)
        if let Some(cutoff_ms) = Self::retention_cutoff_ms(retention_period, now_ms) {
            let mut stmt = conn
                .prepare(
                    "SELECT id, image_file FROM clipboard_items
                     WHERE is_favorite = 0 AND updated_at < ?1",
                )
                .map_err(|e| format!("prepare time retention: {e}"))?;

            let expired: Vec<(String, Option<String>)> = stmt
                .query_map(params![cutoff_ms], |row| Ok((row.get(0)?, row.get(1)?)))
                .map_err(|e| format!("query time retention: {e}"))?
                .filter_map(Result::ok)
                .collect();

            for (id, img) in expired {
                if conn
                    .execute("DELETE FROM clipboard_items WHERE id = ?1", params![id])
                    .unwrap_or(0)
                    > 0
                {
                    deleted_total += 1;
                }
                if let Some(file_name) = img {
                    let _ = fs::remove_file(self.attachments_dir.join(file_name));
                }
            }
        }

        // 2. Count-based limit (max_unpinned_count == 0 means unlimited)
        if max_unpinned_count > 0 {
            let mut stmt = conn
                .prepare(
                    "SELECT id, image_file FROM clipboard_items
                     WHERE is_favorite = 0
                     ORDER BY updated_at DESC, rowid DESC
                     LIMIT -1 OFFSET ?1",
                )
                .map_err(|e| format!("prepare count retention: {e}"))?;

            let victims: Vec<(String, Option<String>)> = stmt
                .query_map(params![max_unpinned_count as i64], |row| {
                    Ok((row.get(0)?, row.get(1)?))
                })
                .map_err(|e| format!("query count retention: {e}"))?
                .filter_map(Result::ok)
                .collect();

            for (id, img) in victims {
                if conn
                    .execute("DELETE FROM clipboard_items WHERE id = ?1", params![id])
                    .unwrap_or(0)
                    > 0
                {
                    deleted_total += 1;
                }
                if let Some(file_name) = img {
                    let _ = fs::remove_file(self.attachments_dir.join(file_name));
                }
            }
        }

        Ok(deleted_total)
    }

    fn fetch_by_id_locked(conn: &Connection, id: &str) -> Result<Option<ClipboardItem>, String> {
        let mut stmt = conn
            .prepare(
                "SELECT id, content_hash, content_type, plain_text, text_preview,
                        image_file, image_width, image_height, image_byte_count,
                        file_paths_json, source_app_name, source_exe_path,
                        source_icon_file, dominant_color_hex, is_favorite, created_at, updated_at
                 FROM clipboard_items WHERE id = ?1",
            )
            .map_err(|e| format!("prepare fetch_by_id: {e}"))?;

        let mut rows = stmt
            .query_map(params![id], Self::row_to_item)
            .map_err(|e| format!("query fetch_by_id: {e}"))?;

        match rows.next() {
            Some(Ok(item)) => Ok(Some(item)),
            Some(Err(e)) => Err(format!("read row: {e}")),
            None => Ok(None),
        }
    }

    fn row_to_item(row: &rusqlite::Row<'_>) -> rusqlite::Result<ClipboardItem> {
        let type_str: String = row.get(2)?;
        let file_paths_raw: String = row.get(9)?;
        let file_paths: Vec<String> = serde_json::from_str(&file_paths_raw).unwrap_or_default();
        let is_fav: i64 = row.get(14)?;

        Ok(ClipboardItem {
            id: row.get(0)?,
            content_hash: row.get(1)?,
            content_type: ContentType::from_str(&type_str),
            plain_text: row.get(3)?,
            text_preview: row.get(4)?,
            image_file: row.get(5)?,
            image_width: row.get::<_, Option<i64>>(6)?.map(|v| v as u32),
            image_height: row.get::<_, Option<i64>>(7)?.map(|v| v as u32),
            image_byte_count: row.get::<_, Option<i64>>(8)?.map(|v| v as u64),
            file_paths,
            source_app_name: row.get(10)?,
            source_exe_path: row.get(11)?,
            source_icon_file: row.get(12)?,
            dominant_color_hex: row.get(13)?,
            is_favorite: is_fav != 0,
            created_at: row.get(15)?,
            updated_at: row.get(16)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classifier::compute_hash;

    #[test]
    fn upsert_dedup_search_favorite_and_clear() {
        let temp_dir = std::env::temp_dir().join(format!("clipaste_test_{}", Uuid::new_v4()));
        let store = Storage::open_at(temp_dir.clone()).unwrap();

        let item1 = store
            .upsert_item(NewClipboardItem {
                content_hash: compute_hash("text", b"hello clipaste"),
                content_type: ContentType::Text,
                plain_text: Some("hello clipaste".into()),
                text_preview: "hello clipaste".into(),
                image_png_bytes: None,
                image_width: None,
                image_height: None,
                file_paths: vec![],
                source_app_name: Some("Notepad".into()),
                source_exe_path: None,
                source_icon_file: None,
                dominant_color_hex: Some("#4D80E8".into()),
            })
            .unwrap();

        let item2 = store
            .upsert_item(NewClipboardItem {
                content_hash: compute_hash("text", b"https://example.com"),
                content_type: ContentType::Link,
                plain_text: Some("https://example.com".into()),
                text_preview: "https://example.com".into(),
                image_png_bytes: None,
                image_width: None,
                image_height: None,
                file_paths: vec![],
                source_app_name: Some("Chrome".into()),
                source_exe_path: None,
                source_icon_file: None,
                dominant_color_hex: Some("#F5B90A".into()),
            })
            .unwrap();

        // Duplicate insert updates existing record instead of duplicating
        let dup = store
            .upsert_item(NewClipboardItem {
                content_hash: compute_hash("text", b"hello clipaste"),
                content_type: ContentType::Text,
                plain_text: Some("hello clipaste".into()),
                text_preview: "hello clipaste".into(),
                image_png_bytes: None,
                image_width: None,
                image_height: None,
                file_paths: vec![],
                source_app_name: Some("Notepad".into()),
                source_exe_path: None,
                source_icon_file: None,
                dominant_color_hex: Some("#4D80E8".into()),
            })
            .unwrap();
        assert_eq!(dup.id, item1.id);

        // Favorite item1 and clear unpinned -> item1 survives, item2 removed
        store.toggle_favorite(&item1.id).unwrap();
        let cleared = store.clear_unpinned().unwrap();
        assert_eq!(cleared, 1);

        let all = store
            .list_items(&QueryParams {
                filter: None,
                search: Some("clipaste".into()),
                limit: None,
                offset: None,
            })
            .unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].id, item1.id);
        assert!(all[0].is_favorite);
        assert_ne!(item1.id, item2.id);

        // Test max_unpinned_count retention keeps favorites intact
        for idx in 0..4 {
            let txt = format!("extra item {idx}");
            store
                .upsert_item_with_policy(
                    NewClipboardItem {
                        content_hash: compute_hash("text", txt.as_bytes()),
                        content_type: ContentType::Text,
                        plain_text: Some(txt.clone()),
                        text_preview: txt,
                        image_png_bytes: None,
                        image_width: None,
                        image_height: None,
                        file_paths: vec![],
                        source_app_name: None,
                        source_exe_path: None,
                        source_icon_file: None,
                        dominant_color_hex: None,
                    },
                    2,
                    "unlimited",
                )
                .unwrap();
        }
        let stats = store.get_stats().unwrap();
        assert_eq!(stats.favorite_count, 1);
        assert_eq!(stats.total_count, 3); // 2 unpinned + 1 favorite

        let _ = fs::remove_dir_all(temp_dir);
    }
}
