# Clipaste for Windows

Windows 原生体验的轻量剪贴板历史管理器，视觉语言与核心交互参考 macOS 版 Clipaste，基于 **Tauri 2 + React + TypeScript + Rust + Win32 API** 构建。

## 界面预览

### 浅色模式
![Clipaste Windows 浅色模式](docs/assets/preview-light.png)

### 深色模式
![Clipaste Windows 深色模式](docs/assets/preview-dark.png)

## 已实现功能（Phase 1 MVP）

- **Win32 事件驱动剪贴板监听**：后台独立线程通过 `AddClipboardFormatListener` / `WM_CLIPBOARDUPDATE` 实时监听，支持**纯文本、链接、代码、颜色值、图片（PNG / CF_DIB / CF_DIBV5）与文件列表（CF_HDROP）**。
- **来源应用识别与品牌色提取**：自动提取来源 `.exe` 应用名称、48×48 透明 PNG 图标，并通过 36-bin 环形 HSV 色相直方图提取主品牌色渲染卡片头部。
- **原生自动粘贴回原窗口**：呼出前记录原前台窗口 `HWND`；按 `Enter` / 双击 / `Alt + 1..9` 自动写回系统剪贴板（带自写回防回环标记）、隐藏面板、恢复原窗口焦点并发送 `Ctrl+V`；遇到管理员权限窗口时安全回退提示手动粘贴。
- **隐私与稳定性**：尊重 Windows `ExcludeClipboardContentFromMonitorProcessing` / `CanIncludeInClipboardHistory` 排除标记；支持单实例运行、系统托盘常驻、暂停监听与失焦自动隐藏（图钉可固定）。
- **SQLite 持久化与搜索**：数据保存在 `%LOCALAPPDATA%\ClipasteWindows\`（WAL 模式 + 图片附件独立存储），支持自动去重、收藏置留、按类型筛选、折叠式胶囊搜索与关键词高亮。
- **桌面贴底毛玻璃视觉**：原生 Windows DWM Acrylic 毛玻璃、10 套强调色与跟随系统/浅色/深色主题实时切换。
- **独立设置窗口（无 AI 冗余）**：按 `Ctrl + ,`、点击面板顶栏齿轮按钮或右键托盘「设置…」即可打开。支持自定义全局快捷键（实时重绑定与冲突提示）、历史保留时长与最大存放条数（100～2000 条/无限制）、开机自启动、隐藏托盘图标、忽略应用（`.exe` 排除）、纯文本粘贴修饰键、单击直接粘贴、复制提示音与存储空间统计。

## 快捷键

| 快捷键 | 功能 |
| --- | --- |
| `Ctrl + Shift + V` | 全局呼出 / 隐藏剪贴板面板（不占用系统 `Win + V`） |
| `←` / `→` / 鼠标滚轮 | 横向切换与浏览卡片 |
| `Enter` / 双击卡片 | 粘贴选中项回原窗口 |
| `Alt + 1` … `Alt + 9` | 快捷粘贴前 9 张可见卡片 |
| `Ctrl + C` | 仅复制到剪贴板（不自动粘贴） |
| `Ctrl + F` / 直接输入字符 | 展开胶囊搜索框并即时过滤 |
| `Delete` | 删除当前选中记录 |
| `Esc` | 关闭菜单 / 清空搜索 / 隐藏面板 |

## 快速运行

### 直接运行已构建的 Release 程序
双击或命令行运行：
```powershell
d:\Project\Clipaste-Windows\src-tauri\target\release\clipaste-windows.exe
```

### 本地开发模式
```powershell
npm install
npm run tauri dev
```

### 测试与构建
```powershell
# 前端类型检查与构建
npm run build

# Rust 单元测试与 Win32 剪贴板回写测试
cd src-tauri
cargo test

# 构建优化版独立可执行文件（内嵌前端 dist，无需启动 Vite）
npm run tauri build -- --no-bundle
```

## 目录结构

```text
Clipaste-Windows/
  design/
    tokens.css               # 视觉设计 Token（浅色/深色主题 + 10 强调色）
  docs/
    design-system.md         # 完整视觉语言与设计规范
    visual-preview.html      # 独立 HTML 视觉交互原型
  src/                       # React + TypeScript 前端
    api/tauri.ts             # Tauri IPC 与事件订阅封装
    components/              # HeaderBar、ClipboardCard
    styles/app.css           # 贴底毛玻璃与卡片样式
  src-tauri/                 # Rust + Win32 后端
    src/
      models.rs              # 核心数据模型
      classifier.rs          # 智能分类与 SHA-256 去重哈希
      dominant_color.rs      # 36-bin HSV 图标主色提取
      storage.rs             # SQLite WAL 存储与附件管理
      platform/
        clipboard.rs         # WM_CLIPBOARDUPDATE 监听 + Ctrl+Shift+V 热键 + 剪贴板读写
        app_icon.rs          # 来源进程识别与 HICON -> PNG 提取
        paste.rs             # 焦点恢复与 SendInput(Ctrl+V) 自动粘贴
        vibrancy.rs          # Windows Acrylic 毛玻璃材质
        window_pos.rs        # 多屏与 DPI 感知的贴底定位
```
