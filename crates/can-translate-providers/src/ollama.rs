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

pub const DEFAULT_OLLAMA_ENDPOINT: &str = "http://127.0.0.1:11434";
pub const OLLAMA_PROVIDER_ID: &str = "ollama";

#[derive(Debug, Clone)]
pub struct OllamaConfig {
    pub endpoint: String,
    pub connect_timeout: Duration,
    pub request_timeout: Duration,
}

impl Default for OllamaConfig {
    fn default() -> Self {
        Self {
            endpoint: DEFAULT_OLLAMA_ENDPOINT.to_string(),
            connect_timeout: Duration::from_secs(3),
            request_timeout: Duration::from_secs(120),
        }
    }
}

pub struct OllamaProvider {
    config: OllamaConfig,
    client: reqwest::Client,
    active_tasks: Arc<Mutex<HashMap<String, CancellationToken>>>,
}

impl OllamaProvider {
    pub fn new(config: OllamaConfig) -> Result<Self, ProviderError> {
        let endpoint = config.endpoint.trim_end_matches('/').to_string();
        let client = reqwest::Client::builder()
            .connect_timeout(config.connect_timeout)
            .build()
            .map_err(|e| ProviderError::InvalidResponse {
                detail: format!("failed to initialize HTTP client: {e}"),
            })?;

        Ok(Self {
            config: OllamaConfig { endpoint, ..config },
            client,
            active_tasks: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    pub fn with_default_endpoint() -> Result<Self, ProviderError> {
        Self::new(OllamaConfig::default())
    }

    pub fn endpoint(&self) -> &str {
        &self.config.endpoint
    }

    pub async fn delete_model(&self, model: &str) -> Result<(), ProviderError> {
        #[derive(Serialize)]
        struct DeleteReq<'a> {
            model: &'a str,
        }
        let resp = self
            .client
            .delete(self.url("/api/delete"))
            .timeout(self.config.connect_timeout)
            .json(&DeleteReq { model })
            .send()
            .await
            .map_err(|e| self.map_request_error(e))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(classify_http_error(status, model, &body));
        }
        Ok(())
    }

    pub async fn pull_model(
        &self,
        model: &str,
        cancel_token: CancellationToken,
    ) -> Result<mpsc::Receiver<crate::download::DownloadEvent>, ProviderError> {
        #[derive(Serialize)]
        struct PullReq<'a> {
            model: &'a str,
            stream: bool,
        }
        #[derive(Deserialize)]
        struct PullChunk {
            status: Option<String>,
            total: Option<u64>,
            completed: Option<u64>,
            error: Option<String>,
        }

        let resp = tokio::select! {
            _ = cancel_token.cancelled() => return Err(ProviderError::Cancelled),
            r = self.client
                .post(self.url("/api/pull"))
                .json(&PullReq { model, stream: true })
                .send() => r.map_err(|e| self.map_request_error(e))?,
        };

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(classify_http_error(status, model, &body));
        }

        let (tx, rx) = mpsc::channel(64);
        let model_id = model.to_string();
        tokio::spawn(async move {
            let _ = tx
                .send(crate::download::DownloadEvent::Started {
                    model_id: model_id.clone(),
                    total_bytes: None,
                })
                .await;

            let mut byte_stream = resp.bytes_stream();
            let mut buffer = Vec::new();
            let mut last_completed = 0u64;

            loop {
                let next = tokio::select! {
                    _ = cancel_token.cancelled() => {
                        let _ = tx.send(crate::download::DownloadEvent::Cancelled {
                            model_id,
                            partial_bytes: last_completed,
                        }).await;
                        return;
                    }
                    c = byte_stream.next() => c,
                };

                let Some(chunk_res) = next else { break };
                let bytes = match chunk_res {
                    Ok(b) => b,
                    Err(e) => {
                        let _ = tx
                            .send(crate::download::DownloadEvent::Failed {
                                model_id,
                                error: e.to_string(),
                            })
                            .await;
                        return;
                    }
                };
                buffer.extend_from_slice(&bytes);

                while let Some(pos) = buffer.iter().position(|&b| b == b'\n') {
                    let line_bytes: Vec<u8> = buffer.drain(..=pos).collect();
                    let line = String::from_utf8_lossy(&line_bytes);
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    if let Ok(parsed) = serde_json::from_str::<PullChunk>(trimmed) {
                        if let Some(err) = parsed.error {
                            let _ = tx
                                .send(crate::download::DownloadEvent::Failed {
                                    model_id,
                                    error: err,
                                })
                                .await;
                            return;
                        }
                        if let Some(done_bytes) = parsed.completed {
                            last_completed = done_bytes;
                            let percent = parsed
                                .total
                                .filter(|&t| t > 0)
                                .map(|t| (done_bytes as f32 / t as f32) * 100.0);
                            let _ = tx
                                .send(crate::download::DownloadEvent::Progress {
                                    downloaded_bytes: done_bytes,
                                    total_bytes: parsed.total,
                                    percent,
                                })
                                .await;
                        }
                        if parsed.status.as_deref() == Some("success") {
                            let _ = tx
                                .send(crate::download::DownloadEvent::Completed {
                                    model_id,
                                    path: "ollama".to_string(),
                                    total_bytes: last_completed,
                                })
                                .await;
                            return;
                        }
                    }
                }
            }
        });

