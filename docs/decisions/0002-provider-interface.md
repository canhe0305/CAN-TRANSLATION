# ADR 0002: TranslationProvider 统一接口、流式输出与取消机制

- **状态**：已采纳（M0）
- **日期**：2026-12-05
- **决策范围**：`can-translate-core` 与 `can-translate-providers` 之间的抽象契约

## 背景

白皮书 §6 要求：
- 所有本地与云端模型供应商（Ollama、OpenAI Compatible、Anthropic）必须实现统一 `TranslationProvider` Trait。
- 翻译核心不得因某个 Provider 的 API 结构差异而修改公共请求结构（`TranslationRequest`）。
- 必须原生支持流式 Token 输出与随时取消正在进行的翻译任务。

## 决策

### 1. 统一流式通道：`tokio::sync::mpsc::Receiver<TranslationEvent>`

`TranslationProvider::translate` 返回 `Result<TranslationStream, ProviderError>`，其中：

```rust
pub struct TranslationStream {
    pub request_id: String,
    pub receiver: tokio::sync::mpsc::Receiver<TranslationEvent>,
    pub cancel_token: tokio_util::sync::CancellationToken,
}
```

事件流严格按顺序发射：
- `TranslationEvent::Started`
- 0 到 N 个 `TranslationEvent::Token(String)`
- 终止事件三选一：`Completed(TranslationResult)`、`Failed(TranslationError)` 或 `Cancelled`

选择 `mpsc::Receiver` + `CancellationToken` 的理由：
- 与 `tokio` 原生兼容，无额外复杂 `Pin<Box<dyn Stream>>` 生命周期负担，代码可读性强；
- 调用方（Tauri IPC Channel、CLI 标准输出、MCP 汇总器）可以统一用 `while let Some(ev) = stream.receiver.recv().await` 消费；
- 取消时既可通过 `stream.cancel()` 触发，也可通过 `provider.cancel(request_id)` 按任务 ID 触发，双重保障立即中止底层 HTTP 流式读取。

### 2. Provider Trait 职责边界

```rust
#[async_trait]
pub trait TranslationProvider: Send + Sync {
    fn provider_id(&self) -> &str;
    async fn check_connection(&self) -> Result<ConnectionStatus, ProviderError>;
    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError>;
    async fn translate(
        &self,
        request: PreparedTranslationRequest,
    ) -> Result<TranslationStream, ProviderError>;
    async fn cancel(&self, request_id: &str) -> Result<(), ProviderError>;
}
```

关键说明：
- **Prompt 构造归属 Core，而非 Provider**：Core 将 `TranslationRequest` 组装为包含 `system_prompt` 与 `user_prompt` 的 `PreparedTranslationRequest` 后再交给 Provider；Provider 只负责协议编解码、鉴权与流式事件映射，确保不同供应商的翻译规则 100% 一致。
- **任务追踪**：每个 Provider 维护 `active_tasks: Mutex<HashMap<String, CancellationToken>>`，流结束或取消时自动移除，避免内存泄漏。
- **Ollama 协议适配**：使用官方 HTTP API（`GET /api/version`、`GET /api/tags`、`POST /api/chat` NDJSON 流；M2 补齐 `POST /api/pull` 与 `POST /api/delete`），默认地址 `http://127.0.0.1:11434`，支持配置覆盖但默认零配置。

### 3. 错误映射边界

Provider 只返回结构化 `ProviderError`（如 `ServiceNotRunning`、`ModelNotFound`、`Timeout`、`InvalidCredentials`、`NetworkUnavailable`、`InvalidResponse`），由 Core 统一映射为用户可理解的 `TranslationError` 与恢复建议，绝不向终端用户透传原始 panic 或未清洗堆栈。

## 后果

- 新增 OpenAI / Anthropic Provider（M3）时，只需实现同一个 Trait 并注册到 `ProviderRegistry`，`TranslationCore`、CLI、MCP 与桌面 UI 均零改动。
- 单元测试可直接使用内存 Mock Provider 精确验证流式拼接、取消竞态与错误映射。
