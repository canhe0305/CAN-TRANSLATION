/// Normalizes model output while preserving paragraph breaks and factual content.
/// Strips common accidental preambles or outer wrapping quotes/fences emitted by LLMs.
pub fn normalize_output(raw: &str, source_had_fence: bool) -> String {
    let mut text = raw.replace("\r\n", "\n").trim().to_string();
    if text.is_empty() {
        return text;
    }

    if !source_had_fence {
        text = strip_outer_code_fence(&text);
    }

    text = strip_leading_label(&text);
    text.trim().to_string()
}

fn strip_outer_code_fence(text: &str) -> String {
    if !text.starts_with("```") || !text.ends_with("```") {
        return text.to_string();
    }

    let Some(first_newline) = text.find('\n') else {
        return text.to_string();
    };
    let end_fence = text.len().saturating_sub(3);
    if first_newline + 1 >= end_fence {
        return text.to_string();
    }

    let inner = &text[first_newline + 1..end_fence];
    // Only unwrap when there are no nested fences inside.
    if inner.contains("```") {
        return text.to_string();
    }

    inner.trim().to_string()
}

fn strip_leading_label(text: &str) -> String {
    const PREFIXES: &[&str] = &[
        "Translation:",
        "Translated text:",
        "Here is the translation:",
        "译文：",
        "译文:",
        "翻译结果：",
        "翻译结果:",
        "翻译：",
        "翻译:",
    ];

    for prefix in PREFIXES {
        if let Some(rest) = text.strip_prefix(prefix) {
            return rest.trim_start().to_string();
        }
    }

    text.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_accidental_preamble_and_preserves_paragraphs() {
        let raw = "译文：\n第一段。\n\n第二段。";
        assert_eq!(normalize_output(raw, false), "第一段。\n\n第二段。");
    }

    #[test]
    fn unwraps_spurious_outer_fence_only_when_source_was_not_fenced() {
        let raw = "```text\n你好世界\n```";
        assert_eq!(normalize_output(raw, false), "你好世界");
        assert_eq!(normalize_output(raw, true), raw);
    }
}
