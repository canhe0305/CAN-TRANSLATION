use crate::error::TranslationError;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    Auto,
    ChineseSimplified,
    ChineseTraditional,
    English,
    Japanese,
    Korean,
    French,
    German,
    Spanish,
    Other(String),
}

impl Language {
    pub fn from_code(code: &str) -> Self {
        match code.trim().to_ascii_lowercase().as_str() {
            "auto" => Self::Auto,
            "zh" | "zh-cn" | "zh-hans" | "chinese" | "chinese_simplified" => {
                Self::ChineseSimplified
            }
            "zh-tw" | "zh-hk" | "zh-hant" | "chinese_traditional" => Self::ChineseTraditional,
            "en" | "en-us" | "en-gb" | "english" => Self::English,
            "ja" | "jp" | "japanese" => Self::Japanese,
            "ko" | "kr" | "korean" => Self::Korean,
            "fr" | "french" => Self::French,
            "de" | "german" => Self::German,
            "es" | "spanish" => Self::Spanish,
            other => Self::Other(other.to_string()),
        }
    }

    pub fn prompt_name(&self) -> &str {
        match self {
            Self::Auto => "the detected source language",
            Self::ChineseSimplified => "Simplified Chinese",
            Self::ChineseTraditional => "Traditional Chinese",
            Self::English => "English",
            Self::Japanese => "Japanese",
            Self::Korean => "Korean",
            Self::French => "French",
            Self::German => "German",
            Self::Spanish => "Spanish",
            Self::Other(name) => name.as_str(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TranslationMode {
    #[default]
    Faithful,
    Natural,
    Academic,
    Technical,
    Literal,
}

impl TranslationMode {
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "faithful" => Some(Self::Faithful),
            "natural" => Some(Self::Natural),
            "academic" => Some(Self::Academic),
            "technical" => Some(Self::Technical),
            "literal" => Some(Self::Literal),
            _ => None,
        }
    }
}

/// Explicitly scoped translation context (Whitepaper §5.5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "kind", content = "text", rename_all = "snake_case")]
pub enum TranslationContext {
    #[default]
    None,
    UserContext(String),
    PreviousText(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranslationRequest {
    pub id: String,
    pub source_text: String,
    pub source_language: Language,
    pub target_language: Language,
    pub mode: TranslationMode,
    pub context: Option<String>,
    #[serde(default)]
    pub structured_context: TranslationContext,
    pub provider_id: Option<String>,
    pub model_id: Option<String>,
    pub stream: bool,
}

impl TranslationRequest {
    pub fn new(
        source_text: impl Into<String>,
        source_language: Language,
        target_language: Language,
    ) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            source_text: source_text.into(),
            source_language,
            target_language,
            mode: TranslationMode::Faithful,
            context: None,
            structured_context: TranslationContext::None,
            provider_id: None,
            model_id: None,
            stream: true,
        }
    }

    pub fn effective_context(&self) -> TranslationContext {
        if self.structured_context != TranslationContext::None {
            return self.structured_context.clone();
        }
        match &self.context {
            Some(text) if !text.trim().is_empty() => TranslationContext::UserContext(text.clone()),
            _ => TranslationContext::None,
        }
    }
}

/// Request prepared by Translation Core with explicit prompts for any Provider.
#[derive(Debug, Clone)]
pub struct PreparedTranslationRequest {
    pub request: TranslationRequest,
    pub model_id: String,
    pub system_prompt: String,
    pub user_prompt: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TranslationStatus {
    Completed,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranslationResult {
    pub request_id: String,
    pub source_text: String,
    pub translated_text: String,
    pub detected_language: Option<Language>,
    pub provider_id: String,
    pub model_id: String,
    pub duration_ms: u64,
    pub status: TranslationStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", content = "payload", rename_all = "snake_case")]
pub enum TranslationEvent {
    Started,
    Token(String),
    Completed(TranslationResult),
    Failed(TranslationError),
    Cancelled,
}

pub struct TranslationStream {
    pub request_id: String,
    pub receiver: mpsc::Receiver<TranslationEvent>,
    cancel_token: CancellationToken,
}

impl TranslationStream {
    pub fn new(
        request_id: String,
        receiver: mpsc::Receiver<TranslationEvent>,
        cancel_token: CancellationToken,
    ) -> Self {
        Self {
            request_id,
            receiver,
            cancel_token,
        }
    }

    pub fn cancel(&self) {
        self.cancel_token.cancel();
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    LiteRt,
    Ollama,
    OpenAiCompatible,
    Anthropic,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectionStatus {
    pub provider_id: String,
    pub kind: ProviderKind,
    pub endpoint: String,
    pub reachable: bool,
    pub version: Option<String>,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderInfo {
    pub id: String,
    pub kind: ProviderKind,
    pub endpoint: String,
    pub reachable: bool,
    pub version: Option<String>,
    pub is_local: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
    pub provider_id: String,
    pub size_bytes: Option<u64>,
    pub parameter_size: Option<String>,
    pub quantization: Option<String>,
    pub installed: bool,
}

/// Safe metadata-only summary for diagnostic logging (Whitepaper §12: never log full text or keys).
#[derive(Debug, Clone, Serialize)]
pub struct RedactedLogSummary {
    pub request_id: String,
    pub source_chars: usize,
    pub source_language: Language,
    pub target_language: Language,
    pub mode: TranslationMode,
    pub provider_id: String,
    pub model_id: String,
}

impl RedactedLogSummary {
    pub fn from_request(
        request: &TranslationRequest,
        provider_id: impl Into<String>,
        model_id: impl Into<String>,
    ) -> Self {
        Self {
            request_id: request.id.clone(),
            source_chars: request.source_text.chars().count(),
            source_language: request.source_language.clone(),
            target_language: request.target_language.clone(),
            mode: request.mode,
            provider_id: provider_id.into(),
            model_id: model_id.into(),
        }
    }
}
