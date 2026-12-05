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
        "You are a professional translator. Translate from {source_desc} into {target_desc}.\n\
         Strict rules (Whitepaper §5.3):\n\
         1. Preserve all source facts accurately.\n\
         2. Preserve all logical and argumentative relationships.\n\
         3. Do not add explanations, notes, or commentary.\n\
         4. Do not omit or skip any content.\n\
         5. Preserve proper nouns accurately.\n\
         6. Preserve numbers, units, dates, and citations exactly.\n\
         7. Preserve paragraph structure and line breaks.\n\
         8. Never summarize or condense the source text.\n\
         9. Output ONLY the translated text with no prefix or suffix framing.\n\
         10. When encountering an uncertain specialized term, do not invent a translation; keep the original term or provide the standard form conservatively.\n\
         Mode guidance: {}",
        mode_instruction(request.mode)
    );

    if has_placeholders {
        system_prompt.push_str(
            "\n11. Keep every placeholder token matching [[CAN_KEEP_N]] completely unchanged in place.",
        );
    }

    let effective_context = context_override.unwrap_or_else(|| request.effective_context());
    let user_prompt = match effective_context {
        TranslationContext::None => format!(
            "Translate the following {source_desc} text into {target_desc} (output ONLY the translation):\n{masked_source_text}"
        ),
        TranslationContext::UserContext(ctx) => {
            let bounded = truncate_context(&ctx, MAX_CONTEXT_CHARS);
            if bounded.is_empty() {
                format!(
                    "Translate the following {source_desc} text into {target_desc} (output ONLY the translation):\n{masked_source_text}"
                )
            } else {
                format!(
                    "Background context (for disambiguation only, do NOT translate this section):\n{bounded}\n\nTranslate the following {source_desc} text into {target_desc} (output ONLY the translation):\n{masked_source_text}"
                )
            }
        }
        TranslationContext::PreviousText(prev) => {
            let bounded = truncate_context(&prev, MAX_CONTEXT_CHARS);
            if bounded.is_empty() {
                format!(
                    "Translate the following {source_desc} text into {target_desc} (output ONLY the translation):\n{masked_source_text}"
                )
            } else {
                format!(
                    "Preceding translated context (for continuity only, do NOT repeat or translate this section):\n{bounded}\n\nTranslate the following {source_desc} text into {target_desc} (output ONLY the translation):\n{masked_source_text}"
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
