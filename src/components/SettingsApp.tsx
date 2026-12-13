import React, { useCallback, useEffect, useRef, useState } from "react";
import {
  Ban,
  Check,
  ChevronsUpDown,
  Download,
  FolderOpen,
  Info,
  Keyboard,
  Minus,
  PanelLeft,
  Plus,
  RefreshCw,
  RotateCcw,
  Settings,
  Shield,
  SlidersHorizontal,
  Trash2,
  X,
} from "lucide-react";
import {
  checkForUpdates,
  clearUnpinned,
  downloadAndInstallUpdate,
  getHotkeyStatus,
  getResolvedTheme,
  getSettings,
  getStorageStats,
  getUpdaterStatus,
  hideCurrentWindow,
  minimizeCurrentWindow,
  openDataDir,
  pickIgnoredApp,
  subscribeEvents,
  updateSettings,
  type UpdateInfo,
  type UpdaterStatus,
} from "../api/tauri";
import {
  ACCENT_PRESETS,
  DEFAULT_SETTINGS,
  type AppSettings,
  type StorageStats,
} from "../types";

type SettingsTab = "general" | "shortcuts" | "ignored" | "advanced" | "about";

interface SelectOption<T extends string | number> {
  value: T;
  label: string;
}

function CleanSelect<T extends string | number>({
  value,
  options,
  onChange,
}: {
  value: T;
  options: ReadonlyArray<SelectOption<T>>;
  onChange: (val: T) => void;
}) {
  const [open, setOpen] = useState(false);
  const wrapRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const close = (e: MouseEvent) => {
      if (wrapRef.current && !wrapRef.current.contains(e.target as Node)) {
        setOpen(false);
      }
    };
    window.addEventListener("mousedown", close);
    return () => window.removeEventListener("mousedown", close);
  }, [open]);

  const currentLabel = options.find((o) => o.value === value)?.label ?? String(value);

  return (
    <div className="custom-select" ref={wrapRef}>
      <button type="button" className="select-btn" onClick={() => setOpen((p) => !p)}>
        <span>{currentLabel}</span>
        <span className="select-caret-pill">
          <ChevronsUpDown size={11} strokeWidth={2.2} />
        </span>
      </button>
      {open && (
        <div className="select-menu" role="listbox">
          {options.map((opt) => (
            <button
              key={String(opt.value)}
              type="button"
              className={`select-opt ${opt.value === value ? "active" : ""}`}
              onClick={() => {
                setOpen(false);
                if (opt.value !== value) onChange(opt.value);
              }}
            >
              <span>{opt.label}</span>
              {opt.value === value && <Check size={12} strokeWidth={2.4} />}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

function ToggleSwitch({
  checked,
  onChange,
  label,
}: {
  checked: boolean;
  onChange: (next: boolean) => void;
  label: string;
}) {
  return (
    <button
      type="button"
      className="toggle-switch"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      onClick={() => onChange(!checked)}
    >
      <span className="toggle-thumb" />
    </button>
  );
}

function ShortcutRecorder({
  value,
  defaultValue,
  forbidWin,
  onChange,
}: {
  value: string;
  defaultValue: string;
  forbidWin?: boolean;
  onChange: (next: string) => void;
}) {
  const [recording, setRecording] = useState(false);

  useEffect(() => {
    if (!recording) return;
    const onKeyDown = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopPropagation();

      if (e.key === "Escape") {
        setRecording(false);
        return;
      }
      if (["Control", "Shift", "Alt", "Meta"].includes(e.key)) {
        return;
      }

      if (forbidWin && e.metaKey) {
        return;
      }

      const parts: string[] = [];
      if (e.ctrlKey) parts.push("Ctrl");
      if (e.shiftKey) parts.push("Shift");
      if (e.altKey) parts.push("Alt");
      if (parts.length === 0) return;

      let keyName = e.key;
      if (keyName === " ") keyName = "Space";
      else if (keyName.length === 1) keyName = keyName.toUpperCase();
      parts.push(keyName);

      setRecording(false);
      onChange(parts.join("+"));
    };

    const onBlur = () => setRecording(false);
    window.addEventListener("keydown", onKeyDown, true);
    window.addEventListener("blur", onBlur);
    return () => {
      window.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("blur", onBlur);
    };
  }, [recording, forbidWin, onChange]);

  const tokens = value.split("+").filter(Boolean);

  return (
    <div className="shortcut-group">
      <button
        type="button"
        className={`shortcut-recorder ${recording ? "recording" : ""}`}
        onClick={() => setRecording(true)}
        title="点击录制新快捷键（Esc 取消）"
      >
        {recording ? (
          "请按下组合键…"
        ) : tokens.length === 0 ? (
          // v1.2 V-F6: nothing registered -> say so instead of an empty pill.
          <span className="keycap-empty">未设置</span>
        ) : (
          tokens.map((k, idx) => (
            <span key={idx} className="keycap">
              {k === "Delete" ? "Del" : k}
            </span>
          ))
        )}
      </button>
      <button
        type="button"
        className="mini-reset"
        title="恢复默认快捷键"
        disabled={value === defaultValue}
        onClick={() => onChange(defaultValue)}
      >
        <RotateCcw size={12} strokeWidth={2} />
      </button>
    </div>
  );
}

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

function formatCheckedAt(value: string | null): string {
  if (!value) return "尚未检查";
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return value;
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(
    date.getHours()
  )}:${pad(date.getMinutes())}`;
}

function notesSummary(body: string | null): string {
  if (!body) return "";
  const text = body.trim().replace(/\r\n/g, "\n");
  return text.length > 220 ? `${text.slice(0, 220)}…` : text;
}

export const SettingsApp: React.FC = () => {
  const [activeTab, setActiveTab] = useState<SettingsTab>("general");
  const [sidebarCollapsed, setSidebarCollapsed] = useState(false);
  const [settings, setSettings] = useState<AppSettings>(DEFAULT_SETTINGS);
  const [resolvedTheme, setResolvedTheme] = useState<"light" | "dark">("light");
  const [stats, setStats] = useState<StorageStats | null>(null);
  const [selectedIgnoredPath, setSelectedIgnoredPath] = useState<string | null>(null);
  const [banner, setBanner] = useState<{ text: string; error?: boolean } | null>(null);
  const [updater, setUpdater] = useState<UpdaterStatus | null>(null);
  const [updateInfo, setUpdateInfo] = useState<UpdateInfo | null>(null);
  const [updateBusy, setUpdateBusy] = useState<"checking" | "installing" | null>(null);
  const [updateProgress, setUpdateProgress] = useState<{ downloaded: number; total: number | null } | null>(
    null
  );
  const [updateMessage, setUpdateMessage] = useState<{ text: string; error?: boolean } | null>(null);
  // v1.2 V-F6: the shortcut that is really registered may differ from (or be
  // missing compared to) the persisted setting; say so instead of lying.
  const [hotkeyWarning, setHotkeyWarning] = useState<string | null>(null);

  const detailRef = useRef<HTMLElement>(null);
  const bannerTimer = useRef<number | null>(null);

  const flashBanner = useCallback((text: string, error = false) => {
    setBanner({ text, error });
    if (bannerTimer.current) window.clearTimeout(bannerTimer.current);
    bannerTimer.current = window.setTimeout(() => setBanner(null), 2800);
  }, []);

  const refreshStats = useCallback(() => {
    getStorageStats().then(setStats).catch(console.error);
  }, []);

  const refreshUpdater = useCallback(() => {
    getUpdaterStatus()
      .then((status) => {
        setUpdater(status);
        if (status.available) setUpdateInfo(status.available);
      })
      .catch(console.error);
  }, []);

  const refreshHotkeyStatus = useCallback(() => {
    getHotkeyStatus()
      .then((status) => setHotkeyWarning(status.warning))
      .catch(console.error);
  }, []);

  const syncThemeToDocument = useCallback(async (themeChoice: AppSettings["theme"], accent: string) => {
    document.documentElement.style.setProperty("--accent", accent);
    if (themeChoice === "system") {
      const resolved = await getResolvedTheme();
      setResolvedTheme(resolved);
      document.documentElement.dataset.theme = resolved;
    } else {
      setResolvedTheme(themeChoice);
      document.documentElement.dataset.theme = themeChoice;
    }
  }, []);

  useEffect(() => {
    getSettings()
      .then((s) => {
        setSettings(s);
        syncThemeToDocument(s.theme, s.accentColor);
      })
      .catch(console.error);
    refreshStats();
    refreshUpdater();
  }, [refreshStats, refreshUpdater, syncThemeToDocument]);

  // v1.2 V-F6: keep the "no usable shortcut" warning in sync with reality.
  useEffect(() => {
    refreshHotkeyStatus();
  }, [refreshHotkeyStatus, settings.hotkey]);

  useEffect(() => {
    let active = true;
    let unsubs: Array<() => void> = [];
    subscribeEvents({
      onSettingsChanged: (next) => {
        if (!active) return;
        setSettings(next);
        syncThemeToDocument(next.theme, next.accentColor);
      },
      onSettingsOpened: () => {
        if (!active) return;
        refreshStats();
      },
      onNewItem: () => {
        if (active) refreshStats();
      },
      onCleared: () => {
        if (active) refreshStats();
      },
      onUpdateAvailable: (info) => {
        if (!active) return;
        setUpdateInfo(info);
        refreshUpdater();
      },
      onUpdateProgress: (progress) => {
        if (active) setUpdateProgress({ downloaded: progress.downloaded, total: progress.total });
      },
    }).then((fns) => {
      if (active) unsubs = fns;
      else fns.forEach((f) => f());
    });
    return () => {
      active = false;
      unsubs.forEach((f) => f());
    };
  }, [refreshStats, refreshUpdater, syncThemeToDocument]);

  const applyPatch = useCallback(
    async (patch: Partial<AppSettings>) => {
      const prev = settings;
      const next: AppSettings = { ...settings, ...patch };
      setSettings(next);
      syncThemeToDocument(next.theme, next.accentColor);

      try {
        const saved = await updateSettings(next);
        setSettings(saved);
        if (patch.maxHistoryCount !== undefined || patch.retentionPeriod !== undefined) {
          refreshStats();
        }
      } catch (err) {
        setSettings(prev);
        syncThemeToDocument(prev.theme, prev.accentColor);
        flashBanner(String(err), true);
      }
    },
    [settings, syncThemeToDocument, refreshStats, flashBanner]
  );

  const switchTab = (tab: SettingsTab) => {
    setActiveTab(tab);
    if (detailRef.current) detailRef.current.scrollTop = 0;
    if (tab === "advanced") refreshStats();
  };

  const handleClearUnpinned = async () => {
    try {
      const count = await clearUnpinned();
      refreshStats();
      flashBanner(`已清理 ${count} 条未收藏记录`);
    } catch (err) {
      flashBanner(`清理失败：${String(err)}`, true);
    }
  };

  const handleAddIgnored = async () => {
    const app = await pickIgnoredApp();
    if (!app) return;
    if (
      settings.ignoredApps.some(
        (a) => a.exePath.toLowerCase() === app.exePath.toLowerCase()
      )
    ) {
      flashBanner(`${app.name} 已在忽略列表中`);
      return;
    }
    await applyPatch({ ignoredApps: [...settings.ignoredApps, app] });
    setSelectedIgnoredPath(app.exePath);
  };

  const handleRemoveIgnored = async () => {
    if (!selectedIgnoredPath) return;
    await applyPatch({
      ignoredApps: settings.ignoredApps.filter((a) => a.exePath !== selectedIgnoredPath),
    });
    setSelectedIgnoredPath(null);
  };

  const handleCheckUpdates = async () => {
    if (updateBusy) return;
    setUpdateBusy("checking");
    setUpdateMessage(null);
    try {
      const info = await checkForUpdates();
      setUpdateInfo(info);
      refreshUpdater();
      setUpdateMessage(
        info ? { text: `发现新版本 v${info.version}` } : { text: "当前已是最新版本" }
      );
    } catch (err) {
      setUpdateMessage({ text: String(err), error: true });
      refreshUpdater();
    } finally {
      setUpdateBusy(null);
    }
  };

  const handleInstallUpdate = async () => {
    // Installing is only possible for a version that was actually detected.
    if (!updateInfo || updateBusy) return;
    setUpdateBusy("installing");
    setUpdateProgress({ downloaded: 0, total: null });
    setUpdateMessage({ text: `正在下载 v${updateInfo.version}…` });
    try {
      await downloadAndInstallUpdate();
      setUpdateMessage({ text: "下载完成，正在启动安装程序…" });
    } catch (err) {
      setUpdateMessage({ text: String(err), error: true });
      setUpdateBusy(null);
      setUpdateProgress(null);
    }
  };

  const currentVersion = updater?.currentVersion ?? "0.1.0";
  const downloadPercent =
    updateProgress?.total && updateProgress.total > 0
      ? Math.min(100, Math.round((updateProgress.downloaded / updateProgress.total) * 100))
      : null;
  const updateNotes = updateInfo ? notesSummary(updateInfo.body) : "";

  const navItems: Array<{
    id: SettingsTab;
    label: string;
    icon: React.ComponentType<{ size?: number; strokeWidth?: number }>;
  }> = [
    { id: "general", label: "通用", icon: Settings },
    { id: "shortcuts", label: "快捷键", icon: Keyboard },
    { id: "ignored", label: "忽略应用", icon: Ban },
    { id: "advanced", label: "高级与存储", icon: SlidersHorizontal },
    { id: "about", label: "关于", icon: Info },
  ];

  return (
    <div className="settings-root" data-resolved-theme={resolvedTheme}>
      {/* Draggable Top Chrome */}
      <header className="settings-titlebar" data-tauri-drag-region>
        <div className="settings-titlebar-left">
          <button
            type="button"
            className="chrome-icon-btn"
            title={sidebarCollapsed ? "展开侧边栏" : "收起侧边栏"}
            onClick={() => setSidebarCollapsed((c) => !c)}
          >
            <PanelLeft size={16} strokeWidth={1.8} />
          </button>
        </div>

        <div className="win-controls">
          <button
            type="button"
            className="win-ctrl-btn"
            title="最小化"
            onClick={() => minimizeCurrentWindow()}
          >
            <Minus size={13} strokeWidth={1.6} />
          </button>
          <button
            type="button"
            className="win-ctrl-btn close"
            title="关闭设置"
            onClick={() => hideCurrentWindow()}
          >
            <X size={13} strokeWidth={1.7} />
          </button>
        </div>
      </header>

      <div className="settings-body">
        {/* Floating Rounded Sidebar */}
        <aside className={`settings-sidebar ${sidebarCollapsed ? "collapsed" : ""}`}>
          {navItems.map((item) => {
            const Icon = item.icon;
            return (
              <button
                key={item.id}
                type="button"
                className={`settings-nav-item ${activeTab === item.id ? "active" : ""}`}
                onClick={() => switchTab(item.id)}
              >
                <Icon size={15} strokeWidth={1.9} />
                <span>{item.label}</span>
              </button>
            );
          })}
        </aside>

        {/* Detail Panel */}
        <main className="settings-detail-scroll" ref={detailRef}>
          {banner && (
            <div className={`settings-status-banner ${banner.error ? "error" : ""}`} role="status">
              {banner.text}
            </div>
          )}

          {activeTab === "general" && (
            <>
              <div className="section-block">
                <h2 className="section-title">启动与语言</h2>
                <div className="section-card">
                  <div className="setting-row">
                    <span className="row-label">开机自动启动 Clipaste</span>
                    <ToggleSwitch
                      label="开机自动启动 Clipaste"
                      checked={settings.launchAtLogin}
                      onChange={(v) => applyPatch({ launchAtLogin: v })}
                    />
                  </div>
                  <div className="setting-row">
                    <span className="row-label">隐藏系统托盘图标</span>
                    <ToggleSwitch
                      label="隐藏系统托盘图标"
                      checked={settings.hideTrayIcon}
                      onChange={(v) => applyPatch({ hideTrayIcon: v })}
                    />
                  </div>
                  <div className="setting-row align-top">
                    <span className="row-label">外观</span>
                    <div className="appearance-grid">
                      {(
                        [
                          { id: "system", label: "跟随系统", cls: "thumb-system" },
                          { id: "light", label: "浅色", cls: "thumb-light" },
                          { id: "dark", label: "深色", cls: "thumb-dark" },
                        ] as const
                      ).map((opt) => (
                        <button
                          key={opt.id}
                          type="button"
                          className={`theme-option ${settings.theme === opt.id ? "active" : ""}`}
                          onClick={() => applyPatch({ theme: opt.id })}
                        >
                          <div className={`theme-thumb ${opt.cls}`}>
                            {opt.id !== "dark" && <div className="mini-win-light" />}
                            {opt.id !== "light" && <div className="mini-win-dark" />}
                          </div>
                          <span>{opt.label}</span>
                        </button>
                      ))}
                    </div>
                  </div>
                  <div className="setting-row">
                    <span className="row-label">主题颜色</span>
                    <div className="accent-row">
                      {ACCENT_PRESETS.map((preset) => {
                        const active =
                          settings.accentColor.toLowerCase() === preset.hex.toLowerCase();
                        return (
                          <button
                            key={preset.hex}
                            type="button"
                            title={preset.name}
                            className={`accent-dot ${active ? "active" : ""}`}
                            style={{ backgroundColor: preset.hex }}
                            onClick={() => applyPatch({ accentColor: preset.hex })}
                          >
                            {active ? "✓" : ""}
                          </button>
                        );
                      })}
                    </div>
                  </div>
                  <div className="setting-row">
                    <span className="row-label">界面语言</span>
                    <CleanSelect
                      value={settings.language}
                      options={[
                        { value: "zh-CN", label: "简体中文" },
                        { value: "en-US", label: "English" },
                      ]}
                      onChange={(v) => applyPatch({ language: v })}
                    />
                  </div>
                </div>
              </div>

              <div className="section-block">
                <h2 className="section-title">反馈与操作</h2>
                <div className="section-card">
                  <div className="setting-row">
                    <span className="row-label">复制提示音</span>
                    <ToggleSwitch
                      label="复制提示音"
                      checked={settings.copySound}
                      onChange={(v) => applyPatch({ copySound: v })}
                    />
                  </div>
                  <div className="setting-row">
                    <span className="row-label">单击直接粘贴</span>
                    <ToggleSwitch
                      label="单击直接粘贴"
                      checked={settings.singleClickPaste}
                      onChange={(v) => applyPatch({ singleClickPaste: v })}
                    />
                  </div>
                </div>
                <p className="section-footer">
                  系统剪贴板捕获到新内容时播放轻量提示音；开启单击直接粘贴后无需双击即可粘回原窗口。
                </p>
              </div>

              <div className="section-block">
                <h2 className="section-title">历史与数据存放数量</h2>
                <div className="section-card">
                  <div className="setting-row">
                    <span className="row-label">历史保留时长</span>
                    <CleanSelect
                      value={settings.retentionPeriod}
                      options={[
                        { value: "1d", label: "1 天" },
                        { value: "3d", label: "3 天" },
                        { value: "1w", label: "1 周" },
                        { value: "1m", label: "1 个月" },
                        { value: "6m", label: "6 个月" },
                        { value: "1y", label: "1 年" },
                        { value: "unlimited", label: "永久保留" },
                      ]}
                      onChange={(v) => applyPatch({ retentionPeriod: v })}
                    />
                  </div>
                  <div className="setting-row">
                    <div>
                      <div className="row-label">最大存放条数</div>
                      <div className="row-sub">超出上限时优先清理最久未使用的未收藏记录</div>
                    </div>
                    <CleanSelect
                      value={settings.maxHistoryCount}
                      options={[
                        { value: 100, label: "100 条" },
                        { value: 300, label: "300 条" },
                        { value: 500, label: "500 条" },
                        { value: 1000, label: "1000 条" },
                        { value: 2000, label: "2000 条" },
                        { value: 0, label: "无限制" },
                      ]}
                      onChange={(v) => applyPatch({ maxHistoryCount: Number(v) })}
                    />
                  </div>
                  <div className="setting-row">
                    <span className="row-label">清空历史记录</span>
                    <button
                      type="button"
                      className="btn-subtle btn-danger"
                      onClick={handleClearUnpinned}
                    >
                      <Trash2 size={13} />
                      <span>清空非收藏</span>
                    </button>
                  </div>
                </div>
                <p className="section-footer">
                  自动清理与手动清空均会永久保留已收藏（★）的内容，避免重要片段丢失。
                </p>
              </div>
            </>
          )}

          {activeTab === "shortcuts" && (
            <>
              <div className="section-block">
                <h2 className="section-title">全局快捷键</h2>
                <div className="section-card">
                  <div className="setting-row">
                    <div>
                      <div className="row-label">显示 / 隐藏剪贴板面板</div>
                      <div className="row-sub">不与系统 Win + V 冲突，点击右侧录制新组合键</div>
                    </div>
                    <ShortcutRecorder
                      value={settings.hotkey}
                      defaultValue={DEFAULT_SETTINGS.hotkey}
                      forbidWin
                      onChange={(v) => applyPatch({ hotkey: v })}
                    />
                  </div>
                  {hotkeyWarning && (
                    <div className="hotkey-warning" role="alert">
                      {hotkeyWarning}
                    </div>
                  )}
                </div>
              </div>

              <div className="section-block">
                <h2 className="section-title">面板内快捷键</h2>
                <div className="section-card">
                  <div className="setting-row">
                    <span className="row-label">收藏 / 取消收藏选中项</span>
                    <ShortcutRecorder
                      value={settings.shortcutToggleFavorite}
                      defaultValue={DEFAULT_SETTINGS.shortcutToggleFavorite}
                      onChange={(v) => applyPatch({ shortcutToggleFavorite: v })}
                    />
                  </div>
                  <div className="setting-row">
                    <span className="row-label">清空未收藏历史</span>
                    <ShortcutRecorder
                      value={settings.shortcutClearHistory}
                      defaultValue={DEFAULT_SETTINGS.shortcutClearHistory}
                      onChange={(v) => applyPatch({ shortcutClearHistory: v })}
                    />
                  </div>
                </div>
              </div>

              <div className="section-block">
                <h2 className="section-title">修饰键</h2>
                <div className="section-card">
                  <div className="setting-row">
                    <span className="row-label">快捷粘贴（+ 1…9）</span>
                    <CleanSelect
                      value={settings.quickPasteModifier}
                      options={[
                        { value: "Alt", label: "Alt" },
                        { value: "Ctrl", label: "Ctrl" },
                      ]}
                      onChange={(v) =>
                        applyPatch({
                          quickPasteModifier: v,
                          plainTextModifier:
                            settings.plainTextModifier === v
                              ? v === "Alt"
                                ? "Shift"
                                : "Alt"
                              : settings.plainTextModifier,
                        })
                      }
                    />
                  </div>
                  <div className="setting-row">
                    <span className="row-label">纯文本粘贴修饰键</span>
                    <CleanSelect
                      value={settings.plainTextModifier}
                      options={[
                        { value: "Shift", label: "Shift" },
                        { value: "Ctrl", label: "Ctrl" },
                        { value: "Alt", label: "Alt" },
                      ].filter((o) => o.value !== settings.quickPasteModifier)}
                      onChange={(v) =>
                        applyPatch({ plainTextModifier: v as AppSettings["plainTextModifier"] })
                      }
                    />
                  </div>
                </div>
                <p className="section-footer">
                  按住快捷粘贴修饰键与数字 1…9 可直接粘贴对应卡片；按住纯文本修饰键回车或双击时将自动去除格式。
                </p>
              </div>

              <div>
                <button
                  type="button"
                  className="btn-subtle"
                  onClick={() =>
                    applyPatch({
                      hotkey: DEFAULT_SETTINGS.hotkey,
                      shortcutToggleFavorite: DEFAULT_SETTINGS.shortcutToggleFavorite,
                      shortcutClearHistory: DEFAULT_SETTINGS.shortcutClearHistory,
                      quickPasteModifier: DEFAULT_SETTINGS.quickPasteModifier,
                      plainTextModifier: DEFAULT_SETTINGS.plainTextModifier,
                    })
                  }
                >
                  <RotateCcw size={13} />
                  <span>恢复所有快捷键为默认值</span>
                </button>
              </div>
            </>
          )}

          {activeTab === "ignored" && (
            <div className="section-block">
              <div className="section-header-row">
                <h2 className="section-title">忽略应用列表</h2>
                <div style={{ display: "flex", gap: 6 }}>
                  <button type="button" className="btn-subtle" onClick={handleAddIgnored}>
                    <Plus size={13} />
                    <span>添加应用 (.exe)</span>
                  </button>
                  <button
                    type="button"
                    className="btn-subtle"
                    disabled={!selectedIgnoredPath}
                    onClick={handleRemoveIgnored}
                  >
                    <Minus size={13} />
                    <span>移除选中</span>
                  </button>
                </div>
              </div>
              <div className="section-card">
                {settings.ignoredApps.length === 0 ? (
                  <div className="empty-ignored">
                    暂无忽略应用，点击右上角“添加应用 (.exe)”选择需要排除的程序。
                  </div>
                ) : (
                  settings.ignoredApps.map((app) => (
                    <div
                      key={app.exePath}
                      className={`setting-row selectable ${
                        selectedIgnoredPath === app.exePath ? "selected" : ""
                      }`}
                      onClick={() => setSelectedIgnoredPath(app.exePath)}
                    >
                      <div className="app-row-left">
                        <div className="app-mini-icon">
                          <Shield size={15} />
                        </div>
                        <div>
                          <div className="row-label">{app.name}</div>
                          <div className="row-sub">{app.exePath}</div>
                        </div>
                      </div>
                      <span className="row-sub">已排除</span>
                    </div>
                  ))
                )}
              </div>
              <p className="section-footer">
                来自以上应用的复制内容不会被记录到历史中；系统同时自动遵循密码管理器写入的 Windows 敏感内容排除标记。
              </p>
            </div>
          )}

          {activeTab === "advanced" && (
            <>
              <div className="section-block">
                <h2 className="section-title">粘贴与交互行为</h2>
                <div className="section-card">
                  <div className="setting-row">
                    <span className="row-label">双击 / 回车自动粘贴到原窗口</span>
                    <ToggleSwitch
                      label="双击 / 回车自动粘贴到原窗口"
                      checked={settings.autoPasteOnActivate}
                      onChange={(v) => applyPatch({ autoPasteOnActivate: v })}
                    />
                  </div>
                  <div className="setting-row">
                    <span className="row-label">粘贴后将记录移至列表最前</span>
                    <ToggleSwitch
                      label="粘贴后将记录移至列表最前"
                      checked={settings.moveToTopAfterPaste}
                      onChange={(v) => applyPatch({ moveToTopAfterPaste: v })}
                    />
                  </div>
                  <div className="setting-row">
                    <span className="row-label">打开面板时清空上次搜索</span>
                    <ToggleSwitch
                      label="打开面板时清空上次搜索"
                      checked={settings.clearSearchOnOpen}
                      onChange={(v) => applyPatch({ clearSearchOnOpen: v })}
                    />
                  </div>
                  <div className="setting-row">
                    <span className="row-label">打开面板时自动聚焦第一条记录</span>
                    <ToggleSwitch
                      label="打开面板时自动聚焦第一条记录"
                      checked={settings.autoFocusFirstOnOpen}
                      onChange={(v) => applyPatch({ autoFocusFirstOnOpen: v })}
                    />
                  </div>
                  <div className="setting-row">
                    <span className="row-label">删除记录需按 Ctrl + Delete</span>
                    <ToggleSwitch
                      label="删除记录需按 Ctrl + Delete"
                      checked={settings.requireCtrlToDelete}
                      onChange={(v) => applyPatch({ requireCtrlToDelete: v })}
                    />
                  </div>
                  <div className="setting-row">
                    <span className="row-label">默认文本粘贴格式</span>
                    <CleanSelect
                      value={settings.defaultPasteFormat}
                      options={[
                        { value: "original", label: "保持原格式" },
                        { value: "plain", label: "始终纯文本" },
                      ]}
                      onChange={(v) => applyPatch({ defaultPasteFormat: v })}
                    />
                  </div>
                </div>
              </div>

              <div className="section-block">
                <h2 className="section-title">本地数据与存储空间</h2>
                <div className="section-card">
                  <div className="setting-row">
                    <div>
                      <div className="row-label">数据库与附件目录</div>
                      <div className="row-sub">{stats?.dataDir || "%LOCALAPPDATA%\\Clipaste\\"}</div>
                    </div>
                    <button
                      type="button"
                      className="btn-subtle"
                      onClick={() => openDataDir()}
                    >
                      <FolderOpen size={13} />
                      <span>打开文件夹</span>
                    </button>
                  </div>
                  {stats?.dataDirNotice ? (
                    <div
                      className={`settings-status-banner${
                        stats.dataDirNotice.kind === "fallback" ? " error" : ""
                      }`}
                      style={{ margin: "4px 0 10px" }}
                    >
                      {stats.dataDirNotice.message}
                    </div>
                  ) : null}
                  <div className="setting-row">
                    <span className="row-label">当前已存储数据量</span>
                    <span className="row-sub" style={{ fontSize: 12.5 }}>
                      {stats
                        ? `${stats.totalCount} 条记录（收藏 ${stats.favoriteCount} 条）· 图片附件 ${formatBytes(
                            stats.attachmentBytes
                          )}`
                        : "统计中…"}
                    </span>
                  </div>
                  <div className="setting-row">
                    <span className="row-label">显示顶部分类筛选栏</span>
                    <ToggleSwitch
                      label="显示顶部分类筛选栏"
                      checked={settings.showSmartFilters}
                      onChange={(v) => applyPatch({ showSmartFilters: v })}
                    />
                  </div>
                </div>
              </div>
            </>
          )}

          {activeTab === "about" && (
            <>
              <div className="about-hero">
                <div className="about-logo">P</div>
                <div style={{ flex: 1 }}>
                  <div style={{ fontSize: 16, fontWeight: 700 }}>Clipaste</div>
                  <div className="row-sub">
                    Windows 版 · 版本 v{currentVersion} · 基于 Tauri 2 + React + Rust
                  </div>
                </div>
              </div>

              <div className="section-block">
                <h2 className="section-title">更新</h2>
                <div className="section-card">
                  <div className="setting-row">
                    <span className="row-label">当前版本</span>
                    <span className="row-sub" style={{ fontSize: 12.5 }}>
                      v{currentVersion}
                    </span>
                  </div>
                  <div className="setting-row">
                    <span className="row-label">上次检查时间</span>
                    <span className="row-sub" style={{ fontSize: 12.5 }}>
                      {formatCheckedAt(updater?.lastCheckAt ?? null)}
                    </span>
                  </div>
                  {updateInfo && (
                    <div className="setting-row align-top">
                      <div style={{ flex: 1 }}>
                        <div className="row-label">发现新版本 v{updateInfo.version}</div>
                        {updateNotes && <div className="row-sub update-notes">{updateNotes}</div>}
                      </div>
                      <button
                        type="button"
                        className="btn-subtle"
                        disabled={updateBusy !== null}
                        onClick={handleInstallUpdate}
                      >
                        <Download size={13} />
                        <span>{updateBusy === "installing" ? "安装中…" : "下载并安装"}</span>
                      </button>
                    </div>
                  )}
                  {updateProgress && (
                    <div className="setting-row">
                      <div className="update-progress">
                        <div className="update-progress-track">
                          <div
                            className="update-progress-bar"
                            style={{
                              width: downloadPercent === null ? "100%" : `${downloadPercent}%`,
                              opacity: downloadPercent === null ? 0.45 : 1,
                            }}
                          />
                        </div>
                        <span className="row-sub">
                          {downloadPercent === null ? "下载中…" : `下载中 ${downloadPercent}%`}
                        </span>
                      </div>
                    </div>
                  )}
                  {updateMessage && (
                    <div
                      className={`settings-status-banner${updateMessage.error ? " error" : ""}`}
                      style={{ margin: "4px 0 10px" }}
                    >
                      {updateMessage.text}
                    </div>
                  )}
                  <div className="setting-row">
                    <span className="row-label">手动检查更新</span>
                    <button
                      type="button"
                      className="btn-subtle"
                      disabled={updateBusy !== null}
                      onClick={handleCheckUpdates}
                    >
                      <RefreshCw size={13} />
                      <span>{updateBusy === "checking" ? "检查中…" : "检查更新"}</span>
                    </button>
                  </div>
                </div>
                <p className="section-footer">
                  更新包使用 minisign 签名校验，只有检测到新版本时才可安装；安装完成后 Clipaste
                  会自动重启（Windows 使用 NSIS passive 安装）。启动 7 秒后会静默检查一次，失败不影响使用。
                </p>
              </div>

              <div className="section-block">
                <h2 className="section-title">项目信息</h2>
                <div className="section-card">
                  <div className="setting-row">
                    <span className="row-label">开源协议</span>
                    <span className="row-sub" style={{ fontSize: 12.5 }}>
                      MIT License
                    </span>
                  </div>
                  <div className="setting-row">
                    <span className="row-label">参考原项目</span>
                    <span className="row-sub" style={{ fontSize: 12.5 }}>
                      github.com/gangz1o/Clipaste
                    </span>
                  </div>
                </div>
              </div>
            </>
          )}
        </main>
      </div>
    </div>
  );
};
