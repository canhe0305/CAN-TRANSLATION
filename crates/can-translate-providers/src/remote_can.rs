use async_trait::async_trait;
use can_protocol::{
    CanEnvelope, HealthApiResponse, TranslateApiRequest, TranslateApiResponse,
};
use can_translate_core::{
    ConnectionStatus, ErrorCode, Language, ModelInfo, PreparedTranslationRequest, ProviderError,
    ProviderKind, TranslationError, TranslationEvent, TranslationMode, TranslationProvider,
    TranslationResult, TranslationStatus, TranslationStream,
};
use futures_util::StreamExt;
use reqwest::StatusCode;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

pub const REMOTE_CAN_PROVIDER_ID: &str = "remote_can";

#[derive(Debug, Clone)]
pub struct RemoteCanConfig {
    pub base_url: String,
    pub api_key: String,
    pub default_model: Option<String>,
    pub timeout: Duration,
}

impl RemoteCanConfig {
    pub fn new(base_url: impl Into<String>, api_key: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into(),
            api_key: api_key.into(),
            default_model: None,
            timeout: Duration::from_secs(90),
        }
    }
}

pub struct RemoteCanProvider {
    config: RemoteCanConfig,
    client: reqwest::Client,
    active_tasks: Arc<Mutex<HashMap<String, CancellationToken>>>,
}

impl RemoteCanProvider {
    pub fn new(config: RemoteCanConfig) -> Result<Self, ProviderError> {
        let base_url = normalize_base_url(&config.base_url);
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| ProviderError::InvalidResponse {
                detail: format!("failed to build HTTP client: {e}"),
            })?;

        Ok(Self {
            config: RemoteCanConfig { base_url, ..config },
            client,
            active_tasks: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    fn endpoint(&self, suffix: &str) -> String {
        format!("{}{suffix}", self.config.base_url)
    }

    fn map_err(&self, err: reqwest::Error) -> ProviderError {
        if err.is_timeout() {
            return ProviderError::Timeout {
                timeout_secs: self.config.timeout.as_secs(),
            };
        }
        ProviderError::NetworkUnavailable {
            detail: format_reqwest_error(&err),
        }
    }
}

fn format_reqwest_error(err: &reqwest::Error) -> String {
    use std::error::Error as _;
    let mut parts = vec![err.to_string()];
    let mut cur = err.source();
    while let Some(src) = cur {
        parts.push(src.to_string());
        cur = src.source();
    }
    parts.join(" -> ")
}

fn normalize_base_url(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    let without_v1 = trimmed
        .strip_suffix("/v1")
        .unwrap_or(trimmed)
        .trim_end_matches('/');
    // Tailscale Serve (*.ts.net without explicit port) serves HTTPS and redirects HTTP -> HTTPS,
    // which causes HTTP clients to strip the Authorization header on redirect.
    if let Some(rest) = without_v1.strip_prefix("http://") {
        let host = rest.split('/').next().unwrap_or("");
        if host.ends_with(".ts.net") && !host.contains(':') {
            return format!("https://{rest}");
        }
    }
    without_v1.to_string()
}

fn language_to_code(lang: &Language) -> String {
    match lang {
        Language::Auto => "auto".to_string(),
        Language::ChineseSimplified => "zh-CN".to_string(),
        Language::ChineseTraditional => "zh-TW".to_string(),
        Language::English => "en".to_string(),
        Language::Japanese => "ja".to_string(),
        Language::Korean => "ko".to_string(),
        Language::French => "fr".to_string(),
        Language::German => "de".to_string(),
        Language::Spanish => "es".to_string(),
        Language::Other(s) => s.clone(),
    }
}

fn mode_to_name(mode: TranslationMode) -> &'static str {
    match mode {
        TranslationMode::Faithful => "faithful",
        TranslationMode::Natural => "natural",
        TranslationMode::Academic => "academic",
        TranslationMode::Technical => "technical",
        TranslationMode::Literal => "literal",
    }
}

#[derive(Deserialize)]
struct ModelsResponse {
    #[serde(default)]
    data: Vec<RemoteModelItem>,
}

#[derive(Deserialize)]
struct RemoteModelItem {
    id: String,
    #[serde(default)]
    owned_by: Option<String>,
}

#[async_trait]
impl TranslationProvider for RemoteCanProvider {
    fn provider_id(&self) -> &str {
        REMOTE_CAN_PROVIDER_ID
    }

