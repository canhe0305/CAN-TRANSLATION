use can_translate_core::{
    ConnectionStatus, DefaultTranslationService, Language, ModelInfo, ProviderRegistry,
    ServiceConfig, TranslationError, TranslationEvent, TranslationMode, TranslationProvider,
    TranslationRequest, TranslationResult, TranslationService,
};
use can_translate_providers::{
    LiteRtBackend, LiteRtConfig, LiteRtProvider, OllamaConfig, OllamaProvider,
    DEFAULT_OLLAMA_ENDPOINT, LITERT_PROVIDER_ID, OLLAMA_PROVIDER_ID,
};
use clap::{Parser, Subcommand};
use serde::Serialize;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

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

    /// Provider to use: "litert" (built-in default) or "ollama"
    #[arg(long, global = true, default_value = LITERT_PROVIDER_ID)]
    provider: String,

    /// Directory containing .litertlm models
    #[arg(long, global = true, default_value = r"d:\AI CODING\litertlm-evaluation\models")]
    models_dir: PathBuf,

    /// LiteRT-LM backend: "gpu" or "cpu"
    #[arg(long, global = true, default_value = "gpu")]
    backend: String,

    /// Optional explicit path to litert-lm.dll / liblitert-lm.dylib
    #[arg(long, global = true)]
    litert_lib: Option<PathBuf>,

    /// Override local Ollama base URL
    #[arg(long, global = true, default_value = DEFAULT_OLLAMA_ENDPOINT)]
    ollama_url: String,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Detect local provider status and installed models
    Detect,

    /// List available models for the selected provider
    Models,

    /// Translate text through TranslationService (supports streaming, auto-detect, protection)
    #[command(alias = "probe-translate")]
    Translate {
        /// Model name (e.g. "gemma-4-E2B-it.litertlm" or "qwen2.5:latest")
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

        /// Optional background context for disambiguation
        #[arg(long)]
        context: Option<String>,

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

fn format_error(err: TranslationError) -> String {
    format!("{}（建议：{}）", err.message, err.suggestion)
}

fn build_ollama(endpoint: &str) -> Result<Arc<OllamaProvider>, String> {
    let config = OllamaConfig {
        endpoint: endpoint.to_string(),
        ..OllamaConfig::default()
    };
    OllamaProvider::new(config)
        .map(Arc::new)
        .map_err(|e| format_error(TranslationError::from(e)))
}

async fn run_detect(provider: &Arc<dyn TranslationProvider>) -> Result<DetectReport, String> {
    let connection = provider
        .check_connection()
        .await
        .map_err(|e| format_error(TranslationError::from(e)))?;

    let installed_models = if connection.reachable {
        provider
            .list_models()
            .await
            .map_err(|e| format_error(TranslationError::from(e)))?
    } else {
        Vec::new()
    };

    Ok(DetectReport {
        connection,
        installed_models,
    })
}

#[allow(clippy::too_many_arguments)]
async fn run_translate(
    service: &DefaultTranslationService,
    provider_id: String,
    model: String,
    from: String,
    to: String,
    mode_name: String,
    context: Option<String>,
    text: String,
    stream_to_stdout: bool,
) -> Result<TranslationResult, String> {
    let mode = TranslationMode::from_name(&mode_name)
        .ok_or_else(|| format!("不支持的翻译模式：{mode_name}"))?;

    let mut request =
        TranslationRequest::new(text, Language::from_code(&from), Language::from_code(&to));
    request.mode = mode;
    request.context = context;
    request.provider_id = Some(provider_id);
    request.model_id = Some(model);

    let mut stream = service
        .translate_stream(request)
        .await
        .map_err(format_error)?;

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
            TranslationEvent::Failed(err) => return Err(format_error(err)),
            TranslationEvent::Cancelled => return Err("翻译任务已取消。".to_string()),
        }
    }

    final_result.ok_or_else(|| "流式通道提前关闭，未收到完成结果。".to_string())
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let json = cli.json;

    let Some(backend) = LiteRtBackend::from_name(&cli.backend) else {
        return emit_result::<(), _>(
            json,
            "init",
            Err(format!("不支持的 LiteRT 后端：{}", cli.backend)),
            |_| {},
        );
    };

    let litert_provider = Arc::new(LiteRtProvider::new(LiteRtConfig {
        library_path: cli.litert_lib,
        models_dir: cli.models_dir,
        cache_dir: None,
        backend,
    }));

    let ollama_provider = match build_ollama(&cli.ollama_url) {
        Ok(p) => p,
        Err(err) => return emit_result::<(), _>(json, "init", Err(err), |_| {}),
    };

    let mut registry = ProviderRegistry::new();
    registry.register(Arc::clone(&litert_provider) as Arc<dyn TranslationProvider>);
    registry.register(Arc::clone(&ollama_provider) as Arc<dyn TranslationProvider>);

    let active_provider: Arc<dyn TranslationProvider> = match cli.provider.as_str() {
        LITERT_PROVIDER_ID => litert_provider,
        OLLAMA_PROVIDER_ID => ollama_provider,
        other => {
            return emit_result::<(), _>(
                json,
                "init",
                Err(format!("未知 Provider：{other}（支持 litert / ollama）")),
                |_| {},
            );
        }
    };

    let service = DefaultTranslationService::new(
        Arc::new(registry),
        ServiceConfig {
            default_provider_id: cli.provider.clone(),
            ..ServiceConfig::default()
        },
    );

    match cli.command {
        Commands::Detect => {
            let res = run_detect(&active_provider).await;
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
            let res = service
                .list_models(&cli.provider)
                .await
                .map_err(format_error);
            emit_result(json, "models", res, |models| {
                println!("已发现 {} 个本地模型：", models.len());
                for m in models {
                    println!("  - {}", m.name);
                }
            })
        }
        Commands::Translate {
            model,
            from,
            to,
            mode,
            context,
            text,
        } => {
            let res = run_translate(
                &service,
                cli.provider.clone(),
                model,
                from,
                to,
                mode,
                context,
                text,
                !json,
            )
            .await;
            emit_result(json, "translate", res, |result| {
                let detected = result
                    .detected_language
                    .as_ref()
                    .map(|l| l.prompt_name())
                    .unwrap_or("manual");
                println!(
                    "[完成 | provider={} | model={} | detected={} | {} ms]",
                    result.provider_id, result.model_id, detected, result.duration_ms
                );
            })
        }
    }
}