        Ok(rx)
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.config.endpoint, path)
    }

    fn map_request_error(&self, err: reqwest::Error) -> ProviderError {
        if err.is_timeout() {
            return ProviderError::Timeout {
                timeout_secs: self.config.request_timeout.as_secs(),
            };
        }
        if err.is_connect() {
            return ProviderError::ServiceNotRunning {
                endpoint: self.config.endpoint.clone(),
            };
        }
        ProviderError::NetworkUnavailable {
            detail: err.to_string(),
        }
    }
}

#[derive(Deserialize)]
struct OllamaVersionResponse {
    version: String,
}

#[derive(Deserialize)]
struct OllamaTagsResponse {
    #[serde(default)]
    models: Vec<OllamaTagEntry>,
}

#[derive(Deserialize)]
struct OllamaTagEntry {
    name: String,
    size: Option<u64>,
    details: Option<OllamaTagDetails>,
}

#[derive(Deserialize)]
struct OllamaTagDetails {
    parameter_size: Option<String>,
    quantization_level: Option<String>,
}

#[derive(Serialize)]
struct OllamaChatRequest {
    model: String,
    stream: bool,
    messages: Vec<OllamaChatMessage>,
}

#[derive(Serialize)]
struct OllamaChatMessage {
    role: &'static str,
    content: String,
}

#[derive(Debug, Deserialize)]
struct OllamaChatChunk {
    message: Option<OllamaAssistantMessage>,
    #[serde(default)]
    done: bool,
    error: Option<String>,
}

#[derive(Debug, Deserialize)]
struct OllamaAssistantMessage {
    #[serde(default)]
    content: String,
}

#[derive(Deserialize)]
struct OllamaErrorBody {
    error: Option<String>,
}

fn parse_ndjson_line(line: &str) -> Result<Option<OllamaChatChunk>, ProviderError> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let chunk: OllamaChatChunk =
        serde_json::from_str(trimmed).map_err(|e| ProviderError::InvalidResponse {
            detail: format!("failed to parse Ollama stream chunk: {e}"),
        })?;
    Ok(Some(chunk))
}

fn classify_http_error(status: StatusCode, model: &str, body: &str) -> ProviderError {
    let parsed_error = serde_json::from_str::<OllamaErrorBody>(body)
        .ok()
        .and_then(|b| b.error)
        .unwrap_or_else(|| body.trim().to_string());

    if status == StatusCode::NOT_FOUND || parsed_error.to_ascii_lowercase().contains("not found") {
        return ProviderError::ModelNotFound {
            model: model.to_string(),
        };
    }

    ProviderError::InvalidResponse {
        detail: format!("HTTP {}: {}", status.as_u16(), parsed_error),
    }
}

fn remove_active_task(
    active_tasks: &Arc<Mutex<HashMap<String, CancellationToken>>>,
    request_id: &str,
) {
    if let Ok(mut guard) = active_tasks.lock() {
        guard.remove(request_id);
    }
}

#[async_trait]
impl TranslationProvider for OllamaProvider {
    fn provider_id(&self) -> &str {
        OLLAMA_PROVIDER_ID
    }

