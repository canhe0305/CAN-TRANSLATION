pub mod error;
pub mod language;
pub mod normalize;
pub mod prompt;
pub mod protect;
pub mod provider;
pub mod segment;
pub mod service;
pub mod types;

pub use error::{ErrorCode, ProviderError, TranslationError};
pub use language::{detect_language, resolve_source_language, DetectionOutcome};
pub use normalize::normalize_output;
pub use prompt::{build_prepared_request, prepare_request, MAX_CONTEXT_CHARS};
pub use protect::{protect_spans, ProtectedSpan, ProtectedText};
pub use provider::{ProviderRegistry, TranslationProvider};
pub use segment::{
    join_segments, split_segments, TextSegment, DEFAULT_SEGMENT_CHARS, MAX_INPUT_CHARS,
};
pub use service::{DefaultTranslationService, ServiceConfig, TranslationService};
pub use types::{
    ConnectionStatus, Language, ModelInfo, PreparedTranslationRequest, ProviderInfo, ProviderKind,
    RedactedLogSummary, TranslationContext, TranslationEvent, TranslationMode, TranslationRequest,
    TranslationResult, TranslationStatus, TranslationStream,
};
