use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use chrono::Utc;
use rusqlite::{params, Connection};
use uuid::Uuid;

use crate::models::{
    AppSettings, ClipboardItem, ContentType, DataDirNotice, NewClipboardItem, QueryParams,
    StorageStats,
};

const DEFAULT_MAX_UNPINNED_ITEMS: usize = 500;

/// Directory name used under `%LOCALAPPDATA%` (kept identical to the product name).
const DATA_DIR_NAME: &str = "Clipaste";
/// Legacy directory names to migrate from, newest first: the temporary
/// `ClipasteDesktop` directory used between the `-windows` rename and the
/// cross-platform naming, then the original `ClipasteWindows` directory.
const LEGACY_DATA_DIR_NAMES: [&str; 2] = ["ClipasteDesktop", "ClipasteWindows"];
/// SQLite sidecar files that must not be held open by another process.
const SQLITE_SIDECAR_FILES: [&str; 2] = ["clipaste.db-wal", "clipaste.db-shm"];

/// Outcome of the legacy -> current data-directory migration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DataDirMigration {
    /// Nothing to migrate: the current directory is already in use (or fresh install).
    NotNeeded,
    /// The newest legacy directory was moved as a whole to the current location.
    /// `leftover` is another legacy directory that still holds its own history and was
    /// deliberately left untouched (databases are never merged automatically).
    Migrated {
        from: PathBuf,
        leftover: Option<PathBuf>,
    },
    /// Migration was skipped or failed; the legacy directory stays in use so that no
    /// history is ever lost.
    Fallback { from: PathBuf, reason: String },
}

impl DataDirMigration {
    /// User-facing hint for the Settings window, `None` when nothing noteworthy happened.
    fn notice(&self) -> Option<DataDirNotice> {
        match self {
            DataDirMigration::NotNeeded => None,
            DataDirMigration::Migrated { from, leftover } => {
                let mut message = format!(
                    "历史记录已迁移到新目录：%LOCALAPPDATA%\\{DATA_DIR_NAME}\\。"
                );
                if let Some(leftover) = leftover {
                    message.push_str(&format!(
                        "检测到另一份更早的历史目录 {}，两份数据库不会自动合并，该目录已原样保留，如需合并请手动处理。",
                        leftover.display()
                    ));
                }
                Some(DataDirNotice {
                    kind: "migrated".to_string(),
                    message,
                    legacy_dir: Some(from.to_string_lossy().to_string()),
                })
            }
            DataDirMigration::Fallback { from, reason } => Some(DataDirNotice {
                kind: "fallback".to_string(),
                message: format!(
                    "旧数据目录暂时无法迁移到 %LOCALAPPDATA%\\{DATA_DIR_NAME}\\（{reason}），当前继续使用旧目录，历史记录不会丢失。"
                ),
                legacy_dir: Some(from.to_string_lossy().to_string()),
            }),
        }
    }
}

/// Resolved data directory plus how it was obtained.
#[derive(Debug, Clone)]
pub struct DataDirPlan {
    pub data_dir: PathBuf,
    pub migration: DataDirMigration,
}

/// Pick the data directory, moving the legacy directory when it is safe to do so.
///
/// Must be called *before* the SQLite connection is opened: moving a live WAL database
/// directory would lose the `-wal`/`-shm` sidecar files.
pub fn plan_data_dir(base: &Path) -> DataDirPlan {
    plan_data_dir_with(base, move_dir_with_retry)
}

