use async_trait::async_trait;
use can_translate_core::{
    ConnectionStatus, DefaultTranslationService, ErrorCode, Language, ModelInfo,
    PreparedTranslationRequest, ProviderError, ProviderKind, ProviderRegistry, RedactedLogSummary,
    ServiceConfig, TranslationEvent, TranslationMode, TranslationProvider, TranslationRequest,
    TranslationResult, TranslationService, TranslationStatus, TranslationStream,
};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

struct MockProvider {
    id: String,
    kind: ProviderKind,
    chunks: Vec<String>,
    delay_ms: u64,
    calls: Arc<AtomicUsize>,
    captured_prompts: Arc<Mutex<Vec<String>>>,
    cancelled_ids: Arc<Mutex<Vec<String>>>,
}

impl MockProvider {
    fn new(id: &str, kind: ProviderKind, chunks: Vec<&str>) -> Self {
        Self {
            id: id.to_string(),
            kind,
            chunks: chunks.into_iter().map(str::to_string).collect(),
            delay_ms: 0,
            calls: Arc::new(AtomicUsize::new(0)),
            captured_prompts: Arc::new(Mutex::new(Vec::new())),
            cancelled_ids: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn with_delay(mut self, delay_ms: u64) -> Self {
        self.delay_ms = delay_ms;
        self
    }
}

#[async_trait]
impl TranslationProvider for MockProvider {
    fn provider_id(&self) -> &str {
        &self.id
    }

    async fn check_connection(&self) -> Result<ConnectionStatus, ProviderError> {
        Ok(ConnectionStatus {
            provider_id: self.id.clone(),
            kind: self.kind.clone(),
            endpoint: "mock://local".to_string(),
            reachable: true,
            version: Some("1.0.0".to_string()),
            detail: None,
        })
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        Ok(vec![ModelInfo {
            id: "mock-model".to_string(),
            name: "Mock Model".to_string(),
            provider_id: self.id.clone(),
            size_bytes: Some(1024),
            parameter_size: Some("4B".to_string()),
            quantization: Some("Q4".to_string()),
            installed: true,
        }])
    }

    async fn translate(
        &self,
        prepared: PreparedTranslationRequest,
    ) -> Result<TranslationStream, ProviderError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.captured_prompts
            .lock()
            .unwrap()
            .push(prepared.user_prompt.clone());

        let (tx, rx) = mpsc::channel(32);
        let cancel_token = CancellationToken::new();
        let task_cancel = cancel_token.clone();
        let chunks = self.chunks.clone();
        let delay_ms = self.delay_ms;
        let provider_id = self.id.clone();
        let model_id = prepared.model_id;
        let req_id = prepared.request.id.clone();
        let source_text = prepared.request.source_text;

        tokio::spawn(async move {
            let _ = tx.send(TranslationEvent::Started).await;
            let mut full = String::new();

            for chunk in chunks {
                if delay_ms > 0 {
                    tokio::select! {
                        _ = task_cancel.cancelled() => {
                            let _ = tx.send(TranslationEvent::Cancelled).await;
                            return;
                        }
                        _ = tokio::time::sleep(Duration::from_millis(delay_ms)) => {}
                    }
                }
                if task_cancel.is_cancelled() {
                    let _ = tx.send(TranslationEvent::Cancelled).await;
                    return;
                }
                full.push_str(&chunk);
                let _ = tx.send(TranslationEvent::Token(chunk)).await;
            }

            let _ = tx
                .send(TranslationEvent::Completed(TranslationResult {
                    request_id: req_id,
                    source_text,
                    translated_text: full,
                    detected_language: None,
                    provider_id,
                    model_id,
                    duration_ms: 5,
                    status: TranslationStatus::Completed,
                }))
                .await;
        });

        Ok(TranslationStream::new(
            prepared.request.id,
            rx,
            cancel_token,
        ))
    }

    async fn cancel(&self, request_id: &str) -> Result<(), ProviderError> {
        self.cancelled_ids
            .lock()
            .unwrap()
            .push(request_id.to_string());
        Ok(())
    }
}

#[tokio::test]
async fn streams_and_restores_split_placeholders_seamlessly() {
    let provider = Arc::new(MockProvider::new(
        "ollama",
        ProviderKind::Ollama,
        vec![
            "请访问 [[CAN_",
            "KEEP_0]] 并运行 [[CAN_KEEP_",
            "1]]。",
        ],
    ));

    let mut registry = ProviderRegistry::new();
    registry.register(provider);

    let service = DefaultTranslationService::new(
        Arc::new(registry),
        ServiceConfig {
            default_model_id: Some("mock-model".to_string()),
            ..ServiceConfig::default()
        },
    );

    let req = TranslationRequest::new(
        "Visit https://example.com and run `cargo test`.",
        Language::Auto,
        Language::ChineseSimplified,
    );

    let mut stream = service.translate_stream(req).await.unwrap();
    let mut streamed = String::new();
    let mut completed = None;

    while let Some(ev) = stream.receiver.recv().await {
        match ev {
            TranslationEvent::Token(t) => streamed.push_str(&t),
            TranslationEvent::Completed(res) => completed = Some(res),
            _ => {}
        }
    }

    let result = completed.expect("must emit completed result");
    assert_eq!(result.detected_language, Some(Language::English));
    assert_eq!(
        streamed,
        "请访问 https://example.com 并运行 `cargo test`。"
    );
    assert_eq!(result.translated_text, streamed);
}

#[tokio::test]
async fn cancels_in_flight_translation_via_service_cancel() {
    let provider = Arc::new(
        MockProvider::new(
            "ollama",
            ProviderKind::Ollama,
            vec!["part1 ", "part2 ", "part3 ", "part4"],
        )
        .with_delay(40),
    );
    let cancelled_ids = Arc::clone(&provider.cancelled_ids);

    let mut registry = ProviderRegistry::new();
    registry.register(provider);

    let service = Arc::new(DefaultTranslationService::new(
        Arc::new(registry),
        ServiceConfig {
            default_model_id: Some("mock-model".to_string()),
            ..ServiceConfig::default()
        },
    ));

    let req = TranslationRequest::new("Hello world", Language::English, Language::ChineseSimplified);
    let req_id = req.id.clone();

    let mut stream = service.translate_stream(req).await.unwrap();
    let cancel_service = Arc::clone(&service);
    let cancel_id = req_id.clone();

    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(55)).await;
        let _ = cancel_service.cancel(&cancel_id).await;
    });

    let mut saw_cancelled = false;
    while let Some(ev) = stream.receiver.recv().await {
        if matches!(ev, TranslationEvent::Cancelled) {
            saw_cancelled = true;
            break;
        }
    }

    assert!(saw_cancelled, "stream should terminate with Cancelled");
    assert!(
        cancelled_ids.lock().unwrap().iter().any(|id| id == &req_id),
        "underlying provider cancel should be invoked"
    );
}

