use unicode_normalization::UnicodeNormalization;

const COMBINING_BREVE: char = '\u{0306}';

/// Normalizes text for deterministic indexing and FTS5 prefix search:
/// - folds Cyrillic `ё`/`Ё` to `е`
/// - preserves Cyrillic `й` while stripping Latin/general combining diacritics via NFKD
/// - converts to lowercase
/// - collapses runs of whitespace to a single ASCII space and trims edges
pub fn for_search(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prev_was_space = true;
    let mut prev_base: Option<char> = None;

    for ch in input.chars() {
        if ch.is_whitespace() {
            if !prev_was_space {
                out.push(' ');
                prev_was_space = true;
            }
            prev_base = None;
            continue;
        }

        // Handle Cyrillic `ё`/`Ё` -> `е` and preserve `й`/`Й` before NFKD strips combining marks.
        match ch {
            'ё' | 'Ё' => {
                out.push('е');
                prev_was_space = false;
                prev_base = Some('е');
                continue;
            }
            'й' | 'Й' => {
                out.push('й');
                prev_was_space = false;
                prev_base = Some('й');
                continue;
            }
            _ => {}
        }

        for decomposed in ch.nfkd() {
            if is_combining_mark(decomposed) {
                // Recompose Cyrillic `и` + combining breve -> `й` if input came pre-decomposed.
                if decomposed == COMBINING_BREVE && prev_base == Some('и') {
                    out.pop();
                    out.push('й');
                    prev_base = Some('й');
                }
                continue;
            }

            for lower in decomposed.to_lowercase() {
                if lower.is_whitespace() {
                    if !prev_was_space {
                        out.push(' ');
                        prev_was_space = true;
                    }
                    prev_base = None;
                } else {
                    out.push(lower);
                    prev_was_space = false;
                    prev_base = Some(lower);
                }
            }
        }
    }

    if out.ends_with(' ') {
        out.pop();
    }
    out
}

fn is_combining_mark(c: char) -> bool {
    matches!(
        c as u32,
        0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F
    )
}

#[cfg(test)]
mod tests {
    use super::for_search;

    #[test]
    fn normalizes_diacritics_case_and_whitespace() {
        assert_eq!(
            for_search("  Beyoncé   —  Mötley Crüe  "),
            "beyonce — motley crue"
        );
        assert_eq!(for_search("Café\t\nDel   Mar"), "cafe del mar");
    }

    #[test]
    fn folds_cyrillic_yo_and_preserves_short_i() {
        assert_eq!(for_search("Ёлка — Прованс"), "елка — прованс");
        assert_eq!(for_search("Виктор Цой"), "виктор цой");
        // Pre-decomposed Cyrillic `и` + combining breve should also normalize to `й`.
        assert_eq!(for_search("Цои\u{0306}"), "цой");
    }

    #[test]
    fn handles_empty_and_whitespace_only() {
        assert_eq!(for_search(""), "");
        assert_eq!(for_search("   \t\r\n  "), "");
    }
}
