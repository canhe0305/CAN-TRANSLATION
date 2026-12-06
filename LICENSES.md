# LICENSES.md — 第三方依赖与许可证登记

根据白皮书 §4.3，所有引入的直接依赖必须登记用途、许可证、版本、可替换性与维护风险评估。

## Rust Workspace 直接依赖（M0）

| Crate | 版本要求 | 许可证 | 使用目的 | 可替换性 | 维护风险 |
|---|---|---|---|---|---|
| `async-trait` | `0.1` | MIT OR Apache-2.0 | 异步 `TranslationProvider` Trait 对象支持 | 可在未来演进为静态分发或原生 dyn async trait | 低（dtolnay 维护，生态标准） |
| `clap` | `4` | MIT OR Apache-2.0 | `cantranslate` 命令行参数解析（与 `CAN PDF` 一致） | 高（独立于 CLI 边界） | 低（Rust 生态主流） |
| `futures-util` | `0.3` | MIT OR Apache-2.0 | HTTP 响应字节流异步迭代 | 高 | 低（rust-lang 维护） |
| `keyring` | `3` | MIT OR Apache-2.0 | 操作系统凭据存储（Windows Credential Manager / macOS Keychain），隔离 API Key | 高 | 低 |
| `libloading` | `0.8` | ISC | 动态加载预编译 LiteRT-LM C ABI 动态库（`litert-lm.dll` / `liblitert-lm.dylib`） | 高（可替换为静态链接或 `dlopen`） | 低（Rust FFI 事实标准） |
| `reqwest` | `0.12` | MIT OR Apache-2.0 | Ollama 与云端 API HTTP/流式客户端（使用纯 Rust `rustls-tls`，避免系统 OpenSSL 跨平台差异） | 中（仅存在于 `can-translate-providers`） | 低（主流 HTTP 客户端） |
| `rusqlite` | `0.32` | MIT | 本地 SQLite 数据库（providers/models/history/settings 持久化，`bundled` 编译内置 SQLite） | 高 | 低 |
| `serde` | `1` | MIT OR Apache-2.0 | 数据模型序列化与反序列化 | 标准依赖 | 低 |
| `serde_json` | `1` | MIT OR Apache-2.0 | Ollama/云端 API 及 `--json` 信封 JSON 编解码 | 标准依赖 | 低 |
| `thiserror` | `2` | MIT OR Apache-2.0 | 结构化错误类型定义与错误映射 | 高（可手写 `Display`/`Error`） | 低（dtolnay 维护） |
| `tokio` | `1` | MIT | 统一异步运行时（全 Workspace 仅引入一套） | 统一运行时 | 低（Rust 异步事实标准） |
| `tokio-util` | `0.7` | MIT | `CancellationToken` 协作式任务取消 | 高 | 低（Tokio 官方） |
| `uuid` | `1` | MIT OR Apache-2.0 | 生成 `TranslationRequest` 唯一 `id` | 高 | 低 |

## 依赖审计约束

- 全 Workspace 仅引入**一套**异步运行时（`tokio`）、**一套** HTTP 客户端（`reqwest` + `rustls-tls`）、**一套**序列化框架（`serde` + `serde_json`）。
- 未引入任何 GPL / AGPL / 商业专有许可依赖。
- 后续里程碑（SQLite、`keyring`、语言检测、Tauri 2、前端包）新增依赖时必须同步更新本表，并在 M6 生成完整 SBOM。
