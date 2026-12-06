# TESTS.md — 测试记录与 M0 验证报告

> 原则：所有“通过”结论均来自真实运行输出；当前主机未覆盖的平台或尚未拉取的模型，必须明确标记为“未验证 / 待后续里程碑实测”。

---

## M3–M6 验收报告（存储/云端 Provider/桌面端/Quick Translate/发布构建 · 2026-12-06）

### 1. Rust 核心工作区测试（32/32 通过，0 warnings）

- `can-translate-core`：13 项单元 + 7 项集成测试通过
- `can-translate-platform`：1 项实机内存/磁盘探测通过
- `can-translate-providers`：10 项单元测试通过（含 LiteRT-LM、Ollama、OpenAI SSE、Anthropic SSE、安全下载/删除）
- `can-translate-storage`：1 项 SQLite 历史搜索/隐私开关/删除测试通过

### 2. 桌面前端与 Tauri 2 发布构建

- **前端构建**：`apps/desktop/web` 执行 `tsc --noEmit && vite build` **0 错误**（457 ms，总产物体积 `257 kB` / gzip `79 kB`）。
- **桌面端编译**：`apps/desktop/src-tauri` 执行 `cargo build --release`（LTO + strip）编译成功，并放置 `litert-lm.dll`、`dxcompiler.dll`、`dxil.dll` 至同级运行目录。
- **桌面启动冒烟测试**：启动 `can-translate.exe` 后保持稳定运行（`Running=True`），无崩溃、无缺失 DLL 报错。

### 3. 尚未在本机验证的项（诚实标注）

- **macOS 打包与实机运行**：当前主机为 Windows 11，macOS（`aarch64-apple-darwin` / `x86_64-apple-darwin`）将通过 `.github/workflows/release.yml` 编译并在 Mac 真机完成安装、Accessibility 划词权限与 Metal GPU 验收。
- **Quick Translate 跨应用实测**：Windows `SendInput` 划词与剪贴板恢复逻辑已编译就绪，待用户在真实办公/浏览器/编辑器场景交互验收。

---

## M2 验收报告（平台资源探测、模型管理与 MCP 闭环 · 2026-12-06）

### 1. 编译与自动化测试（29/29 通过，0 warnings）

- `can-translate-core`：13 项单元 + 7 项集成测试通过
- `can-translate-platform`：1 项实机内存/磁盘探测测试通过（`detects_real_host_memory_and_disk`）
- `can-translate-providers`：8 项单元测试通过（含 `download::tests::rejects_path_traversal_on_delete`）

### 2. 本机真机实测（Windows 11 + RTX 4080）

| # | 验证项 | 实际结果 | 状态 |
|---|---|---|---|
| 1 | `cantranslate detect` | 识别 `windows/x86_64`、`~63 GB` RAM（`High16GbPlus`）、`~89 GB` 可用磁盘；自动发现 `litert-lm.dll` (`C-API 1.1.0`) 与本地 `E2B` / `E4B` 模型 | ✅ 通过 |
| 2 | `cantranslate models recommended` | 正确读取 `config/recommended-models.json`（含 `min_ram_gb` 分层与国内魔搭/HF 镜像地址） | ✅ 通过 |
| 3 | `cantranslate mcp` (`initialize` / `tools/list` / `tools/call`) | 完整通过 JSON-RPC 2.0 (`2024-11-05`) 握手；`translate_detect_language` 识别 `chinese_traditional`；`translate_health` 返回双引擎与硬件状态；`translate_text` 本地输出 `"本地优先的 MCP 翻译有效。"`（`3029 ms`） | ✅ 通过 |

---

## LiteRtProvider（纯 Rust FFI ↔ C ABI 1.1.0）真机验收（2026-12-05）

### 1. 编译与自动化测试（27/27 通过，0 warnings）

- `can-translate-core` 单元测试：**13/13 通过**
- `can-translate-core` 服务集成测试：**7/7 通过**
- `can-translate-providers` 单元测试：**7/7 通过**（新增 `LiteRtBackend` 解析、模型参数识别、LiteRT JSON 消息构建与流式 Chunk JSON 文本提取测试）

### 2. 本机 Windows 11 + RTX 4080 端到端实测（零 Python，纯 Rust `cantranslate`）

