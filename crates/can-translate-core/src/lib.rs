pub mod error;
pub mod prompt;
pub mod provider;
pub mod types;

pub use error::{ErrorCode, ProviderError, TranslationError};
pub use prompt::prepare_request;
pub use provider::{ProviderRegistry, TranslationProvider};
pub use types::{
    ConnectionStatus, Language, ModelInfo, PreparedTranslationRequest, ProviderKind,
    TranslationEvent, TranslationMode, TranslationRequest, TranslationResult, TranslationStatus,
    TranslationStream,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_chinese_variants_distinctly() {
        assert_eq!(Language::from_code("zh-CN"), Language::ChineseSimplified);
        assert_eq!(Language::from_code("zh-TW"), Language::ChineseTraditional);
        assert_eq!(Language::from_code("en"), Language::English);
        assert_eq!(Language::from_code("auto"), Language::Auto);
    }

    #[test]
    fn default_mode_is_faithful() {
        let req = TranslationRequest::new("Hello", Language::Auto, Language::ChineseSimplified);
        assert_eq!(req.mode, TranslationMode::Faithful);
        assert!(req.stream);
        assert!(!req.id.is_empty());
    }

    #[test]
    fn maps_provider_errors_to_actionable_translation_errors() {
        let err = TranslationError::from(ProviderError::ModelNotFound {
            model: "translategemma:4b".to_string(),
        });
        assert_eq!(err.code, ErrorCode::ModelNotFound);
        assert!(err.message.contains("translategemma:4b"));
        assert!(!err.suggestion.is_empty());
    }

    #[test]
    fn builds_faithful_prompt_with_optional_context() {
        let mut req = TranslationRequest::new(
            "Local-first design.",
            Language::English,
            Language::ChineseSimplified,
        );
        req.context = Some("Software engineering whitepaper".to_string());

        let prepared = prepare_request(req, "qwen2.5:latest");
        assert!(prepared.system_prompt.contains("Simplified Chinese"));
        assert!(prepared.system_prompt.contains("strict semantic fidelity"));
        assert!(prepared.user_prompt.contains("Software engineering whitepaper"));
        assert!(prepared.user_prompt.contains("Local-first design."));
    }
}
