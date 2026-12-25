//! Arabic-aware normalisation used for the second FTS column.
//!
//! The point is that `مستشفى` and `مستشفي` find the same document, and that a
//! query written without diacritics finds text written with them.

/// Fold a string to a search-normal form: diacritics and tatweel removed,
/// alef and hamza variants unified, alef maqsura folded to yeh, Latin lowered.
#[must_use]
pub fn fold(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for c in input.chars() {
        let mapped = match c {
            '\u{0610}'..='\u{061A}'
            | '\u{064B}'..='\u{065F}'
            | '\u{0670}'
            | '\u{06D6}'..='\u{06ED}' => continue,
            '\u{0640}' => continue, // tatweel
            '\u{0622}' | '\u{0623}' | '\u{0625}' | '\u{0671}' | '\u{0672}' | '\u{0673}' => {
                '\u{0627}'
            }
            '\u{0649}' => '\u{064A}',
            '\u{0629}' => '\u{0647}',
            '\u{06CC}' => '\u{064A}',
            '\u{06A9}' => '\u{0643}',
            other => other,
        };
        for lowered in mapped.to_lowercase() {
            out.push(lowered);
        }
    }
    out
}

/// Split a query into folded terms.
#[must_use]
pub fn terms(query: &str) -> Vec<String> {
    fold(query)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(ToString::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diacritics_and_alef_forms_fold_together() {
        assert_eq!(fold("مُسْتَشْفَى"), fold("مستشفى"));
        assert_eq!(fold("أحمد"), fold("احمد"));
        assert_eq!(fold("إصدار"), fold("اصدار"));
        assert_eq!(fold("مستشفى"), fold("مستشفي"));
    }

    #[test]
    fn latin_is_lowercased() {
        assert_eq!(fold("Rust PDF"), "rust pdf");
    }
}
