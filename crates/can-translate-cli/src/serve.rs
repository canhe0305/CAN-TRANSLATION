use can_protocol::{
    cors_response_headers, is_allowed_host_header, is_wildcard_bind, now_ms, CanEnvelope, CapabilitiesApiResponse, DetectApiRequest, DetectApiResponse,
    HealthApiResponse, TranslateApiRequest, TranslateApiResponse, APP_ID_TRANSLATE,
    PROTOCOL_VERSION,
};
use can_translate_core::{
    detect_language, DefaultTranslationService, Language, TranslationEvent, TranslationMode,
    TranslationRequest, TranslationService,
};
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use uuid::Uuid;

const MAX_HEADER_BYTES: usize = 16 * 1024;
const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;

pub struct ServeOptions {
    pub host: String,
    pub port: u16,
    pub api_key: Option<String>,
    pub default_provider: String,
    pub default_model: String,
}

pub async fn run_http_server(
    service: Arc<DefaultTranslationService>,
    opts: ServeOptions,
) -> Result<(), String> {
    if is_wildcard_bind(&opts.host) {
        return Err(format!(
            "出于安全考虑不再支持绑定 {}（会暴露到局域网）。请保持默认 127.0.0.1 并用 \
             `tailscale serve --bg http://127.0.0.1:{}` 提供跨设备访问，或显式绑定 Tailscale IP（100.x.y.z）。",
            opts.host, opts.port
        ));
    }
    let addr = format!("{}:{}", opts.host, opts.port);
    let listener = TcpListener::bind(&addr)
        .await
        .map_err(|e| format!("无法绑定 {addr}: {e}"))?;

    let effective_key = opts.api_key.unwrap_or_else(|| {
        let raw = Uuid::new_v4().simple().to_string();
        format!("can-srv-{}", &raw[..24])
    });

    eprintln!(
        "CAN Translate Service Mode listening on http://{addr}\n\
         API Key: {effective_key}\n\
         Tailscale Serve: tailscale serve --bg http://127.0.0.1:{}",
        opts.port
    );

    let shared = Arc::new(ServerState {
        service,
        api_key: effective_key,
        default_provider: opts.default_provider,
        default_model: opts.default_model,
    });

    loop {
        let Ok((stream, _peer)) = listener.accept().await else {
            continue;
        };
        let st = Arc::clone(&shared);
        tokio::spawn(async move {
            let _ = handle_connection(stream, st).await;
        });
    }
}

struct ServerState {
    service: Arc<DefaultTranslationService>,
    api_key: String,
    default_provider: String,
    default_model: String,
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
    cors: &str,
    status: u16,
    reason: &str,
    payload: &T,
) -> std::io::Result<()> {
    let body = serde_json::to_vec(payload).unwrap_or_else(|_| b"{}".to_vec());
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: application/json; charset=utf-8\r\n\
         Content-Length: {}\r\n\
         {cors}\
         Connection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes()).await?;
    stream.write_all(&body).await?;
    stream.flush().await
}

