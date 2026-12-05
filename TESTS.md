# TESTS.md — 测试记录与 M0 验证报告

> 原则：所有“通过”结论均来自真实运行输出；当前主机未覆盖的平台或尚未拉取的模型，必须明确标记为“未验证 / 待后续里程碑实测”。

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
