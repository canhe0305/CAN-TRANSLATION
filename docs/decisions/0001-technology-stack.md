# ADR 0001: 技术栈选择与 CAN PDF 工程对齐

- **状态**：已采纳（M0）
- **日期**：2026-12-05
- **决策范围**：语言、桌面框架、前端技术栈、跨平台构建、CLI/MCP 形态

## 背景

白皮书 §4.2 要求在确定技术栈前，必须首先实地检查现有 CAN 系列真实代码库，记录实际框架、通信方式与打包方案，不凭空假设。

实地检查本机代码库后发现：
1. 白皮书中提到的 `Can Word` 目前在本地磁盘上尚未创建仓库。
2. 现存已验证、支持 Windows 与 macOS 双端发布的 CAN 系列姐妹项目为 **`E:\AI CODING\CAN PDF`**。
3. `CAN PDF` 实际技术栈与工程约定：
   - **核心与桌面壳层**：Rust (`edition = 2021`) + **Tauri 2**（`decorations: false` 无边框、严格 CSP、Release LTO + strip）。
   - **双二进制形态**：桌面 GUI（`can-pdf`）+ 独立命令行与 MCP stdio 工具（`canpdf`），采用 `clap`、`--json` `JsonEnvelope { ok, command, data, error }`、MCP JSON-RPC 2.0 (`2024-11-05`)。
   - **平台能力封装**：通过 `src/system_ocr/{mod.rs, windows.rs, macos.rs}` 的条件编译模式隔离操作系统差异。
   - **视觉体系**：CANS 静默浅灰深绿设计系统（`#ededeb` / `#fdfdfc` / `#252724` / `#767b76` / `#3f4843` / `#e5e8e4` / `#dedfda`，Segoe UI Variable + Microsoft YaHei UI / PingFang SC）。
   - **跨平台打包**：通过 `.github/workflows/release.yml` 在 GitHub Actions 上并行构建 Windows (`x86_64-pc-windows-msvc`) 与 macOS (`aarch64-apple-darwin` + `x86_64-apple-darwin`) 安装包（`.msi` / `-setup.exe` / `.dmg`）。
   - **不可复用部分**：`CAN PDF` 前端基于 Stirling-PDF 的庞大依赖树（Mantine、EmbedPDF、PostHog、Stripe、Supabase、Java/Gradle 等），与 CAN Translate “Lightweight / Translation-first” 原则冲突。

## 决策

1. **核心与后端语言**：采用 **Rust Workspace**，将翻译核心、Provider、存储、平台适配与 CLI 分离到独立 Crate。
2. **桌面框架（M4 起）**：沿用 **Tauri 2**，与 `CAN PDF` 保持一致的窗口控制命令（`app_minimize` / `app_toggle_maximize` / `app_close`）、无边框风格、安全 CSP 和 `app.can.translate` 标识。
3. **前端技术栈（M4 起）**：沿用 `React 19 + TypeScript + Vite` 组合和 **CANS CSS 变量色板**，但从零新建极简前端（`apps/desktop/web`），**不引入** Stirling-PDF、Mantine 或任何重型 UI/埋点框架。
4. **CLI 与 MCP 统一接口**：从 M0 起建设 `cantranslate` 命令行二进制，沿用 `canpdf` 的 `--json` `JsonEnvelope` 与（M2 落地的）MCP `2024-11-05` 协议，使 `CAN PDF`、未来 `CAN Word` 与外部 AI Agent 均可通过统一契约调用翻译能力。
5. **跨平台构建与验证边界**：当前开发机为 Windows x64（本地实测 Windows 编译与运行）；macOS 打包沿用 `CAN PDF` 的 GitHub Actions 矩阵并在 Mac 实机验收，不将 Windows 编译通过冒充为 macOS 已验证。

## 后果

- **正面**：CAN 系列产品在桌面体验、CLI/MCP 自动化接口与 CI 发布流程上完全统一；前端轻量可控，无历史包袱与许可证隐患。
- **权衡**：需要维护一套极简自有前端样式组件，但在双栏翻译与悬浮窗这种高度克制的界面下，维护成本远低于引入大型组件库。