| # | 验证项 | 实际结果 | 状态 |
|---|---|---|---|
| 1 | `cantranslate --json detect` | 自动加载 `litert-lm.dll`（`C-API 1.1.0`, `gpu`），发现 `gemma-4-E2B-it.litertlm` (`2.41 GiB`) 与 `gemma-4-E4B-it.litertlm` (`3.41 GiB`) | ✅ 通过 |
| 2 | EN → ZH 流式翻译（`gemma-4-E2B-it.litertlm`） | `本地优先的翻译运行在 Rust 和 C++ 中，没有 Python。`（含冷加载全流程 `2614 ms`） | ✅ 通过 |
| 3 | EN → ZH + 代码/URL 保护（`technical`） | `调用 `litert_lm_conversation_cancel_process()` 并查看 https://ai.google.dev/edge/litert-lm。`（`2647 ms`） | ✅ 通过 |
| 4 | ZH → EN 双向翻译（`auto → en`） | 自动识别 `chinese_simplified`，输出忠实英文译文（`2810 ms`） | ✅ 通过 |

---

## M1 验收报告（Translation Core · 2026-12-05）

### 1. 编译与自动化测试（23/23 通过，0 warnings）

命令：`cargo test --workspace`

- `can-translate-core` 单元测试（**13/13 通过**）：
  - 语言识别（4 项）：简繁中文独立区分、日/韩/法/德/西语识别、短文本不确定安全回退、手动指定源语言强制覆盖。
  - 文本保护器（4 项）：URL + 行内代码 + 行内公式保护与空格容错还原、围栏代码块原样保护、货币金额 `$100` 不误判为公式、纯代码段识别。
  - 输出规范化（2 项）：去除模型偶发前缀（如 `译文：`）并保留段落换行、仅在原文非代码块时剥离外层多余代码围栏。
  - 长文本分段（3 项）：短文本不分段、多段落无损切分与重组、超长单段按句末标点切分。
- `can-translate-core` 服务集成测试（`tests/service_tests.rs`，**7/7 通过**）：
  - `streams_and_restores_split_placeholders_seamlessly` — 跨 chunk 边界拆分的占位符（`[[CAN_` + `KEEP_0]]`）在流式输出中实时无缝还原。
  - `cancels_in_flight_translation_via_service_cancel` — `service.cancel(request_id)` 即时终止流式翻译并回调底层 Provider `cancel`。
  - `switches_providers_without_changing_core_logic` — `ProviderRegistry` 动态切换本地/云端 Provider，Core 零改动。
  - `never_silently_falls_back_to_cloud_when_local_provider_is_missing` — 默认本地供应商缺失时拒绝静默上传至已注册云端供应商。
  - `splits_long_text_with_previous_context_and_preserves_paragraphs` — 长文本分段调用、自动注入上一段 `PreviousText` 上下文、原样拼回 `\n\n`。
  - `short_circuits_pure_code_blocks_without_calling_provider` — 纯代码块短路原样返回，0 次模型调用。
  - `enforces_input_guards_and_redacts_log_summaries` — 空输入/超长输入拦截 + `RedactedLogSummary` 绝不泄露翻译正文。
- `can-translate-providers` 单元测试（**3/3 通过**）：NDJSON 解析、空行忽略、HTTP 404 模型缺失分类。

### 2. 本机 Ollama 端到端实测（经由 `DefaultTranslationService`）

| # | 验证项 | 实际结果 | 状态 |
|---|---|---|---|
| 1 | `auto → zh-CN` (`technical`) + URL/代码/公式保护 | 本地识别 `english`；`https://ollama.com/library/translategemma`、`` `cargo test` ``、`$E = mc^2$` 全部原样保留（`3064 ms`） | ✅ 通过 |
| 2 | `auto → en` (`faithful`) 繁体中文识别 | 本地识别 `chinese_traditional`；译文忠实完整（`278 ms`） | ✅ 通过 |

### 3. 架构与依赖审查

- `can-translate-core` **零 新增第三方运行时依赖**（仅 `dev-dependencies` 引入工作区已有 `serde_json`），**零 `tauri`/UI 依赖**。
- 下一阶段进入 **M2：Ollama Provider 完整能力（模型拉取进度/取消、删除、设备资源探测）+ `cantranslate` CLI & `cantranslate mcp` 闭环**。

---

## M0 技术验证报告（2026-12-05）

### 1. 本机验证环境

| 项目 | 实测版本 / 状态 |
|---|---|
| 操作系统 | Windows (x86_64) |
| Rust / Cargo | `rustc 1.94.1` / `cargo 1.94.1`（位于 `C:\Users\Canhe\.cargo\bin`） |
| Node.js / npm | `v24.12.0` / `11.6.2` |
| Git | `2.49.0.windows.1` |
| 本地 Ollama | `C:\Users\Canhe\AppData\Local\Programs\Ollama\ollama.exe`，HTTP API 运行于 `http://127.0.0.1:11434`，版本 `0.40.19` |
| 姐妹项目检查 | 实地检查 `E:\AI CODING\CAN PDF`（Tauri 2 + Rust + React/TS + `canpdf` CLI/MCP）；`Can Word` 在本地磁盘尚不存在 |

