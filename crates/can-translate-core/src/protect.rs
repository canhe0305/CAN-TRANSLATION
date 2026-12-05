/// Protects non-translatable spans (fenced code, inline code, URLs, LaTeX math)
/// with deterministic placeholders before sending text to a model, and restores them afterward.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtectedText {
    pub masked: String,
    pub entries: Vec<ProtectedSpan>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtectedSpan {
    pub placeholder: String,
    pub original: String,
}

impl ProtectedText {
    pub fn has_placeholders(&self) -> bool {
        !self.entries.is_empty()
    }

    /// Returns true when the masked text consists solely of placeholders and whitespace.
    pub fn is_only_protected_spans(&self) -> bool {
        if self.entries.is_empty() {
            return false;
        }
        let mut remaining = self.masked.clone();
        for entry in &self.entries {
            remaining = remaining.replace(&entry.placeholder, "");
        }
        remaining.trim().is_empty()
    }

    /// Restores every placeholder back to its original verbatim span.
    pub fn restore(&self, text: &str) -> String {
        let mut output = text.to_string();
        for (idx, entry) in self.entries.iter().enumerate() {
            if output.contains(&entry.placeholder) {
                output = output.replace(&entry.placeholder, &entry.original);
                continue;
            }
            // Tolerate models inserting spaces inside brackets, e.g. "[[ CAN_KEEP_0 ]]".
            let spaced = format!("[[ CAN_KEEP_{idx} ]]");
            if output.contains(&spaced) {
                output = output.replace(&spaced, &entry.original);
            }
        }
        output
    }
}

pub fn protect_spans(input: &str) -> ProtectedText {
    let mut masked = String::with_capacity(input.len());
    let mut entries = Vec::new();
    let mut cursor = 0;

    while cursor < input.len() {
        let rest = &input[cursor..];
        if let Some(span_len) = match_protected_prefix(rest) {
            let original = &rest[..span_len];
            let placeholder = format!("[[CAN_KEEP_{}]]", entries.len());
            entries.push(ProtectedSpan {
                placeholder: placeholder.clone(),
                original: original.to_string(),
            });
            masked.push_str(&placeholder);
            cursor += span_len;
            continue;
        }

        let ch = rest.chars().next().unwrap();
        masked.push(ch);
        cursor += ch.len_utf8();
    }

    ProtectedText { masked, entries }
}

fn match_protected_prefix(rest: &str) -> Option<usize> {
    if let Some(len) = match_fenced_code(rest) {
        return Some(len);
    }
    if let Some(len) = match_display_math(rest) {
        return Some(len);
    }
    if let Some(len) = match_inline_code(rest) {
        return Some(len);
    }
    if let Some(len) = match_url(rest) {
        return Some(len);
    }
    match_inline_math(rest)
}

fn match_fenced_code(rest: &str) -> Option<usize> {
    if !rest.starts_with("```") {
        return None;
    }
    let after_open = &rest[3..];
    let close_pos = after_open.find("```")?;
    Some(3 + close_pos + 3)
}

fn match_display_math(rest: &str) -> Option<usize> {
    if !rest.starts_with("$$") {
        return None;
    }
    let after_open = &rest[2..];
    let close_pos = after_open.find("$$")?;
    if close_pos == 0 {
        return None;
    }
    Some(2 + close_pos + 2)
}

fn match_inline_code(rest: &str) -> Option<usize> {
    if !rest.starts_with('`') || rest.starts_with("```") {
        return None;
    }
    let after_open = &rest[1..];
    let close_pos = after_open.find('`')?;
    let content = &after_open[..close_pos];
    if content.is_empty() || content.contains('\n') {
        return None;
    }
    Some(1 + close_pos + 1)
}

fn match_url(rest: &str) -> Option<usize> {
    let prefixes = ["https://", "http://", "file://"];
    let matched_prefix = prefixes.iter().find(|p| rest.starts_with(**p))?;
    let mut end = matched_prefix.len();

    for ch in rest[end..].chars() {
        if ch.is_whitespace() || matches!(ch, '"' | '\'' | '<' | '>' | '）' | '】' | '，' | '。') {
            break;
        }
        end += ch.len_utf8();
    }

    // Trim trailing sentence punctuation such as ".", ",", ")", ";"
    while end > matched_prefix.len() {
        let last = rest[..end].chars().last()?;
        if matches!(last, '.' | ',' | ';' | ':' | ')' | ']' | '!' | '?') {
            end -= last.len_utf8();
        } else {
            break;
        }
    }

    (end > matched_prefix.len()).then_some(end)
}

fn match_inline_math(rest: &str) -> Option<usize> {
    if !rest.starts_with('$') || rest.starts_with("$$") {
        return None;
    }
    let after_open = &rest[1..];
    let first_char = after_open.chars().next()?;
    if first_char.is_whitespace() {
        return None;
    }

    let close_pos = after_open.find('$')?;
    let body = &after_open[..close_pos];
    if body.is_empty() || body.contains('\n') || body.ends_with(char::is_whitespace) {
        return None;
    }

    // Avoid capturing currency values like "$100 ... $200" across prose.
    let looks_like_formula = body
        .chars()
        .any(|c| matches!(c, '\\' | '^' | '_' | '=' | '+' | '-' | '*' | '/' | '{' | '}'));
    if !looks_like_formula {
        return None;
    }

    Some(1 + close_pos + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protects_and_restores_code_url_and_math() {
        let input = "Visit https://example.com/docs and run `cargo test` for $E = mc^2$.";
        let protected = protect_spans(input);

        assert_eq!(protected.entries.len(), 3);
        assert!(protected.masked.contains("[[CAN_KEEP_0]]"));
        assert!(protected.masked.contains("[[CAN_KEEP_1]]"));
        assert!(protected.masked.contains("[[CAN_KEEP_2]]"));

        let simulated_translation =
            "请访问 [[CAN_KEEP_0]] 并运行 [[ CAN_KEEP_1 ]] 来验证 [[CAN_KEEP_2]]。";
        let restored = protected.restore(simulated_translation);
        assert_eq!(
            restored,
            "请访问 https://example.com/docs 并运行 `cargo test` 来验证 $E = mc^2$。"
        );
    }

    #[test]
    fn protects_fenced_code_blocks_verbatim() {
        let input = "Before\n```rust\nlet x = 1;\n```\nAfter";
        let protected = protect_spans(input);
        assert_eq!(protected.entries.len(), 1);
        assert_eq!(protected.restore(&protected.masked), input);
    }

    #[test]
    fn ignores_currency_prices_not_formulas() {
        let input = "It costs $100 today and $200 tomorrow.";
        let protected = protect_spans(input);
        assert!(protected.entries.is_empty());
        assert_eq!(protected.masked, input);
    }

    #[test]
    fn detects_purely_protected_input() {
        let input = "```rust\nfn main() {}\n```";
        let protected = protect_spans(input);
        assert!(protected.is_only_protected_spans());
    }
}
