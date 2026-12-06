use can_translate_core::{
    detect_language, DefaultTranslationService, Language, TranslationMode, TranslationRequest,
    TranslationService,
};
use can_translate_platform::detect_device_capabilities;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::Path;
use std::sync::Arc;

const PROTOCOL_VERSION: &str = "2024-11-05";

#[derive(Deserialize)]
struct JsonRpcRequest {
    #[allow(dead_code)]
    jsonrpc: Option<String>,
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ToolCallParams {
    name: String,
    #[serde(default)]
    arguments: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListModelsArgs {
    provider_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DetectLanguageArgs {
    text: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TranslateTextArgs {
    text: String,
    source_language: Option<String>,
    target_language: String,
    mode: Option<String>,
    context: Option<String>,
    provider_id: Option<String>,
    model_id: Option<String>,
}

fn jsonrpc_ok(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result
    })
}

fn jsonrpc_err(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message.into()
        }
    })
}

fn tool_definitions() -> Value {
    json!({
        "tools": [
            {
                "name": "translate_health",
                "description": "Check local translation providers (LiteRT-LM & Ollama) and host memory/disk capabilities.",
                "inputSchema": {
                    "type": "object",
                    "properties": {}
                }
            },
            {
                "name": "translate_list_models",
                "description": "List locally available models for a translation provider ('litert' or 'ollama').",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "providerId": { "type": "string", "description": "Provider ID: 'litert' (default) or 'ollama'." }
                    }
                }
            },
            {
                "name": "translate_detect_language",
                "description": "Detect source language locally without invoking an LLM (distinguishes Simplified vs Traditional Chinese).",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "text": { "type": "string", "description": "Sample text to inspect." }
                    },
                    "required": ["text"]
                }
            },
            {
                "name": "translate_text",
                "description": "Translate text locally using CAN Translate's faithful translation core.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "text": { "type": "string", "description": "Source text to translate." },
                        "sourceLanguage": { "type": "string", "description": "Source language code (e.g. 'auto', 'en', 'zh-CN', 'zh-TW'). Defaults to 'auto'." },
                        "targetLanguage": { "type": "string", "description": "Target language code (e.g. 'zh-CN', 'zh-TW', 'en')." },
                        "mode": { "type": "string", "description": "Translation mode: 'faithful' (default), 'natural', 'academic', 'technical', 'literal'." },
                        "context": { "type": "string", "description": "Optional background context for disambiguation." },
                        "providerId": { "type": "string", "description": "Optional provider override ('litert' or 'ollama')." },
                        "modelId": { "type": "string", "description": "Model identifier (e.g. 'gemma-4-E2B-it.litertlm')." }
                    },
                    "required": ["text", "targetLanguage"]
                }
            }
        ]
    })
}

fn serialize_tool_output<T: Serialize>(result: Result<T, String>) -> Value {
    match result {
        Ok(payload) => {
            let text = serde_json::to_string_pretty(&payload)
                .unwrap_or_else(|e| format!("{{\"error\":\"{e}\"}}"));
            json!({
                "content": [{ "type": "text", "text": text }],
                "isError": false
            })
        }
        Err(err) => json!({
            "content": [{ "type": "text", "text": err }],
            "isError": true
        }),
    }
}

fn parse_args<T: for<'de> Deserialize<'de>>(args: Value) -> Result<T, String> {
    serde_json::from_value::<T>(args).map_err(|e| format!("参数解析失败：{e}"))
}

async fn execute_tool_call(
    name: &str,
    arguments: Value,
    service: &DefaultTranslationService,
    default_provider_id: &str,
    default_model_id: Option<&str>,
    models_dir: &Path,
) -> Value {
    match name {
        "translate_health" => {
            let providers = service
                .list_providers()
                .await
                .map_err(|e| e.message);
            let device = detect_device_capabilities(models_dir);
            serialize_tool_output(providers.map(|p| {
                json!({
                    "defaultProvider": default_provider_id,
                    "device": device,
                    "providers": p
                })
            }))
        }
        "translate_list_models" => serialize_tool_output(match parse_args::<ListModelsArgs>(arguments) {
            Ok(a) => {
                let pid = a.provider_id.as_deref().unwrap_or(default_provider_id);
                service.list_models(pid).await.map_err(|e| e.message)
            }
            Err(e) => Err(e),
        }),
        "translate_detect_language" => serialize_tool_output(
            parse_args::<DetectLanguageArgs>(arguments).map(|a| {
                let outcome = detect_language(&a.text, Language::English);
                json!({
                    "language": outcome.language,
                    "confident": outcome.confident
                })
            }),
        ),
        "translate_text" => {
            let res = match parse_args::<TranslateTextArgs>(arguments) {
                Ok(a) => {
                    let from = a.source_language.as_deref().unwrap_or("auto");
                    let mode_name = a.mode.as_deref().unwrap_or("faithful");
                    let Some(mode) = TranslationMode::from_name(mode_name) else {
                        return serialize_tool_output::<Value>(Err(format!(
                            "不支持的翻译模式：{mode_name}"
                        )));
                    };
                    let mut req = TranslationRequest::new(
                        a.text,
                        Language::from_code(from),
                        Language::from_code(&a.target_language),
                    );
                    req.mode = mode;
                    req.context = a.context;
                    req.provider_id = Some(
                        a.provider_id
                            .unwrap_or_else(|| default_provider_id.to_string()),
                    );
                    req.model_id = a
                        .model_id
                        .or_else(|| default_model_id.map(str::to_string));

                    service.translate(req).await.map_err(|e| e.message)
                }
                Err(e) => Err(e),
            };
            serialize_tool_output(res)
        }
        _ => json!({
            "content": [{ "type": "text", "text": format!("未知工具：{name}") }],
            "isError": true
        }),
    }
}

pub async fn run_mcp_stdio(
    service: Arc<DefaultTranslationService>,
    default_provider_id: String,
    default_model_id: Option<String>,
    models_dir: &Path,
) {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();

    for line in stdin.lock().lines() {
        let Ok(raw) = line else { break };
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }

        let req: JsonRpcRequest = match serde_json::from_str(trimmed) {
            Ok(r) => r,
            Err(e) => {
                let err_resp = jsonrpc_err(Value::Null, -32700, format!("Parse error: {e}"));
                let _ = writeln!(out, "{err_resp}");
                let _ = out.flush();
                continue;
            }
        };

        // Notifications have no `id` and must not emit a response.
        let Some(id) = req.id else {
            continue;
        };

        let response = match req.method.as_str() {
            "initialize" => jsonrpc_ok(
                id,
                json!({
                    "protocolVersion": PROTOCOL_VERSION,
                    "capabilities": { "tools": {} },
                    "serverInfo": {
                        "name": "cantranslate",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }),
            ),
            "ping" => jsonrpc_ok(id, json!({})),
            "tools/list" => jsonrpc_ok(id, tool_definitions()),
            "tools/call" => match serde_json::from_value::<ToolCallParams>(req.params) {
                Ok(params) => {
                    let result = execute_tool_call(
                        &params.name,
                        params.arguments,
                        &service,
                        &default_provider_id,
                        default_model_id.as_deref(),
                        models_dir,
                    )
                    .await;
                    jsonrpc_ok(id, result)
                }
                Err(e) => jsonrpc_err(id, -32602, format!("Invalid params: {e}")),
            },
            other => jsonrpc_err(id, -32601, format!("Method not found: {other}")),
        };

        let _ = writeln!(out, "{response}");
        let _ = out.flush();
    }
}
