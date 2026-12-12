use can_protocol::{
    discover_app, read_runtime_lease, CanEnvelope, DetectApiRequest, DetectApiResponse,
    HealthApiResponse, RuntimeLease, TranslateApiRequest, TranslateApiResponse, APP_ID_TRANSLATE,
};
use serde::{Deserialize, Serialize};
use std::io::{self, Read, Write};
use std::process::{Command, Stdio};
use std::time::Duration;

const MAX_NATIVE_MSG_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Deserialize)]
struct NativeRequest {
    #[serde(default)]
    id: Option<String>,
    action: String,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    from: Option<String>,
    #[serde(default)]
    to: Option<String>,
    #[serde(default)]
    mode: Option<String>,
    #[serde(default)]
    context: Option<String>,
    #[serde(default)]
    wake: Option<bool>,
}

#[derive(Debug, Serialize)]
struct NativeResponse {
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

fn read_native_message<R: Read>(reader: &mut R) -> io::Result<Option<Vec<u8>>> {
    let mut len_buf = [0u8; 4];
    match reader.read_exact(&mut len_buf) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 || len > MAX_NATIVE_MSG_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid native message length: {len}"),
        ));
    }
    let mut payload = vec![0u8; len];
    reader.read_exact(&mut payload)?;
    Ok(Some(payload))
}

fn write_native_message<W: Write>(writer: &mut W, resp: &NativeResponse) -> io::Result<()> {
    let bytes = serde_json::to_vec(resp)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
    let len = (bytes.len() as u32).to_le_bytes();
    writer.write_all(&len)?;
    writer.write_all(&bytes)?;
    writer.flush()
}

async fn probe_health(client: &reqwest::Client, lease: &RuntimeLease) -> Option<HealthApiResponse> {
    let url = format!("{}/v1/health", lease.base_url());
    let resp = client
        .get(url)
        .bearer_auth(&lease.token)
        .timeout(Duration::from_secs(2))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let env: CanEnvelope<HealthApiResponse> = resp.json().await.ok()?;
    if env.ok {
        env.data
    } else {
        None
    }
}

fn spawn_desktop_app(headless: bool) -> Result<(), String> {
    let app = discover_app(APP_ID_TRANSLATE)
        .ok_or_else(|| "未找到已安装的 CAN TRANSLATE 应用".to_string())?;
    let mut cmd = Command::new(&app.executable);
    if headless {
        cmd.arg("--headless");
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("启动 CAN TRANSLATE 失败: {e}"))
}

async fn ensure_running_lease(
    client: &reqwest::Client,
    wake: bool,
) -> Result<(RuntimeLease, HealthApiResponse), String> {
    if let Some(lease) = read_runtime_lease(APP_ID_TRANSLATE) {
        if let Some(health) = probe_health(client, &lease).await {
            return Ok((lease, health));
        }
    }

    if !wake {
        return Err("CAN TRANSLATE 未运行".to_string());
    }

    spawn_desktop_app(true)?;

    for _ in 0..30 {
        tokio::time::sleep(Duration::from_millis(500)).await;
        if let Some(lease) = read_runtime_lease(APP_ID_TRANSLATE) {
            if let Some(health) = probe_health(client, &lease).await {
                return Ok((lease, health));
            }
        }
    }

    Err("等待 CAN TRANSLATE 后台服务启动超时".to_string())
}

