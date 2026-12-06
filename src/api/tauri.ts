import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { AppSettings, ClipboardItem, FilterScope, PasteResult } from "../types";

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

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

export async function pasteItem(id: string): Promise<PasteResult> {
  if (!isTauriRuntime()) {
    return { pasted: false, copied: true, message: "浏览器预览模式" };
  }
  return invoke<PasteResult>("paste_item", { id });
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
  if (!isTauriRuntime()) return 0;
  return invoke<number>("clear_unpinned");
}

export async function getSettings(): Promise<AppSettings> {
  if (!isTauriRuntime()) {
    return {
      theme: "light",
      accentColor: "#4D80E8",
      isPinned: false,
      isPaused: false,
      hotkey: "Ctrl+Shift+V",
      quickPasteModifier: "Alt",
    };
  }
  return invoke<AppSettings>("get_settings");
}

export async function updateSettings(settings: AppSettings): Promise<AppSettings> {
  if (!isTauriRuntime()) return settings;
  return invoke<AppSettings>("update_settings", { settings });
}

export async function hidePanel(force = false): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke("hide_panel", { force });
}

export async function quitApp(): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke("quit_app");
}

export async function subscribeEvents(handlers: {
  onNewItem: (item: ClipboardItem) => void;
  onUpdatedItem: (item: ClipboardItem) => void;
  onDeletedItem: (id: string) => void;
  onCleared: () => void;
  onSettingsChanged: (settings: AppSettings) => void;
  onPanelShown: () => void;
}): Promise<UnlistenFn[]> {
  if (!isTauriRuntime()) return [];
  return Promise.all([
    listen<ClipboardItem>("clipboard:new", (e) => handlers.onNewItem(e.payload)),
    listen<ClipboardItem>("clipboard:updated", (e) => handlers.onUpdatedItem(e.payload)),
    listen<string>("clipboard:deleted", (e) => handlers.onDeletedItem(e.payload)),
    listen("clipboard:cleared", () => handlers.onCleared()),
    listen<AppSettings>("settings:changed", (e) => handlers.onSettingsChanged(e.payload)),
    listen("panel:shown", () => handlers.onPanelShown()),
  ]);
}
