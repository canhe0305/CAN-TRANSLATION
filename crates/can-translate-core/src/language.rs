use crate::types::Language;

/// High-frequency characters that strongly distinguish Simplified vs Traditional Chinese.
const SIMPLIFIED_MARKERS: &str = "这为发时来个们国说对与于会里后点动现还经进实过学应义体关从专设资运译简语";
const TRADITIONAL_MARKERS: &str = "這為發時來個們國說對與於會裡後點動現還經進實過學應義體關從專設資運譯繁體語";

const FRENCH_WORDS: &[&str] = &["le", "la", "les", "des", "une", "est", "pour", "avec", "dans", "pas"];
const GERMAN_WORDS: &[&str] = &["der", "die", "das", "und", "ist", "nicht", "mit", "für", "auf", "eine"];
const SPANISH_WORDS: &[&str] = &["el", "la", "los", "las", "una", "por", "para", "con", "que", "está"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectionOutcome {
    pub language: Language,
    pub confident: bool,
}

/// Lightweight local language detector.
/// Distinguishes Simplified vs Traditional Chinese, Japanese, Korean, and major Latin scripts
/// without calling an external model. Falls back to `default_fallback` on very short/ambiguous input.
pub fn detect_language(text: &str, default_fallback: Language) -> DetectionOutcome {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return DetectionOutcome {
            language: default_fallback,
            confident: false,
        };
    }

    let mut counts = ScriptCounts::default();
    for ch in trimmed.chars() {
        counts.record(ch);
    }

    if counts.hiragana_katakana >= 2 {
        return DetectionOutcome {
            language: Language::Japanese,
            confident: true,
        };
    }

    if counts.hangul >= 2 {
        return DetectionOutcome {
            language: Language::Korean,
            confident: true,
        };
    }

    if counts.cjk > 0 && counts.cjk >= counts.latin / 2 {
        let variant = classify_chinese_variant(trimmed);
        return DetectionOutcome {
            language: variant,
            confident: counts.cjk >= 2,
        };
    }

    if counts.latin >= 3 {
        let lang = classify_latin_language(trimmed);
        let confident = counts.latin >= 6 || lang != Language::English;
        return DetectionOutcome {
            language: lang,
            confident,
        };
    }

    DetectionOutcome {
        language: default_fallback,
        confident: false,
    }
}

/// Resolves the effective source language, always honoring explicit user selection.
pub fn resolve_source_language(
    requested: &Language,
    source_text: &str,
    default_fallback: Language,
) -> (Language, Option<Language>) {
    if *requested != Language::Auto {
        return (requested.clone(), None);
    }

    let outcome = detect_language(source_text, default_fallback);
    (outcome.language.clone(), Some(outcome.language))
}

#[derive(Default)]
struct ScriptCounts {
    cjk: usize,
    hiragana_katakana: usize,
    hangul: usize,
    latin: usize,
}

impl ScriptCounts {
    fn record(&mut self, ch: char) {
        let code = ch as u32;
        if (0x3040..=0x30FF).contains(&code) {
            self.hiragana_katakana += 1;
        } else if (0xAC00..=0xD7AF).contains(&code) || (0x1100..=0x11FF).contains(&code) {
            self.hangul += 1;
        } else if (0x4E00..=0x9FFF).contains(&code) || (0x3400..=0x4DBF).contains(&code) {
            self.cjk += 1;
        } else if ch.is_ascii_alphabetic() || is_extended_latin(ch) {
            self.latin += 1;
        }
    }
}

fn is_extended_latin(ch: char) -> bool {
    matches!(ch as u32, 0x00C0..=0x024F)
}

fn classify_chinese_variant(text: &str) -> Language {
    let mut simplified_hits = 0usize;
    let mut traditional_hits = 0usize;

    for ch in text.chars() {
        if SIMPLIFIED_MARKERS.contains(ch) {
            simplified_hits += 1;
        }
        if TRADITIONAL_MARKERS.contains(ch) {
            traditional_hits += 1;
        }
    }

    if traditional_hits > simplified_hits {
        Language::ChineseTraditional
    } else {
        Language::ChineseSimplified
    }
}

fn classify_latin_language(text: &str) -> Language {
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphabetic())
        .filter(|w| !w.is_empty())
        .collect();

    let mut fr_score = count_matches(&words, FRENCH_WORDS);
    let mut de_score = count_matches(&words, GERMAN_WORDS);
    let mut es_score = count_matches(&words, SPANISH_WORDS);

    if lower.contains('ß') || lower.contains('ä') || lower.contains('ö') || lower.contains('ü') {
        de_score += 2;
    }
    if lower.contains('ñ') || lower.contains('¿') || lower.contains('¡') {
        es_score += 2;
    }
    if lower.contains('ç') || lower.contains('œ') || lower.contains('ê') || lower.contains('è') {
        fr_score += 2;
    }

    let best = [("fr", fr_score), ("de", de_score), ("es", es_score)]
        .into_iter()
        .max_by_key(|(_, score)| *score);

    match best {
        Some(("fr", score)) if score >= 2 => Language::French,
        Some(("de", score)) if score >= 2 => Language::German,
        Some(("es", score)) if score >= 2 => Language::Spanish,
        _ => Language::English,
    }
}

fn count_matches(words: &[&str], markers: &[&str]) -> usize {
    words.iter().filter(|w| markers.contains(w)).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_simplified_and_traditional_chinese_separately() {
        let simp = detect_language("这是一个本地优先的翻译核心。", Language::English);
        assert_eq!(simp.language, Language::ChineseSimplified);
        assert!(simp.confident);

        let trad = detect_language("這是一個本地優先的翻譯核心，語言自然流暢。", Language::English);
        assert_eq!(trad.language, Language::ChineseTraditional);
        assert!(trad.confident);
    }

    #[test]
    fn detects_japanese_korean_and_european_languages() {
        assert_eq!(
            detect_language("これはローカル優先の翻訳ツールです。", Language::English).language,
            Language::Japanese
        );
        assert_eq!(
            detect_language("이것은 로컬 우선 번역 도구입니다.", Language::English).language,
            Language::Korean
        );
        assert_eq!(
            detect_language("Bonjour, ceci est une traduction pour les utilisateurs.", Language::English)
                .language,
            Language::French
        );
        assert_eq!(
            detect_language("Das ist eine Übersetzung für lokale Modelle und Texte.", Language::English)
                .language,
            Language::German
        );
        assert_eq!(
            detect_language("¿Cómo está la traducción para los usuarios con modelos locales?", Language::English)
                .language,
            Language::Spanish
        );
    }

    #[test]
    fn falls_back_gracefully_on_short_ambiguous_input() {
        let outcome = detect_language("42", Language::English);
        assert_eq!(outcome.language, Language::English);
        assert!(!outcome.confident);
    }

    #[test]
    fn honors_manual_source_language_override() {
        let (resolved, detected) =
            resolve_source_language(&Language::German, "Hello world", Language::English);
        assert_eq!(resolved, Language::German);
        assert_eq!(detected, None);
    }
}