async fn handle_request(client: &reqwest::Client, req: NativeRequest) -> NativeResponse {
    let id = req.id.clone();
    match req.action.as_str() {
        "ping" | "health" => {
            let wake = req.wake.unwrap_or(false);
            match ensure_running_lease(client, wake).await {
                Ok((lease, health)) => NativeResponse {
                    id,
                    ok: true,
                    data: Some(serde_json::json!({
                        "running": true,
                        "ready": health.ready,
                        "version": health.version,
                        "provider": health.provider,
                        "model": health.model,
                        "port": lease.port,
                    })),
                    error: None,
                },
                Err(err) => NativeResponse {
                    id,
                    ok: true,
                    data: Some(serde_json::json!({
                        "running": false,
                        "ready": false,
                        "installed": discover_app(APP_ID_TRANSLATE).is_some(),
                        "detail": err,
                    })),
                    error: None,
                },
            }
        }
        "open_app" => match spawn_desktop_app(false) {
            Ok(()) => NativeResponse {
                id,
                ok: true,
                data: Some(serde_json::json!({ "launched": true })),
                error: None,
            },
            Err(err) => NativeResponse {
                id,
                ok: false,
                data: None,
                error: Some(err),
            },
        },
        "detect" => {
            let text = req.text.unwrap_or_default();
            if text.trim().is_empty() {
                return NativeResponse {
                    id,
                    ok: false,
                    data: None,
                    error: Some("text is empty".to_string()),
                };
            }
            match ensure_running_lease(client, true).await {
                Ok((lease, _)) => {
                    let url = format!("{}/v1/detect", lease.base_url());
                    let body = DetectApiRequest { text };
                    match client
                        .post(url)
                        .bearer_auth(&lease.token)
                        .json(&body)
                        .timeout(Duration::from_secs(10))
                        .send()
                        .await
                    {
                        Ok(resp) => match resp.json::<CanEnvelope<DetectApiResponse>>().await {
                            Ok(env) if env.ok => NativeResponse {
                                id,
                                ok: true,
                                data: env.data.and_then(|d| serde_json::to_value(d).ok()),
                                error: None,
                            },
                            Ok(env) => NativeResponse {
                                id,
                                ok: false,
                                data: None,
                                error: env.error.or_else(|| Some("detect failed".to_string())),
                            },
                            Err(e) => NativeResponse {
                                id,
                                ok: false,
                                data: None,
                                error: Some(format!("解析检测响应失败: {e}")),
                            },
                        },
                        Err(e) => NativeResponse {
                            id,
                            ok: false,
                            data: None,
                            error: Some(format!("请求本地检测服务失败: {e}")),
                        },
                    }
                }
                Err(err) => NativeResponse {
                    id,
                    ok: false,
                    data: None,
                    error: Some(err),
                },
            }
        }
        "translate" => {
            let text = req.text.unwrap_or_default();
            if text.trim().is_empty() {
                return NativeResponse {
                    id,
                    ok: false,
                    data: None,
                    error: Some("text is empty".to_string()),
                };
            }
            match ensure_running_lease(client, true).await {
                Ok((lease, _)) => {
                    let url = format!("{}/v1/translate", lease.base_url());
                    let body = TranslateApiRequest {
                        text,
                        source_language: req.from.unwrap_or_else(|| "auto".to_string()),
                        target_language: req.to.unwrap_or_else(|| "zh-CN".to_string()),
                        mode: req.mode.unwrap_or_else(|| "natural".to_string()),
                        context: req.context,
                        provider_id: None,
                        model_id: None,
                        priority: "interactive".to_string(),
                    };
                    match client
                        .post(url)
                        .bearer_auth(&lease.token)
                        .json(&body)
                        .timeout(Duration::from_secs(90))
                        .send()
                        .await
                    {
                        Ok(resp) => match resp.json::<CanEnvelope<TranslateApiResponse>>().await {
                            Ok(env) if env.ok => NativeResponse {
                                id,
                                ok: true,
                                data: env.data.and_then(|d| serde_json::to_value(d).ok()),
                                error: None,
                            },
                            Ok(env) => NativeResponse {
                                id,
                                ok: false,
                                data: None,
                                error: env.error.or_else(|| Some("translate failed".to_string())),
                            },
                            Err(e) => NativeResponse {
                                id,
                                ok: false,
                                data: None,
                                error: Some(format!("解析翻译响应失败: {e}")),
                            },
                        },
                        Err(e) => NativeResponse {
                            id,
                            ok: false,
                            data: None,
                            error: Some(format!("请求本地翻译服务失败: {e}")),
                        },
                    }
                }
                Err(err) => NativeResponse {
                    id,
                    ok: false,
                    data: None,
                    error: Some(err),
                },
            }
        }
        other => NativeResponse {
            id,
            ok: false,
            data: None,
            error: Some(format!("unknown action: {other}")),
        },
    }
}

pub async fn run_native_host() {
    let client = reqwest::Client::builder()
        .no_proxy()
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());

    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = stdin.lock();
    let mut writer = stdout.lock();

    loop {
        let raw = match read_native_message(&mut reader) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => break,
            Err(_) => break,
        };
        let resp = match serde_json::from_slice::<NativeRequest>(&raw) {
            Ok(req) => handle_request(&client, req).await,
            Err(e) => NativeResponse {
                id: None,
                ok: false,
                data: None,
                error: Some(format!("invalid json request: {e}")),
            },
        };
        if write_native_message(&mut writer, &resp).is_err() {
            break;
        }
    }
}
