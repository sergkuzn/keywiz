//! Invert letter case ("hELLO" -> "Hello").

/// Swap upper and lower case of every letter; other characters are kept.
///
/// `ß` maps to the capital `ẞ` (and back), so inverting twice restores German text.
#[must_use]
pub fn invert_case(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            'ß' => out.push('ẞ'),
            c if c.is_lowercase() => out.extend(c.to_uppercase()),
            c if c.is_uppercase() => out.extend(c.to_lowercase()),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inverts_mixed_scripts() {
        assert_eq!(invert_case("hELLO Wörld"), "Hello wÖRLD");
        assert_eq!(invert_case("пРИВЕТ"), "Привет");
    }

    #[test]
    fn handles_sharp_s() {
        assert_eq!(invert_case("Straße"), "sTRAẞE");
        assert_eq!(invert_case("sTRAẞE"), "Straße");
    }

    #[test]
    fn keeps_non_letters() {
        assert_eq!(invert_case("123 -_!"), "123 -_!");
    }
}
