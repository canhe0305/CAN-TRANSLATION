# CAN TRANSLATE
## 产品与工程白皮书 v1.0

**Product:** Can Translate  
**Tagline:** Anything you read, in your language.  
**Architecture:** Rust Core · Local-first · Provider-independent  
**Platforms:** macOS + Windows  
**Initial Release:** Translation Core + Quick Translate  
**Document Status:** Engineering Specification  
**Date:** 2026-12-05

---

# 1. 产品定义

## 1.1 产品目标

Can Translate 是一个以本地优先为原则的跨平台 AI 翻译工具。

它提供统一的翻译能力，支持本地模型、云端模型和自定义模型接口，并通过桌面应用、全局快捷操作和可扩展接口，使翻译能力能够在不同应用与工作流程中使用。

产品不绑定单一模型、模型供应商或云端服务。

Can Translate 的主要目标是：

1. 降低本地 AI 翻译的使用门槛。
2. 提供可靠、自然、可控制的双向翻译。
3. 让不同模型能够通过统一接口提供翻译能力。
4. 让翻译成为可以在不同软件之间调用的独立能力。
5. 为后续 Can Word、Can PDF 和浏览器扩展提供统一翻译服务。

## 1.2 产品原则

- **原则一：Local-first** — 默认优先使用本地模型。没有配置云端 API 时，用户仍然可以完成完整的基本翻译流程。
- **原则二：Provider-independent** — 翻译逻辑不得与 Ollama、OpenAI 或其他模型供应商绑定。更换模型不应要求修改翻译核心。
- **原则三：Translation-first** — 翻译是主要任务。聊天、内容生成和自由对话不应成为主界面的默认交互方式。
- **原则四：Meaning preservation** — 首先保证语义忠实。润色、改写、语气转换与解释术语必须是用户明确选择的独立操作。
- **原则五：Low-friction** — 普通用户不需要了解 API、端口、模型参数或运行环境。复杂配置应由应用自动处理。
- **原则六：Cross-platform consistency** — macOS 和 Windows 共享同一翻译核心、模型接口和业务逻辑，不允许形成两套不同的翻译实现。
- **原则七：Lightweight** — 不打包不必要的模型、不重复实现已有成熟功能、不引入没有明确价值的后台服务。

---

# 2. 首版产品范围

## 2.1 必须交付的功能

- macOS 和 Windows 桌面应用。
- 双向文本翻译、自动语言识别、手动指定源语言和目标语言。
- Ollama 自动检测、模型发现、模型下载、选择和删除。
- OpenAI 兼容 API、Anthropic API 适配、自定义 API 配置。
- 本地优先的模型选择策略、流式翻译、取消翻译、基础错误诊断、基础模型设置。
- 全局快捷键、选中文字后快速翻译、剪贴板翻译、悬浮翻译窗口、原文与译文复制、翻译历史。

## 2.2 首版不做的功能

PDF/DOCX 文档翻译、浏览器整页翻译与扩展、复杂术语管理系统、云端账户与同步、用户社区、模型训练与自建模型托管、多人协作、独立插件市场。

## 2.3 首版产品验收目标

用户安装 Can Translate 后，应能够打开软件、自动检测 Ollama 并发现模型、无模型时选择推荐模型下载、完成中英双向翻译、在外部应用使用全局快捷键翻译、无需手动填写 Ollama 地址、按需配置云端模型、本地不可用时获得清晰错误提示。

---

# 3. 系统总体架构

五层架构：

- **Presentation Layer**：Main Window、Translation Panel、Quick Translate Window、Settings、Model Manager、History（不直接调用 Ollama 或云端 API）。
- **Application Layer**：Translation Request、Provider Selection、Task Lifecycle、Cancellation、Settings/History Management、Error Mapping。
- **Translation Core**：Language Detection、Translation Context、Prompt Construction、Translation Mode、Output Normalization、Text Segmentation、Streaming Assembly（不得依赖具体 UI）。
- **Provider Layer**：Ollama、OpenAI Compatible、Anthropic 实现统一 `TranslationProvider` Trait。
- **Platform Layer**：Global Shortcut、Clipboard、Text Selection、Floating Window、Native Notifications、System Credential Storage、Application Lifecycle。

---

# 4. 技术栈与工程约束

- 核心语言：Rust。
- 桌面界面：对齐现存姐妹项目 `CAN PDF` 已验证的 Tauri 2 + React/TypeScript + Vite 方案（记录于 `docs/decisions/0001-technology-stack.md`），但不引入 Stirling-PDF 的第三方庞大前端与 Java 依赖。
- 依赖原则：优先 Rust 官方与成熟 MIT/Apache-2.0/BSD 生态，记录依赖用途、许可证与版本于 `LICENSES.md`。
- 网络架构：首版无自建云端服务器；本地模型直连本机服务；云端模型直连用户配置的 API；翻译内容与 API Key 不上传自有服务器。

---

# 5. Translation Core 与 Provider 接口规范

核心数据结构包括 `TranslationRequest`、`Language`、`TranslationMode`（默认 `Faithful`）、`TranslationResult`、`TranslationEvent`（`Started` / `Token` / `Completed` / `Failed` / `Cancelled`），以及 `TranslationProvider` 与 `TranslationService` 统一接口（详见 `docs/decisions/0002-provider-interface.md` 与 `ARCHITECTURE.md`）。

翻译规则严格保证：保留事实、论证关系、专有名词、数字/单位/日期/引用与段落结构；不擅自增删、不做摘要、不输出无关说明；保护代码、URL、公式与特殊标记。

---

# 6. 安全与隐私原则

1. 本地模型默认不发送文本到云端，不自动切换到云端模型。
2. 云端请求必须经用户配置；API Key 存放在操作系统凭据存储（Windows Credential Manager / macOS Keychain），不落入普通数据库、JSON 配置或日志。
3. 日志中不记录完整翻译正文与 API Key。
4. 剪贴板仅在用户主动触发时读取，不后台持续监听，不无提示覆盖原剪贴板。
5. 取消任务后立即中止网络请求与流式生成。

---

# 7. 开发里程碑与执行规范

- **M0**：项目检查、ADR、最小 Workspace、Ollama 连接实测原型与 M0 报告。
- **M1**：Translation Core（语言识别、Prompt Builder、保护器、流式与取消、错误映射、单元测试）。
- **M2**：Ollama Provider、模型管理、`cantranslate` CLI 与 `cantranslate mcp` 闭环。
- **M3**：SQLite 存储、OS 凭据存储、OpenAI Compatible & Anthropic Providers、Local-first 路由。
- **M4**：Tauri 2 主桌面窗口与设置页（对齐 CAN PDF 视觉体系）。
- **M5**：Quick Translate 全局快捷键、划词/剪贴板安全适配器与悬浮窗。
- **M6**：翻译质量多体裁测试集、跨平台打包、SBOM/许可证审计与发布准备。

所有里程碑遵循：先检查后修改、绝不伪造测试结果、分阶段编译测试提交、保持文档与实现同步。
