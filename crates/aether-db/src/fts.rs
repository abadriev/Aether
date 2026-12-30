use aether_domain::normalize;

/// Builds a safe FTS5 prefix MATCH expression from arbitrary user input:
/// normalized tokens are escaped and formatted as `"tok1"* "tok2"*`.
/// Returns `None` if no searchable alphanumeric tokens remain.
pub fn build_match_query(raw: &str) -> Option<String> {
    let norm = normalize::for_search(raw);
    let mut parts = Vec::new();

    for token in norm.split(|c: char| !c.is_alphanumeric()) {
        if token.is_empty() {
            continue;
        }
        let escaped = token.replace('"', "\"\"");
        parts.push(format!("\"{escaped}\"*"));
        if parts.len() >= 12 {
            break;
        }
    }

    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" "))
    }
}

#[cfg(test)]
mod tests {
    use super::build_match_query;

    #[test]
    fn formats_prefix_tokens_and_strips_syntax_hazards() {
        assert_eq!(
            build_match_query("Linkin Park - Numb"),
            Some("\"linkin\"* \"park\"* \"numb\"*".to_string())
        );
        assert_eq!(
            build_match_query("Ёлка \"Прованс\" OR NEAR(a,b)"),
            Some("\"елка\"* \"прованс\"* \"or\"* \"near\"* \"a\"* \"b\"*".to_string())
        );
        assert_eq!(build_match_query("   *** --- \"\" "), None);
    }
}
