# ARCHITECTURE.md — CAN Translate 系统架构

## 1. 架构总览

CAN Translate 采用严格分层的 Rust Workspace 架构，确保**翻译核心与桌面 UI 彻底解耦**，同时在工程形态与外部接口上与姐妹项目 `CAN PDF` 保持一致。

```text
           Desktop UI (Tauri 2)      cantranslate CLI      cantranslate MCP (stdio)
                    │                        │                        │
                    └────────────────────────┼────────────────────────┘
                                             ▼
                               Application & Translation Core
                             (crates/can-translate-core)
                        ┌────────────────────┴────────────────────┐
                        ▼                                         ▼
               Provider Layer                            Storage & Platform
         (crates/can-translate-providers)     (M3: storage / M2-M5: platform)
         ├── OllamaProvider (Local-first)     ├── SQLite (providers/models/history/settings)
         ├── OpenAICompatibleProvider (M3)    ├── OS Credential Store (Keychain / WinCred)
         └── AnthropicProvider (M3)           └── Hotkey / Selection / Clipboard / SysInfo
```

## 2. 分层职责与依赖边界

| 层级 | Crate / 目录 | 职责 | 禁止依赖 |
|---|---|---|---|
| **CAN 系列契约** | `crates/can-protocol` | `AppManifest` / `RuntimeLease` / `CanEnvelope` / `CanError`、能力别名、本机 HTTP 的 CORS 白名单与 Host 检查。也被 `../CAN-HUB` 以相对路径依赖，是这些类型的唯一定义 | 只允许依赖 `serde` / `serde_json`（测试 `stays_dependency_light`）；新字段必须可选 |
| **Translation Core** | `crates/can-translate-core` | 请求/响应/流式事件模型、语言类型与识别、翻译模式与 Prompt 策略、文本保护、错误映射、服务接口与取消控制 | 严禁依赖 `tauri`、具体 HTTP Provider 实现、UI 状态 |
| **Provider Layer** | `crates/can-translate-providers` | `TranslationProvider` Trait、`ProviderRegistry`、Ollama / OpenAI / Anthropic 独立实现 | 严禁反向依赖 UI 或覆盖 Core 公共请求结构 |
| **Storage Layer (M3)** | `crates/can-translate-storage` | SQLite 本地持久化 + OS 凭据管理封装 | 严禁将 API Key 存入 SQLite 或明文 JSON |
| **Platform Layer (M2/M5)** | `crates/can-translate-platform` | 硬件资源探测、全局快捷键、划词捕获、剪贴板安全读写（`windows.rs` / `macos.rs` 条件编译隔离） | 严禁在公共逻辑中散落平台 `cfg` |
| **本机 HTTP 共用层** | `crates/can-translate-http` | CLI `serve.rs` 与桌面端 `ecosystem_bridge.rs` 共用的请求解析、JSON 响应、令牌校验（空 key 永不通过）、OpenAI 兼容结构与目标语言推断 | 不含路由与状态；路由仍在两个服务里各写一份，改路由要两边同步 |
| **CLI & MCP 入口** | `crates/can-translate-cli` | `cantranslate` 二进制：人类可读与 `--json` 输出、MCP JSON-RPC 2.0 stdio 服务 | 严禁依赖 `tauri` |
| **Desktop 壳层 (M4)** | `apps/desktop/src-tauri` + `web/` | 无边框 Tauri 2 主窗口与悬浮快译窗、React 19 + TS + CANS CSS Tokens | UI 不直接请求 Ollama 或云端 API |

## 3. 与 CAN PDF 的五层统一接口契约

1. **应用身份与桌面窗口**：`identifier = "app.can.translate"`（对齐 `app.can.pdf`）；`decorations: false`；复用 `app_minimize` / `app_toggle_maximize` / `app_close` 命令名与严格 CSP 策略。
2. **CLI 信封契约**：`cantranslate` 支持全局 `--json`，返回与 `canpdf` 完全一致的 `JsonEnvelope { ok, command, data, error }`。
3. **MCP 契约（M2 交付）**：JSON-RPC 2.0 over stdio，协议版本 `2024-11-05`，`camelCase` 参数与 `{ content: [{ type: "text", text }], isError }` 响应结构。
4. **平台能力隔离模式**：沿用 `CAN PDF` 的 `src/system_ocr/{mod.rs, windows.rs, macos.rs}` 组织方式实现跨平台模块。
5. **CANS 视觉 Tokens（M4 交付）**：沿用 `#ededeb` 画布、`#fdfdfc` 纸面、`#252724` 墨色、`#767b76` 次要灰、`#3f4843` 深绿强调、`#e5e8e4` 浅选中、`#dedfda` 边框及 Segoe UI Variable / Microsoft YaHei UI / PingFang SC 字族。

## 3.1 与 CAN HUB / CAN 系列的接口（2026-12-12）

- 本机注册：桌面端启动时写 `~/.can/apps/can-translate.json`，本机服务运行时写 `~/.can/runtime/can-translate.json`（含端口与令牌）。CAN HUB 读取这两处发现本应用。
- 本机 HTTP 服务（CLI `serve.rs`、桌面端 `ecosystem_bridge.rs`）的安全规则见 `AGENTS.md` §4.2：CORS 白名单、Host 检查、未鉴权 health 只回 `ready`、本机 API Key 存系统钥匙串、不绑定 `0.0.0.0`。
- 能力命名与错误规范：`CAN-HUB/docs/series/CAPABILITIES.md`。

## 4. 演进路线（与白皮书里程碑对应）

> 以下为早期规划；当前已发布 v0.1.3，M0–M5 的主要能力均已落地。CAN 系列整合进度见 `CAN-HUB/docs/series/ROADMAP.md`。

- **M0**：建立最小 3-Crate Workspace（`core` / `providers` / `cli`）、完成 ADR 与本机 Ollama 连通性实测。
- **M1**：补齐 `can-translate-core` 完整翻译核心（语言识别、Prompt Builder、代码/URL 保护、`TranslationService`、流式与取消）。
- **M2**：补齐 `OllamaProvider` 下载/删除/诊断 + `can-translate-platform` 资源检测 + `cantranslate mcp`。
- **M3**：引入 `can-translate-storage`（SQLite + OS 凭据）与 OpenAI / Anthropic Providers + Local-first 策略路由。
- **M4**：建立 `apps/desktop`（Tauri 2 + React/TS 轻量前端）。
- **M5**：完善 `can-translate-platform` 全局快捷键/划词/剪贴板与悬浮窗。
- **M6**：多体裁质量评测集、GitHub Actions 双端打包、许可证与隐私审计。