    async fn check_connection(&self) -> Result<ConnectionStatus, ProviderError> {
        let response = self
            .client
            .get(self.url("/api/version"))
            .timeout(self.config.connect_timeout)
            .send()
            .await;

        match response {
            Ok(resp) if resp.status().is_success() => {
                let parsed: OllamaVersionResponse =
                    resp.json().await.map_err(|e| ProviderError::InvalidResponse {
                        detail: format!("invalid /api/version JSON: {e}"),
                    })?;
                Ok(ConnectionStatus {
                    provider_id: OLLAMA_PROVIDER_ID.to_string(),
                    kind: ProviderKind::Ollama,
                    endpoint: self.config.endpoint.clone(),
                    reachable: true,
                    version: Some(parsed.version),
                    detail: None,
                })
            }
            Ok(resp) => Ok(ConnectionStatus {
                provider_id: OLLAMA_PROVIDER_ID.to_string(),
                kind: ProviderKind::Ollama,
                endpoint: self.config.endpoint.clone(),
                reachable: false,
                version: None,
                detail: Some(format!("HTTP {}", resp.status().as_u16())),
            }),
            Err(err) if err.is_connect() || err.is_timeout() => Ok(ConnectionStatus {
                provider_id: OLLAMA_PROVIDER_ID.to_string(),
                kind: ProviderKind::Ollama,
                endpoint: self.config.endpoint.clone(),
                reachable: false,
                version: None,
                detail: Some("Ollama 服务未启动或不可达".to_string()),
            }),
            Err(err) => Err(self.map_request_error(err)),
        }
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        let resp = self
            .client
            .get(self.url("/api/tags"))
            .timeout(self.config.connect_timeout)
            .send()
            .await
            .map_err(|e| self.map_request_error(e))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(classify_http_error(status, "", &body));
        }

        let parsed: OllamaTagsResponse =
            resp.json().await.map_err(|e| ProviderError::InvalidResponse {
                detail: format!("invalid /api/tags JSON: {e}"),
            })?;

        let models = parsed
            .models
            .into_iter()
            .map(|entry| {
                let (parameter_size, quantization) = match entry.details {
                    Some(d) => (d.parameter_size, d.quantization_level),
                    None => (None, None),
                };
                ModelInfo {
                    id: entry.name.clone(),
                    name: entry.name,
                    provider_id: OLLAMA_PROVIDER_ID.to_string(),
                    size_bytes: entry.size,
                    parameter_size,
                    quantization,
                    installed: true,
                }
            })
            .collect();

        Ok(models)
    }

    async fn translate(
        &self,
        prepared: PreparedTranslationRequest,
    ) -> Result<TranslationStream, ProviderError> {
        let payload = OllamaChatRequest {
            model: prepared.model_id.clone(),
            stream: true,
            messages: vec![
                OllamaChatMessage {
                    role: "system",
                    content: prepared.system_prompt,
                },
                OllamaChatMessage {
                    role: "user",
                    content: prepared.user_prompt,
                },
            ],
        };

        let request_id = prepared.request.id.clone();
        let cancel_token = CancellationToken::new();
        {
            let mut guard = self
                .active_tasks
                .lock()
                .map_err(|_| ProviderError::InvalidResponse {
                    detail: "active task registry lock poisoned".to_string(),
                })?;
            guard.insert(request_id.clone(), cancel_token.clone());
        }

        let response_result = tokio::select! {
            _ = cancel_token.cancelled() => {
                remove_active_task(&self.active_tasks, &request_id);
                return Err(ProviderError::Cancelled);
            }
            res = self
                .client
                .post(self.url("/api/chat"))
                .timeout(self.config.request_timeout)
                .json(&payload)
                .send() => res,
        };

        let response = match response_result {
            Ok(resp) => resp,
            Err(err) => {
                remove_active_task(&self.active_tasks, &request_id);
                return Err(self.map_request_error(err));
            }
        };

        if !response.status().is_success() {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            remove_active_task(&self.active_tasks, &request_id);
            return Err(classify_http_error(status, &prepared.model_id, &body));
        }

        let (tx, rx) = mpsc::channel(64);
        let active_tasks = Arc::clone(&self.active_tasks);
        let task_cancel = cancel_token.clone();
        let started_at = Instant::now();
        let model_id = prepared.model_id;
        let source_text = prepared.request.source_text;
        let task_req_id = request_id.clone();

        tokio::spawn(async move {
            let _ = tx.send(TranslationEvent::Started).await;
            let outcome = consume_ollama_stream(
                response,
                &tx,
                &task_cancel,
                &task_req_id,
                &source_text,
                &model_id,
                started_at,
            )
            .await;

            remove_active_task(&active_tasks, &task_req_id);

            match outcome {
                StreamOutcome::Completed(result) => {
                    let _ = tx.send(TranslationEvent::Completed(result)).await;
                }
                StreamOutcome::Cancelled => {
                    let _ = tx.send(TranslationEvent::Cancelled).await;
                }
                StreamOutcome::Failed(err) => {
                    let _ = tx.send(TranslationEvent::Failed(err)).await;
                }
            }
        });

        Ok(TranslationStream::new(request_id, rx, cancel_token))
    }

    async fn cancel(&self, request_id: &str) -> Result<(), ProviderError> {
        let token = {
            let guard = self
                .active_tasks
                .lock()
                .map_err(|_| ProviderError::InvalidResponse {
                    detail: "active task registry lock poisoned".to_string(),
                })?;
            guard.get(request_id).cloned()
        };

        if let Some(token) = token {
            token.cancel();
        }
        Ok(())
    }
}

