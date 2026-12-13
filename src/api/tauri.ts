import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  DEFAULT_SETTINGS,
  type AppSettings,
  type ClipboardItem,
  type FilterScope,
  type IgnoredApp,
  type PasteResult,
  type PlatformCapabilities,
  type StorageStats,
} from "../types";

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export function getWindowKind(): "main" | "settings" {
  if (typeof window !== "undefined") {
    const param = new URLSearchParams(window.location.search).get("window");
    if (param === "settings") return "settings";
  }
  if (isTauriRuntime()) {
    try {
      if (getCurrentWindow().label === "settings") return "settings";
    } catch {
      // ignore
    }
  }
  return "main";
}

let mockSettings: AppSettings = { ...DEFAULT_SETTINGS };

let mockItems: ClipboardItem[] = [
  {
    id: "preview-1",
    contentHash: "hash-1",
    contentType: "image",
    plainText: null,
    textPreview: "图片 1024×185",
    imageFile: "preview-img-1",
    imageWidth: 1024,
    imageHeight: 185,
    imageByteCount: 189938,
    filePaths: [],
    sourceAppName: "截图工具",
    sourceExePath: null,
    sourceIconFile: null,
    dominantColorHex: "#8FB3F8",
    isFavorite: false,
    createdAt: Date.now() - 60_000,
    updatedAt: Date.now() - 60_000,
  },
  {
    id: "preview-2",
    contentHash: "hash-2",
    contentType: "link",
    plainText: "https://github.com/gangz1o/Clipaste",
    textPreview: "https://github.com/gangz1o/Clipaste",
    imageFile: null,
    imageWidth: null,
    imageHeight: null,
    imageByteCount: null,
    filePaths: [],
    sourceAppName: "Chrome",
    sourceExePath: null,
    sourceIconFile: null,
    dominantColorHex: "#F5B90A",
    isFavorite: false,
    createdAt: Date.now() - 120_000,
    updatedAt: Date.now() - 120_000,
  },
  {
    id: "preview-3",
    contentHash: "hash-3",
    contentType: "code",
    plainText:
      'pub fn capture_clipboard() -> Result<ClipboardItem, String> {\n    let seq = unsafe { GetClipboardSequenceNumber() };\n    Ok(ClipboardItem::from_seq(seq))\n}',
    textPreview:
      'pub fn capture_clipboard() -> Result<ClipboardItem, String> {\n    let seq = unsafe { GetClipboardSequenceNumber() };\n    Ok(ClipboardItem::from_seq(seq))\n}',
    imageFile: null,
    imageWidth: null,
    imageHeight: null,
    imageByteCount: null,
    filePaths: [],
    sourceAppName: "VS Code",
    sourceExePath: null,
    sourceIconFile: null,
    dominantColorHex: "#388CF0",
    isFavorite: true,
    createdAt: Date.now() - 180_000,
    updatedAt: Date.now() - 180_000,
  },
  {
    id: "preview-4",
    contentHash: "hash-4",
    contentType: "color",
    plainText: "#7D57E8",
    textPreview: "#7D57E8",
    imageFile: null,
    imageWidth: null,
    imageHeight: null,
    imageByteCount: null,
    filePaths: [],
    sourceAppName: "Figma",
    sourceExePath: null,
    sourceIconFile: null,
    dominantColorHex: "#9B61F5",
    isFavorite: false,
    createdAt: Date.now() - 240_000,
    updatedAt: Date.now() - 240_000,
  },
  {
    id: "preview-5",
    contentHash: "hash-5",
    contentType: "file",
    plainText: "d:\\Project\\Clipaste-Windows\\docs\\design-system.md",
    textPreview: "d:\\Project\\Clipaste-Windows\\docs\\design-system.md",
    imageFile: null,
    imageWidth: null,
    imageHeight: null,
    imageByteCount: null,
    filePaths: ["d:\\Project\\Clipaste-Windows\\docs\\design-system.md"],
    sourceAppName: "文件资源管理器",
    sourceExePath: null,
    sourceIconFile: null,
    dominantColorHex: "#F5B90A",
    isFavorite: false,
    createdAt: Date.now() - 360_000,
    updatedAt: Date.now() - 360_000,
  },
  {
    id: "preview-6",
    contentHash: "hash-6",
    contentType: "text",
    plainText:
      "✨ 本次更新\n\n🔧 核心特性\n- 原生 Win32 WM_CLIPBOARDUPDATE 监听\n- SQLite 持久化与去重\n- 自动提取应用图标主色与原窗口回粘",
    textPreview:
      "✨ 本次更新\n\n🔧 核心特性\n- 原生 Win32 WM_CLIPBOARDUPDATE 监听\n- SQLite 持久化与去重\n- 自动提取应用图标主色与原窗口回粘",
    imageFile: null,
    imageWidth: null,
    imageHeight: null,
    imageByteCount: null,
    filePaths: [],
    sourceAppName: "PowerShell",
    sourceExePath: null,
    sourceIconFile: null,
    dominantColorHex: "#497EDC",
    isFavorite: false,
    createdAt: Date.now() - 600_000,
    updatedAt: Date.now() - 600_000,
  },
];

