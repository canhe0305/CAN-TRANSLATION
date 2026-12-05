use crate::types::{
    Language, PreparedTranslationRequest, TranslationMode, TranslationRequest,
};

fn mode_instruction(mode: TranslationMode) -> &'static str {
    match mode {
        TranslationMode::Faithful => "Prioritize strict semantic fidelity and complete accuracy.",
        TranslationMode::Natural => {
            "Use natural, idiomatic phrasing in the target language without altering facts."
        }
        TranslationMode::Academic => {
            "Use formal academic register while preserving claims and logical connectors."
        }
        TranslationMode::Technical => {
            "Use precise technical terminology and keep identifiers, code, and units intact."
        }
        TranslationMode::Literal => {
            "Stay as close as possible to the source wording and sentence structure."
        }
    }
}

/// Builds a minimal faithful translation prompt for M0 verification.
/// M1 will expand this with lightweight language detection and token protection.
pub fn prepare_request(
    request: TranslationRequest,
    model_id: impl Into<String>,
) -> PreparedTranslationRequest {
    let source_desc = match &request.source_language {
        Language::Auto => "the source language".to_string(),
        other => other.prompt_name().to_string(),
    };
    let target_desc = request.target_language.prompt_name();

    let system_prompt = format!(
        "You are a professional translator. Translate from {source_desc} into {target_desc}.\n\
         Rules:\n\
         1. Preserve all facts, logical relations, proper nouns, numbers, units, dates, and citations.\n\
         2. Do not add explanations, commentary, or extra framing before or after the translation.\n\
         3. Do not omit or summarize any part of the source text.\n\
         4. Preserve paragraph structure, code snippets, URLs, and inline formulas.\n\
         5. Style guidance: {}",
        mode_instruction(request.mode)
    );

    let user_prompt = match &request.context {
        Some(ctx) if !ctx.trim().is_empty() => format!(
            "Context:\n{}\n\nTranslate the following text:\n{}",
            ctx.trim(),
            request.source_text
        ),
        _ => request.source_text.clone(),
    };

    PreparedTranslationRequest {
        request,
        model_id: model_id.into(),
        system_prompt,
        user_prompt,
    }
}