enum StreamOutcome {
    Completed(TranslationResult),
    Cancelled,
    Failed(TranslationError),
}

async fn consume_ollama_stream(
    response: reqwest::Response,
    tx: &mpsc::Sender<TranslationEvent>,
    cancel_token: &CancellationToken,
    request_id: &str,
    source_text: &str,
    model_id: &str,
    started_at: Instant,
) -> StreamOutcome {
    let mut byte_stream = response.bytes_stream();
    let mut buffer: Vec<u8> = Vec::new();
    let mut accumulated = String::new();

    loop {
        let next_chunk = tokio::select! {
            _ = cancel_token.cancelled() => return StreamOutcome::Cancelled,
            chunk = byte_stream.next() => chunk,
        };

        let Some(chunk_res) = next_chunk else {
            break;
        };

        let bytes = match chunk_res {
            Ok(b) => b,
            Err(err) => {
                return StreamOutcome::Failed(TranslationError::from(
                    ProviderError::NetworkUnavailable {
                        detail: err.to_string(),
                    },
                ));
            }
        };

        buffer.extend_from_slice(&bytes);

        while let Some(newline_pos) = buffer.iter().position(|&b| b == b'\n') {
            let line_bytes: Vec<u8> = buffer.drain(..=newline_pos).collect();
            let line = String::from_utf8_lossy(&line_bytes);
            if let Some(outcome) = process_chunk_line(&line, tx, &mut accumulated).await {
                return outcome;
            }
        }
    }

    if !buffer.is_empty() {
        let trailing = String::from_utf8_lossy(&buffer);
        if let Some(outcome) = process_chunk_line(&trailing, tx, &mut accumulated).await {
            return outcome;
        }
    }

    let translated_text = accumulated.trim().to_string();
    if translated_text.is_empty() {
        return StreamOutcome::Failed(TranslationError::new(
            ErrorCode::EmptyOutput,
            "模型返回了空译文",
            "请重试翻译，或更换其他已安装模型。",
        ));
    }

    StreamOutcome::Completed(TranslationResult {
        request_id: request_id.to_string(),
        source_text: source_text.to_string(),
        translated_text,
        detected_language: None,
        provider_id: OLLAMA_PROVIDER_ID.to_string(),
        model_id: model_id.to_string(),
        duration_ms: started_at.elapsed().as_millis() as u64,
        status: TranslationStatus::Completed,
    })
}

async fn process_chunk_line(
    line: &str,
    tx: &mpsc::Sender<TranslationEvent>,
    accumulated: &mut String,
) -> Option<StreamOutcome> {
    let chunk = match parse_ndjson_line(line) {
        Ok(Some(c)) => c,
        Ok(None) => return None,
        Err(err) => return Some(StreamOutcome::Failed(TranslationError::from(err))),
    };

    if let Some(err_msg) = chunk.error {
        return Some(StreamOutcome::Failed(TranslationError::from(
            ProviderError::InvalidResponse { detail: err_msg },
        )));
    }

    if let Some(msg) = chunk.message {
        if !msg.content.is_empty() {
            accumulated.push_str(&msg.content);
            let _ = tx.send(TranslationEvent::Token(msg.content)).await;
        }
    }

    let _ = chunk.done;
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_ollama_ndjson_chunk() {
        let raw = r#"{"model":"qwen2.5:latest","message":{"role":"assistant","content":"你好"},"done":false}"#;
        let chunk = parse_ndjson_line(raw).unwrap().unwrap();
        assert_eq!(chunk.message.unwrap().content, "你好");
        assert!(!chunk.done);
    }

    #[test]
    fn ignores_blank_ndjson_lines() {
        assert!(parse_ndjson_line("   \r\n").unwrap().is_none());
    }

    #[test]
    fn classifies_404_as_model_not_found() {
        let err = classify_http_error(
            StatusCode::NOT_FOUND,
            "translategemma:4b",
            r#"{"error":"model 'translategemma:4b' not found"}"#,
        );
        assert!(matches!(err, ProviderError::ModelNotFound { .. }));
    }
}
