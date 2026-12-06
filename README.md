# Clipaste for Windows

Windows 原生体验的轻量剪贴板历史管理器，视觉语言与核心交互参考 macOS 版 Clipaste，基于 **Tauri 2 + Rust + 前端** 构建。

## 技术栈

- **框架**：Tauri 2
- **系统底层**：Rust + Win32 API（`WM_CLIPBOARDUPDATE` 剪贴板监听、全局热键、窗口焦点恢复与自动粘贴、DWM Acrylic 玻璃材质）
- **本地存储**：SQLite（WAL 模式 + 图片/大文本外置存储）
- **视觉规范**：见 [docs/design-system.md](docs/design-system.md) 与 [design/tokens.css](design/tokens.css)

## 当前阶段

- [x] 建立独立仓库与视觉语言规范（水平贴底毛玻璃卡片面板）
- [ ] 初始化 Tauri 2 + 前端工程骨架
- [ ] Phase 1：系统托盘 + 全局热键 + Win32 剪贴板监听 + 呼出浮窗 + 自动粘回原窗口
- [ ] Phase 2：SQLite 持久化 + 搜索 + 分类筛选 + 收藏/置顶 + 设置页
- [ ] Phase 3：纵向布局 + 侧边预览 + 图片 OCR + 多屏/高 DPI 精修与打包