fn plan_data_dir_with(
    base: &Path,
    mover: impl Fn(&Path, &Path) -> std::io::Result<()>,
) -> DataDirPlan {
    let current = base.join(DATA_DIR_NAME);

    let not_needed = DataDirPlan {
        data_dir: current.clone(),
        migration: DataDirMigration::NotNeeded,
    };

    // Legacy directories that actually hold history, newest first. Empty leftover
    // scaffolding from an interrupted migration does not count as history.
    let sources = legacy_data_dirs(base);

    // An unrelated file squats on the new path: never delete it, keep the best legacy dir.
    if current.exists() && !current.is_dir() {
        return match sources.into_iter().next() {
            Some(source) => fallback(
                source,
                format!("目标路径 {} 已被同名文件占用", current.display()),
            ),
            None => not_needed,
        };
    }

    // Something already lives in the current directory (fresh install or an earlier
    // run of this version) -> never touch it.
    if current.exists() && !dir_is_disposable(&current) {
        return not_needed;
    }
    if sources.is_empty() {
        return not_needed;
    }

    // An interrupted previous migration can leave empty `attachments/` + `icons/`
    // scaffolding behind; that is the only content we are allowed to discard.
    if current.exists() {
        if let Err(e) = fs::remove_dir_all(&current) {
            return fallback(sources[0].clone(), format!("清理残留空目录失败: {e}"));
        }
    }

    let primary = sources[0].clone();
    let leftover = sources.get(1).cloned();

    // A stale `-wal`/`-shm` held open by another process (crashed instance, AV scanner)
    // would make the move fail halfway, so bail out up front.
    if let Err(reason) = ensure_sidecar_files_free(&primary) {
        return fallback(primary, reason);
    }

    if let Err(e) = mover(&primary, &current) {
        return fallback(primary, format!("移动目录失败: {e}"));
    }

    // Drop legacy directories that hold nothing but empty scaffolding (`ClipasteDesktop`
    // frequently ends up like that once its contents were moved). Directories holding
    // real history are never deleted.
    for name in LEGACY_DATA_DIR_NAMES {
        let dir = base.join(name);
        if dir.exists() && dir_is_disposable(&dir) {
            let _ = fs::remove_dir_all(&dir);
        }
    }

    DataDirPlan {
        data_dir: current,
        migration: DataDirMigration::Migrated {
            from: primary,
            leftover,
        },
    }
}

/// Legacy directories that hold actual data (not just empty scaffolding), newest first.
fn legacy_data_dirs(base: &Path) -> Vec<PathBuf> {
    LEGACY_DATA_DIR_NAMES
        .iter()
        .map(|name| base.join(name))
        .filter(|dir| dir.is_dir() && !dir_is_disposable(dir))
        .collect()
}

fn fallback(legacy: PathBuf, reason: String) -> DataDirPlan {
    DataDirPlan {
        data_dir: legacy.clone(),
        migration: DataDirMigration::Fallback {
            from: legacy,
            reason,
        },
    }
}

/// `true` when the path is a directory holding nothing but (nested) empty directories.
fn dir_is_disposable(path: &Path) -> bool {
    let Ok(entries) = fs::read_dir(path) else {
        return false;
    };
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            return false;
        };
        if !file_type.is_dir() || file_type.is_symlink() || !dir_is_disposable(&entry.path()) {
            return false;
        }
    }
    true
}

/// Refuse to move a directory whose SQLite sidecar files are still locked elsewhere.
fn ensure_sidecar_files_free(dir: &Path) -> Result<(), String> {
    for name in SQLITE_SIDECAR_FILES {
        let path = dir.join(name);
        if !path.exists() {
            continue;
        }
        // Read+write without truncation: a handle held without FILE_SHARE_WRITE access
        // makes this fail, which is exactly the condition that breaks a directory move.
        match fs::OpenOptions::new().read(true).write(true).open(&path) {
            Ok(file) => drop(file),
            Err(e) => return Err(format!("{name} 仍被占用: {e}")),
        }
    }
    Ok(())
}

/// Rename with a few short retries: antivirus / indexer handles are usually transient.
fn move_dir_with_retry(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut last_err = None;
    for attempt in 0..5 {
        match fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) => {
                last_err = Some(e);
                if attempt < 4 {
                    std::thread::sleep(Duration::from_millis(120));
                }
            }
        }
    }
    Err(last_err.unwrap_or_else(|| std::io::Error::other("rename failed")))
}

pub struct Storage {
    conn: Mutex<Connection>,
    data_dir: PathBuf,
    attachments_dir: PathBuf,
    icons_dir: PathBuf,
    migration: DataDirMigration,
}

impl Storage {
    pub fn open_default() -> Result<Self, String> {
        // Per-OS base directory (`%LOCALAPPDATA%` on Windows) lives in the
        // platform layer; the Windows location is unchanged by M0.
        Self::open_with_base(crate::platform::data_base_dir())
    }