#[tokio::test]
async fn switches_providers_without_changing_core_logic() {
    let local = Arc::new(MockProvider::new("ollama", ProviderKind::Ollama, vec!["本地译文"]));
    let cloud = Arc::new(MockProvider::new(
        "openai",
        ProviderKind::OpenAiCompatible,
        vec!["云端译文"],
    ));

    let mut registry = ProviderRegistry::new();
    registry.register(local);
    registry.register(cloud);

    let service = DefaultTranslationService::new(
        Arc::new(registry),
        ServiceConfig {
            default_model_id: Some("mock-model".to_string()),
            ..ServiceConfig::default()
        },
    );

    let default_res = service
        .translate(TranslationRequest::new(
            "Hello",
            Language::English,
            Language::ChineseSimplified,
        ))
        .await
        .unwrap();
    assert_eq!(default_res.provider_id, "ollama");
    assert_eq!(default_res.translated_text, "本地译文");

    let mut explicit_cloud =
        TranslationRequest::new("Hello", Language::English, Language::ChineseSimplified);
    explicit_cloud.provider_id = Some("openai".to_string());
    let cloud_res = service.translate(explicit_cloud).await.unwrap();
    assert_eq!(cloud_res.provider_id, "openai");
    assert_eq!(cloud_res.translated_text, "云端译文");
}

