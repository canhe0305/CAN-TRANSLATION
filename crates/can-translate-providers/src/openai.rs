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

#[derive(Debug, Clone)]
pub struct OpenAiConfig {
    pub provider_id: String,
    pub base_url: String,
    pub api_key: String,
    pub default_model: Option<String>,
    pub timeout: Duration,
}

impl OpenAiConfig {
    pub fn new(
        provider_id: impl Into<String>,
        base_url: impl Into<String>,
        api_key: impl Into<String>,
    ) -> Self {
        Self {
            provider_id: provider_id.into(),
            base_url: base_url.into(),
            api_key: api_key.into(),
            default_model: None,
            timeout: Duration::from_secs(90),
        }
    }
}

pub struct OpenAiCompatibleProvider {
    config: OpenAiConfig,
    client: reqwest::Client,
    active_tasks: Arc<Mutex<HashMap<String, CancellationToken>>>,
}

impl OpenAiCompatibleProvider {
    pub fn new(config: OpenAiConfig) -> Result<Self, ProviderError> {
        let base_url = config.base_url.trim_end_matches('/').to_string();
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| ProviderError::InvalidResponse {
                detail: format!("failed to build HTTP client: {e}"),
            })?;

        Ok(Self {
            config: OpenAiConfig { base_url, ..config },
            client,
            active_tasks: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    fn endpoint(&self, suffix: &str) -> String {
        let base = self
            .config
            .base_url
            .trim()
            .trim_end_matches('/')
            .trim_end_matches("/chat/completions")
            .trim_end_matches('/');

        // Respect already-versioned paths such as /v1, /v2, /v3, /v4 (Zhipu GLM), /v1beta,
        // /paas/v4, /compatible-mode/v1, etc. Only append /v1 for bare host URLs like https://api.openai.com.
        let has_version_or_path = base.ends_with("/v1")
            || base.ends_with("/v2")
            || base.ends_with("/v3")
            || base.ends_with("/v4")
            || base.ends_with("/v1beta")
            || base.contains("/paas/")
            || base.contains("/compatible-mode");

        if has_version_or_path {
            format!("{base}{suffix}")
        } else {
            format!("{base}/v1{suffix}")
        }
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
struct ChatRequest<'a> {
    model: &'a str,
    stream: bool,
    messages: [ChatMessage<'a>; 2],
}

#[derive(Serialize)]
struct ChatMessage<'a> {
    role: &'a str,
    content: &'a str,
}

#[derive(Deserialize)]
struct ModelsResponse {
    #[serde(default)]
    data: Vec<OpenAiModelItem>,
}

#[derive(Deserialize)]
struct OpenAiModelItem {
    id: String,
}

#[derive(Deserialize)]
struct SseChunk {
    #[serde(default)]
    choices: Vec<SseChoice>,
}

#[derive(Deserialize)]
struct SseChoice {
    delta: Option<SseDelta>,
}

#[derive(Deserialize)]
struct SseDelta {
    content: Option<String>,
}

fn parse_openai_sse_line(line: &str) -> Result<Option<String>, ProviderError> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with(':') {
        return Ok(None);
    }
    let Some(data) = trimmed.strip_prefix("data:") else {
        return Ok(None);
    };
    let payload = data.trim();
    if payload == "[DONE]" {
        return Ok(None);
    }
    let chunk: SseChunk =
        serde_json::from_str(payload).map_err(|e| ProviderError::InvalidResponse {
            detail: format!("invalid OpenAI SSE chunk: {e}"),
        })?;
    let text = chunk
        .choices
        .into_iter()
        .filter_map(|c| c.delta.and_then(|d| d.content))
        .collect::<String>();
    Ok((!text.is_empty()).then_some(text))
}

fn classify_status(status: StatusCode, provider_id: &str, model: &str, body: &str) -> ProviderError {
    if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
        return ProviderError::InvalidCredentials {
            provider_id: provider_id.to_string(),
        };
    }
    if status == StatusCode::NOT_FOUND {
        return ProviderError::ModelNotFound {
            model: model.to_string(),
        };
    }
    ProviderError::InvalidResponse {
        detail: format!("HTTP {}: {}", status.as_u16(), body.trim()),
    }
}

#[async_trait]
impl TranslationProvider for OpenAiCompatibleProvider {
    fn provider_id(&self) -> &str {
        &self.config.provider_id
    }

