# Clipaste

原生体验的轻量剪贴板历史管理器，视觉语言与核心交互参考 macOS 版 Clipaste。Windows 版先行发布，macOS 与 Linux 版本在路线图中。技术栈：**Tauri 2 + React + TypeScript + Rust + 原生平台 API**。

## 平台路线

| 平台 | 状态 | 说明 |
| --- | --- | --- |
| Windows 10 / 11 | 首发版本 | Win32 事件驱动监听、DWM Acrylic 毛玻璃、自动粘贴回原窗口 |
| macOS | 其次 | 复用同一套 React 前端与 SQLite 数据层，接入 NSPasteboard / Accessibility |
| Linux（X11） | 再次 | X11 下支持全局热键与模拟粘贴 |
| Linux（Wayland） | 降级模式 | 受协议限制，**不保证自动粘贴**，仅提供面板浏览与写回系统剪贴板 |

数据目录与数据库结构在三个平台保持一致（`clipaste.db` + `attachments/` + `icons/`），便于后续跨平台共用同一份历史记录格式。

## 界面预览

### 浅色模式
![Clipaste 浅色模式](docs/assets/preview-light.png)

### 深色模式
![Clipaste 深色模式](docs/assets/preview-dark.png)

### 设置窗口
![Clipaste 设置窗口](docs/assets/settings-preview-general.png)

## 已实现功能（Windows）

- **Win32 事件驱动剪贴板监听**：后台独立线程通过 `AddClipboardFormatListener` / `WM_CLIPBOARDUPDATE` 实时监听，支持**纯文本、链接、代码、颜色值、图片（PNG / CF_DIB / CF_DIBV5）与文件列表（CF_HDROP）**。
- **来源应用识别与品牌色提取**：自动提取来源 `.exe` 应用名称、48×48 透明 PNG 图标，并通过 36-bin 环形 HSV 色相直方图提取主品牌色渲染卡片头部。
- **原生自动粘贴回原窗口**：呼出前记录原前台窗口 `HWND`；按 `Enter` / 双击 / `Alt + 1..9` 自动写回系统剪贴板（带自写回防回环标记）、隐藏面板、恢复原窗口焦点并发送 `Ctrl+V`；遇到管理员权限窗口时安全回退提示手动粘贴。
- **关闭自动粘贴时的可见反馈（v1.2）**：内容写入剪贴板后，面板延迟 **900ms** 再消失，并在面板内显示 indigo 提示条「已复制，请按 `Ctrl+V` 粘贴」（macOS 为 `⌘V`）。这 900ms 里面板不再吃键盘——焦点已交还目标窗口，用户直接 `Ctrl+V` 就粘进目标 App；期间按任意键、`Esc`、点击面板或再次呼出面板都会立即隐藏，不会叠加第二条提示。
- **隐私与稳定性**：尊重 Windows `ExcludeClipboardContentFromMonitorProcessing` / `CanIncludeInClipboardHistory` 排除标记；支持单实例运行、系统托盘常驻、暂停监听与失焦自动隐藏（图钉可固定）。
- **SQLite 持久化与搜索**：数据保存在 `%LOCALAPPDATA%\Clipaste\`（WAL 模式 + 图片附件独立存储），支持自动去重、收藏置留、按类型筛选、折叠式胶囊搜索与关键词高亮。
- **桌面贴底毛玻璃视觉**：原生 Windows DWM Acrylic 毛玻璃、10 套强调色与跟随系统/浅色/深色主题实时切换。
- **独立设置窗口（无 AI 冗余）**：按 `Ctrl + ,`、点击面板顶栏齿轮按钮或右键托盘「设置…」即可打开。支持自定义全局快捷键（实时重绑定与冲突提示；启动时按「你的组合键 → `Ctrl+Shift+V` → `Ctrl+Alt+V` → `Alt+Shift+V`」依次真注册，成功者同步改写持久化设置，全部被占用时面板与设置页会显示可见告警，并把持久化值清成「未设置」，界面不会显示一只按不动的组合键）、历史保留时长与最大存放条数（100～2000 条/无限制）、开机自启动、隐藏托盘图标、忽略应用（两种入口，见下节）、纯文本粘贴修饰键、单击直接粘贴、复制提示音与存储空间统计。

### 忽略应用：只有两种入口（产品裁决 v1.2）

忽略应用**不提供托盘菜单入口**，只有下面两种方式：

1. **设置 → 忽略应用列表**：点击「添加应用」浏览选择程序加入，列表内可随时移除。
2. **面板记录卡片右键「忽略此应用」**：直接在让你烦躁的那条记录上忽略它的来源应用（计划在 M1 第一个迭代落地，本版本文档先行）。

忽略键三平台同口径、**一个 App 一条**（`AppSettings.ignored_apps[].exe_path` 字段名不变，内容按平台存放）：

| 平台 | 忽略键 |
| --- | --- |
| Windows | 可执行文件全路径（如 `C:\Program Files\KeePassXC\KeePassXC.exe`），同时匹配文件名 |
| macOS | bundle id（如 `org.keepassxc.keepassxc`） |
| Linux | 可执行名（如 `keepassxc`） |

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
双击或命令行运行（路径按本机实际检出位置替换）：
```powershell
src-tauri\target\release\clipaste-desktop.exe
```

### 开发与测试（仅测试钩子）

- `CLIPASTE_COPY_HINT_MS=10000`：仅用于手工验证「已复制，请按 Ctrl+V」提示条的宽限时长（默认 **900ms**，非法值/未设置仍走 900ms；日志会打 `hint grace = 10000ms (env CLIPASTE_COPY_HINT_MS)` 或 `hint grace = 900ms (default)`）。发布版本不需要设置它。

### 本地开发模式
```powershell
npm install
npm run tauri dev
```

### 测试与构建
```powershell
# 前端类型检查与构建
npm run build

