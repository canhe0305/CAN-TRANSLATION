use crate::error::{ErrorCode, TranslationError};
use crate::language::resolve_source_language;
use crate::normalize::normalize_output;
use crate::prompt::build_prepared_request;
use crate::protect::{protect_spans, ProtectedText};
use crate::provider::{ProviderRegistry, TranslationProvider};
use crate::segment::{join_segments, split_segments, DEFAULT_SEGMENT_CHARS, MAX_INPUT_CHARS};
use crate::types::{
    Language, ModelInfo, ProviderInfo, ProviderKind, TranslationContext, TranslationEvent,
    TranslationRequest, TranslationResult, TranslationStatus, TranslationStream,
};
use async_trait::async_trait;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

#[async_trait]
pub trait TranslationService: Send + Sync {
    async fn translate(&self, request: TranslationRequest)
        -> Result<TranslationResult, TranslationError>;

    async fn translate_stream(
        &self,
        request: TranslationRequest,
    ) -> Result<TranslationStream, TranslationError>;

    async fn cancel(&self, request_id: &str) -> Result<(), TranslationError>;

    async fn list_providers(&self) -> Result<Vec<ProviderInfo>, TranslationError>;

    async fn list_models(&self, provider_id: &str) -> Result<Vec<ModelInfo>, TranslationError>;
}

#[derive(Debug, Clone)]
pub struct ServiceConfig {
    pub default_provider_id: String,
    pub default_model_id: Option<String>,
    pub fallback_source_language: Language,
    pub max_input_chars: usize,
    pub segment_chars: usize,
}

impl Default for ServiceConfig {
    fn default() -> Self {
        Self {
            default_provider_id: "ollama".to_string(),
            default_model_id: None,
            fallback_source_language: Language::English,
            max_input_chars: MAX_INPUT_CHARS,
            segment_chars: DEFAULT_SEGMENT_CHARS,
        }
    }
}

struct ActiveTask {
    cancel_token: CancellationToken,
    provider: Arc<dyn TranslationProvider>,
    active_sub_request_id: Option<String>,
}

pub struct DefaultTranslationService {
    registry: Arc<ProviderRegistry>,
    config: ServiceConfig,
    active_tasks: Arc<Mutex<HashMap<String, ActiveTask>>>,
}

