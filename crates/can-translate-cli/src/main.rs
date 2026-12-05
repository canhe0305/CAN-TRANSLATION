use can_translate_core::{
    prepare_request, ConnectionStatus, Language, ModelInfo, TranslationError, TranslationEvent,
    TranslationMode, TranslationProvider, TranslationRequest, TranslationResult,
};
use can_translate_providers::{OllamaConfig, OllamaProvider, DEFAULT_OLLAMA_ENDPOINT};
use clap::{Parser, Subcommand};
use serde::Serialize;
use std::io::{self, Write};
use std::process::ExitCode;

#[derive(Parser)]
#[command(
    name = "cantranslate",
    version,
    about = "CAN Translate local-first CLI (aligned with CAN PDF interface conventions)"
)]
struct Cli {
    /// Emit machine-readable JSON envelope (same schema as `canpdf --json`)
    #[arg(long, global = true)]
    json: bool,

    /// Override local Ollama base URL
    #[arg(long, global = true, default_value = DEFAULT_OLLAMA_ENDPOINT)]
    ollama_url: String,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Detect local Ollama service status and installed models
    Detect,

    /// List available models from local Ollama
    Models,

    /// Run a streaming translation connectivity probe against a local Ollama model
    ProbeTranslate {
        /// Model name in Ollama (e.g. "qwen2.5:latest" or "translategemma:4b")
        #[arg(long)]
        model: String,

        /// Source language code (default: "auto")
        #[arg(long, default_value = "auto")]
        from: String,

        /// Target language code (e.g. "zh-CN", "zh-TW", "en")
        #[arg(long, default_value = "zh-CN")]
        to: String,

        /// Translation mode: faithful, natural, academic, technical, literal
        #[arg(long, default_value = "faithful")]
        mode: String,

        /// Text to translate
        text: String,
    },
}

/// Unified JSON envelope aligned with `CAN PDF` (`canpdf --json`).
#[derive(Serialize)]
struct JsonEnvelope<T: Serialize> {
    ok: bool,
    command: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

#[derive(Serialize)]
struct DetectReport {
    connection: ConnectionStatus,
    installed_models: Vec<ModelInfo>,
}

fn emit_result<T: Serialize, F: FnOnce(&T)>(
    json_mode: bool,
    command: &'static str,
    result: Result<T, String>,
    print_human: F,
) -> ExitCode {
    match result {
        Ok(data) => {
            if json_mode {
                let envelope = JsonEnvelope {
                    ok: true,
                    command,
                    data: Some(data),
                    error: None,
                };
                println!("{}", serde_json::to_string_pretty(&envelope).unwrap());
            } else {
                print_human(&data);
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            if json_mode {
                let envelope: JsonEnvelope<()> = JsonEnvelope {
                    ok: false,
                    command,
                    data: None,
                    error: Some(err),
                };
                println!("{}", serde_json::to_string_pretty(&envelope).unwrap());
            } else {
                eprintln!("错误：{err}");
            }
            ExitCode::from(1)
        }
    }
}

fn build_ollama(endpoint: &str) -> Result<OllamaProvider, String> {
    let config = OllamaConfig {
        endpoint: endpoint.to_string(),
        ..OllamaConfig::default()
    };
    OllamaProvider::new(config).map_err(|e| TranslationError::from(e).message)
}

async fn run_detect(provider: &OllamaProvider) -> Result<DetectReport, String> {
    let connection = provider
        .check_connection()
        .await
        .map_err(|e| TranslationError::from(e).message)?;

    let installed_models = if connection.reachable {
        provider
            .list_models()
            .await
            .map_err(|e| TranslationError::from(e).message)?
    } else {
        Vec::new()
    };

    Ok(DetectReport {
        connection,
        installed_models,
    })
}

async fn run_probe_translate(
    provider: &OllamaProvider,
    model: String,
    from: String,
    to: String,
    mode_name: String,
    text: String,
    stream_to_stdout: bool,
) -> Result<TranslationResult, String> {
    if text.trim().is_empty() {
        return Err("待翻译文本不能为空。".to_string());
    }

    let mode = TranslationMode::from_name(&mode_name)
        .ok_or_else(|| format!("不支持的翻译模式：{mode_name}"))?;

    let mut request = TranslationRequest::new(text, Language::from_code(&from), Language::from_code(&to));
    request.mode = mode;
    request.provider_id = Some(provider.provider_id().to_string());
    request.model_id = Some(model.clone());

    let prepared = prepare_request(request, model);
    let mut stream = provider
        .translate(prepared)
        .await
        .map_err(|e| {
            let mapped = TranslationError::from(e);
            format!("{}（建议：{}）", mapped.message, mapped.suggestion)
        })?;

    let mut final_result: Option<TranslationResult> = None;

    while let Some(event) = stream.receiver.recv().await {
        match event {
            TranslationEvent::Started => {}
            TranslationEvent::Token(token) => {
                if stream_to_stdout {
                    print!("{token}");
                    let _ = io::stdout().flush();
                }
            }
            TranslationEvent::Completed(result) => {
                if stream_to_stdout {
                    println!();
                }
                final_result = Some(result);
            }
            TranslationEvent::Failed(err) => {
                return Err(format!("{}（建议：{}）", err.message, err.suggestion));
            }
            TranslationEvent::Cancelled => {
                return Err("翻译任务已取消。".to_string());
            }
        }
    }

    final_result.ok_or_else(|| "流式通道提前关闭，未收到完成结果。".to_string())
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let json = cli.json;

    let provider = match build_ollama(&cli.ollama_url) {
        Ok(p) => p,
        Err(err) => return emit_result::<(), _>(json, "init", Err(err), |_| {}),
    };

    match cli.command {
        Commands::Detect => {
            let res = run_detect(&provider).await;
            emit_result(json, "detect", res, |report| {
                println!("Provider: {}", report.connection.provider_id);
                println!("Endpoint: {}", report.connection.endpoint);
                println!(
                    "Reachable: {} (Version: {})",
                    report.connection.reachable,
                    report.connection.version.as_deref().unwrap_or("unknown")
                );
                if let Some(detail) = &report.connection.detail {
                    println!("Detail: {detail}");
                }
                println!("Installed Models ({}):", report.installed_models.len());
                for m in &report.installed_models {
                    let size_mb = m.size_bytes.map(|b| b / (1024 * 1024)).unwrap_or(0);
                    println!(
                        "  - {} ({}, {}, ~{} MB)",
                        m.name,
                        m.parameter_size.as_deref().unwrap_or("?"),
                        m.quantization.as_deref().unwrap_or("?"),
                        size_mb
                    );
                }
            })
        }
        Commands::Models => {
            let res = provider
                .list_models()
                .await
                .map_err(|e| TranslationError::from(e).message);
            emit_result(json, "models", res, |models| {
                println!("已发现 {} 个本地模型：", models.len());
                for m in models {
                    println!("  - {}", m.name);
                }
            })
        }
        Commands::ProbeTranslate {
            model,
            from,
            to,
            mode,
            text,
        } => {
            let res = run_probe_translate(&provider, model, from, to, mode, text, !json).await;
            emit_result(json, "probe-translate", res, |result| {
                println!(
                    "[完成 | provider={} | model={} | {} ms]",
                    result.provider_id, result.model_id, result.duration_ms
                );
            })
        }
    }
}
