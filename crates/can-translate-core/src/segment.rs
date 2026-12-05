/// Maximum allowed characters per single translation request (resource guard, Whitepaper §12).
pub const MAX_INPUT_CHARS: usize = 24_000;

/// Target maximum characters per segment before paragraph-preserving chunking kicks in.
pub const DEFAULT_SEGMENT_CHARS: usize = 2_400;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextSegment {
    pub text: String,
    pub trailing_separator: String,
}

/// Splits text into segments no larger than `max_chars` (when possible) while preserving
/// exact paragraph and line separators for lossless reassembly.
pub fn split_segments(input: &str, max_chars: usize) -> Vec<TextSegment> {
    if input.chars().count() <= max_chars || max_chars == 0 {
        return vec![TextSegment {
            text: input.to_string(),
            trailing_separator: String::new(),
        }];
    }

    let normalized = input.replace("\r\n", "\n");
    let paragraphs = split_keeping_separator(&normalized, "\n\n");
    let mut segments: Vec<TextSegment> = Vec::new();
    let mut current_text = String::new();
    let mut current_len = 0usize;

    for (para, sep) in paragraphs {
        let para_len = para.chars().count();

        if para_len > max_chars {
            if !current_text.is_empty() {
                segments.push(TextSegment {
                    text: std::mem::take(&mut current_text),
                    trailing_separator: "\n\n".to_string(),
                });
                current_len = 0;
            }
            let sub_chunks = split_oversized_paragraph(&para, max_chars, &sep);
            segments.extend(sub_chunks);
            continue;
        }

        let added_len = if current_text.is_empty() {
            para_len
        } else {
            para_len + 2
        };

        if !current_text.is_empty() && current_len + added_len > max_chars {
            segments.push(TextSegment {
                text: std::mem::take(&mut current_text),
                trailing_separator: "\n\n".to_string(),
            });
            current_len = 0;
        }

        if !current_text.is_empty() {
            current_text.push_str("\n\n");
            current_len += 2;
        }
        current_text.push_str(&para);
        current_len += para_len;

        if sep.is_empty() && !current_text.is_empty() {
            segments.push(TextSegment {
                text: std::mem::take(&mut current_text),
                trailing_separator: String::new(),
            });
            current_len = 0;
        }
    }

    if !current_text.is_empty() {
        segments.push(TextSegment {
            text: current_text,
            trailing_separator: String::new(),
        });
    }

    segments
}

pub fn join_segments(translated_parts: &[String], original_segments: &[TextSegment]) -> String {
    let mut out = String::new();
    for (idx, part) in translated_parts.iter().enumerate() {
        out.push_str(part);
        if let Some(seg) = original_segments.get(idx) {
            out.push_str(&seg.trailing_separator);
        }
    }
    out
}

fn split_keeping_separator(text: &str, sep: &str) -> Vec<(String, String)> {
    let parts: Vec<&str> = text.split(sep).collect();
    let last_idx = parts.len().saturating_sub(1);
    parts
        .into_iter()
        .enumerate()
        .map(|(i, part)| {
            let trailing = if i < last_idx { sep } else { "" };
            (part.to_string(), trailing.to_string())
        })
        .collect()
}

fn split_oversized_paragraph(
    para: &str,
    max_chars: usize,
    final_separator: &str,
) -> Vec<TextSegment> {
    let mut result = Vec::new();
    let mut remaining = para;

    while remaining.chars().count() > max_chars {
        let split_byte = find_best_split_byte(remaining, max_chars);
        let (head, tail) = remaining.split_at(split_byte);
        let trimmed_head = head.trim_end();
        let trimmed_tail = tail.trim_start();
        let sep = if head.ends_with('\n') || tail.starts_with('\n') {
            "\n"
        } else {
            " "
        };

        result.push(TextSegment {
            text: trimmed_head.to_string(),
            trailing_separator: sep.to_string(),
        });
        remaining = trimmed_tail;
    }

    result.push(TextSegment {
        text: remaining.to_string(),
        trailing_separator: final_separator.to_string(),
    });
    result
}

fn find_best_split_byte(text: &str, max_chars: usize) -> usize {
    let limit_byte = text
        .char_indices()
        .nth(max_chars)
        .map(|(idx, _)| idx)
        .unwrap_or(text.len());
    let window = &text[..limit_byte];

    if let Some(pos) = window.rfind('\n') {
        if pos > limit_byte / 3 {
            return pos + 1;
        }
    }

    let sentence_end = window
        .char_indices()
        .rev()
        .find(|(_, ch)| matches!(ch, '。' | '！' | '？' | '.' | '!' | '?'))
        .map(|(idx, ch)| idx + ch.len_utf8());

    if let Some(pos) = sentence_end {
        if pos > limit_byte / 3 {
            return pos;
        }
    }

    if let Some(pos) = window.rfind(' ') {
        if pos > limit_byte / 3 {
            return pos + 1;
        }
    }

    limit_byte
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_short_text_in_single_segment() {
        let segs = split_segments("Hello world.", 100);
        assert_eq!(segs.len(), 1);
        assert_eq!(segs[0].text, "Hello world.");
    }

    #[test]
    fn splits_and_reassembles_paragraphs_losslessly() {
        let input = "Paragraph one is here.\n\nParagraph two is here.\n\nParagraph three is here.";
        let segs = split_segments(input, 35);
        assert!(segs.len() >= 2);
        let texts: Vec<String> = segs.iter().map(|s| s.text.clone()).collect();
        assert_eq!(join_segments(&texts, &segs), input);
    }

    #[test]
    fn splits_long_single_paragraph_on_sentence_boundary() {
        let input = "First sentence ends here. Second sentence ends here. Third sentence ends here.";
        let segs = split_segments(input, 35);
        assert!(segs.len() >= 2);
        assert!(segs[0].text.ends_with('.'));
    }
}
