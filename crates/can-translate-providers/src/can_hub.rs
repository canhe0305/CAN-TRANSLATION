use async_trait::async_trait;
use can_protocol::{canonical_capability, is_pid_alive, read_runtime_lease, RuntimeLease};
use can_translate_core::{
    ConnectionStatus, ErrorCode, Language, ModelInfo, PreparedTranslationRequest, ProviderError,
    ProviderKind, TranslationError, TranslationEvent, TranslationMode, TranslationProvider,
    TranslationResult, TranslationStatus, TranslationStream,
};
use reqwest::StatusCode;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

pub const CAN_HUB_PROVIDER_ID: &str = "can_relate";
pub const CAN_HUB_AUTO_MODEL: &str = "can-relate-auto";
const CAN_RELATE_LEASE_ID: &str = "can-relate";
const LEGACY_CAN_HUB_LEASE_ID: &str = "can-hub";
const LEGACY_CAN_HUB_AUTO_MODEL: &str = "can-hub-auto";
const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(120);

static REQUEST_SEQ: AtomicU64 = AtomicU64::new(1);

/// Zero-config translation provider that routes requests through the local
/// CAN RELATE gateway (`~/.can/runtime/can-relate.json` -> `127.0.0.1:47631`).
///
/// CAN RELATE decides whether to run on its configured local/cloud AI model or
/// relay to a paired Tailscale node (e.g. MacBook Air -> Windows GPU PC).
pub struct CanHubProvider {
    client: reqwest::Client,
    lease_override: Option<RuntimeLease>,
    active_tasks: Arc<Mutex<HashMap<String, CancellationToken>>>,
}

impl Default for CanHubProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl CanHubProvider {
    pub fn new() -> Self {
        Self::build(None)
    }

    /// Construct with an explicit runtime lease (primarily for unit/integration tests).
    pub fn with_lease(lease: RuntimeLease) -> Self {
        Self::build(Some(lease))
    }

    fn build(lease_override: Option<RuntimeLease>) -> Self {
        // Loopback gateway traffic must never traverse system HTTP/SOCKS proxies.
        let client = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(5))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());

        Self {
            client,
            lease_override,
            active_tasks: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    fn resolve_lease(&self) -> Option<RuntimeLease> {
        if let Some(lease) = &self.lease_override {
            return Some(lease.clone());
        }
        discover_hub_lease()
    }

    async fn fetch_services(
        &self,
        lease: &RuntimeLease,
    ) -> Result<HubServicesResponse, ProviderError> {
        let url = format!("{}/v1/services", lease.base_url());
        let resp = self
            .client
            .get(&url)
            .bearer_auth(&lease.token)
            .timeout(Duration::from_secs(6))
            .send()
            .await
            .map_err(map_reqwest_error)?;

        let status = resp.status();
        if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
            return Err(ProviderError::InvalidCredentials {
                provider_id: CAN_HUB_PROVIDER_ID.to_string(),
            });
        }
        if !status.is_success() {
            return Err(ProviderError::InvalidResponse {
                detail: format!("CAN RELATE /v1/services 返回 HTTP {status}"),
            });
        }

        resp.json::<HubServicesResponse>()
            .await
            .map_err(|e| ProviderError::InvalidResponse {
                detail: format!("解析 CAN RELATE 服务列表失败: {e}"),
            })
    }
}

/// Read `~/.can/runtime/can-relate.json`, falling back to the previous
/// `can-hub.json` lease, and supporting both `CAN_SUITE_HOME` and legacy `CAN_HOME`.
pub fn discover_hub_lease() -> Option<RuntimeLease> {
    for lease_id in [CAN_RELATE_LEASE_ID, LEGACY_CAN_HUB_LEASE_ID] {
        if let Some(lease) = read_runtime_lease(lease_id) {
            return Some(lease);
        }
    }
    let legacy_home = std::env::var("CAN_HOME").ok()?;
    let trimmed = legacy_home.trim();
    if trimmed.is_empty() {
        return None;
    }
    for lease_id in [CAN_RELATE_LEASE_ID, LEGACY_CAN_HUB_LEASE_ID] {
        let path = PathBuf::from(trimmed)
            .join("runtime")
            .join(format!("{lease_id}.json"));
        let Ok(raw) = std::fs::read_to_string(path) else {
            continue;
        };
        let Ok(lease) = serde_json::from_str::<RuntimeLease>(&raw) else {
            continue;
        };
        if lease.port == 0 || lease.token.is_empty() || !is_pid_alive(lease.pid) {
            continue;
        }
        return Some(lease);
    }
    None
}

