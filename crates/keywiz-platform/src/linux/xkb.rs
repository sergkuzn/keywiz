//! Layout tables built from the system's XKB data via libxkbcommon.

use keywiz_core::{KeyPos, LayoutTable};
use xkbcommon::xkb;

use crate::{Error, LayoutTables, Result};

/// XKB keycodes are evdev codes shifted by 8.
const EVDEV_OFFSET: u32 = 8;
/// Base and Shift levels only; `AltGr` levels may come later.
const MAX_LEVEL: u32 = 2;

#[derive(Debug, Default)]
pub struct XkbLayoutTables;

impl LayoutTables for XkbLayoutTables {
    /// `layout` is a GNOME/XKB name, optionally with a variant: `"de"`, `"de+nodeadkeys"`.
    fn table(&self, layout: &str) -> Result<LayoutTable> {
        let (name, variant) = layout.split_once('+').unwrap_or((layout, ""));
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let keymap = xkb::Keymap::new_from_names(
            &context,
            "",
            "",
            name,
            variant,
            None,
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        )
        .ok_or_else(|| Error::UnknownLayout(layout.to_owned()))?;

        let mut table = LayoutTable::new(layout);
        for raw in keymap.min_keycode().raw()..=keymap.max_keycode().raw() {
            let Some(code) = raw.checked_sub(EVDEV_OFFSET).and_then(|c| u16::try_from(c).ok())
            else {
                continue;
            };
            let keycode = xkb::Keycode::new(raw);
            for level in 0..keymap.num_levels_for_key(keycode, 0).min(MAX_LEVEL) {
                for &sym in keymap.key_get_syms_by_level(keycode, 0, level) {
                    let ch = char::from_u32(xkb::keysym_to_utf32(sym)).filter(|c| !c.is_control());
                    if let Some(ch) = ch {
                        #[allow(clippy::cast_possible_truncation)] // level < MAX_LEVEL
                        table.insert(KeyPos { code, level: level as u8 }, ch);
                    }
                }
            }
        }
        Ok(table)
    }
}
