import React, { useEffect, useRef, useState } from "react";
import {
  Code2,
  FileText,
  Folder,
  Image as ImageIcon,
  Inbox,
  Link2,
  Moon,
  MoreHorizontal,
  Pause,
  Pin,
  Play,
  Power,
  Search,
  Settings,
  Star,
  Sun,
  Trash2,
  X,
} from "lucide-react";
import { ACCENT_PRESETS, type AppSettings, type FilterScope } from "../types";

interface HeaderBarProps {
  activeFilter: FilterScope;
  onFilterChange: (filter: FilterScope) => void;
  searchQuery: string;
  onSearchChange: (q: string) => void;
  searchExpanded: boolean;
  onSearchExpandedChange: (expanded: boolean) => void;
  searchInputRef: React.RefObject<HTMLInputElement | null>;
  settings: AppSettings;
  onUpdateSettings: (patch: Partial<AppSettings>) => void;
  onOpenSettings: () => void;
  onClearUnpinned: () => void;
  onQuit: () => void;
}

const FILTER_TABS: ReadonlyArray<{
  id: FilterScope;
  label: string;
  icon: React.ComponentType<{ size?: number; strokeWidth?: number }>;
  dividerBefore?: boolean;
  smart?: boolean;
}> = [
  { id: "all", label: "全部", icon: Inbox },
  { id: "favorites", label: "收藏", icon: Star },
  { id: "text", label: "文本", icon: FileText, dividerBefore: true, smart: true },
  { id: "link", label: "链接", icon: Link2, smart: true },
  { id: "image", label: "图片", icon: ImageIcon, smart: true },
  { id: "code", label: "代码", icon: Code2, smart: true },
  { id: "file", label: "文件", icon: Folder, smart: true },
];

