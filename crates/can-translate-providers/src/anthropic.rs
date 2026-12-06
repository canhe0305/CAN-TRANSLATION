use async_trait::async_trait;
use can_translate_core::{
    ConnectionStatus, ErrorCode, ModelInfo, PreparedTranslationRequest, ProviderError,
    ProviderKind, TranslationError, TranslationEvent, TranslationProvider, TranslationResult,
    TranslationStatus, TranslationStream,
};
use futures_util::StreamExt;
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

pub const ANTHROPIC_PROVIDER_ID: &str = "anthropic";
pub const DEFAULT_ANTHROPIC_ENDPOINT: &str = "https://api.anthropic.com";
const ANTHROPIC_VERSION: &str = "2023-06-01";

#[derive(Debug, Clone)]
pub struct AnthropicConfig {
    pub base_url: String,
    pub api_key: String,
    pub default_model: String,
    pub timeout: Duration,
}

impl Default for AnthropicConfig {
    fn default() -> Self {
        Self {
            base_url: DEFAULT_ANTHROPIC_ENDPOINT.to_string(),
            api_key: String::new(),
            default_model: "claude-sonnet-4-20250514".to_string(),
            timeout: Duration::from_secs(90),
        }
    }
}

pub struct AnthropicProvider {
    config: AnthropicConfig,
    client: reqwest::Client,
    active_tasks: Arc<Mutex<HashMap<String, CancellationToken>>>,
}

impl AnthropicProvider {
    pub fn new(config: AnthropicConfig) -> Result<Self, ProviderError> {
        let base_url = config.base_url.trim_end_matches('/').to_string();
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| ProviderError::InvalidResponse {
                detail: format!("failed to build HTTP client: {e}"),
            })?;

        Ok(Self {
            config: AnthropicConfig { base_url, ..config },
            client,
            active_tasks: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.config.base_url, path)
    }

    fn map_err(&self, err: reqwest::Error) -> ProviderError {
        if err.is_timeout() {
            return ProviderError::Timeout {
                timeout_secs: self.config.timeout.as_secs(),
            };
        }
        ProviderError::NetworkUnavailable {
            detail: err.to_string(),
        }
    }
}

#[derive(Serialize)]
struct MessagesRequest<'a> {
    model: &'a str,
    max_tokens: u32,
    stream: bool,
    system: &'a str,
    messages: [AnthropicMsg<'a>; 1],
}

#[derive(Serialize)]
struct AnthropicMsg<'a> {
    role: &'a str,
    content: &'a str,
}

#[derive(Deserialize)]
struct AnthropicStreamEvent {
    #[serde(rename = "type")]
    event_type: String,
    delta: Option<AnthropicDelta>,
}

#[derive(Deserialize)]
struct AnthropicDelta {
    text: Option<String>,
}

fn parse_anthropic_sse_data(line: &str) -> Result<Option<String>, ProviderError> {
    let trimmed = line.trim();
    let Some(data) = trimmed.strip_prefix("data:") else {
        return Ok(None);
    };
    let payload = data.trim();
    if payload.is_empty() {
        return Ok(None);
    }
    let parsed: AnthropicStreamEvent =
        serde_json::from_str(payload).map_err(|e| ProviderError::InvalidResponse {
            detail: format!("invalid Anthropic SSE event: {e}"),
        })?;
    if parsed.event_type == "content_block_delta" {
        if let Some(delta) = parsed.delta {
            return Ok(delta.text.filter(|t| !t.is_empty()));
        }
    }
    Ok(None)
}

#[async_trait]
impl TranslationProvider for AnthropicProvider {
    fn provider_id(&self) -> &str {
        ANTHROPIC_PROVIDER_ID
    }

