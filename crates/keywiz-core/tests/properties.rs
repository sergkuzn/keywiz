//! Property tests for the pure text transformations.

use keywiz_core::case::invert_case;
use keywiz_core::convert::{convert_text, detect_source};
use keywiz_core::{KeyPos, LayoutTable};
use proptest::prelude::*;

const US: &str = "qwertyuiopasdfghjklzxcvbnm";
const RU: &str = "йцукенгшщзфывапролдячсмить";

/// Two bijective layouts over 26 keys, base + shift levels.
fn tables() -> (LayoutTable, LayoutTable) {
    let build = |name: &str, chars: &str| {
        LayoutTable::from_entries(
            name,
            chars.chars().enumerate().flat_map(|(i, c)| {
                let code = u16::try_from(i).unwrap();
                [
                    (KeyPos { code, level: 0 }, c),
                    (KeyPos { code, level: 1 }, c.to_uppercase().next().unwrap()),
                ]
            }),
        )
    };
    (build("us", US), build("ru", RU))
}

proptest! {
    #[test]
    fn conversion_round_trips(text in "[a-zA-Z ,.!0-9]{0,40}") {
        let (us, ru) = tables();
        let there = convert_text(&text, &us, &ru);
        prop_assert_eq!(convert_text(&there, &ru, &us), text);
    }

    #[test]
    fn letters_are_detected(text in "[a-z]{1,20}") {
        let (us, ru) = tables();
        prop_assert_eq!(detect_source(&text, &[&us, &ru]), 0);
        prop_assert_eq!(detect_source(&convert_text(&text, &us, &ru), &[&us, &ru]), 1);
    }

    #[test]
    fn invert_case_is_an_involution(text in "[a-zA-ZäöüÄÖÜßẞа-яА-ЯёЁ 0-9.,!?-]{0,40}") {
        prop_assert_eq!(invert_case(&invert_case(&text)), text);
    }
}
