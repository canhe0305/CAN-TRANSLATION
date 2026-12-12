//! Shared pieces of the CAN TRANSLATE local HTTP API.
//!
//! Two servers speak the same protocol: `cantranslate serve` (`crates/can-translate-cli/src/serve.rs`)
//! and the desktop ecosystem bridge (`apps/desktop/src-tauri/src/ecosystem_bridge.rs`).
//! Request parsing, response writing, token checks and the OpenAI-compatible helpers live here
//! so the two cannot drift. Routing stays in each server because their state differs.
//! Security helpers (CORS, Host guard, wildcard bind) live in `can-protocol`.

use can_translate_core::{detect_language, Language};
use serde::Deserialize;
use std::collections::HashMap;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub const MAX_HEADER_BYTES: usize = 16 * 1024;
/// 2 MiB per request body.
pub const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;

pub struct ParsedHttpRequest {
    pub method: String,
    /// Path without the query string.
    pub path: String,
    /// Header names are lower-cased.
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}

/// Read one HTTP/1.1 request. Returns `None` on EOF, malformed input or size limits.
pub async fn read_http_request<S: AsyncRead + Unpin>(stream: &mut S) -> Option<ParsedHttpRequest> {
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

/// Write a JSON response and close. `cors` is a block of header lines (each ending in `\r\n`),
/// usually from `can_protocol::cors_response_headers`, or empty.
pub async fn write_json_response<S: AsyncWrite + Unpin, T: serde::Serialize>(
    stream: &mut S,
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

/// The token a client sent: `Authorization: Bearer <t>` (scheme case-insensitive) or `X-API-Key`.
pub fn extract_request_token(headers: &HashMap<String, String>) -> Option<&str> {
    if let Some(val) = headers.get("authorization") {
        let trimmed = val.trim();
        if trimmed.len() >= 7 && trimmed.is_char_boundary(7) && trimmed[..7].eq_ignore_ascii_case("bearer ") {
            return Some(trimmed[7..].trim());
        }
    }
    headers.get("x-api-key").map(|s| s.trim())
}

/// True when the request carries one of `accepted`. Empty keys never match, so a missing or
/// empty configured key can never turn authentication off.
pub fn token_matches(headers: &HashMap<String, String>, accepted: &[&str]) -> bool {
    let Some(provided) = extract_request_token(headers) else {
        return false;
    };
    !provided.is_empty() && accepted.iter().any(|key| !key.is_empty() && *key == provided)
}

pub fn language_to_bcp47(lang: &Language) -> String {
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

/// `POST /v1/chat/completions` body (OpenAI-compatible subset).
#[derive(Debug, Deserialize)]
pub struct OpenAiChatRequest {
    #[serde(default)]
    pub model: Option<String>,
    pub messages: Vec<OpenAiMessage>,
    #[serde(default)]
    pub stream: bool,
}

#[derive(Debug, Deserialize)]
pub struct OpenAiMessage {
    pub role: String,
    pub content: serde_json::Value,
}

/// Message content is either a string or an array of `{ "text": ... }` parts.
pub fn extract_message_text(content: &serde_json::Value) -> String {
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

/// Guess the target language of an OpenAI-style translation prompt. Falls back to
/// "Chinese text -> English, anything else -> Simplified Chinese".
pub fn infer_target_language_from_prompt(system_prompt: &str, user_text: &str) -> Language {
    let probe = format!("{} {}", system_prompt, &user_text.chars().take(160).collect::<String>())
        .to_lowercase();

    let rules: &[(&[&str], Language)] = &[
        (
            &["traditional chinese", "繁体中文", "繁體中文", "zh-tw", "zh-hk"],
            Language::ChineseTraditional,
        ),
        (
            &[
                "simplified chinese",
                "into chinese",
                "to chinese",
                "翻译成中文",
                "译成中文",
                "翻译为中文",
                "简体中文",
                "zh-cn",
                "中文",
            ],
            Language::ChineseSimplified,
        ),
        (
            &["into english", "to english", "翻译成英文", "翻译成英语", "译成英文", "英语", "英文"],
            Language::English,
        ),
        (
            &["into japanese", "to japanese", "翻译成日语", "翻译成日文", "日本語", "日语"],
            Language::Japanese,
        ),
        (
            &["into korean", "to korean", "翻译成韩语", "翻译成韩文", "한국어", "韩语"],
            Language::Korean,
        ),
        (
            &["into french", "to french", "翻译成法语", "français", "法语"],
            Language::French,
        ),
        (
            &["into german", "to german", "翻译成德语", "deutsch", "德语"],
            Language::German,
        ),
        (
            &["into spanish", "to spanish", "翻译成西班牙语", "español", "西班牙语"],
            Language::Spanish,
        ),
    ];

    for (keywords, lang) in rules {
        if keywords.iter().any(|k| probe.contains(k)) {
            return lang.clone();
        }
    }

    let detected = detect_language(user_text, Language::English).language;
    match detected {
        Language::ChineseSimplified | Language::ChineseTraditional => Language::English,
        _ => Language::ChineseSimplified,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn tokens_are_extracted_and_empty_keys_never_match() {
        assert_eq!(extract_request_token(&headers(&[("authorization", "BEARER abc ")])), Some("abc"));
        assert_eq!(extract_request_token(&headers(&[("x-api-key", " k ")])), Some("k"));
        assert_eq!(extract_request_token(&headers(&[("authorization", "Basic x")])), None);

        let h = headers(&[("authorization", "Bearer abc")]);
        assert!(token_matches(&h, &["zzz", "abc"]));
        assert!(!token_matches(&h, &["zzz"]));
        assert!(!token_matches(&headers(&[("authorization", "Bearer ")]), &[""]));
        assert!(!token_matches(&headers(&[]), &[""]));
    }

    #[test]
    fn infers_targets_from_prompts() {
        assert_eq!(
            infer_target_language_from_prompt("Translate into Traditional Chinese", "hi"),
            Language::ChineseTraditional
        );
        assert_eq!(infer_target_language_from_prompt("Translate to Korean", "hi"), Language::Korean);
        assert_eq!(infer_target_language_from_prompt("", "这是中文"), Language::ChineseSimplified);
    }

    #[tokio::test]
    async fn parses_requests_and_writes_responses() {
        let (mut client, mut server) = tokio::io::duplex(64 * 1024);
        client
            .write_all(b"POST /v1/translate?x=1 HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 2\r\n\r\n{}")
            .await
            .unwrap();
        let req = read_http_request(&mut server).await.unwrap();
        assert_eq!((req.method.as_str(), req.path.as_str()), ("POST", "/v1/translate"));
        assert_eq!(req.headers["host"], "127.0.0.1");
        assert_eq!(req.body, b"{}");

        write_json_response(&mut server, "", 200, "OK", &serde_json::json!({ "ok": true }))
            .await
            .unwrap();
        drop(server);
        let mut out = String::new();
        client.read_to_string(&mut out).await.unwrap();
        assert!(out.starts_with("HTTP/1.1 200 OK\r\n") && out.ends_with("{\"ok\":true}"), "{out}");
    }
}
