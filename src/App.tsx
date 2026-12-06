import React, { useCallback, useEffect, useRef, useState } from "react";
import { Clipboard } from "lucide-react";
import {
  clearUnpinned,
  copyItem,
  deleteItem,
  getSettings,
  hidePanel,
  listItems,
  pasteItem,
  quitApp,
  subscribeEvents,
  toggleFavorite,
  updateSettings,
} from "./api/tauri";
import { ClipboardCard } from "./components/ClipboardCard";
import { HeaderBar } from "./components/HeaderBar";
import type { AppSettings, ClipboardItem, FilterScope } from "./types";

const DEFAULT_SETTINGS: AppSettings = {
  theme: "light",
  accentColor: "#4D80E8",
  isPinned: false,
  isPaused: false,
  hotkey: "Ctrl+Shift+V",
  quickPasteModifier: "Alt",
};

export const App: React.FC = () => {
  const [items, setItems] = useState<ClipboardItem[]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [activeFilter, setActiveFilter] = useState<FilterScope>("all");
  const [searchQuery, setSearchQuery] = useState("");
  const [searchExpanded, setSearchExpanded] = useState(false);
  const [settings, setSettings] = useState<AppSettings>(DEFAULT_SETTINGS);
  const [notice, setNotice] = useState<string | null>(null);

  const trackRef = useRef<HTMLDivElement>(null);
  const searchInputRef = useRef<HTMLInputElement>(null);
  const noticeTimerRef = useRef<number | null>(null);

  const showNotice = useCallback((msg: string) => {
    setNotice(msg);
    if (noticeTimerRef.current) {
      window.clearTimeout(noticeTimerRef.current);
    }
    noticeTimerRef.current = window.setTimeout(() => setNotice(null), 2400);
  }, []);

  // Apply theme & accent CSS tokens to root document
  useEffect(() => {
    document.documentElement.dataset.theme = settings.theme;
    document.documentElement.style.setProperty("--accent", settings.accentColor);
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
        if (active) reloadItems(activeFilter, searchQuery, true);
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
        if (active) setSettings(next);
      },
      onPanelShown: () => {
        if (!active) return;
        reloadItems(activeFilter, searchQuery, true);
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
  }, [reloadItems]);

  const handleUpdateSettings = useCallback(
    async (patch: Partial<AppSettings>) => {
      const next: AppSettings = { ...settings, ...patch };
      setSettings(next);
      try {
        await updateSettings(next);
      } catch (err) {
        console.error("updateSettings failed:", err);
      }
    },
    [settings]
  );

  const handlePaste = useCallback(
    async (id: string) => {
      try {
        const res = await pasteItem(id);
        if (res.message) {
          showNotice(res.message);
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

  // Global panel keyboard navigation & quick-paste shortcuts
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const isSearchFocused = document.activeElement === searchInputRef.current;

      // Ctrl+F -> focus search
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "f") {
        e.preventDefault();
        setSearchExpanded(true);
        setTimeout(() => searchInputRef.current?.focus(), 10);
        return;
      }

      // Alt+1..9 (or Ctrl+1..9) -> quick paste visible item #1..#9
      const wantsAlt = settings.quickPasteModifier === "Alt";
      const modifierMatched = wantsAlt
        ? e.altKey && !e.ctrlKey && !e.metaKey
        : e.ctrlKey && !e.altKey && !e.metaKey;
      if (modifierMatched && e.key >= "1" && e.key <= "9") {
        const idx = Number(e.key) - 1;
        if (items[idx]) {
          e.preventDefault();
          handlePaste(items[idx].id);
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
          handlePaste(selectedId);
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
    settings.quickPasteModifier,
    handlePaste,
    handleCopyOnly,
    handleDelete,
  ]);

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
                : `在任意应用中复制文本、链接、图片或文件，按 ${settings.hotkey} 随时呼出`}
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