export const HeaderBar: React.FC<HeaderBarProps> = ({
  activeFilter,
  onFilterChange,
  searchQuery,
  onSearchChange,
  searchExpanded,
  onSearchExpandedChange,
  searchInputRef,
  settings,
  onUpdateSettings,
  onOpenSettings,
  onClearUnpinned,
  onQuit,
}) => {
  const [menuOpen, setMenuOpen] = useState(false);
  const menuRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!menuOpen) return;
    const onPointerDown = (e: MouseEvent) => {
      if (menuRef.current && !menuRef.current.contains(e.target as Node)) {
        setMenuOpen(false);
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopImmediatePropagation();
        setMenuOpen(false);
      }
    };
    window.addEventListener("mousedown", onPointerDown);
    window.addEventListener("keydown", onKeyDown, true);
    return () => {
      window.removeEventListener("mousedown", onPointerDown);
      window.removeEventListener("keydown", onKeyDown, true);
    };
  }, [menuOpen]);

  const isExpanded = searchExpanded || searchQuery.trim().length > 0;
  const visibleTabs = FILTER_TABS.filter((t) => !t.smart || settings.showSmartFilters);

  return (
    <header className="panel-header">
      <div className="header-left">
        <button
          type="button"
          className={`icon-btn ${settings.isPinned ? "pinned" : ""}`}
          title={settings.isPinned ? "取消固定面板" : "固定面板（失焦不自动隐藏）"}
          onClick={() => onUpdateSettings({ isPinned: !settings.isPinned })}
        >
          <Pin size={15} strokeWidth={1.85} />
        </button>
      </div>

      <div className="header-center">
        <nav className="tab-strip" aria-label="剪贴板筛选">
          {visibleTabs.map((tab) => {
            const Icon = tab.icon;
            const active = activeFilter === tab.id;
            return (
              <React.Fragment key={tab.id}>
                {tab.dividerBefore && <span className="header-divider" aria-hidden="true" />}
                <button
                  type="button"
                  className={`tab-pill ${active ? "active" : ""}`}
                  onClick={() => onFilterChange(tab.id)}
                >
                  <Icon size={14} strokeWidth={1.85} />
                  <span>{tab.label}</span>
                </button>
              </React.Fragment>
            );
          })}
        </nav>

        <span className="header-divider" aria-hidden="true" />

        <div className="overflow-wrapper" ref={menuRef}>
          <button
            type="button"
            className={`icon-btn ${menuOpen ? "active-menu" : ""}`}
            title="更多选项与外观"
            onClick={() => setMenuOpen((prev) => !prev)}
          >
            <MoreHorizontal size={15} strokeWidth={2} />
          </button>

          {menuOpen && (
            <div className="overflow-popover" role="menu">
              <div className="popover-section">
                <div className="popover-label">主题外观</div>
                <div className="popover-row">
                  <button
                    type="button"
                    className={`popover-chip ${settings.theme === "light" ? "selected" : ""}`}
                    onClick={() => onUpdateSettings({ theme: "light" })}
                  >
                    <Sun size={13} />
                    <span>浅色</span>
                  </button>
                  <button
                    type="button"
                    className={`popover-chip ${settings.theme === "dark" ? "selected" : ""}`}
                    onClick={() => onUpdateSettings({ theme: "dark" })}
                  >
                    <Moon size={13} />
                    <span>深色</span>
                  </button>
                </div>
              </div>

              <div className="popover-section">
                <div className="popover-label">强调色</div>
                <div className="accent-grid">
                  {ACCENT_PRESETS.map((preset) => (
                    <button
                      key={preset.hex}
                      type="button"
                      title={preset.name}
                      className={`accent-swatch ${
                        settings.accentColor.toLowerCase() === preset.hex.toLowerCase()
                          ? "active"
                          : ""
                      }`}
                      style={{ backgroundColor: preset.hex }}
                      onClick={() => onUpdateSettings({ accentColor: preset.hex })}
                    />
                  ))}
                </div>
              </div>

              <div className="popover-divider" />

              <button
                type="button"
                className="popover-action"
                onClick={() => {
                  setMenuOpen(false);
                  onOpenSettings();
                }}
              >
                <Settings size={14} />
                <span>偏好设置… (Ctrl+,)</span>
              </button>

              <button
                type="button"
                className="popover-action"
                onClick={() => {
                  onUpdateSettings({ isPaused: !settings.isPaused });
                  setMenuOpen(false);
                }}
              >
                {settings.isPaused ? <Play size={14} /> : <Pause size={14} />}
                <span>{settings.isPaused ? "恢复剪贴板监听" : "暂停剪贴板监听"}</span>
              </button>

              <button
                type="button"
                className="popover-action danger"
                onClick={() => {
                  onClearUnpinned();
                  setMenuOpen(false);
                }}
              >
                <Trash2 size={14} />
                <span>清空未收藏历史</span>
              </button>

              <button
                type="button"
                className="popover-action"
                onClick={() => {
                  setMenuOpen(false);
                  onQuit();
                }}
              >
                <Power size={14} />
                <span>退出 Clipaste</span>
              </button>
            </div>
          )}
        </div>

        <div className={`search-pill ${isExpanded ? "expanded" : ""}`}>
          <button
            type="button"
            className="search-trigger"
            title="搜索历史 (Ctrl+F)"
            onClick={() => {
              onSearchExpandedChange(true);
              setTimeout(() => searchInputRef.current?.focus(), 10);
            }}
          >
            <Search size={13} strokeWidth={2} />
          </button>
          <input
            ref={searchInputRef}
            type="text"
            className="search-input"
            value={searchQuery}
            placeholder="搜索历史…"
            onFocus={() => onSearchExpandedChange(true)}
            onBlur={() => {
              if (!searchQuery.trim()) {
                onSearchExpandedChange(false);
              }
            }}
            onChange={(e) => onSearchChange(e.target.value)}
          />
          {searchQuery.length > 0 && (
            <button
              type="button"
              className="search-clear"
              title="清除搜索"
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => {
                onSearchChange("");
                searchInputRef.current?.focus();
              }}
            >
              <X size={12} strokeWidth={2.2} />
            </button>
          )}
        </div>

        <button
          type="button"
          className="icon-btn"
          title="打开设置 (Ctrl+,)"
          onClick={onOpenSettings}
        >
          <Settings size={14} strokeWidth={1.85} />
        </button>
      </div>

      <div className="header-right">
        {settings.isPaused && (
          <span className="paused-badge" title="监听已暂停">
            已暂停
          </span>
        )}
      </div>
    </header>
  );
};
