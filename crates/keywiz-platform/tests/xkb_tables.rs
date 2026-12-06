//! Uses the system XKB data (package `xkb-data`), so it runs on Linux only.
#![cfg(target_os = "linux")]

use keywiz_core::convert::{convert_auto, convert_text};
use keywiz_platform::LayoutTables;
use keywiz_platform::linux::XkbLayoutTables;

#[test]
fn us_and_ru_tables_convert() {
    let us = XkbLayoutTables.table("us").unwrap();
    let ru = XkbLayoutTables.table("ru").unwrap();
    assert_eq!(convert_text("Ghbdtn vbh!", &us, &ru), "Привет мир!");
    // Punctuation keys differ too: US ',' is 'б' on the Russian layout.
    assert_eq!(convert_text(",", &us, &ru), "б");
    assert_eq!(convert_auto("Привет", &[&us, &ru]), ("Ghbdtn".into(), 0));
}

#[test]
fn german_layout_has_umlauts_and_swapped_yz() {
    let us = XkbLayoutTables.table("us").unwrap();
    let de = XkbLayoutTables.table("de").unwrap();
    assert!(de.contains('ä') && de.contains('ß'));
    assert_eq!(convert_text("zy", &us, &de), "yz");
}

#[test]
fn unknown_layout_is_an_error() {
    assert!(XkbLayoutTables.table("no-such-layout").is_err());
}
