<p align="center">
  <img src="apps/desktop/src-tauri/icons/128x128@2x.png" alt="CAN Translate Logo" width="96" height="96" />
</p>

# CAN Translate

**Anything you read, in your language.**

CAN Translate 是一款基于 **Rust 核心 + Tauri 2 + React 19**、本地优先（Local-first）、供应商无关（Provider-independent）的跨平台 AI 翻译工具（Windows & macOS），属于 **CAN 生态**（与 `CAN PDF`、`CAN Word` 保持统一的 CLI `--json` 信封、MCP 协议与极简视觉规范）。

> 🤖 **给 AI Agent 与 CAN 生态集成方**：请直接阅读 [`AGENTS.md`](./AGENTS.md) 与机器可读清单 [`can-manifest.json`](./can-manifest.json)，30 秒即可完成 CLI 管道与 MCP 调用对接。

---

## 核心特性（v0.1.0）

- **纯离线本地推理（GPU 加速）**：内置 `LiteRtProvider` 直连 LiteRT-LM C ABI，默认 `Gemma 4 E2B`（16GB+ 可选 `E4B`），启动自动后台预热，热翻译 ~320ms。
- **微信式原位截屏翻译（Windows）**：`Ctrl+Alt+S` 一键框选屏幕任意区域，原生 WinRT 离线 OCR 识别并原地覆盖译文。
- **单模型实时同声传译（Windows）**：基于 `Gemma 4 E2B` 原生音频能力，支持系统内录（WASAPI Loopback）与麦克风双语悬浮字幕条。
- **多云端 API 管理**：支持 DeepSeek、智谱 GLM / GLM Coding、OpenAI、OpenRouter、Anthropic、Ollama 及自定义兼容端点；**严格“先连通验证、再保存”**，API Key 仅存于操作系统原生加密凭据库（Windows 凭据管理器 / macOS 钥匙串）。
- **悬浮伴侣模式 & 托盘常驻**：全局快捷键随叫随到、失焦自动隐藏，支持 `Quick ↔ Main` 一键无损交接。
- **CAN 生态接口（CLI & MCP）**：内置 `cantranslate` 命令行（支持 `--json` 统一信封与标准输入管道 `canpdf text ... | cantranslate translate`）及 `cantranslate mcp`（JSON-RPC 2.0 `2024-11-05`）。

---

## 下载与运行

前往 [GitHub Releases](https://github.com/canhe0305/CAN-TRANSLATION/releases) 下载对应平台版本：

- **Windows 安装版**：`CAN Translate_*_x64-setup.exe` / `.msi`
- **Windows 绿色便携版**：`CAN-Translate-windows-x64-portable.zip`（内置 `portable` 标记文件，数据全部存在同级 `data/` 目录，解压即用）
- **macOS 安装版**：`CAN Translate_*_aarch64.dmg`（Apple Silicon） / `x64.dmg`（Intel）

*(如果只使用云端 API，下载软件即可直接使用；如需纯离线本地翻译/同声传译，可在软件「设置 → 模型」中按需下载 `Gemma 4 E2B`。)*

---

## 生态联调示例（CLI & MCP）

```powershell
# 1. 与 CAN PDF 管道联调（提取 PDF 文本直接翻译）
canpdf text paper.pdf --pages 1-2 | cantranslate translate --to zh-CN --mode academic

# 2. 机器可读 JSON 模式
cantranslate --json translate --to zh-CN --mode technical "Zero-copy IPC pipeline"

# 3. 启动 MCP stdio 服务（供 Agent / IDE 直接调用）
cantranslate mcp
```

---

## 工程结构

```text
CAN-TRANSLATION/
├── can-manifest.json                  # CAN 生态机器可读能力清单
├── AGENTS.md                          # AI Agent 快速接入与架构约束手册
├── Cargo.toml                         # Rust Workspace
├── config/recommended-models.json     # 推荐本地模型目录
├── crates/
│   ├── can-protocol/                  # CAN 系列共享契约（CAN HUB 也依赖它）
│   ├── can-translate-http/            # 两个本机 HTTP 服务共用的解析、鉴权与 OpenAI 兼容辅助
│   ├── can-translate-core/            # 纯 Rust 翻译核心、语种识别与提示词/占位符保护
│   ├── can-translate-providers/       # LiteRT-LM、Ollama、OpenAI 兼容、Anthropic 适配器
│   ├── can-translate-storage/         # 本地 SQLite 与系统凭据库（keyring v3）
│   ├── can-translate-platform/        # 宿主机硬件分级检测
│   └── can-translate-cli/             # `cantranslate` CLI 与 `cantranslate mcp` 服务
├── apps/desktop/
│   ├── src-tauri/                     # Tauri 2 原生壳（托盘、快捷键、截屏 OCR、内录同传、便携模式）
│   └── web/                           # React 19 + Vite + TypeScript 极简界面
├── ARCHITECTURE.md                    # 系统架构与 CAN 系列接口规范
├── WHITEPAPER.md                      # 产品与工程白皮书
└── LICENSES.md                        # 依赖与许可证登记表
```

---

## 本地开发与构建

```powershell
# 运行 Rust 单元测试
cargo test --workspace

# 编译前端
cd apps/desktop/web; npm ci; npm run build

# 启动桌面端（嵌入已编译前端）
cd apps/desktop/src-tauri; cargo build --release --features custom-protocol
```
