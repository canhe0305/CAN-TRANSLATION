<p align="center">
  <img src="apps/desktop/src-tauri/icons/128x128@2x.png" alt="CAN Translate Logo" width="96" height="96" />
</p>

# CAN Translate

**Anything you read, in your language.**

CAN Translate 是一款基于 Rust 核心、本地优先（Local-first）、供应商无关（Provider-independent）的跨平台 AI 翻译工具，支持 Windows 与 macOS，并与 **CAN 系列**（如 `CAN PDF`）保持统一的工程壳层、CLI JSON 信封、MCP 协议与极简视觉规范。

## 当前阶段

- **当前版本**：`v0.1.0`（已完成 **M0 → M6** 全部核心工程模块与 Windows Release 构建）
  - **纯 Rust + C++ 本地内置推理**：`LiteRtProvider` 直连 LiteRT-LM C ABI `1.1.0`（默认 `Gemma 4 E2B`，16GB+ 可选 `E4B`），同时支持 `OllamaProvider`、`OpenAICompatibleProvider`、`AnthropicProvider`。
  - **桌面端（`apps/desktop`）**：Tauri 2 无边框双栏主窗口 + Quick Translate 全局快捷键悬浮窗 + 历史记录 + 6 分区设置 + 系统凭据密钥隔离。
  - **命令行与生态接口（`cantranslate`）**：支持 `--json` 统一信封与 `cantranslate mcp`（JSON-RPC 2.0 `2024-11-05`，与 `CAN PDF` 同构）。

## 本地启动桌面端（Windows）

- **直接运行已编译程序**：`apps/desktop/src-tauri/target/release/can-translate.exe`（同级目录已附带 `litert-lm.dll`、`dxcompiler.dll`、`dxil.dll`）。
- **开发调试**：
  ```powershell
  # 终端 1：启动轻量前端
  cd apps/desktop/web; npm run dev
  # 终端 2：启动 Tauri 桌面壳
  cd apps/desktop/src-tauri; cargo run
  ```

## 工程结构

```text
CAN-TRANSLATION/
├── Cargo.toml                         # Rust Workspace
├── config/recommended-models.json     # 推荐本地模型配置
├── crates/
│   ├── can-translate-core/            # 翻译核心模型、错误类型与统一事件（零 UI 依赖）
│   ├── can-translate-providers/       # Provider Trait 与 Ollama 适配器（M3 扩展 OpenAI/Anthropic）
│   └── can-translate-cli/             # `cantranslate` CLI（M2 扩展 MCP stdio）
├── docs/decisions/                    # 架构决策记录（ADR）
├── WHITEPAPER.md                      # 产品与工程白皮书 v1.0
├── ARCHITECTURE.md                    # 架构设计与 CAN 系列接口对齐规范
├── CORTEX.md                          # 开发与验收执行规范
├── TESTS.md                           # 真实测试记录与 M0 验证报告
└── LICENSES.md                        # 依赖与许可证登记表
```

## 快速运行（M0 原型）

在 Windows PowerShell 下（如 `cargo` 未在默认 PATH，可先加入 `$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"`）：

```powershell
# 运行单元测试
cargo test

# 检测本地 Ollama 状态与已安装模型（人类可读 / JSON 信封）
cargo run -p can-translate-cli -- detect
cargo run -p can-translate-cli -- --json detect

# 列出已发现模型
cargo run -p can-translate-cli -- models

# 使用本机 Ollama 模型执行流式翻译连通性测试
cargo run -p can-translate-cli -- probe-translate --model qwen2.5:latest --to zh-CN "Local-first translation keeps your reading private."
```

## 文档导航

- [WHITEPAPER.md](WHITEPAPER.md) — 产品定义与工程白皮书
- [ARCHITECTURE.md](ARCHITECTURE.md) — 分层架构与 CAN PDF 接口对齐
- [CORTEX.md](CORTEX.md) — 分阶段执行与隐私红线规范
- [TESTS.md](TESTS.md) — 真实运行测试记录与 M0 验收报告
- [LICENSES.md](LICENSES.md) — 第三方依赖与许可证审计表
- [docs/decisions/0001-technology-stack.md](docs/decisions/0001-technology-stack.md) — 技术栈决策 ADR
- [docs/decisions/0002-provider-interface.md](docs/decisions/0002-provider-interface.md) — Provider 接口与流式取消 ADR
