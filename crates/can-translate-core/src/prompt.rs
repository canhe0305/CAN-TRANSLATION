use crate::types::{
    Language, PreparedTranslationRequest, TranslationContext, TranslationMode, TranslationRequest,
};

/// Upper bound on context length so context never accumulates unboundedly (Whitepaper §5.5).
pub const MAX_CONTEXT_CHARS: usize = 1_500;

fn mode_instruction(mode: TranslationMode) -> &'static str {
    match mode {
        TranslationMode::Faithful => {
            "Prioritize strict semantic fidelity and complete factual accuracy."
        }
        TranslationMode::Natural => {
            "Use natural, idiomatic phrasing in the target language without altering facts or logic."
        }
        TranslationMode::Academic => {
            "Use formal academic register while strictly preserving claims, citations, and logical connectors."
        }
        TranslationMode::Technical => {
            "Use precise technical terminology and keep identifiers, API names, code, and units intact."
        }
        TranslationMode::Literal => {
            "Stay as close as possible to the source wording and sentence structure without inventing meaning."
        }
    }
}

fn truncate_context(text: &str, max_chars: usize) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    trimmed.chars().take(max_chars).collect()
}

/// Builds a complete translation prompt enforcing all 10 Whitepaper §5.3 rules.
pub fn build_prepared_request(
    request: TranslationRequest,
    resolved_source_lang: &Language,
    masked_source_text: &str,
    has_placeholders: bool,
    context_override: Option<TranslationContext>,
    model_id: impl Into<String>,
) -> PreparedTranslationRequest {
    let source_desc = resolved_source_lang.prompt_name();
    let target_desc = request.target_language.prompt_name();

    let mut system_prompt = format!(
        "Translate {source_desc} to {target_desc}. {} Output ONLY the translation, with no notes, explanations, or omissions. Preserve all facts, proper nouns, numbers, units, dates, and paragraph breaks.",
        mode_instruction(request.mode)
    );

    if has_placeholders {
        system_prompt.push_str(" Keep every [[CAN_KEEP_N]] token unchanged.");
    }

    let effective_context = context_override.unwrap_or_else(|| request.effective_context());
    let directive = format!(
        "Translate to {target_desc} (output ONLY the single best translation, no options, no pinyin, no explanations):"
    );
    let user_prompt = match effective_context {
        TranslationContext::None => format!("{directive}\n{masked_source_text}"),
        TranslationContext::UserContext(ctx) => {
            let bounded = truncate_context(&ctx, MAX_CONTEXT_CHARS);
            if bounded.is_empty() {
                format!("{directive}\n{masked_source_text}")
            } else {
                format!("Context (do not translate):\n{bounded}\n\n{directive}\n{masked_source_text}")
            }
        }
        TranslationContext::PreviousText(prev) => {
            let bounded = truncate_context(&prev, MAX_CONTEXT_CHARS);
            if bounded.is_empty() {
                format!("{directive}\n{masked_source_text}")
            } else {
                format!(
                    "Preceding translated context (do not translate):\n{bounded}\n\n{directive}\n{masked_source_text}"
                )
            }
        }
    };

    PreparedTranslationRequest {
        request,
        model_id: model_id.into(),
        system_prompt,
        user_prompt,
    }
}

/// Convenience wrapper for simple single-segment preparation.
pub fn prepare_request(
    request: TranslationRequest,
    model_id: impl Into<String>,
) -> PreparedTranslationRequest {
    let source_lang = request.source_language.clone();
    let source_text = request.source_text.clone();
    build_prepared_request(request, &source_lang, &source_text, false, None, model_id)
}
