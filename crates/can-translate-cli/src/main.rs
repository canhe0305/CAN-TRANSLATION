mod mcp;
mod native_host;
mod serve;

use can_translate_core::{
    ConnectionStatus, DefaultTranslationService, Language, ModelInfo, ProviderRegistry,
    ServiceConfig, TranslationError, TranslationEvent, TranslationMode, TranslationProvider,
    TranslationRequest, TranslationResult, TranslationService,
};
use can_translate_platform::{detect_device_capabilities, DeviceCapabilities};
use can_translate_providers::{
    delete_litert_model, download_model_with_progress, DownloadEvent, LiteRtBackend, LiteRtConfig,
    LiteRtProvider, OllamaConfig, OllamaProvider, DEFAULT_OLLAMA_ENDPOINT, LITERT_PROVIDER_ID,
    OLLAMA_PROVIDER_ID,
};
use clap::{Parser, Subcommand};
use serde::{Deserialize, Serialize};
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

#[derive(Parser)]
#[command(
    name = "cantranslate",
    version,
    about = "CAN Translate local-first CLI & MCP tool (aligned with CAN PDF interface conventions)"
)]
struct Cli {
    /// Emit machine-readable JSON envelope (same schema as `canpdf --json`)
    #[arg(long, global = true)]
    json: bool,

    /// Provider to use: "litert" (built-in default) or "ollama"
    #[arg(long, global = true, default_value = LITERT_PROVIDER_ID)]
    provider: String,

    /// Directory containing .litertlm models
    #[arg(long, global = true, default_value = "models")]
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
    /// Detect local provider status, host hardware tier, and installed models
    Detect,

    /// Manage local models (list, recommended, pull, delete)
    Models {
        #[command(subcommand)]
        action: Option<ModelAction>,
    },

    /// Translate text through TranslationService (supports streaming, auto-detect, protection)
    #[command(alias = "probe-translate")]
    Translate {
        /// Model name (e.g. "gemma-4-E2B-it.litertlm" or "translategemma:4b")
        #[arg(long, default_value = "gemma-4-E2B-it.litertlm")]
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

        /// Text to translate (omit or pass "-" to read from stdin, e.g. piped from `canpdf text`)
        text: Option<String>,
    },

    /// Start an MCP (Model Context Protocol) JSON-RPC 2.0 server over stdio
    Mcp,

    /// Run Chromium Native Messaging Host bridge for Chrome / Dia browser extension
    NativeHost,

    /// Start headless HTTP/SSE Service Mode server (for Tailscale Serve or remote CAN clients)
    Serve {
        /// Bind host (default: 127.0.0.1 for Tailscale Serve; or a Tailscale IP 100.x.y.z. 0.0.0.0 is refused)
        #[arg(long, default_value = "127.0.0.1")]
        host: String,

        /// HTTP port to listen on
        #[arg(long, default_value_t = can_protocol::DEFAULT_TRANSLATE_PORT)]
        port: u16,

        /// Bearer API key (auto-generated if omitted; pass "" to disable auth on trusted loopback)
        #[arg(long)]
        api_key: Option<String>,

        /// Default model ID
        #[arg(long, default_value = "gemma-4-E2B-it.litertlm")]
        model: String,
    },
}

#[derive(Subcommand)]
enum ModelAction {
    /// List installed models for the active provider
    List,
    /// Show recommended models filtered/annotated for host RAM
    Recommended,
    /// Explicitly download a model (LiteRT-LM via mirror/URL, or Ollama via /api/pull)
    Pull {
        /// Model ID (e.g. "gemma-4-E2B-it.litertlm" or "translategemma:4b")
        model: String,
        /// Optional explicit download URL (for .litertlm models)
        #[arg(long)]
        url: Option<String>,
        /// Use HuggingFace instead of CN mirror when resolving recommended LiteRT-LM URLs
        #[arg(long)]
        huggingface: bool,
    },
    /// Delete an installed local model
    Delete {
        /// Model ID to delete
        model: String,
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
    device: DeviceCapabilities,
    connection: ConnectionStatus,
    installed_models: Vec<ModelInfo>,
}

#[derive(Deserialize, Serialize)]
struct RecommendedCatalog {
    models: Vec<RecommendedModelEntry>,
}

#[derive(Deserialize, Serialize)]
struct RecommendedModelEntry {
    id: String,
    display_name: String,
    provider: String,
    tier: String,
    role: String,
    min_ram_gb: u64,
    size_bytes: u64,
    #[serde(default)]
    download_urls: std::collections::HashMap<String, String>,
    notes: String,
}

fn load_recommended_catalog() -> Result<RecommendedCatalog, String> {
    let raw = include_str!("../../../config/recommended-models.json");
    serde_json::from_str(raw).map_err(|e| format!("解析推荐模型配置失败：{e}"))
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

async fn run_detect(
    provider: &Arc<dyn TranslationProvider>,
    models_dir: &std::path::Path,
) -> Result<DetectReport, String> {
    let device = detect_device_capabilities(models_dir);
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
        device,
        connection,
        installed_models,
    })
}

