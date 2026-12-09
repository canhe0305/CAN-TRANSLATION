use can_protocol::{
    now_ms, register_app, write_runtime_lease, AppManifest, CanEnvelope, DetectApiRequest,
    DetectApiResponse, HealthApiResponse, RuntimeLease, TranslateApiRequest, TranslateApiResponse,
    APP_ID_TRANSLATE, DEFAULT_TRANSLATE_PORT, PROTOCOL_VERSION,
};
use can_translate_core::{
    detect_language, Language, TranslationEvent, TranslationMode, TranslationRequest,
    TranslationService,
};
use std::collections::HashMap;
use std::sync::Arc;
use tauri::Manager;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use uuid::Uuid;

use crate::AppState;

const MAX_HEADER_BYTES: usize = 16 * 1024;
const MAX_BODY_BYTES: usize = 2 * 1024 * 1024; // 2 MiB per translation request

pub fn is_headless_launch() -> bool {
    std::env::args().any(|a| a == "--headless" || a == "--daemon")
}

/// Register CAN TRANSLATE in `~/.can/apps/can-translate.json` so sibling CAN apps
/// (`CAN PDF`, `CAN Word`) can discover and launch it on demand.
pub fn register_self_manifest() {
    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(_) => return,
    };
    let cli = exe
        .parent()
        .map(|dir| {
            #[cfg(windows)]
            let name = "cantranslate.exe";
            #[cfg(not(windows))]
            let name = "cantranslate";
            dir.join(name)
        })
        .filter(|p| p.exists())
        .map(|p| p.to_string_lossy().into_owned());

    let manifest = AppManifest {
        protocol: PROTOCOL_VERSION,
        id: APP_ID_TRANSLATE.to_string(),
        name: "CAN TRANSLATE".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        executable: exe.to_string_lossy().into_owned(),
        cli,
        url_scheme: Some("can-translate".to_string()),
        capabilities: vec![
            "translate".to_string(),
            "translate_stream".to_string(),
            "detect".to_string(),
            "screenshot_ocr".to_string(),
            "live_interpret".to_string(),
        ],
        updated_at_ms: now_ms(),
    };

    let _ = register_app(&manifest);
}

/// Spawn the zero-bloat `127.0.0.1` loopback HTTP/SSE translation service and publish
/// `~/.can/runtime/can-translate.json`.
pub fn spawn_loopback_server(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        let listener = match bind_loopback_listener().await {
            Some(l) => l,
            None => return,
        };
        let port = match listener.local_addr() {
            Ok(addr) => addr.port(),
            Err(_) => return,
        };
        let token = Arc::new(format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple()));

        let lease = RuntimeLease {
            protocol: PROTOCOL_VERSION,
            id: APP_ID_TRANSLATE.to_string(),
            pid: std::process::id(),
            host: "127.0.0.1".to_string(),
            port,
            token: (*token).clone(),
            ready: true,
            capabilities: vec![
                "translate".to_string(),
                "translate_stream".to_string(),
                "detect".to_string(),
            ],
            started_at_ms: now_ms(),
        };
        let _ = write_runtime_lease(&lease);

        loop {
            let Ok((stream, _peer)) = listener.accept().await else {
                continue;
            };
            let app_clone = app.clone();
            let tok_clone = Arc::clone(&token);
            tauri::async_runtime::spawn(async move {
                let _ = handle_connection(stream, app_clone, tok_clone).await;
            });
        }
    });
}

async fn bind_loopback_listener() -> Option<TcpListener> {
    for port in DEFAULT_TRANSLATE_PORT..DEFAULT_TRANSLATE_PORT + 20 {
        if let Ok(listener) = TcpListener::bind(("127.0.0.1", port)).await {
            return Some(listener);
        }
    }
    TcpListener::bind(("127.0.0.1", 0)).await.ok()
}

struct ParsedHttpRequest {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

async fn read_http_request(stream: &mut TcpStream) -> Option<ParsedHttpRequest> {
    let mut buf = Vec::with_capacity(2048);
    let mut tmp = [0u8; 2048];
    let header_end;
    loop {
        let n = stream.read(&mut tmp).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = pos + 4;
            break;
        }
        if buf.len() > MAX_HEADER_BYTES {
            return None;
        }
    }

    let head = std::str::from_utf8(&buf[..header_end]).ok()?;
    let mut lines = head.split("\r\n");
    let first = lines.next()?;
    let mut parts = first.split_whitespace();
    let method = parts.next()?.to_string();
    let raw_path = parts.next()?;
    let path = raw_path.split('?').next().unwrap_or(raw_path).to_string();

    let mut headers = HashMap::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    let content_len: usize = headers
        .get("content-length")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0);
    if content_len > MAX_BODY_BYTES {
        return None;
    }

    let mut body = buf[header_end..].to_vec();
    while body.len() < content_len {
        let n = stream.read(&mut tmp).await.ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    body.truncate(content_len);

    Some(ParsedHttpRequest {
        method,
        path,
        headers,
        body,
    })
}