function isPreviewMode(): boolean {
  return (
    !isTauriRuntime() &&
    typeof window !== "undefined" &&
    new URLSearchParams(window.location.search).get("preview") === "1"
  );
}

const PREVIEW_IMAGE_SVG =
  "data:image/svg+xml;utf8," +
  encodeURIComponent(
    `<svg xmlns="http://www.w3.org/2000/svg" width="420" height="260" viewBox="0 0 420 260">
      <rect width="420" height="260" rx="14" fill="#ffffff"/>
      <rect x="0" y="0" width="110" height="260" rx="14" fill="#f1f5f9"/>
      <rect x="18" y="24" width="74" height="22" rx="7" fill="#4D80E8" opacity="0.22"/>
      <rect x="18" y="58" width="60" height="14" rx="5" fill="#cbd5e1"/>
      <rect x="18" y="84" width="68" height="14" rx="5" fill="#cbd5e1"/>
      <rect x="18" y="110" width="52" height="14" rx="5" fill="#cbd5e1"/>
      <rect x="132" y="26" width="264" height="44" rx="10" fill="#f8fafc" stroke="#e2e8f0"/>
      <rect x="132" y="84" width="264" height="44" rx="10" fill="#f8fafc" stroke="#e2e8f0"/>
      <rect x="132" y="142" width="264" height="84" rx="10" fill="#f8fafc" stroke="#e2e8f0"/>
      <circle cx="364" cy="48" r="10" fill="#4D80E8"/>
      <circle cx="364" cy="106" r="10" fill="#94a3b8"/>
    </svg>`
  );

export function mediaUrl(category: "attachments" | "icons", fileName: string | null): string | null {
  if (!fileName) return null;
  if (isPreviewMode() && fileName === "preview-img-1") {
    return PREVIEW_IMAGE_SVG;
  }
  return `http://clipaste.localhost/${category}/${encodeURIComponent(fileName)}`;
}

export async function listItems(params: {
  filter: FilterScope;
  search: string;
  limit?: number;
  offset?: number;
}): Promise<ClipboardItem[]> {
  if (!isTauriRuntime()) {
    if (!isPreviewMode()) return [];
    const q = params.search.trim().toLowerCase();
    return mockItems.filter((it) => {
      if (params.filter === "favorites" && !it.isFavorite) return false;
      if (
        params.filter !== "all" &&
        params.filter !== "favorites" &&
        it.contentType !== params.filter
      ) {
        return false;
      }
      if (q) {
        const hay = `${it.plainText ?? ""} ${it.textPreview} ${it.sourceAppName ?? ""}`.toLowerCase();
        return hay.includes(q);
      }
      return true;
    });
  }
  return invoke<ClipboardItem[]>("list_items", {
    query: {
      filter: params.filter,
      search: params.search || null,
      limit: params.limit ?? 120,
      offset: params.offset ?? 0,
    },
  });
}

export async function pasteItem(id: string, plainText = false): Promise<PasteResult> {
  if (!isTauriRuntime()) {
    return { pasted: false, copied: true, message: "浏览器预览模式" };
  }
  return invoke<PasteResult>("paste_item", { id, plainText });
}

export async function copyItem(id: string): Promise<boolean> {
  if (!isTauriRuntime()) return true;
  return invoke<boolean>("copy_item", { id });
}