#[derive(Debug, Deserialize)]
struct HubServicesResponse {
    #[serde(default)]
    services: Vec<HubServiceDescriptor>,
}

#[derive(Debug, Deserialize)]
struct HubServiceDescriptor {
    service_id: String,
    capability: String,
    status: String,
    #[serde(default)]
    models: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct HubInvokeResponse {
    ok: bool,
    #[serde(default)]
    data: Option<HubTranslateData>,
    #[serde(default)]
    execution: Option<HubExecution>,
    #[serde(default)]
    error: Option<HubError>,
}

#[derive(Debug, Deserialize)]
struct HubTranslateData {
    text: String,
    #[serde(default)]
    detected_source_language: Option<String>,
    #[serde(default)]
    model: Option<String>,
}

#[derive(Debug, Deserialize)]
struct HubExecution {
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    latency_ms: u64,
}

#[derive(Debug, Deserialize)]
struct HubError {
    #[serde(default)]
    message: String,
}

fn is_ready_translate_service(service: &HubServiceDescriptor) -> bool {
    canonical_capability(&service.capability) == "translate.text"
        && service.status.eq_ignore_ascii_case("ready")
}

fn map_reqwest_error(err: reqwest::Error) -> ProviderError {
    if err.is_timeout() {
        return ProviderError::Timeout {
            timeout_secs: DEFAULT_REQUEST_TIMEOUT.as_secs(),
        };
    }
    ProviderError::NetworkUnavailable {
        detail: format!("无法连接本机 CAN RELATE: {err}"),
    }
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

/// Ensure `request_id` parses as a valid UUID for CAN RELATE's `InvokeRequest`.
fn ensure_uuid_string(raw: &str) -> String {
    let trimmed = raw.trim();
    let bytes = trimmed.as_bytes();
    let looks_like_uuid = bytes.len() == 36
        && bytes[8] == b'-'
        && bytes[13] == b'-'
        && bytes[18] == b'-'
        && bytes[23] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(i, b)| matches!(i, 8 | 13 | 18 | 23) || b.is_ascii_hexdigit());
    if looks_like_uuid {
        return trimmed.to_string();
    }

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let seq = REQUEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id() as u64;
    let hi = nanos ^ (pid << 32);
    let lo = seq.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ nanos.rotate_left(17);

    format!(
        "{:08x}-{:04x}-4{:03x}-8{:03x}-{:012x}",
        (hi >> 32) as u32,
        ((hi >> 16) & 0xffff) as u16,
        (hi & 0x0fff) as u16,
        ((lo >> 48) & 0x0fff) as u16,
        lo & 0x0000_ffff_ffff_ffff
    )
}

#[async_trait]
impl TranslationProvider for CanHubProvider {
    fn provider_id(&self) -> &str {
        CAN_HUB_PROVIDER_ID
    }