impl DefaultTranslationService {
    pub fn new(registry: Arc<ProviderRegistry>, config: ServiceConfig) -> Self {
        Self {
            registry,
            config,
            active_tasks: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    fn resolve_provider(
        &self,
        requested_provider: Option<&str>,
    ) -> Result<Arc<dyn TranslationProvider>, TranslationError> {
        // Local-first rule: default to configured local provider; never silently switch to cloud.
        let provider_id = requested_provider.unwrap_or(&self.config.default_provider_id);
        self.registry.get(provider_id).ok_or_else(|| {
            TranslationError::new(
                ErrorCode::ProviderNotFound,
                format!("未找到模型供应商：{provider_id}"),
                "请检查模型供应商是否已启用，或在设置中选择可用供应商。",
            )
        })
    }

    fn resolve_model(&self, requested_model: Option<&str>) -> Result<String, TranslationError> {
        let model = requested_model
            .or(self.config.default_model_id.as_deref())
            .map(str::trim)
            .filter(|m| !m.is_empty());

        match model {
            Some(m) => Ok(m.to_string()),
            None => Err(TranslationError::new(
                ErrorCode::ModelNotSelected,
                "尚未选择翻译模型",
                "请在模型设置中选择一个已安装的本地模型，或配置云端模型。",
            )),
        }
    }

    fn validate_input(&self, text: &str) -> Result<(), TranslationError> {
        if text.trim().is_empty() {
            return Err(TranslationError::new(
                ErrorCode::EmptyInput,
                "待翻译文本不能为空",
                "请输入或选中需要翻译的文本后再试。",
            ));
        }

        let char_count = text.chars().count();
        if char_count > self.config.max_input_chars {
            return Err(TranslationError::new(
                ErrorCode::InputTooLong,
                format!(
                    "输入文本过长（{char_count} 字符，上限 {} 字符）",
                    self.config.max_input_chars
                ),
                "请将长文本拆分为多段后分别翻译。",
            ));
        }

        Ok(())
    }
}

#[async_trait]
impl TranslationService for DefaultTranslationService {
    async fn translate(
        &self,
        request: TranslationRequest,
    ) -> Result<TranslationResult, TranslationError> {
        let mut stream = self.translate_stream(request).await?;
        while let Some(event) = stream.receiver.recv().await {
            match event {
                TranslationEvent::Started | TranslationEvent::Token(_) => {}
                TranslationEvent::Completed(result) => return Ok(result),
                TranslationEvent::Failed(err) => return Err(err),
                TranslationEvent::Cancelled => {
                    return Err(TranslationError::new(
                        ErrorCode::Cancelled,
                        "翻译已取消",
                        "需要时可重新发起翻译。",
                    ));
                }
            }
        }

        Err(TranslationError::new(
            ErrorCode::InvalidOutput,
            "翻译通道提前关闭，未收到完成结果",
            "请重试翻译。",
        ))
    }

    async fn translate_stream(
        &self,
        request: TranslationRequest,
    ) -> Result<TranslationStream, TranslationError> {
        self.validate_input(&request.source_text)?;

        let provider = self.resolve_provider(request.provider_id.as_deref())?;
        let model_id = self.resolve_model(request.model_id.as_deref())?;
        let (resolved_source, detected_language) = resolve_source_language(
            &request.source_language,
            &request.source_text,
            self.config.fallback_source_language.clone(),
        );

        let segments = split_segments(&request.source_text, self.config.segment_chars);
        let request_id = request.id.clone();
        let cancel_token = CancellationToken::new();

        {
            let mut guard = self.active_tasks.lock().map_err(|_| {
                TranslationError::new(
                    ErrorCode::InvalidOutput,
                    "内部任务表锁定异常",
                    "请重启应用或重试翻译。",
                )
            })?;
            guard.insert(
                request_id.clone(),
                ActiveTask {
                    cancel_token: cancel_token.clone(),
                    provider: Arc::clone(&provider),
                    active_sub_request_id: None,
                },
            );
        }

        let (tx, rx) = mpsc::channel(64);
        let active_tasks = Arc::clone(&self.active_tasks);
        let task_cancel = cancel_token.clone();
        let task_request_id = request_id.clone();

        tokio::spawn(async move {
            let started_at = Instant::now();
            let _ = tx.send(TranslationEvent::Started).await;

            let outcome = run_segmented_translation(
                &request,
                &resolved_source,
                detected_language,
                &segments,
                &provider,
                &model_id,
                &tx,
                &task_cancel,
                &active_tasks,
                started_at,
            )
            .await;

            remove_active_task(&active_tasks, &task_request_id);

            match outcome {
                OrchestrationOutcome::Completed(result) => {
                    let _ = tx.send(TranslationEvent::Completed(result)).await;
                }
                OrchestrationOutcome::Cancelled => {
                    let _ = tx.send(TranslationEvent::Cancelled).await;
                }
                OrchestrationOutcome::Failed(err) => {
                    let _ = tx.send(TranslationEvent::Failed(err)).await;
                }
            }
        });

        Ok(TranslationStream::new(request_id, rx, cancel_token))
    }

    async fn cancel(&self, request_id: &str) -> Result<(), TranslationError> {
        let cancel_target = {
            let guard = self.active_tasks.lock().map_err(|_| {
                TranslationError::new(
                    ErrorCode::InvalidOutput,
                    "内部任务表锁定异常",
                    "请重试。",
                )
            })?;
            guard.get(request_id).map(|task| {
                (
                    task.cancel_token.clone(),
                    Arc::clone(&task.provider),
                    task.active_sub_request_id.clone(),
                )
            })
        };

        if let Some((token, provider, sub_id)) = cancel_target {
            token.cancel();
            if let Some(id) = sub_id {
                let _ = provider.cancel(&id).await;
            }
        }

        Ok(())
    }

    async fn list_providers(&self) -> Result<Vec<ProviderInfo>, TranslationError> {
        let ids = self.registry.list_ids();
        let mut infos = Vec::with_capacity(ids.len());

        for id in ids {
            let Some(provider) = self.registry.get(&id) else {
                continue;
            };
            match provider.check_connection().await {
                Ok(status) => {
                    let is_local =
                        matches!(status.kind, ProviderKind::LiteRt | ProviderKind::Ollama);
                    infos.push(ProviderInfo {
                        id: status.provider_id,
                        kind: status.kind,
                        endpoint: status.endpoint,
                        reachable: status.reachable,
                        version: status.version,
                        is_local,
                    });
                }
                Err(_) => {
                    infos.push(ProviderInfo {
                        id,
                        kind: ProviderKind::Ollama,
                        endpoint: String::new(),
                        reachable: false,
                        version: None,
                        is_local: false,
                    });
                }
            }
        }

        Ok(infos)
    }

    async fn list_models(&self, provider_id: &str) -> Result<Vec<ModelInfo>, TranslationError> {
        let provider = self.resolve_provider(Some(provider_id))?;
        provider.list_models().await.map_err(TranslationError::from)
    }
}

enum OrchestrationOutcome {
    Completed(TranslationResult),
    Cancelled,
    Failed(TranslationError),
}

#[allow(clippy::too_many_arguments)]
async fn run_segmented_translation(
    request: &TranslationRequest,
    resolved_source: &Language,
    detected_language: Option<Language>,
    segments: &[crate::segment::TextSegment],
    provider: &Arc<dyn TranslationProvider>,
    model_id: &str,
    tx: &mpsc::Sender<TranslationEvent>,
    cancel_token: &CancellationToken,
    active_tasks: &Arc<Mutex<HashMap<String, ActiveTask>>>,
    started_at: Instant,
) -> OrchestrationOutcome {
    let mut translated_parts: Vec<String> = Vec::with_capacity(segments.len());
    let mut previous_output: Option<String> = None;
    let total = segments.len();

    for (idx, seg) in segments.iter().enumerate() {
        if cancel_token.is_cancelled() {
            return OrchestrationOutcome::Cancelled;
        }

        let protected = protect_spans(&seg.text);
        if protected.is_only_protected_spans() {
            let verbatim = seg.text.clone();
            let _ = tx.send(TranslationEvent::Token(verbatim.clone())).await;
            if idx + 1 < total && !seg.trailing_separator.is_empty() {
                let _ = tx
                    .send(TranslationEvent::Token(seg.trailing_separator.clone()))
                    .await;
            }
            translated_parts.push(verbatim);
            continue;
        }

        let context_override = choose_segment_context(request, previous_output.as_deref());
        let mut sub_request = request.clone();
        sub_request.id = if total == 1 {
            request.id.clone()
        } else {
            format!("{}-seg-{idx}", request.id)
        };
        sub_request.source_text = protected.masked.clone();

        set_active_sub_request(active_tasks, &request.id, Some(sub_request.id.clone()));

        let prepared = build_prepared_request(
            sub_request,
            resolved_source,
            &protected.masked,
            protected.has_placeholders(),
            context_override,
            model_id,
        );

        let mut provider_stream = match provider.translate(prepared).await {
            Ok(s) => s,
            Err(err) => {
                let mapped = TranslationError::from(err);
                if mapped.code == ErrorCode::Cancelled {
                    return OrchestrationOutcome::Cancelled;
                }
                return OrchestrationOutcome::Failed(mapped);
            }
        };

        let seg_outcome = collect_segment_stream(
            &mut provider_stream,
            &protected,
            seg.text.contains("```"),
            tx,
            cancel_token,
        )
        .await;

        let translated_seg = match seg_outcome {
            SegmentOutcome::Done(text) => text,
            SegmentOutcome::Cancelled => return OrchestrationOutcome::Cancelled,
            SegmentOutcome::Failed(err) => return OrchestrationOutcome::Failed(err),
        };

        if idx + 1 < total && !seg.trailing_separator.is_empty() {
            let _ = tx
                .send(TranslationEvent::Token(seg.trailing_separator.clone()))
                .await;
        }

        previous_output = Some(translated_seg.clone());
        translated_parts.push(translated_seg);
    }

    let final_text = join_segments(&translated_parts, segments);
    if final_text.trim().is_empty() {
        return OrchestrationOutcome::Failed(TranslationError::new(
            ErrorCode::EmptyOutput,
            "模型返回了空译文",
            "请重试翻译，或更换其他已安装模型。",
        ));
    }

    OrchestrationOutcome::Completed(TranslationResult {
        request_id: request.id.clone(),
        source_text: request.source_text.clone(),
        translated_text: final_text,
        detected_language,
        provider_id: provider.provider_id().to_string(),
        model_id: model_id.to_string(),
        duration_ms: started_at.elapsed().as_millis() as u64,
        status: TranslationStatus::Completed,
    })
}

fn choose_segment_context(
    request: &TranslationRequest,
    previous_output: Option<&str>,
) -> Option<TranslationContext> {
    let explicit = request.effective_context();
    if explicit != TranslationContext::None {
        return Some(explicit);
    }
    previous_output.map(|prev| TranslationContext::PreviousText(prev.to_string()))
}

enum SegmentOutcome {
    Done(String),
    Cancelled,
    Failed(TranslationError),
}

async fn collect_segment_stream(
    provider_stream: &mut TranslationStream,
    protected: &ProtectedText,
    source_had_fence: bool,
    tx: &mpsc::Sender<TranslationEvent>,
    cancel_token: &CancellationToken,
) -> SegmentOutcome {
    let mut raw_accumulated = String::new();
    let mut emitter = PlaceholderStreamEmitter::new(protected);

    loop {
        let next_event = tokio::select! {
            _ = cancel_token.cancelled() => {
                provider_stream.cancel();
                return SegmentOutcome::Cancelled;
            }
            ev = provider_stream.receiver.recv() => ev,
        };

        let Some(event) = next_event else {
            break;
        };

        match event {
            TranslationEvent::Started => {}
            TranslationEvent::Token(token) => {
                raw_accumulated.push_str(&token);
                if let Some(ready) = emitter.push(&token) {
                    let _ = tx.send(TranslationEvent::Token(ready)).await;
                }
            }
            TranslationEvent::Completed(res) => {
                if raw_accumulated.is_empty() {
                    raw_accumulated = res.translated_text;
                }
                if let Some(tail) = emitter.flush() {
                    let _ = tx.send(TranslationEvent::Token(tail)).await;
                }
                let normalized = normalize_output(&raw_accumulated, source_had_fence);
                let restored = protected.restore(&normalized);
                return SegmentOutcome::Done(restored);
            }
            TranslationEvent::Failed(err) => return SegmentOutcome::Failed(err),
            TranslationEvent::Cancelled => return SegmentOutcome::Cancelled,
        }
    }

    if let Some(tail) = emitter.flush() {
        let _ = tx.send(TranslationEvent::Token(tail)).await;
    }

    let normalized = normalize_output(&raw_accumulated, source_had_fence);
    let restored = protected.restore(&normalized);
    if restored.trim().is_empty() {
        return SegmentOutcome::Failed(TranslationError::new(
            ErrorCode::EmptyOutput,
            "模型返回了空译文",
            "请重试翻译，或更换其他已安装模型。",
        ));
    }

    SegmentOutcome::Done(restored)
}

/// Buffers partial `[[CAN_KEEP_...` prefixes during streaming so placeholders are
/// seamlessly restored to their original code/URL/math before reaching the UI.
struct PlaceholderStreamEmitter<'a> {
    protected: &'a ProtectedText,
    pending: String,
}

impl<'a> PlaceholderStreamEmitter<'a> {
    fn new(protected: &'a ProtectedText) -> Self {
        Self {
            protected,
            pending: String::new(),
        }
    }