# Rust 单元测试（含数据目录迁移测试）
cd src-tauri
cargo test -p clipaste-desktop

# 构建优化版独立可执行文件（内嵌前端 dist，无需启动 Vite）
npm run tauri build -- --no-bundle

# 构建安装包（Windows 上产出 .msi / .exe）
npm run tauri build
```

### 持续集成

CI 分两道闸：PR 上只跑 `CI`（`.github/workflows/ci.yml`）——前端 `npm run build`、**Windows 上的 Rust `cargo check` + `cargo test -p clipaste-desktop`**、以及 Playwright e2e，目标 4 分钟内出结果；合并到 `main` 或打 `v*` tag 后才跑 `Build`（`.github/workflows/build.yml`）——Windows 安装包、Ubuntu 骨架验收（跨平台 port 落地前允许失败）与 Windows 热键冒烟。只改 `**/*.md`、`docs/**`、`design/**`、`.gitignore` 的 PR 不触发 `CI`。

Rust 步骤带 `swatinem/rust-cache`：首次运行（缓存未命中）要冷编译一遍 Rust 依赖，缓存命中后整个闸门通常是 1–2 分钟。

本地复现 PR 闸门：

```bash
npm ci && npm run build                                        # 前端 tsc + vite
cd src-tauri && cargo check && cargo test -p clipaste-desktop   # Windows 上的 Rust 闸门
npx playwright test                                            # 浏览器 e2e
```

### 发布产物
打 `v*` tag 会触发 `.github/workflows/build.yml`，在 Windows / Ubuntu 上构建并上传安装包 artifact；该 tag 还没有 Release 时会创建它并把安装包附加进去，已有的 Release 则直接补充产物。`main` 上的普通推送同样完整构建并保留 artifact，但不创建 Release。

### 自动更新

从 **v0.2.0** 起 Clipaste 内置自动更新（`tauri-plugin-updater` + minisign 包签名，不是 Windows Authenticode）：启动 7 秒后静默检查一次，也可以在「设置 → 关于 → 更新」里手动检查、下载并安装；Windows 走 NSIS passive 安装，完成后自动重启。默认更新源是 `https://github.com/Shu0T1an/clipaste-desktop/releases/latest/download/latest.json`，公钥在 `src-tauri/tauri.conf.json` 的 `plugins.updater.pubkey`。

发版比原来多一步：`v*` tag 的 Build 用仓库 secrets `TAURI_SIGNING_PRIVATE_KEY`（私钥若设了密码再加 `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`）给安装包签名，产出 `.sig`，然后生成并把 `latest.json`（版本号 + `windows-x86_64` 的签名和安装包 URL）附加到该 tag 的 Release。维护者用 `gh secret set TAURI_SIGNING_PRIVATE_KEY < clipaste-updater.key` 写入私钥；私钥不要提交进仓库。

**v0.1.0 不包含自动更新，0.1.0 用户必须手动安装一次 v0.2.0**，之后才能自动升级。本地或 QA 测试可用环境变量 `CLIPASTE_UPDATER_ENDPOINT` 覆盖更新地址（仅测试用，非法值回退默认 GitHub 地址；http 地址只在 debug 构建里被接受，release 强制 https），完整流程见 `tests/updater/run-local-update-e2e.ps1`。静默检查失败只写 stderr（`clipaste-desktop.exe 2> updater.log` 可查看），不影响使用。本地 `npm run tauri build` 需要设置签名私钥，或加 `--no-bundle` 只构建可执行文件。

## 从旧版本升级（数据迁移）

当前版本把数据放在 `%LOCALAPPDATA%\Clipaste\`。历史上有过两种旧目录：最初的 `%LOCALAPPDATA%\ClipasteWindows\`，以及过渡版本短暂使用过的 `%LOCALAPPDATA%\ClipasteDesktop\`。应用启动时会在**打开数据库之前**自动完成迁移：

- 新目录 `Clipaste` 没有实际数据、且任一个旧目录存在时，整体移动**较新**的旧目录（`ClipasteDesktop` 优先于 `ClipasteWindows`，含 SQLite `-wal` / `-shm`）；过渡版本的用户因此不需要再手动迁一次。
- 两个旧目录都还带着各自的历史时，只迁移较新的那份，较旧的那份原样保留（两份数据库不会自动合并，设置窗口会给出提示）。
- 移动前会检查 `-wal` / `-shm` 是否仍被其它进程占用，被占用则本次不迁移。
- 移动失败时保留旧目录并继续使用旧路径，设置窗口「本地数据与存储空间」会显示提示；历史记录不会被删除或隐藏。
- 迁移成功后清理只剩空目录的旧目录，并删除旧的 `ClipasteWindows` / `ClipasteDesktop` 开机自启注册表值，按当前设置重建 `Clipaste`。

## 目录结构

```text
clipaste-desktop/
  design/
    tokens.css               # 视觉设计 Token（浅色/深色主题 + 10 强调色）
  docs/
    design-system.md         # 完整视觉语言与设计规范
    visual-preview.html      # 独立 HTML 视觉交互原型
  src/                       # React + TypeScript 前端
    api/tauri.ts             # Tauri IPC 与事件订阅封装
    components/              # HeaderBar、ClipboardCard、SettingsApp
    styles/app.css           # 贴底毛玻璃与卡片样式
  src-tauri/                 # Rust + Win32 后端
    src/
      models.rs              # 核心数据模型
      classifier.rs          # 智能分类与 SHA-256 去重哈希
      dominant_color.rs      # 36-bin HSV 图标主色提取
      storage.rs             # SQLite WAL 存储、附件管理与旧数据目录迁移
      platform/
        clipboard.rs         # WM_CLIPBOARDUPDATE 监听 + Ctrl+Shift+V 热键 + 剪贴板读写
        app_icon.rs          # 来源进程识别与 HICON -> PNG 提取
        paste.rs             # 焦点恢复与 SendInput(Ctrl+V) 自动粘贴
        system.rs            # 开机自启、系统主题、文件选择对话框
        vibrancy.rs          # Windows Acrylic 毛玻璃材质
        window_pos.rs        # 多屏与 DPI 感知的贴底定位
```

## 致谢

- 视觉语言与核心交互参考 macOS 版 **Clipaste**（github.com/gangz1o/Clipaste），Windows 版本沿用同一套卡片、胶囊搜索与贴底面板的信息层级。
- 界面细节与设计规范记录在 `docs/design-system.md` 与 `docs/visual-preview.html`，可对照 macOS 版评估一致性。
- 感谢 Tauri、React、Rust 与 `windows` crate 生态提供的跨平台基础能力。

## 协议

本项目基于 [MIT License](LICENSE) 开源，Copyright (c) 2026 ts。