    async fn check_connection(&self) -> Result<ConnectionStatus, ProviderError> {
        if self.config.api_key.trim().is_empty() {
            return Ok(ConnectionStatus {
                provider_id: self.config.provider_id.clone(),
                kind: ProviderKind::OpenAiCompatible,
                endpoint: self.config.base_url.clone(),
                reachable: false,
                version: None,
                detail: Some("未配置 API Key".to_string()),
            });
        }

        let url = self.endpoint("/chat/completions");
        if let Some(model) = self
            .config
            .default_model
            .as_deref()
            .map(str::trim)
            .filter(|m| !m.is_empty())
        {
            // Probe with a tiny real chat completion so providers that don't implement GET /models
            // (e.g. Zhipu GLM Coding Plan & many OpenAI-compatible relays) are verified accurately.
            let body = serde_json::json!({
                "model": model,
                "stream": false,
                "max_tokens": 4,
                "messages": [{ "role": "user", "content": "Hi" }]
            });
            let resp = self
                .client
                .post(&url)
                .bearer_auth(&self.config.api_key)
                .json(&body)
                .timeout(Duration::from_secs(15))
                .send()
                .await;

            return match resp {
                Ok(r) if r.status().is_success() => Ok(ConnectionStatus {
                    provider_id: self.config.provider_id.clone(),
                    kind: ProviderKind::OpenAiCompatible,
                    endpoint: url,
                    reachable: true,
                    version: Some(model.to_string()),
                    detail: Some("连接成功".to_string()),
                }),
                Ok(r) => {
                    let code = r.status();
                    let err_body = r.text().await.unwrap_or_default();
                    let short_body: String = err_body.trim().chars().take(180).collect();
                    let detail = if code == StatusCode::UNAUTHORIZED || code == StatusCode::FORBIDDEN {
                        format!("API Key 无效或无权限 (HTTP {})：{}", code.as_u16(), short_body)
                    } else {
                        format!("HTTP {} ({})：{}", code.as_u16(), url, short_body)
                    };
                    Ok(ConnectionStatus {
                        provider_id: self.config.provider_id.clone(),
                        kind: ProviderKind::OpenAiCompatible,
                        endpoint: url,
                        reachable: false,
                        version: None,
                        detail: Some(detail),
                    })
                }
                Err(e) => Ok(ConnectionStatus {
                    provider_id: self.config.provider_id.clone(),
                    kind: ProviderKind::OpenAiCompatible,
                    endpoint: url.clone(),
                    reachable: false,
                    version: None,
                    detail: Some(format!("网络请求失败 ({url})：{e}")),
                }),
            };
        }

        let resp = self
            .client
            .get(self.endpoint("/models"))
            .bearer_auth(&self.config.api_key)
            .timeout(Duration::from_secs(10))
            .send()
            .await;

        match resp {
            Ok(r) if r.status().is_success() => Ok(ConnectionStatus {
                provider_id: self.config.provider_id.clone(),
                kind: ProviderKind::OpenAiCompatible,
                endpoint: self.config.base_url.clone(),
                reachable: true,
                version: None,
                detail: None,
            }),
            Ok(r) => {
                let code = r.status();
                let detail = if code == StatusCode::UNAUTHORIZED || code == StatusCode::FORBIDDEN {
                    "API Key 无效或无权限".to_string()
                } else {
                    format!("HTTP {}", code.as_u16())
                };
                Ok(ConnectionStatus {
                    provider_id: self.config.provider_id.clone(),
                    kind: ProviderKind::OpenAiCompatible,
                    endpoint: self.config.base_url.clone(),
                    reachable: false,
                    version: None,
                    detail: Some(detail),
                })
            }
            Err(e) => Ok(ConnectionStatus {
                provider_id: self.config.provider_id.clone(),
                kind: ProviderKind::OpenAiCompatible,
                endpoint: self.config.base_url.clone(),
                reachable: false,
                version: None,
                detail: Some(e.to_string()),
            }),
        }
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        if self.config.api_key.trim().is_empty() {
            return Err(ProviderError::InvalidCredentials {
                provider_id: self.config.provider_id.clone(),
            });
        }

        let resp = self
            .client
            .get(self.endpoint("/models"))
            .bearer_auth(&self.config.api_key)
            .timeout(Duration::from_secs(15))
            .send()
            .await
            .map_err(|e| self.map_err(e))?;

        if !resp.status().is_success() {
            let st = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(classify_status(st, &self.config.provider_id, "", &body));
        }

        let parsed: ModelsResponse =
            resp.json().await.map_err(|e| ProviderError::InvalidResponse {
                detail: format!("invalid /models JSON: {e}"),
            })?;

        Ok(parsed
            .data
            .into_iter()
            .map(|m| ModelInfo {
                id: m.id.clone(),
                name: m.id,
                provider_id: self.config.provider_id.clone(),
                size_bytes: None,
                parameter_size: None,
                quantization: None,
                installed: false,
            })
            .collect())
    }

    async fn translate(
        &self,
        prepared: PreparedTranslationRequest,
    ) -> Result<TranslationStream, ProviderError> {
        if self.config.api_key.trim().is_empty() {
            return Err(ProviderError::InvalidCredentials {
                provider_id: self.config.provider_id.clone(),
            });
        }

        let model_id = if prepared.model_id.trim().is_empty() {
            self.config
                .default_model
                .clone()
                .ok_or_else(|| ProviderError::ModelNotFound {
                    model: "(unset)".to_string(),
                })?
        } else {
            prepared.model_id.clone()
        };

        let body = ChatRequest {
            model: &model_id,
            stream: true,
            messages: [
                ChatMessage {
                    role: "system",
                    content: &prepared.system_prompt,
                },
                ChatMessage {
                    role: "user",
                    content: &prepared.user_prompt,
                },
            ],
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
                .post(self.endpoint("/chat/completions"))
                .bearer_auth(&self.config.api_key)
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
            return Err(classify_status(st, &self.config.provider_id, &model_id, &err_body));
        }

        let (tx, rx) = mpsc::channel(64);
        let active_tasks = Arc::clone(&self.active_tasks);
        let task_cancel = cancel_token.clone();
        let provider_id = self.config.provider_id.clone();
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
                    match parse_openai_sse_line(&line) {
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
                    provider_id,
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
    fn parses_openai_sse_delta_and_done() {
        let line = r#"data: {"choices":[{"delta":{"content":"你好"}}]}"#;
        assert_eq!(parse_openai_sse_line(line).unwrap().as_deref(), Some("你好"));
        assert_eq!(parse_openai_sse_line("data: [DONE]").unwrap(), None);
    }
}