    async fn check_connection(&self) -> Result<ConnectionStatus, ProviderError> {
        if self.config.base_url.is_empty() {
            return Ok(ConnectionStatus {
                provider_id: REMOTE_CAN_PROVIDER_ID.to_string(),
                kind: ProviderKind::OpenAiCompatible,
                endpoint: String::new(),
                reachable: false,
                version: None,
                detail: Some("未配置远程设备地址".to_string()),
            });
        }

        let url = self.endpoint("/v1/health");
        let mut req = self.client.get(&url).timeout(Duration::from_secs(12));
        if !self.config.api_key.trim().is_empty() {
            req = req.bearer_auth(self.config.api_key.trim());
        }

        match req.send().await {
            Ok(resp) => {
                let status = resp.status();
                if !status.is_success() {
                    return Ok(ConnectionStatus {
                        provider_id: REMOTE_CAN_PROVIDER_ID.to_string(),
                        kind: ProviderKind::OpenAiCompatible,
                        endpoint: self.config.base_url.clone(),
                        reachable: false,
                        version: None,
                        detail: Some(format!("HTTP {status}")),
                    });
                }
                let env: CanEnvelope<HealthApiResponse> =
                    resp.json().await.map_err(|e| ProviderError::InvalidResponse {
                        detail: format!("invalid health payload: {e}"),
                    })?;
                if let Some(health) = env.data {
                    Ok(ConnectionStatus {
                        provider_id: REMOTE_CAN_PROVIDER_ID.to_string(),
                        kind: ProviderKind::OpenAiCompatible,
                        endpoint: self.config.base_url.clone(),
                        reachable: health.ready,
                        version: Some(health.version),
                        detail: Some(format!("{} · {}", health.provider, health.model)),
                    })
                } else {
                    Ok(ConnectionStatus {
                        provider_id: REMOTE_CAN_PROVIDER_ID.to_string(),
                        kind: ProviderKind::OpenAiCompatible,
                        endpoint: self.config.base_url.clone(),
                        reachable: false,
                        version: None,
                        detail: env.error,
                    })
                }
            }
            Err(err) => Ok(ConnectionStatus {
                provider_id: REMOTE_CAN_PROVIDER_ID.to_string(),
                kind: ProviderKind::OpenAiCompatible,
                endpoint: self.config.base_url.clone(),
                reachable: false,
                version: None,
                detail: Some(format_reqwest_error(&err)),
            }),
        }
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        if self.config.base_url.is_empty() {
            return Ok(Vec::new());
        }
        let url = self.endpoint("/v1/models");
        let mut req = self.client.get(&url).timeout(Duration::from_secs(8));
        if !self.config.api_key.trim().is_empty() {
            req = req.bearer_auth(self.config.api_key.trim());
        }
        let resp = req.send().await.map_err(|e| self.map_err(e))?;
        let status = resp.status();
        if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
            return Err(ProviderError::InvalidCredentials {
                provider_id: REMOTE_CAN_PROVIDER_ID.to_string(),
            });
        }
        if !status.is_success() {
            return Err(ProviderError::InvalidResponse {
                detail: format!("remote /v1/models returned HTTP {status}"),
            });
        }

        let parsed: ModelsResponse = resp
            .json()
            .await
            .map_err(|e| ProviderError::InvalidResponse {
                detail: format!("invalid models response: {e}"),
            })?;

