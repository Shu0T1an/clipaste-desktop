//! In-app updates: minisign-verified update packages fetched from the release
//! `latest.json` manifest.
//!
//! The updater plugin configuration (`plugins.updater.endpoints` / `pubkey` in
//! `tauri.conf.json`) is the production default. `CLIPASTE_UPDATER_ENDPOINT`
//! exists only so QA can point a build at a local manifest; an illegal value is
//! logged and ignored, which falls back to the configured GitHub endpoint.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Url};
use tauri_plugin_updater::{Error as UpdaterError, Update, UpdaterExt};

/// Production manifest: never changes without a config change.
pub const DEFAULT_ENDPOINT: &str =
    "https://github.com/Shu0T1an/clipaste-desktop/releases/latest/download/latest.json";

/// Test-only override, see `README.md` ("自动更新").
const ENDPOINT_ENV: &str = "CLIPASTE_UPDATER_ENDPOINT";

/// Startup check runs silently a few seconds after launch so it never blocks
/// the panel or the clipboard listener.
const STARTUP_CHECK_DELAY: Duration = Duration::from_secs(7);

/// Update metadata handed to the settings window.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub current_version: String,
    pub version: String,
    pub date: Option<String>,
    pub body: Option<String>,
}

/// What the settings window needs to render the "更新" section.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdaterStatus {
    pub current_version: String,
    pub endpoint: String,
    pub last_check_at: Option<String>,
    pub available: Option<UpdateInfo>,
}

/// Emitted as `updater:progress` while the package downloads.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadProgress {
    pub downloaded: u64,
    pub total: Option<u64>,
}

/// Holds the update found by the last check so install can only run for a
/// version that was actually detected.
#[derive(Default)]
pub struct UpdaterState {
    pending: Mutex<Option<Arc<Update>>>,
    last_check_at: Mutex<Option<String>>,
}

fn info_from_update(update: &Update) -> UpdateInfo {
    UpdateInfo {
        current_version: update.current_version.clone(),
        version: update.version.clone(),
        date: update.date.and_then(|date| {
            chrono::DateTime::from_timestamp(date.unix_timestamp(), 0)
                .map(|dt| dt.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
        }),
        body: update.body.clone(),
    }
}

/// The endpoint reported in the UI (the environment override when it is set).
fn reported_endpoint() -> String {
    std::env::var(ENDPOINT_ENV)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| DEFAULT_ENDPOINT.to_string())
}

fn env_endpoint() -> Option<Url> {
    let raw = std::env::var(ENDPOINT_ENV).ok()?;
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    match Url::parse(raw) {
        Ok(url) => Some(url),
        Err(err) => {
            eprintln!(
                "[clipaste] {ENDPOINT_ENV} 不是合法的更新地址（{err}），回退到默认更新地址"
            );
            None
        }
    }
}

fn build_updater(app: &AppHandle) -> Result<tauri_plugin_updater::Updater, String> {
    if let Some(endpoint) = env_endpoint() {
        // `endpoints` consumes the builder, so a rejected override (e.g. http
        // in a release build) rebuilds from the configuration instead.
        match app.updater_builder().endpoints(vec![endpoint]) {
            Ok(builder) => return builder.build().map_err(|err| describe(&err)),
            Err(err) => {
                eprintln!(
                    "[clipaste] {ENDPOINT_ENV} 被拒绝（{err}），回退到默认更新地址"
                )
            }
        }
    }
    app.updater_builder().build().map_err(|err| describe(&err))
}

/// One silent or user-triggered check. Stores the update for a later install.
pub async fn check_for_update(app: &AppHandle) -> Result<Option<UpdateInfo>, String> {
    let attempted_at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    if let Ok(mut guard) = app.state::<UpdaterState>().last_check_at.lock() {
        *guard = Some(attempted_at);
    }

    let updater = build_updater(app)?;
    let found = updater.check().await.map_err(|err| describe(&err))?;
    let info = found.as_ref().map(info_from_update);

    if let Ok(mut guard) = app.state::<UpdaterState>().pending.lock() {
        *guard = found.map(Arc::new);
    }

    Ok(info)
}