    async fn check_connection(&self) -> Result<ConnectionStatus, ProviderError> {
        let Some(lease) = self.resolve_lease() else {
            return Ok(ConnectionStatus {
                provider_id: CAN_HUB_PROVIDER_ID.to_string(),
                kind: ProviderKind::OpenAiCompatible,
                endpoint: String::new(),
                reachable: false,
                version: None,
                detail: Some("未检测到运行中的 CAN RELATE，请先启动 CAN RELATE".to_string()),
            });
        };

        let endpoint = lease.base_url();
        match self.fetch_services(&lease).await {
            Ok(resp) => {
                let ready: Vec<&HubServiceDescriptor> = resp
                    .services
                    .iter()
                    .filter(|s| is_ready_translate_service(s))
                    .collect();
                if ready.is_empty() {
                    return Ok(ConnectionStatus {
                        provider_id: CAN_HUB_PROVIDER_ID.to_string(),
                        kind: ProviderKind::OpenAiCompatible,
                        endpoint,
                        reachable: false,
                        version: None,
                        detail: Some(
                            "CAN RELATE 已运行，但尚未在 CAN RELATE 设置中启用 AI 模型或配对远程设备"
                                .to_string(),
                        ),
                    });
                }

                let is_relay_only = ready.iter().all(|s| {
                    s.service_id == "can-relate-remote-relay"
                        || s.service_id == "can-hub-remote-relay"
                });
                let first_model = ready
                    .iter()
                    .flat_map(|s| s.models.iter())
                    .find(|m| {
                        let trimmed = m.trim();
                        !trimmed.is_empty()
                            && trimmed != "remote-auto"
                            && trimmed != CAN_HUB_AUTO_MODEL
                            && trimmed != LEGACY_CAN_HUB_AUTO_MODEL
                    })
                    .cloned();

                let detail = if is_relay_only {
                    "已连接 CAN RELATE（跨设备算力中继）".to_string()
                } else if let Some(model) = first_model {
                    format!("已连接 CAN RELATE · {model}")
                } else {
                    "已连接 CAN RELATE（自动路由）".to_string()
                };

                Ok(ConnectionStatus {
                    provider_id: CAN_HUB_PROVIDER_ID.to_string(),
                    kind: ProviderKind::OpenAiCompatible,
                    endpoint,
                    reachable: true,
                    version: Some("1.0".to_string()),
                    detail: Some(detail),
                })
            }
            Err(err) => Ok(ConnectionStatus {
                provider_id: CAN_HUB_PROVIDER_ID.to_string(),
                kind: ProviderKind::OpenAiCompatible,
                endpoint,
                reachable: false,
                version: None,
                detail: Some(err.to_string()),
            }),
        }
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        let Some(lease) = self.resolve_lease() else {
            return Ok(Vec::new());
        };
        let resp = self.fetch_services(&lease).await?;
        let ready: Vec<&HubServiceDescriptor> = resp
            .services
            .iter()
            .filter(|s| is_ready_translate_service(s))
            .collect();
        if ready.is_empty() {
            return Ok(Vec::new());
        }

        let mut models = vec![ModelInfo {
            id: CAN_HUB_AUTO_MODEL.to_string(),
            name: "CAN RELATE 自动路由".to_string(),
            provider_id: CAN_HUB_PROVIDER_ID.to_string(),
            size_bytes: None,
            parameter_size: None,
            quantization: None,
            installed: true,
        }];

        let mut seen = HashSet::new();
        seen.insert(CAN_HUB_AUTO_MODEL.to_string());
        seen.insert(LEGACY_CAN_HUB_AUTO_MODEL.to_string());
        seen.insert("remote-auto".to_string());

        for service in ready {
            for model in &service.models {
                let trimmed = model.trim();
                if trimmed.is_empty() || !seen.insert(trimmed.to_string()) {
                    continue;
                }
                models.push(ModelInfo {
                    id: trimmed.to_string(),
                    name: format!("CAN RELATE · {trimmed}"),
                    provider_id: CAN_HUB_PROVIDER_ID.to_string(),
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
        let lease = self
            .resolve_lease()
            .ok_or_else(|| ProviderError::NetworkUnavailable {
                detail: "未检测到运行中的 CAN RELATE，请先打开 CAN RELATE".to_string(),
            })?;

        let request_id = prepared.request.id.clone();
        let cancel_token = CancellationToken::new();
        {
            let mut guard = self.active_tasks.lock().unwrap();
            guard.insert(request_id.clone(), cancel_token.clone());
        }

        let requested_model = {
            let trimmed = prepared.model_id.trim();
            if trimmed.is_empty()
                || trimmed == CAN_HUB_AUTO_MODEL
                || trimmed == LEGACY_CAN_HUB_AUTO_MODEL
                || trimmed == "can-translate-local"
                || trimmed == "remote-auto"
            {
                None
            } else {
                Some(trimmed.to_string())
            }
        };

        let invoke_body = serde_json::json!({
            "request_id": ensure_uuid_string(&request_id),
            "api_version": "1.0",
            "priority": "interactive",
            "stream": false,
            "payload": {
                "source_language": language_to_code(&prepared.request.source_language),
                "target_language": language_to_code(&prepared.request.target_language),
                "text": prepared.request.source_text,
                "mode": mode_to_name(prepared.request.mode),
                "model": requested_model,
                "context": prepared.request.context,
            }
        });

        let url = format!("{}/v1/capabilities/translate.text/invoke", lease.base_url());
        let req_builder = self
            .client
            .post(&url)
            .bearer_auth(&lease.token)
            .timeout(DEFAULT_REQUEST_TIMEOUT)
            .json(&invoke_body);

        let started = Instant::now();
        let resp = tokio::select! {
            _ = cancel_token.cancelled() => {
                self.active_tasks.lock().unwrap().remove(&request_id);
                return Err(ProviderError::Cancelled);
            }
            res = req_builder.send() => {
                match res {
                    Ok(r) => r,
                    Err(e) => {
                        self.active_tasks.lock().unwrap().remove(&request_id);
                        return Err(map_reqwest_error(e));
                    }
                }
            }
        };

        let status = resp.status();
        if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
            self.active_tasks.lock().unwrap().remove(&request_id);
            return Err(ProviderError::InvalidCredentials {
                provider_id: CAN_HUB_PROVIDER_ID.to_string(),
            });
        }
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            self.active_tasks.lock().unwrap().remove(&request_id);
            return Err(ProviderError::InvalidResponse {
                detail: format!("CAN RELATE 网关返回 HTTP {status}: {body}"),
            });
        }

        let (tx, rx) = mpsc::channel(16);
        let active_tasks = Arc::clone(&self.active_tasks);
        let req_id_clone = request_id.clone();
        let source_text = prepared.request.source_text.clone();
        let fallback_model = requested_model.unwrap_or_else(|| CAN_HUB_AUTO_MODEL.to_string());

        tokio::spawn(async move {
            let _ = tx.send(TranslationEvent::Started).await;
            match resp.json::<HubInvokeResponse>().await {
                Ok(parsed) if parsed.ok => {
                    if let Some(data) = parsed.data {
                        let model_id = data
                            .model
                            .or_else(|| parsed.execution.as_ref().and_then(|e| e.model.clone()))
                            .unwrap_or(fallback_model);
                        let duration_ms = parsed
                            .execution
                            .map(|e| e.latency_ms)
                            .filter(|ms| *ms > 0)
                            .unwrap_or_else(|| started.elapsed().as_millis() as u64);

                        let _ = tx
                            .send(TranslationEvent::Completed(TranslationResult {
                                request_id: req_id_clone.clone(),
                                source_text,
                                translated_text: data.text,
                                detected_language: data
                                    .detected_source_language
                                    .as_deref()
                                    .map(Language::from_code),
                                provider_id: CAN_HUB_PROVIDER_ID.to_string(),
                                model_id,
                                duration_ms,
                                status: TranslationStatus::Completed,
                            }))
                            .await;
                    } else {
                        let _ = tx
                            .send(TranslationEvent::Failed(TranslationError::new(
                                ErrorCode::InvalidOutput,
                                "CAN RELATE 返回了空翻译结果",
                                "请检查 CAN RELATE 设置中的 AI 模型或已配对设备状态。",
                            )))
                            .await;
                    }
                }
                Ok(parsed) => {
                    let msg = parsed
                        .error
                        .map(|e| e.message)
                        .filter(|m| !m.trim().is_empty())
                        .unwrap_or_else(|| "CAN RELATE 翻译调用失败".to_string());
                    let _ = tx
                        .send(TranslationEvent::Failed(TranslationError::new(
                            ErrorCode::InvalidOutput,
                            msg,
                            "请检查 CAN RELATE 设置中的 AI 模型连接或已配对的远程设备。",
                        )))
                        .await;
                }
                Err(e) => {
                    let _ = tx
                        .send(TranslationEvent::Failed(TranslationError::new(
                            ErrorCode::InvalidOutput,
                            format!("解析 CAN RELATE 响应失败: {e}"),
                            "请确认 CAN RELATE 已更新到最新版本。",
                        )))
                        .await;
                }
            }
            active_tasks.lock().unwrap().remove(&req_id_clone);
        });

        Ok(TranslationStream::new(request_id, rx, cancel_token))
    }

    async fn cancel(&self, request_id: &str) -> Result<(), ProviderError> {
        if let Some(token) = self.active_tasks.lock().unwrap().remove(request_id) {
            token.cancel();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_valid_uuid_and_synthesizes_for_non_uuid() {
        let valid = "550e8400-e29b-41d4-a716-446655440000";
        assert_eq!(ensure_uuid_string(valid), valid);

        let generated = ensure_uuid_string("req-non-uuid");
        assert_eq!(generated.len(), 36);
        assert_eq!(generated.as_bytes()[8], b'-');
        assert_eq!(generated.as_bytes()[14], b'4');
        assert_eq!(generated.as_bytes()[19], b'8');
    }

    #[test]
    fn filters_only_ready_translate_services() {
        let ready_alias = HubServiceDescriptor {
            service_id: "hub-ai".into(),
            capability: "translate".into(),
            status: "ready".into(),
            models: vec!["qwen3.5:9b".into()],
        };
        let offline = HubServiceDescriptor {
            service_id: "hub-ai".into(),
            capability: "translate.text".into(),
            status: "offline".into(),
            models: vec![],
        };
        let other_cap = HubServiceDescriptor {
            service_id: "xfer".into(),
            capability: "transfer.send".into(),
            status: "ready".into(),
            models: vec![],
        };

        assert!(is_ready_translate_service(&ready_alias));
        assert!(!is_ready_translate_service(&offline));
        assert!(!is_ready_translate_service(&other_cap));
    }
}
