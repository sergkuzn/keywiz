//! Convert text typed on the wrong layout ("ghbdtn" -> "привет").
//!
//! A [`LayoutTable`] maps physical key positions to characters for one layout.
//! Tables are built by the platform crate (xkbcommon on Linux, `ToUnicodeEx` on
//! Windows); this module only does the lookups, so it is fully testable.

use std::collections::HashMap;

/// A physical key plus shift level (0 = base, 1 = Shift).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct KeyPos {
    /// Platform scan code (evdev code on Linux).
    pub code: u16,
    pub level: u8,
}

#[derive(Debug, Clone, Default)]
pub struct LayoutTable {
    name: String,
    by_pos: HashMap<KeyPos, char>,
    by_char: HashMap<char, KeyPos>,
}

impl LayoutTable {
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self { name: name.into(), ..Self::default() }
    }

    #[must_use]
    pub fn from_entries(
        name: impl Into<String>,
        entries: impl IntoIterator<Item = (KeyPos, char)>,
    ) -> Self {
        let mut table = Self::new(name);
        for (pos, ch) in entries {
            table.insert(pos, ch);
        }
        table
    }

    /// If a character sits on several keys, the first inserted position wins.
    pub fn insert(&mut self, pos: KeyPos, ch: char) {
        self.by_pos.insert(pos, ch);
        self.by_char.entry(ch).or_insert(pos);
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    #[must_use]
    pub fn char_at(&self, pos: KeyPos) -> Option<char> {
        self.by_pos.get(&pos).copied()
    }

    #[must_use]
    pub fn pos_of(&self, ch: char) -> Option<KeyPos> {
        self.by_char.get(&ch).copied()
    }

    #[must_use]
    pub fn contains(&self, ch: char) -> bool {
        self.by_char.contains_key(&ch)
    }
}

/// Retype `text` as if its keys had been pressed on `to` instead of `from`.
/// Characters without a counterpart are kept unchanged.
#[must_use]
pub fn convert_text(text: &str, from: &LayoutTable, to: &LayoutTable) -> String {
    text.chars().map(|c| from.pos_of(c).and_then(|pos| to.char_at(pos)).unwrap_or(c)).collect()
}

/// Guess which of `layouts` the text was typed on.
///
/// Each layout scores one point per character that it has but not every other
/// layout has (shared characters like digits say nothing). Ties go to the
/// earliest layout, so an undecidable text is treated as typed on `layouts[0]`.
#[must_use]
pub fn detect_source(text: &str, layouts: &[&LayoutTable]) -> usize {
    let distinctive = |c: char| !layouts.iter().all(|l| l.contains(c));
    let score = |l: &LayoutTable| text.chars().filter(|&c| distinctive(c) && l.contains(c)).count();
    layouts
        .iter()
        .enumerate()
        .max_by(|(ia, a), (ib, b)| score(a).cmp(&score(b)).then(ib.cmp(ia)))
        .map_or(0, |(i, _)| i)
}

/// The layout after `current` in a binding's list (wraps around).
#[must_use]
pub fn next_index(current: usize, len: usize) -> usize {
    (current + 1) % len
}

/// Detect the source layout, convert to the next one. Returns the text and target index.
#[must_use]
pub fn convert_auto(text: &str, layouts: &[&LayoutTable]) -> (String, usize) {
    let from = detect_source(text, layouts);
    let to = next_index(from, layouts.len());
    (convert_text(text, layouts[from], layouts[to]), to)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Tiny us/ru tables covering the keys used in tests (codes are evdev codes).
    pub(crate) fn us_ru() -> (LayoutTable, LayoutTable) {
        // code, us, US, ru, RU
        type Row = (u16, char, char, char, char);
        let keys: &[Row] = &[
            (16, 'q', 'Q', 'й', 'Й'),
            (17, 'w', 'W', 'ц', 'Ц'),
            (18, 'e', 'E', 'у', 'У'),
            (19, 'r', 'R', 'к', 'К'),
            (20, 't', 'T', 'е', 'Е'),
            (34, 'g', 'G', 'п', 'П'),
            (35, 'h', 'H', 'р', 'Р'),
            (32, 'd', 'D', 'в', 'В'),
            (48, 'b', 'B', 'и', 'И'),
            (49, 'n', 'N', 'т', 'Т'),
            (2, '1', '!', '1', '!'),
            (3, '2', '@', '2', '"'),
            (57, ' ', ' ', ' ', ' '),
        ];
        let table = |name: &str, pick: fn(&Row) -> (char, char)| {
            LayoutTable::from_entries(
                name,
                keys.iter().flat_map(|k| {
                    let (lo, up) = pick(k);
                    [(KeyPos { code: k.0, level: 0 }, lo), (KeyPos { code: k.0, level: 1 }, up)]
                }),
            )
        };
        (table("us", |k| (k.1, k.2)), table("ru", |k| (k.3, k.4)))
    }

    #[test]
    fn converts_both_ways_preserving_case() {
        let (us, ru) = us_ru();
        assert_eq!(convert_text("Ghbdtn", &us, &ru), "Привет");
        assert_eq!(convert_text("Привет", &ru, &us), "Ghbdtn");
    }

    #[test]
    fn keeps_unknown_characters() {
        let (us, ru) = us_ru();
        assert_eq!(convert_text("q€z", &us, &ru), "й€z");
    }

    #[test]
    fn detects_source_layout() {
        let (us, ru) = us_ru();
        assert_eq!(detect_source("ghbdtn", &[&us, &ru]), 0);
        assert_eq!(detect_source("привет", &[&us, &ru]), 1);
        assert_eq!(detect_source("12 21", &[&us, &ru]), 0, "tie goes to the first layout");
        assert_eq!(detect_source("12 21", &[&ru, &us]), 0);
    }

    #[test]
    fn convert_auto_picks_direction() {
        let (us, ru) = us_ru();
        assert_eq!(convert_auto("ghbdtn", &[&us, &ru]), ("привет".into(), 1));
        assert_eq!(convert_auto("привет", &[&us, &ru]), ("ghbdtn".into(), 0));
    }

    #[test]
    fn next_index_cycles() {
        assert_eq!(next_index(0, 3), 1);
        assert_eq!(next_index(2, 3), 0);
    }
}
