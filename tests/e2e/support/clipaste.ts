import type { Page } from '@playwright/test';
import type { TauriMock } from 'qa-toolkit/playwright/fixtures';

/**
 * Shared fixtures for the Clipaste browser specs.
 *
 * Everything here goes through the qa-toolkit `tauriMock` fixture: the real
 * `invoke()` from `@tauri-apps/api/core` resolves against `window.__TAURI_MOCK__`,
 * so the specs exercise the shipping frontend without a Rust backend.
 */

export interface MockSettings {
  theme: 'system' | 'light' | 'dark';
  accentColor: string;
  isPinned: boolean;
  isPaused: boolean;
  hotkey: string;
  quickPasteModifier: 'Alt' | 'Ctrl';
  plainTextModifier: 'Shift' | 'Ctrl' | 'Alt';
  launchAtLogin: boolean;
  hideTrayIcon: boolean;
  language: 'zh-CN' | 'en-US';
  copySound: boolean;
  singleClickPaste: boolean;
  retentionPeriod: '1d' | '3d' | '1w' | '1m' | '6m' | '1y' | 'unlimited';
  maxHistoryCount: number;
  shortcutToggleFavorite: string;
  shortcutClearHistory: string;
  ignoredApps: Array<{ name: string; exePath: string }>;
  autoPasteOnActivate: boolean;
  moveToTopAfterPaste: boolean;
  clearSearchOnOpen: boolean;
  autoFocusFirstOnOpen: boolean;
  requireCtrlToDelete: boolean;
  defaultPasteFormat: 'original' | 'plain';
  showSmartFilters: boolean;
}

/** Mirrors DEFAULT_SETTINGS in src/types.ts. */
export const DEFAULT_SETTINGS: MockSettings = {
  theme: 'light',
  accentColor: '#4D80E8',
  isPinned: false,
  isPaused: false,
  hotkey: 'Ctrl+Shift+V',
  quickPasteModifier: 'Alt',
  plainTextModifier: 'Shift',
  launchAtLogin: false,
  hideTrayIcon: false,
  language: 'zh-CN',
  copySound: true,
  singleClickPaste: false,
  retentionPeriod: '1m',
  maxHistoryCount: 500,
  shortcutToggleFavorite: 'Ctrl+D',
  shortcutClearHistory: 'Ctrl+Shift+Delete',
  ignoredApps: [],
  autoPasteOnActivate: true,
  moveToTopAfterPaste: true,
  clearSearchOnOpen: false,
  autoFocusFirstOnOpen: true,
  requireCtrlToDelete: false,
  defaultPasteFormat: 'original',
  showSmartFilters: true,
};

export const STORAGE_STATS = {
  totalCount: 248,
  favoriteCount: 16,
  attachmentBytes: 18_400_000,
  dataDir: '%LOCALAPPDATA%\\Clipaste\\',
};