        let mut models: Vec<ModelInfo> = parsed
            .data
            .into_iter()
            .map(|m| ModelInfo {
                id: m.id.clone(),
                name: match m.owned_by {
                    Some(owner) if !owner.is_empty() && owner != "can-translate" => {
                        format!("{} ({owner})", m.id)
                    }
                    _ => m.id,
                },
                provider_id: REMOTE_CAN_PROVIDER_ID.to_string(),
                size_bytes: None,
                parameter_size: None,
                quantization: None,
                installed: true,
            })
            .collect();

        if models.is_empty() {
            if let Some(default_model) = &self.config.default_model {
                models.push(ModelInfo {
                    id: default_model.clone(),
                    name: default_model.clone(),
                    provider_id: REMOTE_CAN_PROVIDER_ID.to_string(),
                    size_bytes: None,
                    parameter_size: None,
                    quantization: None,
                    installed: true,
                });
            }
        }
        Ok(models)
    }

    async fn translate(
        &self,
        prepared: PreparedTranslationRequest,
    ) -> Result<TranslationStream, ProviderError> {
        if self.config.base_url.is_empty() {
            return Err(ProviderError::NetworkUnavailable {
                detail: "远程 CAN 设备地址尚未配置".to_string(),
            });
        }

        let request_id = prepared.request.id.clone();
        let cancel_token = CancellationToken::new();
        {
            let mut guard = self.active_tasks.lock().unwrap();
            guard.insert(request_id.clone(), cancel_token.clone());
        }

        let model_id = if prepared.model_id.trim().is_empty()
            || prepared.model_id == "can-translate-local"
        {
            self.config.default_model.clone()
        } else {
            Some(prepared.model_id.clone())
        };

        let api_req = TranslateApiRequest {
            text: prepared.request.source_text.clone(),
            source_language: language_to_code(&prepared.request.source_language),
            target_language: language_to_code(&prepared.request.target_language),
            mode: mode_to_name(prepared.request.mode).to_string(),
            context: prepared.request.context.clone(),
            provider_id: None,
            model_id: model_id.clone(),
            priority: "high".to_string(),
        };

        let use_stream = prepared.request.stream;
        let url = if use_stream {
            self.endpoint("/v1/translate/stream")
        } else {
            self.endpoint("/v1/translate")
        };

        let mut req_builder = self
            .client
            .post(&url)
            .timeout(self.config.timeout)
            .json(&api_req);
        if !self.config.api_key.trim().is_empty() {
            req_builder = req_builder.bearer_auth(self.config.api_key.trim());
        }

        let resp = tokio::select! {
            _ = cancel_token.cancelled() => {
                let mut guard = self.active_tasks.lock().unwrap();
                guard.remove(&request_id);
                return Err(ProviderError::Cancelled);
            }
            res = req_builder.send() => {
                res.map_err(|e| self.map_err(e))?
            }
        };

        let status = resp.status();
        if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
            let mut guard = self.active_tasks.lock().unwrap();
            guard.remove(&request_id);
            return Err(ProviderError::InvalidCredentials {
                provider_id: REMOTE_CAN_PROVIDER_ID.to_string(),
            });
        }
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            let mut guard = self.active_tasks.lock().unwrap();
            guard.remove(&request_id);
            return Err(ProviderError::InvalidResponse {
                detail: format!("HTTP {status}: {body}"),
            });
        }

        let (tx, rx) = mpsc::channel(64);
        let active_tasks = Arc::clone(&self.active_tasks);
        let task_token = cancel_token.clone();
        let req_id_clone = request_id.clone();
        let source_text = prepared.request.source_text.clone();
        let fallback_model = model_id.unwrap_or_else(|| "can-translate-local".to_string());

        tokio::spawn(async move {
            let started = Instant::now();
            let _ = tx.send(TranslationEvent::Started).await;

            if !use_stream {
                match resp.json::<CanEnvelope<TranslateApiResponse>>().await {
                    Ok(env) if env.ok => {
                        if let Some(data) = env.data {
                            let _ = tx
                                .send(TranslationEvent::Completed(TranslationResult {
                                    request_id: req_id_clone.clone(),
                                    source_text,
                                    translated_text: data.translated_text,
                                    detected_language: data
                                        .detected_source_language
                                        .as_deref()
                                        .map(Language::from_code),
                                    provider_id: REMOTE_CAN_PROVIDER_ID.to_string(),
                                    model_id: data.model_id,
                                    duration_ms: data.duration_ms,
                                    status: TranslationStatus::Completed,
                                }))
                                .await;
                        }
                    }
                    Ok(env) => {
                        let _ = tx
                            .send(TranslationEvent::Failed(TranslationError::new(
                                ErrorCode::InvalidOutput,
                                env.error.unwrap_or_else(|| "远程翻译失败".to_string()),
                                "请检查远程设备上的模型状态。",
                            )))
                            .await;
                    }
                    Err(e) => {
                        let _ = tx
                            .send(TranslationEvent::Failed(TranslationError::new(
                                ErrorCode::InvalidOutput,
                                format!("解析远程响应失败: {e}"),
                                "请确认远程 CAN Translate 版本兼容。",
                            )))
                            .await;
                    }
                }
                let mut guard = active_tasks.lock().unwrap();
                guard.remove(&req_id_clone);
                return;
            }

            let mut byte_stream = resp.bytes_stream();
            let mut buffer = String::new();
            let mut accumulated = String::new();
            let mut finished = false;

            loop {
                tokio::select! {
                    _ = task_token.cancelled() => {
                        let _ = tx.send(TranslationEvent::Cancelled).await;
                        finished = true;
                        break;
                    }
                    next = byte_stream.next() => {
                        match next {
                            Some(Ok(bytes)) => {
                                buffer.push_str(&String::from_utf8_lossy(&bytes));
                                while let Some(pos) = buffer.find("\n\n") {
                                    let frame = buffer[..pos].to_string();
                                    buffer = buffer[pos + 2..].to_string();
                                    if let Some(ev) = parse_can_sse_frame(&frame) {
                                        match ev {
                                            CanSseEvent::Token(tok) => {
                                                accumulated.push_str(&tok);
                                                if tx.send(TranslationEvent::Token(tok)).await.is_err() {
                                                    finished = true;
                                                    break;
                                                }
                                            }
                                            CanSseEvent::Done(res) => {
                                                let final_text = if res.translated_text.is_empty() {
                                                    accumulated.clone()
                                                } else {
                                                    res.translated_text
                                                };
                                                let _ = tx.send(TranslationEvent::Completed(TranslationResult {
                                                    request_id: req_id_clone.clone(),
                                                    source_text: source_text.clone(),
                                                    translated_text: final_text,
                                                    detected_language: res.detected_source_language.as_deref().map(Language::from_code),
                                                    provider_id: REMOTE_CAN_PROVIDER_ID.to_string(),
                                                    model_id: res.model_id,
                                                    duration_ms: res.duration_ms,
                                                    status: TranslationStatus::Completed,
                                                })).await;
                                                finished = true;
                                                break;
                                            }
                                            CanSseEvent::Error(msg) => {
                                                let _ = tx.send(TranslationEvent::Failed(TranslationError::new(
                                                    ErrorCode::InvalidOutput,
                                                    msg,
                                                    "请检查远程 CAN Translate 服务状态。",
                                                ))).await;
                                                finished = true;
                                                break;
                                            }
                                        }
                                    }
                                }
                                if finished {
                                    break;
                                }
                            }
                            Some(Err(e)) => {
                                let _ = tx.send(TranslationEvent::Failed(TranslationError::new(
                                    ErrorCode::NetworkUnavailable,
                                    format!("远程流中断: {e}"),
                                    "请检查 Tailscale 或局域网连接。",
                                ))).await;
                                finished = true;
                                break;
                            }
                            None => break,
                        }
                    }
                }
            }

            if !finished {
                let _ = tx
                    .send(TranslationEvent::Completed(TranslationResult {
                        request_id: req_id_clone.clone(),
                        source_text,
                        translated_text: accumulated,
                        detected_language: None,
                        provider_id: REMOTE_CAN_PROVIDER_ID.to_string(),
                        model_id: fallback_model,
                        duration_ms: started.elapsed().as_millis() as u64,
                        status: TranslationStatus::Completed,
                    }))
                    .await;
            }

            let mut guard = active_tasks.lock().unwrap();
            guard.remove(&req_id_clone);
        });

        Ok(TranslationStream::new(request_id, rx, cancel_token))
    }

    async fn cancel(&self, request_id: &str) -> Result<(), ProviderError> {
        let token = self.active_tasks.lock().unwrap().remove(request_id);
        if let Some(t) = token {
            t.cancel();
        }
        Ok(())
    }
}