async fn write_json_response<T: serde::Serialize>(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    payload: &T,
) -> std::io::Result<()> {
    let body = serde_json::to_vec(payload).unwrap_or_else(|_| b"{}".to_vec());
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: application/json; charset=utf-8\r\n\
         Content-Length: {}\r\n\
         Access-Control-Allow-Origin: *\r\n\
         Access-Control-Allow-Headers: Authorization, Content-Type\r\n\
         Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n\
         Connection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes()).await?;
    stream.write_all(&body).await?;
    stream.flush().await
}

fn check_bearer_auth(headers: &HashMap<String, String>, expected_token: &str) -> bool {
    let Some(val) = headers.get("authorization") else {
        return false;
    };
    val.strip_prefix("Bearer ")
        .map(|tok| tok.trim() == expected_token)
        .unwrap_or(false)
}

fn language_to_bcp47(lang: &Language) -> String {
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

async fn handle_connection(
    mut stream: TcpStream,
    app: tauri::AppHandle,
    token: Arc<String>,
) -> std::io::Result<()> {
    let Some(req) = read_http_request(&mut stream).await else {
        return Ok(());
    };

    if req.method.eq_ignore_ascii_case("OPTIONS") {
        let resp = "HTTP/1.1 204 No Content\r\n\
                    Access-Control-Allow-Origin: *\r\n\
                    Access-Control-Allow-Headers: Authorization, Content-Type\r\n\
                    Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n\
                    Content-Length: 0\r\n\
                    Connection: close\r\n\r\n";
        stream.write_all(resp.as_bytes()).await?;
        return stream.flush().await;
    }

    if req.method == "GET" && req.path == "/v1/health" {
        let (provider, model, ready) = app
            .try_state::<AppState>()
            .map(|st| {
                let p = st
                    .storage
                    .get_setting("general.default_provider")
                    .ok()
                    .flatten()
                    .unwrap_or_else(|| "litert".to_string());
                let m = st
                    .storage
                    .get_setting("general.default_model")
                    .ok()
                    .flatten()
                    .unwrap_or_else(|| crate::DEFAULT_MODEL_ID.to_string());
                let r = st
                    .warmup_status
                    .lock()
                    .ok()
                    .map(|w| w.status == "ready" || p != "litert")
                    .unwrap_or(true);
                (p, m, r)
            })
            .unwrap_or_else(|| ("litert".to_string(), crate::DEFAULT_MODEL_ID.to_string(), false));

        let env = CanEnvelope::ok(
            "health",
            HealthApiResponse {
                id: APP_ID_TRANSLATE.to_string(),
                version: env!("CARGO_PKG_VERSION").to_string(),
                protocol: PROTOCOL_VERSION,
                ready,
                provider,
                model,
                capabilities: vec![
                    "translate".to_string(),
                    "translate_stream".to_string(),
                    "detect".to_string(),
                ],
            },
        );
        return write_json_response(&mut stream, 200, "OK", &env).await;
    }

    if !check_bearer_auth(&req.headers, &token) {
        let env: CanEnvelope<()> = CanEnvelope::err("auth", "missing or invalid bearer token");
        return write_json_response(&mut stream, 401, "Unauthorized", &env).await;
    }

    match (req.method.as_str(), req.path.as_str()) {
        ("POST", "/v1/detect") => {
            let parsed: Result<DetectApiRequest, _> = serde_json::from_slice(&req.body);
            match parsed {
                Ok(body) => {
                    let outcome = detect_language(&body.text, Language::English);
                    let env = CanEnvelope::ok(
                        "detect",
                        DetectApiResponse {
                            language: language_to_bcp47(&outcome.language),
                        },
                    );
                    write_json_response(&mut stream, 200, "OK", &env).await
                }
                Err(e) => {
                    let env: CanEnvelope<()> =
                        CanEnvelope::err("detect", format!("invalid json body: {e}"));
                    write_json_response(&mut stream, 400, "Bad Request", &env).await
                }
            }
        }
        ("POST", "/v1/translate") => {
            let parsed: Result<TranslateApiRequest, _> = serde_json::from_slice(&req.body);
            let body = match parsed {
                Ok(b) => b,
                Err(e) => {
                    let env: CanEnvelope<()> =
                        CanEnvelope::err("translate", format!("invalid json body: {e}"));
                    return write_json_response(&mut stream, 400, "Bad Request", &env).await;
                }
            };
            let Some(st) = app.try_state::<AppState>() else {
                let env: CanEnvelope<()> = CanEnvelope::err("translate", "app state unavailable");
                return write_json_response(&mut stream, 503, "Service Unavailable", &env).await;
            };
            let service = st.build_service();
            let target_lang_code = body.target_language.clone();
            let tr_req = TranslationRequest {
                id: Uuid::new_v4().to_string(),
                source_text: body.text,
                source_language: Language::from_code(&body.source_language),
                target_language: Language::from_code(&body.target_language),
                mode: TranslationMode::from_name(&body.mode).unwrap_or(TranslationMode::Natural),
                context: body.context,
                structured_context: Default::default(),
                provider_id: body.provider_id,
                model_id: body.model_id,
                stream: false,
            };
            match service.translate(tr_req).await {
                Ok(res) => {
                    let env = CanEnvelope::ok(
                        "translate",
                        TranslateApiResponse {
                            translated_text: res.translated_text,
                            detected_source_language: res
                                .detected_language
                                .as_ref()
                                .map(language_to_bcp47),
                            target_language: target_lang_code,
                            provider_id: res.provider_id,
                            model_id: res.model_id,
                            duration_ms: res.duration_ms,
                        },
                    );
                    write_json_response(&mut stream, 200, "OK", &env).await
                }
                Err(err) => {
                    let env: CanEnvelope<()> =
                        CanEnvelope::err("translate", format!("{} ({})", err.message, err.suggestion));
                    write_json_response(&mut stream, 500, "Internal Server Error", &env).await
                }
            }
        }
        ("POST", "/v1/translate/stream") => {
            let parsed: Result<TranslateApiRequest, _> = serde_json::from_slice(&req.body);
            let body = match parsed {
                Ok(b) => b,
                Err(e) => {
                    let env: CanEnvelope<()> =
                        CanEnvelope::err("translate_stream", format!("invalid json body: {e}"));
                    return write_json_response(&mut stream, 400, "Bad Request", &env).await;
                }
            };
            let Some(st) = app.try_state::<AppState>() else {
                let env: CanEnvelope<()> =
                    CanEnvelope::err("translate_stream", "app state unavailable");
                return write_json_response(&mut stream, 503, "Service Unavailable", &env).await;
            };
            let service = st.build_service();
            let target_lang_code = body.target_language.clone();
            let tr_req = TranslationRequest {
                id: Uuid::new_v4().to_string(),
                source_text: body.text,
                source_language: Language::from_code(&body.source_language),
                target_language: Language::from_code(&body.target_language),
                mode: TranslationMode::from_name(&body.mode).unwrap_or(TranslationMode::Natural),
                context: body.context,
                structured_context: Default::default(),
                provider_id: body.provider_id,
                model_id: body.model_id,
                stream: true,
            };
            let mut tr_stream = match service.translate_stream(tr_req).await {
                Ok(s) => s,
                Err(err) => {
                    let env: CanEnvelope<()> = CanEnvelope::err(
                        "translate_stream",
                        format!("{} ({})", err.message, err.suggestion),
                    );
                    return write_json_response(&mut stream, 500, "Internal Server Error", &env)
                        .await;
                }
            };

            let sse_head = "HTTP/1.1 200 OK\r\n\
                            Content-Type: text/event-stream; charset=utf-8\r\n\
                            Cache-Control: no-cache\r\n\
                            Access-Control-Allow-Origin: *\r\n\
                            Connection: close\r\n\r\n";
            stream.write_all(sse_head.as_bytes()).await?;
            stream.flush().await?;

            while let Some(ev) = tr_stream.receiver.recv().await {
                let frame = match ev {
                    TranslationEvent::Token(tok) => {
                        let data = serde_json::json!({ "token": tok }).to_string();
                        format!("event: token\ndata: {data}\n\n")
                    }
                    TranslationEvent::Completed(res) => {
                        let data = serde_json::to_string(&TranslateApiResponse {
                            translated_text: res.translated_text,
                            detected_source_language: res
                                .detected_language
                                .as_ref()
                                .map(language_to_bcp47),
                            target_language: target_lang_code.clone(),
                            provider_id: res.provider_id,
                            model_id: res.model_id,
                            duration_ms: res.duration_ms,
                        })
                        .unwrap_or_else(|_| "{}".to_string());
                        format!("event: done\ndata: {data}\n\n")
                    }
                    TranslationEvent::Failed(err) => {
                        let data = serde_json::json!({
                            "error": format!("{} ({})", err.message, err.suggestion)
                        })
                        .to_string();
                        format!("event: error\ndata: {data}\n\n")
                    }
                    _ => continue,
                };
                if stream.write_all(frame.as_bytes()).await.is_err() {
                    // Client disconnected (e.g. user flipped PDF page); cancel upstream work.
                    tr_stream.cancel();
                    break;
                }
                let _ = stream.flush().await;
            }
            Ok(())
        }
        _ => {
            let env: CanEnvelope<()> = CanEnvelope::err("not_found", "unknown endpoint");
            write_json_response(&mut stream, 404, "Not Found", &env).await
        }
    }
}