    /// Resolve + migrate the data directory, then open SQLite (in that order).
    fn open_with_base(base: PathBuf) -> Result<Self, String> {
        let plan = plan_data_dir(&base);
        if let DataDirMigration::Fallback { reason, .. } = &plan.migration {
            eprintln!("[clipaste] 数据目录迁移未完成，继续使用旧目录: {reason}");
        }
        let mut storage = Self::open_at(plan.data_dir)?;
        storage.migration = plan.migration;
        Ok(storage)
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
            migration: DataDirMigration::NotNeeded,
        })
    }

    pub fn attachments_dir(&self) -> &Path {
        &self.attachments_dir
    }

    /// How the data directory was resolved (used to fix up legacy autostart entries).
    pub fn data_dir_migration(&self) -> &DataDirMigration {
        &self.migration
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
            data_dir_notice: self.migration.notice(),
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

    // ---- legacy (`ClipasteWindows` / temporary `ClipasteDesktop`) -> `Clipaste` migration ----

    fn migration_base() -> PathBuf {
        std::env::temp_dir().join(format!("clipaste_migration_{}", Uuid::new_v4()))
    }

    fn write_fake_db(dir: &Path, payload: &[u8]) {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join("clipaste.db"), payload).unwrap();
    }

    #[test]
    fn migrates_original_windows_dir_when_current_absent() {
        let base = migration_base();
        let legacy = base.join("ClipasteWindows");
        fs::create_dir_all(legacy.join("attachments")).unwrap();
        fs::write(legacy.join("clipaste.db"), b"sqlite-bytes").unwrap();
        fs::write(legacy.join("clipaste.db-wal"), b"wal-bytes").unwrap();
        fs::write(legacy.join("attachments").join("a.png"), b"png").unwrap();

        let plan = plan_data_dir(&base);
        let current = base.join("Clipaste");

        assert_eq!(plan.data_dir, current);
        match &plan.migration {
            DataDirMigration::Migrated { from, leftover } => {
                assert_eq!(from, &legacy);
                assert!(leftover.is_none());
            }
            other => panic!("expected migration, got {other:?}"),
        }
        assert_eq!(plan.migration.notice().unwrap().kind, "migrated");
        // Whole directory moved, WAL sidecar included, legacy path gone.
        assert!(!legacy.exists());
        assert_eq!(
            fs::read(current.join("clipaste.db")).unwrap(),
            b"sqlite-bytes"
        );
        assert_eq!(
            fs::read(current.join("clipaste.db-wal")).unwrap(),
            b"wal-bytes"
        );
        assert!(current.join("attachments").join("a.png").exists());

        // Second launch: nothing left to migrate and no hint is shown any more.
        let again = plan_data_dir(&base);
        assert_eq!(again.data_dir, current);
        assert!(matches!(again.migration, DataDirMigration::NotNeeded));
        assert!(again.migration.notice().is_none());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn migrates_intermediate_desktop_dir_when_current_absent() {
        let base = migration_base();
        let intermediate = base.join("ClipasteDesktop");
        write_fake_db(&intermediate, b"desktop-db");

        let plan = plan_data_dir(&base);
        assert_eq!(plan.data_dir, base.join("Clipaste"));
        match &plan.migration {
            DataDirMigration::Migrated { from, leftover } => {
                assert_eq!(from, &intermediate);
                assert!(leftover.is_none());
            }
            other => panic!("expected migration, got {other:?}"),
        }
        assert!(!intermediate.exists());
        assert_eq!(
            fs::read(base.join("Clipaste").join("clipaste.db")).unwrap(),
            b"desktop-db"
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn prefers_intermediate_dir_and_keeps_older_history_when_both_exist() {
        let base = migration_base();
        let intermediate = base.join("ClipasteDesktop");
        let original = base.join("ClipasteWindows");
        write_fake_db(&intermediate, b"desktop-db");
        write_fake_db(&original, b"windows-db");

        let plan = plan_data_dir(&base);
        let current = base.join("Clipaste");
        assert_eq!(plan.data_dir, current);
        match &plan.migration {
            DataDirMigration::Migrated { from, leftover } => {
                assert_eq!(from, &intermediate);
                assert_eq!(leftover.as_ref(), Some(&original));
            }
            other => panic!("expected migration, got {other:?}"),
        }
        // Newest database wins; the older one is never merged or deleted.
        assert_eq!(
            fs::read(current.join("clipaste.db")).unwrap(),
            b"desktop-db"
        );
        assert_eq!(
            fs::read(original.join("clipaste.db")).unwrap(),
            b"windows-db"
        );
        let message = plan.migration.notice().unwrap().message;
        assert!(message.contains("ClipasteWindows"));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn keeps_current_dir_when_it_already_holds_data() {
        let base = migration_base();
        let legacy = base.join("ClipasteWindows");
        let current = base.join("Clipaste");
        write_fake_db(&legacy, b"legacy");
        write_fake_db(&current, b"current");

        let plan = plan_data_dir(&base);
        assert_eq!(plan.data_dir, current);
        assert!(matches!(plan.migration, DataDirMigration::NotNeeded));
        // Nothing is deleted on either side.
        assert_eq!(fs::read(legacy.join("clipaste.db")).unwrap(), b"legacy");
        assert_eq!(fs::read(current.join("clipaste.db")).unwrap(), b"current");

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn creates_new_dir_when_neither_exists() {
        let base = migration_base();
        let plan = plan_data_dir(&base);
        assert_eq!(plan.data_dir, base.join("Clipaste"));
        assert!(matches!(plan.migration, DataDirMigration::NotNeeded));
        // Nothing is created here; Storage::open_at does that after the decision.
        assert!(!plan.data_dir.exists());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn replaces_empty_scaffolding_left_by_interrupted_migration() {
        let base = migration_base();
        let legacy = base.join("ClipasteWindows");
        let current = base.join("Clipaste");
        write_fake_db(&legacy, b"legacy");
        // Empty leftovers from a crashed/failed previous attempt must not hide history.
        fs::create_dir_all(current.join("attachments")).unwrap();
        fs::create_dir_all(current.join("icons")).unwrap();

        let plan = plan_data_dir(&base);
        assert_eq!(plan.data_dir, current);
        assert!(matches!(plan.migration, DataDirMigration::Migrated { .. }));
        assert_eq!(fs::read(current.join("clipaste.db")).unwrap(), b"legacy");
        assert!(!legacy.exists());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn removes_empty_intermediate_scaffolding_after_migration() {
        let base = migration_base();
        let legacy = base.join("ClipasteWindows");
        let intermediate = base.join("ClipasteDesktop");
        write_fake_db(&legacy, b"legacy");
        // Only empty scaffolding, no history: not a migration source, cleaned up after.
        fs::create_dir_all(intermediate.join("attachments")).unwrap();

        let plan = plan_data_dir(&base);
        assert!(matches!(
            plan.migration,
            DataDirMigration::Migrated { ref from, leftover: None } if from == &legacy
        ));
        assert!(!legacy.exists());
        assert!(!intermediate.exists());
        assert_eq!(
            fs::read(base.join("Clipaste").join("clipaste.db")).unwrap(),
            b"legacy"
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn falls_back_to_legacy_dir_when_move_fails() {
        let base = migration_base();
        let legacy = base.join("ClipasteWindows");
        write_fake_db(&legacy, b"legacy");

        let plan = plan_data_dir_with(&base, |_, _| {
            Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "file locked by another process",
            ))
        });

        assert_eq!(plan.data_dir, legacy);
        match &plan.migration {
            DataDirMigration::Fallback { reason, .. } => {
                assert!(reason.contains("移动目录失败"));
            }
            other => panic!("expected fallback, got {other:?}"),
        }
        assert_eq!(plan.migration.notice().unwrap().kind, "fallback");
        // Legacy directory and its data are intact.
        assert_eq!(fs::read(legacy.join("clipaste.db")).unwrap(), b"legacy");
        assert!(!base.join("Clipaste").exists());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn falls_back_to_legacy_dir_when_target_path_is_a_file() {
        let base = migration_base();
        let legacy = base.join("ClipasteWindows");
        write_fake_db(&legacy, b"legacy");
        fs::write(base.join("Clipaste"), b"squatter").unwrap();

        let plan = plan_data_dir(&base);
        assert_eq!(plan.data_dir, legacy);
        assert!(matches!(plan.migration, DataDirMigration::Fallback { .. }));
        assert_eq!(fs::read(legacy.join("clipaste.db")).unwrap(), b"legacy");
        // The squatting file is left alone.
        assert_eq!(fs::read(base.join("Clipaste")).unwrap(), b"squatter");

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn stats_expose_migration_notice_and_new_dir() {
        let base = migration_base();
        let legacy = base.join("ClipasteWindows");
        fs::create_dir_all(legacy.join("attachments")).unwrap();
        fs::write(legacy.join("attachments").join("a.png"), b"png").unwrap();

        let plan = plan_data_dir(&base);
        let mut store = Storage::open_at(plan.data_dir.clone()).unwrap();
        store.migration = plan.migration;

        let stats = store.get_stats().unwrap();
        assert_eq!(stats.data_dir, base.join("Clipaste").to_string_lossy());
        let notice = stats.data_dir_notice.expect("migration notice expected");
        assert_eq!(notice.kind, "migrated");
        assert!(notice.legacy_dir.unwrap().ends_with("ClipasteWindows"));

        drop(store);
        let _ = fs::remove_dir_all(&base);
    }

    fn seed_history(dir: &Path, preview: &str) {
        let store = Storage::open_at(dir.to_path_buf()).unwrap();
        store
            .upsert_item(NewClipboardItem {
                content_hash: compute_hash("text", preview.as_bytes()),
                content_type: ContentType::Text,
                plain_text: Some(preview.into()),
                text_preview: preview.into(),
                image_png_bytes: None,
                image_width: None,
                image_height: None,
                file_paths: vec![],
                source_app_name: Some("Notepad".into()),
                source_exe_path: None,
                source_icon_file: None,
                dominant_color_hex: None,
            })
            .unwrap();
    }

    fn previews(store: &Storage) -> Vec<String> {
        store
            .list_items(&QueryParams {
                filter: None,
                search: None,
                limit: None,
                offset: None,
            })
            .unwrap()
            .into_iter()
            .map(|item| item.text_preview)
            .collect()
    }

    /// End-to-end check of the real upgrade path from the original directory: a populated
    /// legacy database must be moved as a whole and stay readable afterwards, and the
    /// second launch must be a no-op.
    #[test]
    fn open_with_base_moves_legacy_history_into_new_dir() {
        let base = migration_base();
        let legacy = base.join("ClipasteWindows");
        seed_history(&legacy, "legacy item");

        let store = Storage::open_with_base(base.clone()).unwrap();
        assert!(matches!(
            store.data_dir_migration(),
            DataDirMigration::Migrated { .. }
        ));
        assert!(!legacy.exists());
        assert_eq!(
            store
                .get_stats()
                .unwrap()
                .data_dir_notice
                .expect("notice")
                .kind,
            "migrated"
        );
        assert_eq!(previews(&store), vec!["legacy item".to_string()]);
        drop(store);

        // Second launch: new dir owns the data now, nothing is moved and no hint remains.
        let again = Storage::open_with_base(base.clone()).unwrap();
        assert!(matches!(
            again.data_dir_migration(),
            DataDirMigration::NotNeeded
        ));
        assert!(again.get_stats().unwrap().data_dir_notice.is_none());
        assert_eq!(previews(&again), vec!["legacy item".to_string()]);
        drop(again);

        let _ = fs::remove_dir_all(&base);
    }

    /// Same guarantee for users who already went through the temporary `ClipasteDesktop`
    /// directory: their history must not need a second manual migration.
    #[test]
    fn open_with_base_moves_intermediate_history_into_new_dir() {
        let base = migration_base();
        let intermediate = base.join("ClipasteDesktop");
        seed_history(&intermediate, "intermediate item");

        let store = Storage::open_with_base(base.clone()).unwrap();
        assert!(matches!(
            store.data_dir_migration(),
            DataDirMigration::Migrated { .. }
        ));
        assert!(!intermediate.exists());
        assert_eq!(previews(&store), vec!["intermediate item".to_string()]);
        drop(store);

        let again = Storage::open_with_base(base.clone()).unwrap();
        assert!(matches!(
            again.data_dir_migration(),
            DataDirMigration::NotNeeded
        ));
        assert_eq!(previews(&again), vec!["intermediate item".to_string()]);
        drop(again);

        let _ = fs::remove_dir_all(&base);
    }
}
