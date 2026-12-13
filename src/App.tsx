import React, { useCallback, useEffect, useRef, useState } from "react";
import { Clipboard } from "lucide-react";
import {
  clearUnpinned,
  copyItem,
  deleteItem,
  getHotkeyStatus,
  getResolvedTheme,
  getSettings,
  hidePanel,
  listItems,
  openSettingsWindow,
  pasteItem,
  quitApp,
  subscribeEvents,
  toggleFavorite,
  updateSettings,
} from "./api/tauri";
import { ClipboardCard } from "./components/ClipboardCard";
import { HeaderBar } from "./components/HeaderBar";
import {
  DEFAULT_SETTINGS,
  pasteReasonHint,
  type AppSettings,
  type ClipboardItem,
  type FilterScope,
} from "./types";

function playCopyTick() {
  try {
    const Ctx = window.AudioContext || (window as unknown as { webkitAudioContext: typeof AudioContext }).webkitAudioContext;
    if (!Ctx) return;
    const ctx = new Ctx();
    const osc = ctx.createOscillator();
    const gain = ctx.createGain();
    osc.type = "sine";
    osc.frequency.setValueAtTime(680, ctx.currentTime);
    osc.frequency.exponentialRampToValueAtTime(920, ctx.currentTime + 0.045);
    gain.gain.setValueAtTime(0.055, ctx.currentTime);
    gain.gain.exponentialRampToValueAtTime(0.001, ctx.currentTime + 0.055);
    osc.connect(gain);
    gain.connect(ctx.destination);
    osc.start();
    osc.stop(ctx.currentTime + 0.06);
    setTimeout(() => ctx.close().catch(() => {}), 150);
  } catch {
    // Audio playback may be blocked or unavailable
  }
}

function matchesShortcut(e: KeyboardEvent, shortcut: string): boolean {
  const parts = shortcut.split("+").map((s) => s.trim().toLowerCase());
  const needsCtrl = parts.includes("ctrl") || parts.includes("control");
  const needsShift = parts.includes("shift");
  const needsAlt = parts.includes("alt");
  const keyToken = parts.find((p) => !["ctrl", "control", "shift", "alt"].includes(p));
  if (!keyToken) return false;
  if (e.ctrlKey !== needsCtrl || e.shiftKey !== needsShift || e.altKey !== needsAlt) return false;

  const pressed = e.key.toLowerCase() === " " ? "space" : e.key.toLowerCase();
  return pressed === keyToken || (keyToken === "del" && pressed === "delete");
}

function isModifierHeld(e: KeyboardEvent, mod: AppSettings["plainTextModifier"]): boolean {
  if (mod === "Shift") return e.shiftKey;
  if (mod === "Ctrl") return e.ctrlKey;
  return e.altKey;
}