enum CanSseEvent {
    Token(String),
    Done(TranslateApiResponse),
    Error(String),
}

#[derive(Deserialize)]
struct SseTokenPayload {
    token: String,
}

#[derive(Deserialize)]
struct SseErrorPayload {
    error: String,
}

fn parse_can_sse_frame(frame: &str) -> Option<CanSseEvent> {
    let mut event_name = "";
    let mut data_lines = Vec::new();
    for line in frame.lines() {
        let line = line.trim_end_matches('\r');
        if let Some(ev) = line.strip_prefix("event:") {
            event_name = ev.trim();
        } else if let Some(data) = line.strip_prefix("data:") {
            data_lines.push(data.trim_start());
        }
    }
    if data_lines.is_empty() {
        return None;
    }
    let payload = data_lines.join("\n");
    match event_name {
        "token" => serde_json::from_str::<SseTokenPayload>(&payload)
            .ok()
            .map(|p| CanSseEvent::Token(p.token)),
        "done" => serde_json::from_str::<TranslateApiResponse>(&payload)
            .ok()
            .map(CanSseEvent::Done),
        "error" => serde_json::from_str::<SseErrorPayload>(&payload)
            .ok()
            .map(|p| CanSseEvent::Error(p.error)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_base_url_with_or_without_v1() {
        assert_eq!(
            normalize_base_url("https://win-pc.tailnet.ts.net/"),
            "https://win-pc.tailnet.ts.net"
        );
        assert_eq!(
            normalize_base_url("http://127.0.0.1:17890/v1/"),
            "http://127.0.0.1:17890"
        );
    }

    #[test]
    fn parses_can_sse_frames() {
        let tok_frame = "event: token\ndata: {\"token\":\"你好\"}";
        match parse_can_sse_frame(tok_frame) {
            Some(CanSseEvent::Token(t)) => assert_eq!(t, "你好"),
            _ => panic!("expected token event"),
        }

        let done_frame = "event: done\ndata: {\"translated_text\":\"你好世界\",\"detected_source_language\":\"en\",\"target_language\":\"zh-CN\",\"provider_id\":\"litert\",\"model_id\":\"gemma-4-E2B-it.litertlm\",\"duration_ms\":42}";
        match parse_can_sse_frame(done_frame) {
            Some(CanSseEvent::Done(res)) => {
                assert_eq!(res.translated_text, "你好世界");
                assert_eq!(res.duration_ms, 42);
            }
            _ => panic!("expected done event"),
        }

        let err_frame = "event: error\ndata: {\"error\":\"model missing\"}";
        match parse_can_sse_frame(err_frame) {
            Some(CanSseEvent::Error(msg)) => assert_eq!(msg, "model missing"),
            _ => panic!("expected error event"),
        }
    }
}
