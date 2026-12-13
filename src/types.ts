export type ContentType = "text" | "link" | "image" | "code" | "color" | "file";

export type FilterScope = "all" | "favorites" | ContentType;

export interface ClipboardItem {
  id: string;
  contentHash: string;
  contentType: ContentType;
  plainText: string | null;
  textPreview: string;
  imageFile: string | null;
  imageWidth: number | null;
  imageHeight: number | null;
  imageByteCount: number | null;
  filePaths: string[];
  sourceAppName: string | null;
  sourceExePath: string | null;
  sourceIconFile: string | null;
  dominantColorHex: string | null;
  isFavorite: boolean;
  createdAt: number;
  updatedAt: number;
}

export interface IgnoredApp {
  name: string;
  exePath: string;
}

export interface AppSettings {
  theme: "system" | "light" | "dark";
  accentColor: string;
  isPinned: boolean;
  isPaused: boolean;
  hotkey: string;
  quickPasteModifier: "Alt" | "Ctrl";
  plainTextModifier: "Shift" | "Ctrl" | "Alt";
  launchAtLogin: boolean;
  hideTrayIcon: boolean;
  language: "zh-CN" | "en-US";
  copySound: boolean;
  singleClickPaste: boolean;
  retentionPeriod: "1d" | "3d" | "1w" | "1m" | "6m" | "1y" | "unlimited";
  maxHistoryCount: number; // 100 | 300 | 500 | 1000 | 2000 | 0
  shortcutToggleFavorite: string;
  shortcutClearHistory: string;
  ignoredApps: IgnoredApp[];
  autoPasteOnActivate: boolean;
  moveToTopAfterPaste: boolean;
  clearSearchOnOpen: boolean;
  autoFocusFirstOnOpen: boolean;
  requireCtrlToDelete: boolean;
  defaultPasteFormat: "original" | "plain";
  showSmartFilters: boolean;
}

export const DEFAULT_SETTINGS: AppSettings = {
  theme: "system",
  accentColor: "#4D80E8",
  isPinned: false,
  isPaused: false,
  hotkey: "Ctrl+Shift+V",
  quickPasteModifier: "Alt",
  plainTextModifier: "Shift",
  launchAtLogin: false,
  hideTrayIcon: false,
  language: "zh-CN",
  copySound: true,
  singleClickPaste: false,
  retentionPeriod: "1m",
  maxHistoryCount: 500,
  shortcutToggleFavorite: "Ctrl+D",
  shortcutClearHistory: "Ctrl+Shift+Delete",
  ignoredApps: [],
  autoPasteOnActivate: true,
  moveToTopAfterPaste: true,
  clearSearchOnOpen: false,
  autoFocusFirstOnOpen: true,
  requireCtrlToDelete: false,
  defaultPasteFormat: "original",
  showSmartFilters: true,
};

export interface DataDirNotice {
  /// "migrated" | "fallback"
  kind: "migrated" | "fallback" | string;
  message: string;
  legacyDir: string | null;
}

export interface StorageStats {
  totalCount: number;
  favoriteCount: number;
  attachmentBytes: number;
  dataDir: string;
  dataDirNotice?: DataDirNotice | null;
}

/**
 * Why an automatic paste did not happen (M0 platform contract).
 * Only ever present when `pasted === false`.
 */
export type PasteReason =
  | "unsupported"
  | "permissionDenied"
  | "secureInput"
  | "elevatedTarget"
  | "targetGone"
  | "modifiersHeld"
  | "writeFailed"
  | "autoPasteDisabled";

export interface PasteResult {
  pasted: boolean;
  copied: boolean;
  message: string | null;
  reason?: PasteReason | null;
}

/**
 * Short hint for a paste failure reason.
 *
 * Contract v1.1 adds `autoPasteDisabled`; the `default` branch keeps a future
 * backend value from breaking the UI, which is why this is a switch instead of
 * a lookup table.
 */
export function pasteReasonHint(reason: PasteReason | null | undefined): string {
  switch (reason) {
    case "unsupported":
      return "当前平台不支持自动粘贴，请手动粘贴";
    case "permissionDenied":
      return "请在系统设置中授予辅助功能权限";
    case "secureInput":
      return "系统处于安全输入状态，请手动粘贴";
    case "elevatedTarget":
      return "目标窗口权限更高，请手动粘贴";
    case "targetGone":
      return "原窗口已关闭，请手动粘贴";
    case "modifiersHeld":
      return "请松开修饰键后重试";
    case "writeFailed":
      return "写入剪贴板失败";
    case "autoPasteDisabled":
      return "自动粘贴已关闭，内容已在剪贴板";
    case null:
    case undefined:
      return "";
    default:
      // A newer backend may report a reason this build does not know yet.
      return "";
  }
}

/**
 * How well the current platform supports one capability. `kind` is always
 * present so the UI can explain why something is unavailable instead of
 * failing silently.
 */
export type PlatformSupport =
  | { kind: "full" }
  | { kind: "approx"; note: string }
  | { kind: "needsPermission"; note: string; requestHint: string }
  | { kind: "none"; note: string };

/** Mirrors Rust `CapabilitySet` from `get_platform_capabilities()`. */
export interface PlatformCapabilities {
  clipboardWatch: PlatformSupport;
  imageTypes: PlatformSupport;
  fileTypes: PlatformSupport;
  autoPaste: PlatformSupport;
  hotkey: PlatformSupport;
  autostart: PlatformSupport;
  material: PlatformSupport;
  singleInstance: PlatformSupport;
  sourceApp: PlatformSupport;
  panelAnchor: PlatformSupport;
}

export const ACCENT_PRESETS: ReadonlyArray<{ name: string; hex: string }> = [
  { name: "Purple", hex: "#7D57E8" },
  { name: "Blue", hex: "#4D80E8" },
  { name: "Indigo", hex: "#4066D6" },
  { name: "Brown", hex: "#B38752" },
  { name: "Cyan", hex: "#40BDD9" },
  { name: "Teal", hex: "#299E8F" },
  { name: "Orange", hex: "#FA871F" },
  { name: "Pink", hex: "#E85994" },
  { name: "Red", hex: "#F55C6E" },
  { name: "Gray", hex: "#8C8275" },
];