    async fn check_connection(&self) -> Result<ConnectionStatus, ProviderError> {
        if self.config.api_key.trim().is_empty() {
            return Ok(ConnectionStatus {
                provider_id: ANTHROPIC_PROVIDER_ID.to_string(),
                kind: ProviderKind::Anthropic,
                endpoint: self.config.base_url.clone(),
                reachable: false,
                version: Some(ANTHROPIC_VERSION.to_string()),
                detail: Some("未配置 Anthropic API Key".to_string()),
            });
        }

        let resp = self
            .client
            .get(self.url("/v1/models"))
            .header("x-api-key", &self.config.api_key)
            .header("anthropic-version", ANTHROPIC_VERSION)
            .timeout(Duration::from_secs(10))
            .send()
            .await;

        match resp {
            Ok(r) if r.status().is_success() => Ok(ConnectionStatus {
                provider_id: ANTHROPIC_PROVIDER_ID.to_string(),
                kind: ProviderKind::Anthropic,
                endpoint: self.config.base_url.clone(),
                reachable: true,
                version: Some(ANTHROPIC_VERSION.to_string()),
                detail: None,
            }),
            Ok(r) => Ok(ConnectionStatus {
                provider_id: ANTHROPIC_PROVIDER_ID.to_string(),
                kind: ProviderKind::Anthropic,
                endpoint: self.config.base_url.clone(),
                reachable: false,
                version: Some(ANTHROPIC_VERSION.to_string()),
                detail: Some(format!("HTTP {}", r.status().as_u16())),
            }),
            Err(e) => Ok(ConnectionStatus {
                provider_id: ANTHROPIC_PROVIDER_ID.to_string(),
                kind: ProviderKind::Anthropic,
                endpoint: self.config.base_url.clone(),
                reachable: false,
                version: Some(ANTHROPIC_VERSION.to_string()),
                detail: Some(e.to_string()),
            }),
        }
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        Ok(vec![ModelInfo {
            id: self.config.default_model.clone(),
            name: self.config.default_model.clone(),
            provider_id: ANTHROPIC_PROVIDER_ID.to_string(),
            size_bytes: None,
            parameter_size: None,
            quantization: None,
            installed: false,
        }])
    }