    fn push(&mut self, token: &str) -> Option<String> {
        if !self.protected.has_placeholders() {
            return Some(token.to_string());
        }

        self.pending.push_str(token);
        let restored = self.protected.restore(&self.pending);

        if let Some(start_pos) = find_partial_placeholder_start(&restored) {
            let ready = restored[..start_pos].to_string();
            self.pending = restored[start_pos..].to_string();
            return (!ready.is_empty()).then_some(ready);
        }

        self.pending.clear();
        (!restored.is_empty()).then_some(restored)
    }

    fn flush(&mut self) -> Option<String> {
        if self.pending.is_empty() {
            return None;
        }
        let restored = self.protected.restore(&self.pending);
        self.pending.clear();
        (!restored.is_empty()).then_some(restored)
    }
}

fn find_partial_placeholder_start(text: &str) -> Option<usize> {
    if let Some(pos) = text.rfind("[[") {
        let tail = &text[pos..];
        if could_be_partial_placeholder(tail) {
            return Some(pos);
        }
    }
    if text.ends_with('[') {
        return Some(text.len() - 1);
    }
    None
}

fn could_be_partial_placeholder(tail: &str) -> bool {
    if tail.len() > 24 || tail.contains("]]") || tail.contains('\n') {
        return false;
    }
    const SAMPLE: &str = "[[CAN_KEEP_";
    const SAMPLE_SPACED: &str = "[[ CAN_KEEP_";

    tail == "["
        || SAMPLE.starts_with(tail)
        || SAMPLE_SPACED.starts_with(tail)
        || tail.starts_with(SAMPLE)
        || tail.starts_with(SAMPLE_SPACED)
}

fn set_active_sub_request(
    active_tasks: &Arc<Mutex<HashMap<String, ActiveTask>>>,
    request_id: &str,
    sub_id: Option<String>,
) {
    if let Ok(mut guard) = active_tasks.lock() {
        if let Some(task) = guard.get_mut(request_id) {
            task.active_sub_request_id = sub_id;
        }
    }
}

fn remove_active_task(
    active_tasks: &Arc<Mutex<HashMap<String, ActiveTask>>>,
    request_id: &str,
) {
    if let Ok(mut guard) = active_tasks.lock() {
        guard.remove(request_id);
    }
}