export interface MockClipboardItem {
  id: string;
  contentHash: string;
  contentType: 'text' | 'link' | 'image' | 'code' | 'color' | 'file';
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

const BASE_TIME = 1_700_000_000_000;

function item(partial: Partial<MockClipboardItem> & Pick<MockClipboardItem, 'id' | 'contentType' | 'textPreview' | 'sourceAppName'>): MockClipboardItem {
  return {
    contentHash: `hash-${partial.id}`,
    plainText: null,
    imageFile: null,
    imageWidth: null,
    imageHeight: null,
    imageByteCount: null,
    filePaths: [],
    sourceExePath: null,
    sourceIconFile: null,
    dominantColorHex: null,
    isFavorite: false,
    createdAt: BASE_TIME,
    updatedAt: BASE_TIME,
    ...partial,
  };
}

/** Three different content types: text, link and image. */
export const TEXT_ITEM = item({
  id: 'item-text',
  contentType: 'text',
  plainText: 'Clipaste keeps the last 500 clipboard entries.',
  textPreview: 'Clipaste keeps the last 500 clipboard entries.',
  sourceAppName: '记事本',
  dominantColorHex: '#525866',
});

export const LINK_ITEM = item({
  id: 'item-link',
  contentType: 'link',
  plainText: 'https://github.com/Shu0T1an/clipaste-desktop',
  textPreview: 'https://github.com/Shu0T1an/clipaste-desktop',
  sourceAppName: 'Chrome',
  dominantColorHex: '#F5B90A',
});

export const IMAGE_ITEM = item({
  id: 'item-image',
  contentType: 'image',
  plainText: null,
  textPreview: '图片 1024×768',
  imageFile: 'screenshot-1.png',
  imageWidth: 1024,
  imageHeight: 768,
  imageByteCount: 189_938,
  sourceAppName: '截图工具',
  dominantColorHex: '#8FB3F8',
});

export const HISTORY_ITEMS: MockClipboardItem[] = [TEXT_ITEM, LINK_ITEM, IMAGE_ITEM];

/**
 * The real Tauri runtime injects `__TAURI_EVENT_PLUGIN_INTERNALS__`; the mock
 * does not, and `unlisten()` touches it. Installing a no-op keeps React
 * StrictMode's mount/unmount cycle free of unhandled rejections.
 */
export async function installEventPluginInternals(page: Page): Promise<void> {
  await page.addInitScript(() => {
    const target = window as unknown as Record<string, unknown>;
    target.__TAURI_EVENT_PLUGIN_INTERNALS__ = {
      registerListener: () => 1,
      unregisterListener: () => undefined,
    };
  });
}

export interface BackendOptions {
  settings?: Partial<MockSettings>;
  items?: MockClipboardItem[];
  /** Value returned by `get_resolved_theme`. */
  resolvedTheme?: 'light' | 'dark';
}

/**
 * Registers every command the Clipaste frontend invokes on boot.
 *
 * Real command names (see src/api/tauri.ts):
 *   get_settings, get_resolved_theme, list_items, get_storage_stats,
 *   update_settings, paste_item, copy_item, toggle_favorite, delete_item,
 *   clear_unpinned, pick_ignored_app, open_data_dir, open_settings,
 *   hide_panel, hide_current_window, quit_app
 * Plus the Tauri event plugin bridge: plugin:event|listen / plugin:event|unlisten.
 */
export async function mockBackend(
  page: Page,
  tauriMock: TauriMock,
  options: BackendOptions = {},
): Promise<{ settings: MockSettings; items: MockClipboardItem[] }> {
  const settings: MockSettings = { ...DEFAULT_SETTINGS, ...options.settings };
  const items = options.items ?? HISTORY_ITEMS;

  await installEventPluginInternals(page);

  await tauriMock.mockCommand('get_settings', settings);
  await tauriMock.mockCommand('get_resolved_theme', options.resolvedTheme ?? 'light');
  await tauriMock.mockCommand('list_items', items);
  await tauriMock.mockCommand('get_storage_stats', STORAGE_STATS);
  await tauriMock.mockCommand('update_settings', settings);
  await tauriMock.mockCommand('toggle_favorite', null);
  await tauriMock.mockCommand('paste_item', { pasted: true, copied: false, message: null });
  await tauriMock.mockCommand('copy_item', true);
  await tauriMock.mockCommand('delete_item', true);
  await tauriMock.mockCommand('clear_unpinned', 0);
  await tauriMock.mockCommand('pick_ignored_app', null);
  await tauriMock.mockCommand('open_data_dir', null);
  await tauriMock.mockCommand('open_settings', null);
  await tauriMock.mockCommand('hide_panel', null);
  await tauriMock.mockCommand('hide_current_window', null);
  await tauriMock.mockCommand('quit_app', null);
  await tauriMock.mockCommand('plugin:event|listen', 1);
  await tauriMock.mockCommand('plugin:event|unlisten', null);

  return { settings, items };
}
