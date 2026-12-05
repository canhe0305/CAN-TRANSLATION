# CAN Translate

**Anything you read, in your language.**

CAN Translate 是一款基于 Rust 核心、本地优先（Local-first）、供应商无关（Provider-independent）的跨平台 AI 翻译工具，支持 Windows 与 macOS，并与 **CAN 系列**（如 `CAN PDF`）保持统一的工程壳层、CLI JSON 信封、MCP 协议与极简视觉规范。

## 当前阶段

- **当前里程碑**：已完成 `M1`（Translation Core）及纯 Rust **`LiteRtProvider`**（直连 LiteRT-LM C ABI `1.1.0`，零 Python 依赖，已在本机 RTX 4080 + `gemma-4-E2B-it.litertlm` 实测通过）。
- **下一步**：`M2`（模型下载进度与取消、设备内存检测 8GB/16GB+ 分层推荐、`cantranslate mcp` 对齐 `CAN PDF`）。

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