export async function toggleFavorite(id: string): Promise<ClipboardItem | null> {
  if (!isTauriRuntime()) {
    mockItems = mockItems.map((it) =>
      it.id === id ? { ...it, isFavorite: !it.isFavorite } : it
    );
    return mockItems.find((it) => it.id === id) ?? null;
  }
  return invoke<ClipboardItem | null>("toggle_favorite", { id });
}

export async function deleteItem(id: string): Promise<boolean> {
  if (!isTauriRuntime()) {
    mockItems = mockItems.filter((it) => it.id !== id);
    return true;
  }
  return invoke<boolean>("delete_item", { id });
}

export async function clearUnpinned(): Promise<number> {
  if (!isTauriRuntime()) {
    const before = mockItems.length;
    mockItems = mockItems.filter((it) => it.isFavorite);
    return before - mockItems.length;
  }
  return invoke<number>("clear_unpinned");
}

export async function getSettings(): Promise<AppSettings> {
  if (!isTauriRuntime()) {
    return { ...mockSettings };
  }
  return invoke<AppSettings>("get_settings");
}

export async function getResolvedTheme(): Promise<"light" | "dark"> {
  if (!isTauriRuntime()) {
    if (mockSettings.theme === "dark") return "dark";
    if (mockSettings.theme === "light") return "light";
    return window.matchMedia?.("(prefers-color-scheme: dark)").matches ? "dark" : "light";
  }
  const res = await invoke<string>("get_resolved_theme");
  return res === "dark" ? "dark" : "light";
}

export async function updateSettings(settings: AppSettings): Promise<AppSettings> {
  if (!isTauriRuntime()) {
    mockSettings = { ...settings };
    return mockSettings;
  }
  return invoke<AppSettings>("update_settings", { settings });
}

/** Which global shortcut is really registered, plus a warning when none is. */
export async function getHotkeyStatus(): Promise<HotkeyStatus> {
  if (!isTauriRuntime()) {
    return { registered: "Ctrl+Shift+V", warning: null, candidates: [] };
  }
  return invoke<HotkeyStatus>("get_hotkey_status");
}

/** Capability table of the running platform (M0: Windows is all `full`). */
export async function getPlatformCapabilities(): Promise<PlatformCapabilities> {
  if (!isTauriRuntime()) {
    const full = { kind: "full" } as const;
    return {
      clipboardWatch: full,
      imageTypes: full,
      fileTypes: full,
      autoPaste: full,
      hotkey: full,
      autostart: full,
      material: full,
      singleInstance: full,
      sourceApp: full,
      panelAnchor: full,
    };
  }
  return invoke<PlatformCapabilities>("get_platform_capabilities");
}

export async function getStorageStats(): Promise<StorageStats> {
  if (!isTauriRuntime()) {
    return {
      totalCount: 248,
      favoriteCount: 16,
      attachmentBytes: 18_400_000,
      dataDir: "%LOCALAPPDATA%\\Clipaste\\",
      dataDirNotice: null,
    };
  }
  return invoke<StorageStats>("get_storage_stats");
}

export async function openDataDir(): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke("open_data_dir");
}

export async function pickIgnoredApp(): Promise<IgnoredApp | null> {
  if (!isTauriRuntime()) {
    return { name: "KeePassXC", exePath: "C:\\Program Files\\KeePassXC\\KeePassXC.exe" };
  }
  return invoke<IgnoredApp | null>("pick_ignored_app");
}

export async function openSettingsWindow(): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke("open_settings");
}

export async function hidePanel(force = false): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke("hide_panel", { force });
}

export async function quitApp(): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke("quit_app");
}

export async function minimizeCurrentWindow(): Promise<void> {
  if (!isTauriRuntime()) return;
  await getCurrentWindow().minimize();
}

export async function hideCurrentWindow(): Promise<void> {
  if (!isTauriRuntime()) return;
  await getCurrentWindow().hide();
}

export interface UpdateInfo {
  currentVersion: string;
  version: string;
  date: string | null;
  body: string | null;
}

export interface UpdaterStatus {
  currentVersion: string;
  endpoint: string;
  lastCheckAt: string | null;
  available: UpdateInfo | null;
}

export interface UpdateProgress {
  downloaded: number;
  total: number | null;
}

const DEFAULT_UPDATER_ENDPOINT =
  "https://github.com/Shu0T1an/clipaste-desktop/releases/latest/download/latest.json";