fn check_auth(headers: &HashMap<String, String>, expected_key: &str) -> bool {
    if expected_key.is_empty() {
        return true;
    }
    if let Some(val) = headers.get("authorization") {
        if let Some(tok) = val.strip_prefix("Bearer ").or_else(|| val.strip_prefix("bearer ")) {
            if tok.trim() == expected_key {
                return true;
            }
        }
    }
    if let Some(key) = headers.get("x-api-key") {
        if key.trim() == expected_key {
            return true;
        }
    }
    false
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

#[derive(Debug, Deserialize)]
struct OpenAiChatRequest {
    #[serde(default)]
    model: Option<String>,
    messages: Vec<OpenAiMessage>,
    #[allow(dead_code)]
    #[serde(default)]
    stream: bool,
}

#[derive(Debug, Deserialize)]
struct OpenAiMessage {
    role: String,
    content: serde_json::Value,
}

fn extract_message_text(content: &serde_json::Value) -> String {
    if let Some(s) = content.as_str() {
        return s.to_string();
    }
    if let Some(arr) = content.as_array() {
        let mut out = Vec::new();
        for item in arr {
            if let Some(t) = item.get("text").and_then(|v| v.as_str()) {
                out.push(t);
            }
        }
        return out.join("\n");
    }
    String::new()
}

fn infer_target_language_from_prompt(system_prompt: &str, user_text: &str) -> Language {
    let probe = format!("{} {}", system_prompt, &user_text.chars().take(160).collect::<String>())
        .to_lowercase();
    if probe.contains("traditional chinese") || probe.contains("繁體中文") || probe.contains("繁体中文") || probe.contains("zh-tw") {
        return Language::ChineseTraditional;
    }
    if probe.contains("chinese") || probe.contains("中文") || probe.contains("zh-cn") {
        return Language::ChineseSimplified;
    }
    if probe.contains("english") || probe.contains("英文") || probe.contains("英语") {
        return Language::English;
    }
    if probe.contains("japanese") || probe.contains("日语") || probe.contains("日本語") {
        return Language::Japanese;
    }
    let detected = detect_language(user_text, Language::English).language;
    match detected {
        Language::ChineseSimplified | Language::ChineseTraditional => Language::English,
        _ => Language::ChineseSimplified,
    }
}

async fn handle_connection(mut stream: TcpStream, state: Arc<ServerState>) -> std::io::Result<()> {
    let Some(req) = read_http_request(&mut stream).await else {
        return Ok(());
    };

    let cors = cors_response_headers(req.headers.get("origin").map(String::as_str));

    // DNS rebinding guard: refuse requests addressed to foreign domain names.
    if let Some(host) = req.headers.get("host") {
        if !is_allowed_host_header(host) {
            let err = serde_json::json!({ "ok": false, "error": "Host not allowed" });
            return write_json_response(&mut stream, &cors, 403, "Forbidden", &err).await;
        }
    }

    if req.method.eq_ignore_ascii_case("OPTIONS") {
        let resp = format!(
            "HTTP/1.1 204 No Content\r\n\
             {cors}\
             Content-Length: 0\r\n\
             Connection: close\r\n\r\n"
        );
        stream.write_all(resp.as_bytes()).await?;
        return stream.flush().await;
    }

    let authorized = check_auth(&req.headers, &state.api_key);

    if req.method == "GET" && (req.path == "/v1/health" || req.path == "/health") {
        // Unauthenticated callers only learn that the service is up and ready.
        if !authorized {
            let env = CanEnvelope::ok("health", HealthApiResponse::minimal(APP_ID_TRANSLATE, true));
            return write_json_response(&mut stream, &cors, 200, "OK", &env).await;
        }
        let env = CanEnvelope::ok(
            "health",
            HealthApiResponse {
                id: APP_ID_TRANSLATE.to_string(),
                version: env!("CARGO_PKG_VERSION").to_string(),
                protocol: PROTOCOL_VERSION,
                ready: true,
                provider: state.default_provider.clone(),
                model: state.default_model.clone(),
                capabilities: vec![
                    "translate".to_string(),
                    "translate_stream".to_string(),
                    "detect".to_string(),
                    "openai_compat".to_string(),
                    "capabilities".to_string(),
                ],
            },
        );
        return write_json_response(&mut stream, &cors, 200, "OK", &env).await;
    }

    if !authorized {
        let err = serde_json::json!({
            "ok": false,
            "error": {
                "message": "Missing or invalid Bearer token",
                "type": "authentication_error"
            }
        });
        return write_json_response(&mut stream, &cors, 401, "Unauthorized", &err).await;
    }

    if req.method == "GET" && req.path == "/v1/capabilities" {
        let env = CanEnvelope::ok(
            "capabilities",
            CapabilitiesApiResponse {
                id: APP_ID_TRANSLATE.to_string(),
                version: env!("CARGO_PKG_VERSION").to_string(),
                protocol: PROTOCOL_VERSION,
                service_mode: true,
                provider: state.default_provider.clone(),
                model: state.default_model.clone(),
                capabilities: vec![
                    "translate".to_string(),
                    "translate_stream".to_string(),
                    "detect".to_string(),
                    "openai_compat".to_string(),
                ],
                modes: vec![
                    "faithful".to_string(),
                    "natural".to_string(),
                    "academic".to_string(),
                    "technical".to_string(),
                    "literal".to_string(),
                ],
                streaming: true,
                openai_compatible: true,
            },
        );
        return write_json_response(&mut stream, &cors, 200, "OK", &env).await;
    }

    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/v1/models") => {
            let created = now_ms() / 1000;
            let mut models = vec![serde_json::json!({
                "id": "can-translate-local",
                "object": "model",
                "created": created,
                "owned_by": "can-translate"
            })];
            if let Ok(list) = state.service.list_models(&state.default_provider).await {
                for m in list {
                    if m.installed {
                        models.push(serde_json::json!({
                            "id": m.id,
                            "object": "model",
                            "created": created,
                            "owned_by": state.default_provider
                        }));
                    }
                }
            }
            let payload = serde_json::json!({
                "object": "list",
                "data": models
            });
            write_json_response(&mut stream, &cors, 200, "OK", &payload).await
        }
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
                    write_json_response(&mut stream, &cors, 200, "OK", &env).await
                }
                Err(e) => {
                    let env: CanEnvelope<()> =
                        CanEnvelope::err("detect", format!("invalid json body: {e}"));
                    write_json_response(&mut stream, &cors, 400, "Bad Request", &env).await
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
                    return write_json_response(&mut stream, &cors, 400, "Bad Request", &env).await;
                }
            };
            let target_lang_code = body.target_language.clone();
            let resolved_model_id = body
                .model_id
                .filter(|m| !m.trim().is_empty() && m != "can-translate-local");
            let tr_req = TranslationRequest {
                id: Uuid::new_v4().to_string(),
                source_text: body.text,
                source_language: Language::from_code(&body.source_language),
                target_language: Language::from_code(&body.target_language),
                mode: TranslationMode::from_name(&body.mode).unwrap_or(TranslationMode::Natural),
                context: body.context,
                structured_context: Default::default(),
                provider_id: body.provider_id,
                model_id: resolved_model_id,
                stream: false,
            };
            match state.service.translate(tr_req).await {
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
                    write_json_response(&mut stream, &cors, 200, "OK", &env).await
                }
                Err(err) => {
                    let env: CanEnvelope<()> = CanEnvelope::err(
                        "translate",
                        format!("{} ({})", err.message, err.suggestion),
                    );
                    write_json_response(&mut stream, &cors, 500, "Internal Server Error", &env).await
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
                    return write_json_response(&mut stream, &cors, 400, "Bad Request", &env).await;
                }
            };
            let target_lang_code = body.target_language.clone();
            let resolved_model_id = body
                .model_id
                .filter(|m| !m.trim().is_empty() && m != "can-translate-local");
            let tr_req = TranslationRequest {
                id: Uuid::new_v4().to_string(),
                source_text: body.text,
                source_language: Language::from_code(&body.source_language),
                target_language: Language::from_code(&body.target_language),
                mode: TranslationMode::from_name(&body.mode).unwrap_or(TranslationMode::Natural),
                context: body.context,
                structured_context: Default::default(),
                provider_id: body.provider_id,
                model_id: resolved_model_id,
                stream: true,
            };
            let mut tr_stream = match state.service.translate_stream(tr_req).await {
                Ok(s) => s,
                Err(err) => {
                    let env: CanEnvelope<()> = CanEnvelope::err(
                        "translate_stream",
                        format!("{} ({})", err.message, err.suggestion),
                    );
                    return write_json_response(&mut stream, &cors, 500, "Internal Server Error", &env)
                        .await;
                }
            };
            let sse_head = format!(
                "HTTP/1.1 200 OK\r\n\
                 Content-Type: text/event-stream; charset=utf-8\r\n\
                 Cache-Control: no-cache\r\n\
                 {cors}\
                 Connection: close\r\n\r\n"
            );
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
                    tr_stream.cancel();
                    break;
                }
                let _ = stream.flush().await;
            }
            Ok(())
        }
        ("POST", "/v1/chat/completions") => {
            let parsed: Result<OpenAiChatRequest, _> = serde_json::from_slice(&req.body);
            let body = match parsed {
                Ok(b) => b,
                Err(e) => {
                    let err = serde_json::json!({
                        "error": { "message": format!("Invalid JSON body: {e}"), "type": "invalid_request_error" }
                    });
                    return write_json_response(&mut stream, &cors, 400, "Bad Request", &err).await;
                }
            };
            let mut system_parts = Vec::new();
            let mut user_text = String::new();
            for msg in &body.messages {
                let text = extract_message_text(&msg.content);
                if text.trim().is_empty() {
                    continue;
                }
                match msg.role.as_str() {
                    "system" | "developer" => system_parts.push(text),
                    "user" => user_text = text,
                    _ => {}
                }
            }
            if user_text.trim().is_empty() {
                let err = serde_json::json!({
                    "error": { "message": "No user message content provided", "type": "invalid_request_error" }
                });
                return write_json_response(&mut stream, &cors, 400, "Bad Request", &err).await;
            }
            let system_joined = system_parts.join("\n");
            let target_lang = infer_target_language_from_prompt(&system_joined, &user_text);
            let model_label = body
                .model
                .clone()
                .filter(|m| !m.trim().is_empty())
                .unwrap_or_else(|| "can-translate-local".to_string());
            let completion_id = format!("chatcmpl-{}", Uuid::new_v4().simple());
            let created = now_ms() / 1000;
            let tr_req = TranslationRequest {
                id: Uuid::new_v4().to_string(),
                source_text: user_text,
                source_language: Language::Auto,
                target_language: target_lang,
                mode: TranslationMode::Natural,
                context: if system_joined.trim().is_empty() {
                    None
                } else {
                    Some(system_joined)
                },
                structured_context: Default::default(),
                provider_id: None,
                model_id: None,
                stream: false,
            };
            match state.service.translate(tr_req).await {
                Ok(res) => {
                    let payload = serde_json::json!({
                        "id": completion_id,
                        "object": "chat.completion",
                        "created": created,
                        "model": model_label,
                        "choices": [{
                            "index": 0,
                            "message": { "role": "assistant", "content": res.translated_text },
                            "finish_reason": "stop"
                        }],
                        "usage": { "prompt_tokens": 0, "completion_tokens": 0, "total_tokens": 0 }
                    });
                    write_json_response(&mut stream, &cors, 200, "OK", &payload).await
                }
                Err(err) => {
                    let payload = serde_json::json!({
                        "error": { "message": format!("{} ({})", err.message, err.suggestion), "type": "server_error" }
                    });
                    write_json_response(&mut stream, &cors, 500, "Internal Server Error", &payload).await
                }
            }
        }
        _ => {
            let env: CanEnvelope<()> = CanEnvelope::err("not_found", "unknown endpoint");
            write_json_response(&mut stream, &cors, 404, "Not Found", &env).await
        }
    }
}