/// Run the check once, 7 seconds after launch, without blocking the UI.
pub fn spawn_startup_check(app: AppHandle) {
    std::thread::Builder::new()
        .name("clipaste-update-check".to_string())
        .spawn(move || {
            std::thread::sleep(STARTUP_CHECK_DELAY);
            let handle = app.clone();
            match tauri::async_runtime::block_on(check_for_update(&handle)) {
                Ok(Some(info)) => {
                    eprintln!(
                        "[clipaste] 发现新版本 {}（当前 {}）",
                        info.version, info.current_version
                    );
                    let _ = handle.emit("updater:available", info);
                }
                Ok(None) => {
                    eprintln!("[clipaste] 启动静默检查更新：当前已是最新版本");
                }
                Err(err) => {
                    eprintln!("[clipaste] 启动静默检查更新失败：{err}");
                }
            }
        })
        .ok();
}

/// Human readable, Chinese message for the UI; signature failures get a
/// dedicated message instead of the raw minisign text.
fn describe(err: &UpdaterError) -> String {
    match err {
        UpdaterError::Minisign(_)
        | UpdaterError::Base64(_)
        | UpdaterError::SignatureUtf8(_)
        | UpdaterError::SignedVersionMismatch { .. }
        | UpdaterError::MissingSignedVersion => {
            "更新包签名校验失败，已取消安装。请从官方 Release 页面重新下载安装包。".to_string()
        }
        UpdaterError::Reqwest(_) | UpdaterError::Network(_) => {
            format!("无法连接更新服务器：{err}")
        }
        UpdaterError::ReleaseNotFound => "更新服务器没有返回可用的版本信息".to_string(),
        UpdaterError::InsecureTransportProtocol => "更新地址必须使用 https".to_string(),
        UpdaterError::TargetNotFound(_) | UpdaterError::TargetsNotFound(_) => {
            "更新信息里没有 Windows x64 的安装包".to_string()
        }
        other => format!("更新失败：{other}"),
    }
}

#[tauri::command]
pub fn updater_status(app: AppHandle) -> UpdaterStatus {
    let state = app.state::<UpdaterState>();
    let available = state
        .pending
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().map(|update| info_from_update(update)));
    UpdaterStatus {
        current_version: app.package_info().version.to_string(),
        endpoint: reported_endpoint(),
        last_check_at: state.last_check_at.lock().ok().and_then(|guard| guard.clone()),
        available,
    }
}

#[tauri::command]
pub async fn updater_check(app: AppHandle) -> Result<Option<UpdateInfo>, String> {
    check_for_update(&app).await
}

#[tauri::command]
pub async fn updater_download_and_install(app: AppHandle) -> Result<(), String> {
    let update = {
        let state = app.state::<UpdaterState>();
        let guard = state
            .pending
            .lock()
            .map_err(|_| "更新状态不可用，请重新检查更新".to_string())?;
        guard.clone()
    };
    let update = update.ok_or_else(|| "没有可安装的更新，请先检查更新".to_string())?;

    let progress_app = app.clone();
    let mut downloaded: u64 = 0;
    // Windows: the plugin launches the NSIS installer in passive mode and exits
    // the app; the installer restarts Clipaste. Other platforms return here.
    let result = update
        .download_and_install(
            move |chunk, total| {
                downloaded += chunk as u64;
                let _ = progress_app.emit(
                    "updater:progress",
                    DownloadProgress {
                        downloaded,
                        total,
                    },
                );
            },
            || {},
        )
        .await;

    match result {
        Ok(()) => {
            if let Ok(mut guard) = app.state::<UpdaterState>().pending.lock() {
                *guard = None;
            }
            Ok(())
        }
        Err(err) => {
            let message = describe(&err);
            eprintln!("[clipaste] 更新安装失败：{message}");
            Err(message)
        }
    }
}