export const App: React.FC = () => {
  const [items, setItems] = useState<ClipboardItem[]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [activeFilter, setActiveFilter] = useState<FilterScope>("all");
  const [searchQuery, setSearchQuery] = useState("");
  const [searchExpanded, setSearchExpanded] = useState(false);
  const [settings, setSettings] = useState<AppSettings>(DEFAULT_SETTINGS);
  const [notice, setNotice] = useState<string | null>(null);
  // v1.2 V-F1: indigo "copied, press Ctrl+V" hint that keeps the panel visible
  // for a moment after the clipboard was written while auto-paste is off.
  const [copyHint, setCopyHint] = useState<string | null>(null);
  // v1.2 V-F6: visible warning when no global hotkey could be registered.
  const [hotkeyWarning, setHotkeyWarning] = useState<string | null>(null);

  const trackRef = useRef<HTMLDivElement>(null);
  const searchInputRef = useRef<HTMLInputElement>(null);
  const noticeTimerRef = useRef<number | null>(null);
  const settingsRef = useRef(settings);
  settingsRef.current = settings;

  const showNotice = useCallback((msg: string) => {
    setNotice(msg);
    if (noticeTimerRef.current) {
      window.clearTimeout(noticeTimerRef.current);
    }
    noticeTimerRef.current = window.setTimeout(() => setNotice(null), 2400);
  }, []);

  // Apply resolved theme & accent CSS tokens to root document
  useEffect(() => {
    document.documentElement.style.setProperty("--accent", settings.accentColor);
    if (settings.theme === "system") {
      getResolvedTheme()
        .then((t) => {
          document.documentElement.dataset.theme = t;
        })
        .catch(() => {
          document.documentElement.dataset.theme = "light";
        });
    } else {
      document.documentElement.dataset.theme = settings.theme;
    }
  }, [settings.theme, settings.accentColor]);

  const reloadItems = useCallback(
    async (filter = activeFilter, search = searchQuery, selectFirst = false) => {
      try {
        const rows = await listItems({ filter, search });
        setItems(rows);
        setSelectedId((prev) => {
          if (!selectFirst && prev && rows.some((r) => r.id === prev)) return prev;
          return rows[0]?.id ?? null;
        });
      } catch (err) {
        console.error("listItems failed:", err);
      }
    },
    [activeFilter, searchQuery]
  );

  // Initial load
  useEffect(() => {
    getSettings().then(setSettings).catch(console.error);
    getHotkeyStatus()
      .then((status) => setHotkeyWarning(status.warning))
      .catch(console.error);
  }, []);

  // Reload whenever filter or search changes
  useEffect(() => {
    reloadItems(activeFilter, searchQuery);
  }, [activeFilter, searchQuery, reloadItems]);

  // Subscribe to real-time Rust backend events
  useEffect(() => {
    let active = true;
    let unlisteners: Array<() => void> = [];

    subscribeEvents({
      onNewItem: () => {
        if (!active) return;
        if (settingsRef.current.copySound) {
          playCopyTick();
        }
        reloadItems(activeFilter, searchQuery, true);
      },
      onUpdatedItem: () => {
        if (active) reloadItems();
      },
      onDeletedItem: () => {
        if (active) reloadItems();
      },
      onCleared: () => {
        if (active) reloadItems();
      },
      onSettingsChanged: (next) => {
        if (!active) return;
        setSettings(next);
        // v1.2 V-F6 self-heal: a self-healed shortcut arrives as
        // `settings:changed`, but the warning is only cleared by the real
        // registration status, so re-read it instead of trusting the value.
        getHotkeyStatus()
          .then((status) => {
            if (active) setHotkeyWarning(status.warning);
          })
          .catch(() => undefined);
      },
      onPanelHidden: () => {
        if (active) setCopyHint(null);
      },
      onHotkeyUnavailable: (payload) => {
        if (active) setHotkeyWarning(payload.message);
      },
      onCopyHint: (hint) => {
        if (active) setCopyHint(hint.text);
      },
      onPanelShown: () => {
        if (!active) return;
        setCopyHint(null);
        const s = settingsRef.current;
        if (s.clearSearchOnOpen) {
          setSearchQuery("");
          setSearchExpanded(false);
          reloadItems(activeFilter, "", s.autoFocusFirstOnOpen);
        } else {
          reloadItems(activeFilter, searchQuery, s.autoFocusFirstOnOpen);
        }
        if (trackRef.current) {
          trackRef.current.scrollTo({ left: 0, behavior: "auto" });
        }
      },
    }).then((fns) => {
      if (active) {
        unlisteners = fns;
      } else {
        fns.forEach((f) => f());
      }
    });

    return () => {
      active = false;
      unlisteners.forEach((f) => f());
    };
  }, [activeFilter, searchQuery, reloadItems]);

  const handleUpdateSettings = useCallback(
    async (patch: Partial<AppSettings>) => {
      const next: AppSettings = { ...settings, ...patch };
      setSettings(next);
      try {
        await updateSettings(next);
      } catch (err) {
        showNotice(`更新设置失败：${String(err)}`);
      }
    },
    [settings, showNotice]
  );

  const handlePaste = useCallback(
    async (id: string, plainText = false) => {
      try {
        const res = await pasteItem(id, plainText);
        if (res.reason === "autoPasteDisabled") {
          // v1.2 V-F1: the indigo copy hint (panel:copy-hint) is the feedback
          // here, a second toast would stack two messages.
        } else if (res.message) {
          showNotice(res.message);
        } else if (res.reason) {
          showNotice(pasteReasonHint(res.reason));
        }
      } catch (err) {
        showNotice(`粘贴失败：${String(err)}`);
      }
    },
    [showNotice]
  );

  const handleCopyOnly = useCallback(
    async (id: string) => {
      try {
        await copyItem(id);
        showNotice("已复制到剪贴板");
      } catch (err) {
        showNotice(`复制失败：${String(err)}`);
      }
    },
    [showNotice]
  );

  const handleToggleFavorite = useCallback(
    async (id: string) => {
      try {
        await toggleFavorite(id);
        await reloadItems();
      } catch (err) {
        console.error("toggleFavorite failed:", err);
      }
    },
    [reloadItems]
  );

  const handleDelete = useCallback(
    async (id: string) => {
      try {
        await deleteItem(id);
        await reloadItems();
      } catch (err) {
        console.error("deleteItem failed:", err);
      }
    },
    [reloadItems]
  );

  const handleClearUnpinned = useCallback(async () => {
    try {
      const count = await clearUnpinned();
      showNotice(`已清理 ${count} 条未收藏记录`);
    } catch (err) {
      showNotice(`清理失败：${String(err)}`);
    }
  }, [showNotice]);

  // Keep selected card scrolled cleanly into view
  useEffect(() => {
    if (!selectedId || !trackRef.current) return;
    const cardEl = trackRef.current.querySelector<HTMLElement>(
      `[data-card-id="${CSS.escape(selectedId)}"]`
    );
    cardEl?.scrollIntoView({ behavior: "smooth", inline: "nearest", block: "nearest" });
  }, [selectedId]);

  // Global panel keyboard navigation & shortcuts
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const isSearchFocused = document.activeElement === searchInputRef.current;

      // Ctrl+, -> open Settings window
      if ((e.ctrlKey || e.metaKey) && e.key === ",") {
        e.preventDefault();
        openSettingsWindow();
        return;
      }

      // Ctrl+F -> focus search
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "f") {
        e.preventDefault();
        setSearchExpanded(true);
        setTimeout(() => searchInputRef.current?.focus(), 10);
        return;
      }

      // Custom panel shortcuts: Toggle favorite & Clear history
      if (selectedId && matchesShortcut(e, settings.shortcutToggleFavorite)) {
        e.preventDefault();
        handleToggleFavorite(selectedId);
        return;
      }
      if (matchesShortcut(e, settings.shortcutClearHistory)) {
        e.preventDefault();
        handleClearUnpinned();
        return;
      }

      // Alt+1..9 (or Ctrl+1..9) -> quick paste visible item #1..#9
      const wantsAlt = settings.quickPasteModifier === "Alt";
      const modifierMatched = wantsAlt ? e.altKey && !e.ctrlKey : e.ctrlKey && !e.altKey;
      if (modifierMatched && e.key >= "1" && e.key <= "9") {
        const idx = Number(e.key) - 1;
        if (items[idx]) {
          e.preventDefault();
          handlePaste(items[idx].id, isModifierHeld(e, settings.plainTextModifier));
        }
        return;
      }

      if (e.key === "Escape") {
        e.preventDefault();
        if (searchQuery) {
          setSearchQuery("");
          setSearchExpanded(false);
          searchInputRef.current?.blur();
        } else {
          hidePanel(true);
        }
        return;
      }

      if (e.key === "ArrowRight") {
        if (isSearchFocused && searchQuery.length > 0) return;
        e.preventDefault();
        if (items.length === 0) return;
        const idx = items.findIndex((x) => x.id === selectedId);
        const nextIdx = idx < 0 ? 0 : Math.min(items.length - 1, idx + 1);
        setSelectedId(items[nextIdx].id);
        return;
      }

      if (e.key === "ArrowLeft") {
        if (isSearchFocused && searchQuery.length > 0) return;
        e.preventDefault();
        if (items.length === 0) return;
        const idx = items.findIndex((x) => x.id === selectedId);
        const nextIdx = idx <= 0 ? 0 : idx - 1;
        setSelectedId(items[nextIdx].id);
        return;
      }

      if (e.key === "Enter") {
        if (selectedId) {
          e.preventDefault();
          handlePaste(selectedId, isModifierHeld(e, settings.plainTextModifier));
        }
        return;
      }

      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "c" && !isSearchFocused) {
        if (selectedId) {
          e.preventDefault();
          handleCopyOnly(selectedId);
        }
        return;
      }

      if (e.key === "Delete" && !isSearchFocused) {
        if (settings.requireCtrlToDelete && !e.ctrlKey) return;
        if (selectedId) {
          e.preventDefault();
          handleDelete(selectedId);
        }
        return;
      }

      // Type-to-search: printable single character starts search immediately
      if (
        !isSearchFocused &&
        !e.ctrlKey &&
        !e.altKey &&
        !e.metaKey &&
        e.key.length === 1 &&
        e.key !== " "
      ) {
        setSearchExpanded(true);
        setSearchQuery((prev) => prev + e.key);
        setTimeout(() => searchInputRef.current?.focus(), 0);
      }
    };

    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    items,
    selectedId,
    searchQuery,
    settings,
    handlePaste,
    handleCopyOnly,
    handleToggleFavorite,
    handleClearUnpinned,
    handleDelete,
  ]);

  // v1.2 V-F1: while the hint is visible, any key/Esc/click dismisses it at
  // once (the backend key watcher covers keys that go to the target app).
  useEffect(() => {
    if (!copyHint) return;
    const dismiss = () => {
      setCopyHint(null);
      void hidePanel(true);
    };
    const onKeyDown = () => dismiss();
    const onPointerDown = () => dismiss();
    window.addEventListener("keydown", onKeyDown, true);
    window.addEventListener("pointerdown", onPointerDown, true);
    return () => {
      window.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("pointerdown", onPointerDown, true);
    };
  }, [copyHint]);

  // Map vertical mouse wheel to smooth horizontal card scrolling
  const handleWheel = useCallback((e: React.WheelEvent<HTMLDivElement>) => {
    const el = trackRef.current;
    if (!el) return;
    if (Math.abs(e.deltaY) > Math.abs(e.deltaX)) {
      el.scrollLeft += e.deltaY;
    }
  }, []);

  return (
    <div className="clipaste-panel">
      <HeaderBar
        activeFilter={activeFilter}
        onFilterChange={setActiveFilter}
        searchQuery={searchQuery}
        onSearchChange={setSearchQuery}
        searchExpanded={searchExpanded}
        onSearchExpandedChange={setSearchExpanded}
        searchInputRef={searchInputRef}
        settings={settings}
        onUpdateSettings={handleUpdateSettings}
        onOpenSettings={() => openSettingsWindow()}
        onClearUnpinned={handleClearUnpinned}
        onQuit={() => quitApp()}
      />

      {settings.isPaused && (
        <button
          type="button"
          className="paused-banner"
          onClick={() => handleUpdateSettings({ isPaused: false })}
        >
          剪贴板监听已暂停，点击恢复监听
        </button>
      )}

      {notice && (
        <div className="panel-notice" role="status">
          {notice}
        </div>
      )}

      {copyHint && (
        <div className="panel-copy-hint" role="status">
          {copyHint}
        </div>
      )}

      {hotkeyWarning && (
        <button
          type="button"
          className="panel-hotkey-warning"
          role="alert"
          title="点击打开设置，换一个组合键"
          onClick={() => void openSettingsWindow()}
        >
          {hotkeyWarning}
        </button>
      )}

      <main className="card-track" ref={trackRef} onWheel={handleWheel}>
        {items.length === 0 ? (
          <div className="empty-state">
            <Clipboard size={28} strokeWidth={1.6} />
            <div className="empty-title">
              {searchQuery ? "没有匹配的剪贴板记录" : "暂无剪贴板历史"}
            </div>
            <div className="empty-subtitle">
              {searchQuery
                ? "试试更换关键词或切换顶部分类筛选"
                : settings.hotkey
                  ? `在任意应用中复制文本、链接、图片或文件，按 ${settings.hotkey} 随时呼出`
                  : "在任意应用中复制文本、链接、图片或文件，用托盘图标随时呼出"}
            </div>
          </div>
        ) : (
          items.map((item, idx) => (
            <ClipboardCard
              key={item.id}
              item={item}
              index={idx}
              selected={item.id === selectedId}
              searchQuery={searchQuery}
              quickPasteModifier={settings.quickPasteModifier}
              singleClickPaste={settings.singleClickPaste}
              onSelect={setSelectedId}
              onPaste={handlePaste}
              onCopyOnly={handleCopyOnly}
              onToggleFavorite={handleToggleFavorite}
              onDelete={handleDelete}
            />
          ))
        )}
      </main>
    </div>
  );
};