### 2. 编译与单元测试

命令：`cargo test --workspace`

- 编译结果：**0 errors, 0 warnings**（`Finished test profile in 29.35s`）。
- `can-translate-core`：**4/4 通过**
  - `tests::parses_chinese_variants_distinctly` — ok
  - `tests::default_mode_is_faithful` — ok
  - `tests::maps_provider_errors_to_actionable_translation_errors` — ok
  - `tests::builds_faithful_prompt_with_optional_context` — ok
- `can-translate-providers`：**3/3 通过**
  - `ollama::tests::parses_valid_ollama_ndjson_chunk` — ok
  - `ollama::tests::ignores_blank_ndjson_lines` — ok
  - `ollama::tests::classifies_404_as_model_not_found` — ok

### 3. 本机 Ollama 真机实测结果

| # | 验证项 | 命令摘要 | 实际结果 | 状态 |
|---|---|---|---|---|
| 1 | Ollama 探测（文本） | `cantranslate detect` | `reachable: true`, `version: 0.40.19`, 发现 6 个本地模型（`qwen2.5:latest`, `llama3.2:3b`, `mistral-nemo:latest`, `llava:v1.6`, `nomic-embed-text:latest`, `llama3.2:latest`） | ✅ 通过 |
| 2 | Ollama 探测（JSON 信封） | `cantranslate --json detect` | 返回与 `canpdf --json` 同构的 `{ ok: true, command: "detect", data: ... }` | ✅ 通过 |
| 3 | 英译中流式翻译 | `cantranslate probe-translate --model qwen2.5:latest --from en --to zh-CN "Local-first translation keeps your reading private and fast."` | 流式输出：`本地优先翻译可以保持您的阅读私密且快速。`（`1422 ms`） | ✅ 通过 |
| 4 | 中译英双向翻译（JSON） | `cantranslate --json probe-translate --model qwen2.5:latest --from zh-CN --to en "本机优先的翻译核心不依赖任何单一模型供应商。"` | 返回 `ok: true`，译文：`The primary translation core for this device does not rely on any single model supplier.`（`211 ms`） | ✅ 通过 |
| 5 | 缺模型错误映射 | `cantranslate --json probe-translate --model translategemma:4b ...` | 退出码 `1`，`ok: false`，友好提示：`未找到模型：translategemma:4b（建议：请在模型管理中下载该模型，或切换为已安装的本地模型。）`，无原始堆栈 | ✅ 通过 |
| 6 | Ollama 离线降级 | `cantranslate --ollama-url http://127.0.0.1:19999 --json detect` | 退出码 `0`，`reachable: false`，`detail: "Ollama 服务未启动或不可达"`，`installed_models: []`，无崩溃 | ✅ 通过 |

### 4. TranslateGemma 候选模型可用性核查

- **官方库确认**：经核查 Ollama 官方模型库（`ollama.com/library/translategemma`），Google 基于 Gemma 3 发布的 `translategemma:4b`、`translategemma:12b`、`translategemma:27b` 均已在 Ollama 上线，支持 55 种语言。
- **本机安装状态**：本机当前尚未拉取 `translategemma:*`（遵循白皮书 §6.2 “模型下载必须由用户明确发起”原则，M0 阶段未自动后台拉取）。待 M2 实现交互式下载与进度取消功能时进行真机拉取与质量实测。

### 5. 未验证项与已知限制（诚实披露）

1. **macOS 编译与 Ollama 连接**：当前开发机为 Windows，未在 macOS 本机执行编译和实测；将在后续接入 GitHub Actions macOS 矩阵（`aarch64-apple-darwin` + `x86_64-apple-darwin`）并在 Mac 真机补齐验收。
2. **TranslateGemma 实测质量与体积**：尚未拉取到本地，实际下载体积、首次加载耗时与中英双向质量待 M2/M6 评测补录。
3. **默认 Shell PATH**：本机 Rust 工具链位于 `C:\Users\Canhe\.cargo\bin`，部分非登录终端需显式加入 PATH 后执行 `cargo`。

### 6. 下一阶段（M1）任务边界

M0 已达成停止条件。进入 **M1：Translation Core** 后将完成：
- 轻量本地语言识别（含简繁中文区分与短文本回退策略）；
- 完整 Prompt Builder（5 种模式 + 上下文管理 + 白皮书十条忠实规则）；
- 代码块、URL、公式与特殊标记保护/还原器；
- `TranslationService`、长文本分段策略、流式任务取消测试与日志脱敏验证。