async fn run_pull_model(
    provider_id: &str,
    ollama: &Arc<OllamaProvider>,
    models_dir: &std::path::Path,
    model: String,
    explicit_url: Option<String>,
    use_hf: bool,
    json_mode: bool,
) -> Result<DownloadEvent, String> {
    let cancel = CancellationToken::new();
    let mut rx = if provider_id == LITERT_PROVIDER_ID {
        let url = match explicit_url {
            Some(u) => u,
            None => {
                let catalog = load_recommended_catalog()?;
                let entry = catalog
                    .models
                    .into_iter()
                    .find(|m| m.id == model && m.provider == LITERT_PROVIDER_ID)
                    .ok_or_else(|| format!("未在推荐清单中找到 {model}，请通过 --url 指定下载地址。"))?;
                let key = if use_hf { "huggingface" } else { "cn_mirror" };
                entry
                    .download_urls
                    .get(key)
                    .cloned()
                    .ok_or_else(|| format!("模型 {model} 未配置 {key} 下载地址。"))?
            }
        };
        download_model_with_progress(model, url, models_dir.to_path_buf(), cancel).await
    } else {
        ollama
            .pull_model(&model, cancel)
            .await
            .map_err(|e| format_error(TranslationError::from(e)))?
    };

    let mut final_ev: Option<DownloadEvent> = None;
    while let Some(ev) = rx.recv().await {
        match &ev {
            DownloadEvent::Started { model_id, total_bytes } if !json_mode => {
                let mb = total_bytes.map(|b| b / (1024 * 1024)).unwrap_or(0);
                println!("开始下载 {model_id} (~{mb} MB)...");
            }
            DownloadEvent::Progress {
                downloaded_bytes,
                total_bytes,
                percent,
            } if !json_mode => {
                let dl_mb = *downloaded_bytes / (1024 * 1024);
                let tot_mb = total_bytes.map(|b| b / (1024 * 1024)).unwrap_or(0);
                let pct = percent.unwrap_or(0.0);
                print!("\r  进度: {dl_mb} / {tot_mb} MB ({pct:.1}%)");
                let _ = io::stdout().flush();
            }
            DownloadEvent::Completed { .. } => {
                if !json_mode {
                    println!();
                }
                final_ev = Some(ev);
                break;
            }
            DownloadEvent::Failed { error, .. } => {
                if !json_mode {
                    println!();
                }
                return Err(error.clone());
            }
            DownloadEvent::Cancelled { .. } => {
                return Err("下载已取消。".to_string());
            }
            _ => {}
        }
    }

    final_ev.ok_or_else(|| "下载流意外结束。".to_string())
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
    if matches!(cli.command, Commands::NativeHost) {
        native_host::run_native_host().await;
        return ExitCode::SUCCESS;
    }
    let json = cli.json;

    let Some(backend) = LiteRtBackend::from_name(&cli.backend) else {
        return emit_result::<(), _>(
            json,
            "init",
            Err(format!("不支持的 LiteRT 后端：{}", cli.backend)),
            |_| {},
        );
    };

    let models_dir = cli.models_dir.clone();
    let litert_provider = Arc::new(LiteRtProvider::new(LiteRtConfig {
        library_path: cli.litert_lib,
        models_dir: models_dir.clone(),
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
        OLLAMA_PROVIDER_ID => Arc::clone(&ollama_provider) as Arc<dyn TranslationProvider>,
        other => {
            return emit_result::<(), _>(
                json,
                "init",
                Err(format!("未知 Provider：{other}（支持 litert / ollama）")),
                |_| {},
            );
        }
    };

    let service = Arc::new(DefaultTranslationService::new(
        Arc::new(registry),
        ServiceConfig {
            default_provider_id: cli.provider.clone(),
            default_model_id: Some("gemma-4-E2B-it.litertlm".to_string()),
            ..ServiceConfig::default()
        },
    ));

    match cli.command {
        Commands::Detect => {
            let res = run_detect(&active_provider, &models_dir).await;
            emit_result(json, "detect", res, |report| {
                let ram_gb = report.device.total_ram_bytes / (1024 * 1024 * 1024);
                let disk_gb = report.device.available_disk_bytes / (1024 * 1024 * 1024);
                println!(
                    "Device: {}/{} | RAM: ~{} GB ({:?}) | Free Disk: ~{} GB | Default Recommended: {}",
                    report.device.os,
                    report.device.arch,
                    ram_gb,
                    report.device.memory_tier,
                    disk_gb,
                    report.device.recommended_default_model
                );
                println!("Provider: {}", report.connection.provider_id);
                println!("Endpoint: {}", report.connection.endpoint);
                println!(
                    "Reachable: {} (Version: {})",
                    report.connection.reachable,
                    report.connection.version.as_deref().unwrap_or("unknown")
                );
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
        Commands::Models { action } => match action.unwrap_or(ModelAction::List) {
            ModelAction::List => {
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
            ModelAction::Recommended => {
                let res = load_recommended_catalog();
                emit_result(json, "models-recommended", res, |cat| {
                    println!("推荐模型清单：");
                    for m in &cat.models {
                        println!(
                            "  - {} [{} | {} | min {} GB RAM]: {}",
                            m.id, m.provider, m.tier, m.min_ram_gb, m.role
                        );
                    }
                })
            }
            ModelAction::Pull {
                model,
                url,
                huggingface,
            } => {
                let res = run_pull_model(
                    &cli.provider,
                    &ollama_provider,
                    &models_dir,
                    model,
                    url,
                    huggingface,
                    json,
                )
                .await;
                emit_result(json, "models-pull", res, |ev| {
                    if let DownloadEvent::Completed {
                        model_id,
                        path,
                        total_bytes,
                    } = ev
                    {
                        println!(
                            "下载完成：{model_id} -> {path} ({} MB)",
                            total_bytes / (1024 * 1024)
                        );
                    }
                })
            }
            ModelAction::Delete { model } => {
                let res = if cli.provider == LITERT_PROVIDER_ID {
                    delete_litert_model(&models_dir, &model).map(|_| model.clone())
                } else {
                    ollama_provider
                        .delete_model(&model)
                        .await
                        .map(|_| model.clone())
                        .map_err(|e| format_error(TranslationError::from(e)))
                };
                emit_result(json, "models-delete", res, |id| {
                    println!("已删除模型：{id}");
                })
            }
        },
        Commands::Translate {
            model,
            from,
            to,
            mode,
            context,
            text,
        } => {
            let resolved_text = match text {
                Some(t) if t != "-" => Ok(t),
                _ => {
                    let mut buf = String::new();
                    io::stdin()
                        .read_to_string(&mut buf)
                        .map_err(|e| format!("读取标准输入失败：{e}"))
                        .map(|_| buf)
                }
            };
            let res = match resolved_text {
                Ok(t) => {
                    run_translate(
                        &service,
                        cli.provider.clone(),
                        model,
                        from,
                        to,
                        mode,
                        context,
                        t,
                        !json,
                    )
                    .await
                }
                Err(e) => Err(e),
            };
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
        Commands::Mcp => {
            mcp::run_mcp_stdio(
                service,
                cli.provider,
                Some("gemma-4-E2B-it.litertlm".to_string()),
                &models_dir,
            )
            .await;
            ExitCode::SUCCESS
        }
        Commands::NativeHost => ExitCode::SUCCESS,
        Commands::Serve {
            host,
            port,
            api_key,
            model,
        } => {
            let res = serve::run_http_server(
                service,
                serve::ServeOptions {
                    host,
                    port,
                    api_key,
                    default_provider: cli.provider,
                    default_model: model,
                },
            )
            .await;
            match res {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("Service Mode failed: {e}");
                    ExitCode::FAILURE
                }
            }
        }
    }
}