export async function getUpdaterStatus(): Promise<UpdaterStatus> {
  if (!isTauriRuntime()) {
    return {
      currentVersion: "0.1.0",
      endpoint: DEFAULT_UPDATER_ENDPOINT,
      lastCheckAt: null,
      available: null,
    };
  }
  return invoke<UpdaterStatus>("updater_status");
}

export async function checkForUpdates(): Promise<UpdateInfo | null> {
  if (!isTauriRuntime()) return null;
  return invoke<UpdateInfo | null>("updater_check");
}

export async function downloadAndInstallUpdate(): Promise<void> {
  if (!isTauriRuntime()) {
    throw new Error("浏览器预览模式不支持安装更新");
  }
  await invoke("updater_download_and_install");
}

/** `get_hotkey_status()` (v1.2 V-F6): never claims an unregistered shortcut. */
export interface HotkeyStatus {
  registered: string | null;
  warning: string | null;
  candidates: string[];
}

export interface HotkeyUnavailablePayload {
  message: string;
  candidates: string[];
}

export interface CopyHintPayload {
  text: string;
  durationMs: number;
}

export async function subscribeEvents(handlers: {
  onNewItem?: (item: ClipboardItem) => void;
  onUpdatedItem?: (item: ClipboardItem) => void;
  onDeletedItem?: (id: string) => void;
  onCleared?: () => void;
  onSettingsChanged?: (settings: AppSettings) => void;
  onPanelShown?: () => void;
  onPanelHidden?: () => void;
  onCopyHint?: (hint: CopyHintPayload) => void;
  onHotkeyUnavailable?: (payload: HotkeyUnavailablePayload) => void;
  onSettingsOpened?: () => void;
  onUpdateAvailable?: (info: UpdateInfo) => void;
  onUpdateProgress?: (progress: UpdateProgress) => void;
}): Promise<UnlistenFn[]> {
  if (!isTauriRuntime()) return [];
  const subs: Promise<UnlistenFn>[] = [];
  if (handlers.onNewItem) {
    const fn = handlers.onNewItem;
    subs.push(listen<ClipboardItem>("clipboard:new", (e) => fn(e.payload)));
  }
  if (handlers.onUpdatedItem) {
    const fn = handlers.onUpdatedItem;
    subs.push(listen<ClipboardItem>("clipboard:updated", (e) => fn(e.payload)));
  }
  if (handlers.onDeletedItem) {
    const fn = handlers.onDeletedItem;
    subs.push(listen<string>("clipboard:deleted", (e) => fn(e.payload)));
  }
  if (handlers.onCleared) {
    const fn = handlers.onCleared;
    subs.push(listen("clipboard:cleared", () => fn()));
  }
  if (handlers.onSettingsChanged) {
    const fn = handlers.onSettingsChanged;
    subs.push(listen<AppSettings>("settings:changed", (e) => fn(e.payload)));
  }
  if (handlers.onPanelShown) {
    const fn = handlers.onPanelShown;
    subs.push(listen("panel:shown", () => fn()));
  }
  if (handlers.onPanelHidden) {
    const fn = handlers.onPanelHidden;
    subs.push(listen("panel:hidden", () => fn()));
  }
  if (handlers.onCopyHint) {
    const fn = handlers.onCopyHint;
    subs.push(listen<CopyHintPayload>("panel:copy-hint", (e) => fn(e.payload)));
  }
  if (handlers.onHotkeyUnavailable) {
    const fn = handlers.onHotkeyUnavailable;
    subs.push(
      listen<HotkeyUnavailablePayload>("hotkey:unavailable", (e) => fn(e.payload))
    );
  }
  if (handlers.onSettingsOpened) {
    const fn = handlers.onSettingsOpened;
    subs.push(listen("settings:opened", () => fn()));
  }
  if (handlers.onUpdateAvailable) {
    const fn = handlers.onUpdateAvailable;
    subs.push(listen<UpdateInfo>("updater:available", (e) => fn(e.payload)));
  }
  if (handlers.onUpdateProgress) {
    const fn = handlers.onUpdateProgress;
    subs.push(listen<UpdateProgress>("updater:progress", (e) => fn(e.payload)));
  }
  return Promise.all(subs);
}