#[tokio::test]
async fn never_silently_falls_back_to_cloud_when_local_provider_is_missing() {
    let cloud = Arc::new(MockProvider::new(
        "openai",
        ProviderKind::OpenAiCompatible,
        vec!["cloud leak"],
    ));
    let mut registry = ProviderRegistry::new();
    registry.register(cloud);

    let service = DefaultTranslationService::new(
        Arc::new(registry),
        ServiceConfig {
            default_provider_id: "ollama".to_string(),
            default_model_id: Some("mock-model".to_string()),
            ..ServiceConfig::default()
        },
    );

    let err = service
        .translate(TranslationRequest::new(
            "Sensitive local text",
            Language::English,
            Language::ChineseSimplified,
        ))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::ProviderNotFound);
}

#[tokio::test]
async fn splits_long_text_with_previous_context_and_preserves_paragraphs() {
    let provider = Arc::new(MockProvider::new("ollama", ProviderKind::Ollama, vec!["段落译文"]));
    let calls = Arc::clone(&provider.calls);
    let prompts = Arc::clone(&provider.captured_prompts);

    let mut registry = ProviderRegistry::new();
    registry.register(provider);

    let service = DefaultTranslationService::new(
        Arc::new(registry),
        ServiceConfig {
            default_model_id: Some("mock-model".to_string()),
            segment_chars: 40,
            ..ServiceConfig::default()
        },
    );

    let req = TranslationRequest::new(
        "First paragraph is long enough.\n\nSecond paragraph is also long enough.",
        Language::English,
        Language::ChineseSimplified,
    );

    let result = service.translate(req).await.unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(result.translated_text, "段落译文\n\n段落译文");

    let recorded = prompts.lock().unwrap();
    assert!(recorded[1].contains("Preceding translated context"));
    assert!(recorded[1].contains("段落译文"));
}

#[tokio::test]
async fn short_circuits_pure_code_blocks_without_calling_provider() {
    let provider = Arc::new(MockProvider::new("ollama", ProviderKind::Ollama, vec!["unused"]));
    let calls = Arc::clone(&provider.calls);

    let mut registry = ProviderRegistry::new();
    registry.register(provider);

    let service = DefaultTranslationService::new(
        Arc::new(registry),
        ServiceConfig {
            default_model_id: Some("mock-model".to_string()),
            ..ServiceConfig::default()
        },
    );

    let code = "```rust\nprintln!(\"keep me\");\n```";
    let result = service
        .translate(TranslationRequest::new(
            code,
            Language::Auto,
            Language::ChineseSimplified,
        ))
        .await
        .unwrap();

    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert_eq!(result.translated_text, code);
}

#[tokio::test]
async fn enforces_input_guards_and_redacts_log_summaries() {
    let provider = Arc::new(MockProvider::new("ollama", ProviderKind::Ollama, vec!["ok"]));
    let mut registry = ProviderRegistry::new();
    registry.register(provider);

    let service = DefaultTranslationService::new(
        Arc::new(registry),
        ServiceConfig {
            default_model_id: Some("mock-model".to_string()),
            max_input_chars: 20,
            ..ServiceConfig::default()
        },
    );

    let empty_err = service
        .translate(TranslationRequest::new("   ", Language::Auto, Language::English))
        .await
        .unwrap_err();
    assert_eq!(empty_err.code, ErrorCode::EmptyInput);

    let long_err = service
        .translate(TranslationRequest::new(
            "This input exceeds twenty characters easily.",
            Language::Auto,
            Language::ChineseSimplified,
        ))
        .await
        .unwrap_err();
    assert_eq!(long_err.code, ErrorCode::InputTooLong);

    let mut secret_req = TranslationRequest::new(
        "SUPER_SECRET_BODY_DO_NOT_LOG",
        Language::English,
        Language::ChineseSimplified,
    );
    secret_req.mode = TranslationMode::Academic;

    let summary = RedactedLogSummary::from_request(&secret_req, "ollama", "mock-model");
    let serialized = serde_json::to_string(&summary).unwrap();
    assert!(!serialized.contains("SUPER_SECRET_BODY_DO_NOT_LOG"));
    assert_eq!(summary.source_chars, 28);
}