    async fn translate(
        &self,
        prepared: PreparedTranslationRequest,
    ) -> Result<TranslationStream, ProviderError> {
        if self.config.api_key.trim().is_empty() {
            return Err(ProviderError::InvalidCredentials {
                provider_id: ANTHROPIC_PROVIDER_ID.to_string(),
            });
        }

        let model_id = if prepared.model_id.trim().is_empty() {
            self.config.default_model.clone()
        } else {
            prepared.model_id.clone()
        };

        let body = MessagesRequest {
            model: &model_id,
            max_tokens: 4096,
            stream: true,
            system: &prepared.system_prompt,
            messages: [AnthropicMsg {
                role: "user",
                content: &prepared.user_prompt,
            }],
        };

        let request_id = prepared.request.id.clone();
        let cancel_token = CancellationToken::new();
        if let Ok(mut g) = self.active_tasks.lock() {
            g.insert(request_id.clone(), cancel_token.clone());
        }

        let resp_res = tokio::select! {
            _ = cancel_token.cancelled() => {
                if let Ok(mut g) = self.active_tasks.lock() { g.remove(&request_id); }
                return Err(ProviderError::Cancelled);
            }
            r = self
                .client
                .post(self.url("/v1/messages"))
                .header("x-api-key", &self.config.api_key)
                .header("anthropic-version", ANTHROPIC_VERSION)
                .timeout(self.config.timeout)
                .json(&body)
                .send() => r,
        };

        let resp = match resp_res {
            Ok(r) => r,
            Err(e) => {
                if let Ok(mut g) = self.active_tasks.lock() {
                    g.remove(&request_id);
                }
                return Err(self.map_err(e));
            }
        };

        if !resp.status().is_success() {
            let st = resp.status();
            let err_body = resp.text().await.unwrap_or_default();
            if let Ok(mut g) = self.active_tasks.lock() {
                g.remove(&request_id);
            }
            if st == StatusCode::UNAUTHORIZED || st == StatusCode::FORBIDDEN {
                return Err(ProviderError::InvalidCredentials {
                    provider_id: ANTHROPIC_PROVIDER_ID.to_string(),
                });
            }
            return Err(ProviderError::InvalidResponse {
                detail: format!("HTTP {}: {}", st.as_u16(), err_body.trim()),
            });
        }

        let (tx, rx) = mpsc::channel(64);
        let active_tasks = Arc::clone(&self.active_tasks);
        let task_cancel = cancel_token.clone();
        let source_text = prepared.request.source_text;
        let req_id_task = request_id.clone();

        tokio::spawn(async move {
            let started_at = Instant::now();
            let _ = tx.send(TranslationEvent::Started).await;
            let mut byte_stream = resp.bytes_stream();
            let mut buffer = Vec::new();
            let mut accumulated = String::new();

            loop {
                let next = tokio::select! {
                    _ = task_cancel.cancelled() => {
                        if let Ok(mut g) = active_tasks.lock() { g.remove(&req_id_task); }
                        let _ = tx.send(TranslationEvent::Cancelled).await;
                        return;
                    }
                    c = byte_stream.next() => c,
                };
                let Some(chunk_res) = next else { break };
                let bytes = match chunk_res {
                    Ok(b) => b,
                    Err(e) => {
                        if let Ok(mut g) = active_tasks.lock() {
                            g.remove(&req_id_task);
                        }
                        let _ = tx
                            .send(TranslationEvent::Failed(TranslationError::from(
                                ProviderError::NetworkUnavailable {
                                    detail: e.to_string(),
                                },
                            )))
                            .await;
                        return;
                    }
                };
                buffer.extend_from_slice(&bytes);

                while let Some(pos) = buffer.iter().position(|&b| b == b'\n') {
                    let line_bytes: Vec<u8> = buffer.drain(..=pos).collect();
                    let line = String::from_utf8_lossy(&line_bytes);
                    match parse_anthropic_sse_data(&line) {
                        Ok(Some(token)) => {
                            accumulated.push_str(&token);
                            let _ = tx.send(TranslationEvent::Token(token)).await;
                        }
                        Ok(None) => {}
                        Err(err) => {
                            if let Ok(mut g) = active_tasks.lock() {
                                g.remove(&req_id_task);
                            }
                            let _ = tx
                                .send(TranslationEvent::Failed(TranslationError::from(err)))
                                .await;
                            return;
                        }
                    }
                }
            }

            if let Ok(mut g) = active_tasks.lock() {
                g.remove(&req_id_task);
            }

            let final_text = accumulated.trim().to_string();
            if final_text.is_empty() {
                let _ = tx
                    .send(TranslationEvent::Failed(TranslationError::new(
                        ErrorCode::EmptyOutput,
                        "模型返回了空译文",
                        "请重试翻译或检查模型配置。",
                    )))
                    .await;
                return;
            }

            let _ = tx
                .send(TranslationEvent::Completed(TranslationResult {
                    request_id: req_id_task,
                    source_text,
                    translated_text: final_text,
                    detected_language: None,
                    provider_id: ANTHROPIC_PROVIDER_ID.to_string(),
                    model_id,
                    duration_ms: started_at.elapsed().as_millis() as u64,
                    status: TranslationStatus::Completed,
                }))
                .await;
        });

        Ok(TranslationStream::new(request_id, rx, cancel_token))
    }

    async fn cancel(&self, request_id: &str) -> Result<(), ProviderError> {
        if let Ok(g) = self.active_tasks.lock() {
            if let Some(tok) = g.get(request_id) {
                tok.cancel();
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_anthropic_content_block_delta() {
        let line = r#"data: {"type":"content_block_delta","delta":{"text":"你好"}}"#;
        assert_eq!(parse_anthropic_sse_data(line).unwrap().as_deref(), Some("你好"));
        let ping = r#"data: {"type":"ping"}"#;
        assert_eq!(parse_anthropic_sse_data(ping).unwrap(), None);
    }
}
