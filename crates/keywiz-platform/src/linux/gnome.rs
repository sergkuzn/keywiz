//! GNOME input sources via `gsettings`.
//!
//! GNOME has no public API to activate a layout, so we:
//! 1. read `mru-sources` (most recently used first; element 0 is the active one),
//! 2. hold the `switch-input-source` modifiers and tap its key N times, where N
//!    is the target's position in the MRU list.
//!
//! TODO(phase 0 spike): confirm the MRU behaviour on GNOME 50. Fallback: a small
//! GNOME Shell extension exposing a D-Bus `Activate(layout)` method.

use std::process::Command;

use keywiz_core::{Hotkey, Key, Modifiers};

use crate::{Error, InputBridge, LayoutSwitcher, Result};

const SCHEMA_SOURCES: &str = "org.gnome.desktop.input-sources";
const SCHEMA_KEYBINDINGS: &str = "org.gnome.desktop.wm.keybindings";

#[derive(Debug, Default)]
pub struct GnomeLayoutSwitcher;

impl GnomeLayoutSwitcher {
    fn mru(&self) -> Result<Vec<String>> {
        let mru = parse_sources(&gsettings_get(SCHEMA_SOURCES, "mru-sources")?);
        if mru.is_empty() { self.layouts() } else { Ok(mru) }
    }

    fn switch_shortcut() -> Result<Hotkey> {
        let value = gsettings_get(SCHEMA_KEYBINDINGS, "switch-input-source")?;
        parse_accel_list(&value)
            .into_iter()
            .next()
            .ok_or_else(|| Error::Other("no usable switch-input-source shortcut in GNOME".into()))
    }
}

impl LayoutSwitcher for GnomeLayoutSwitcher {
    fn layouts(&self) -> Result<Vec<String>> {
        Ok(parse_sources(&gsettings_get(SCHEMA_SOURCES, "sources")?))
    }

    fn current(&self) -> Result<String> {
        self.mru()?
            .into_iter()
            .next()
            .ok_or_else(|| Error::Other("GNOME reports no input sources".into()))
    }

    fn activate(&mut self, layout: &str, input: &mut dyn InputBridge) -> Result<()> {
        let mru = self.mru()?;
        let steps = mru
            .iter()
            .position(|l| l == layout)
            .ok_or_else(|| Error::UnknownLayout(layout.to_owned()))?;
        if steps == 0 {
            return Ok(());
        }
        let presses =
            u8::try_from(steps).map_err(|_| Error::Other("too many input sources".into()))?;
        input.cycle_chord(Self::switch_shortcut()?, presses)
    }
}

fn gsettings_get(schema: &str, key: &str) -> Result<String> {
    let out = Command::new("gsettings").args(["get", schema, key]).output()?;
    if !out.status.success() {
        return Err(Error::Other(format!(
            "gsettings get {schema} {key} failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Parse `[('xkb', 'us'), ('xkb', 'de'), ('ibus', 'mozc-jp')]`.
///
/// Non-XKB sources are kept as `"<type>:<id>"` because they still count when
/// cycling with the switch shortcut.
fn parse_sources(gvariant: &str) -> Vec<String> {
    gvariant
        .split('(')
        .skip(1)
        .filter_map(|chunk| {
            let inner = chunk.split(')').next()?;
            let mut fields = inner.split(',').map(|f| f.trim().trim_matches('\''));
            let kind = fields.next()?;
            let id = fields.next()?;
            Some(if kind == "xkb" { id.to_owned() } else { format!("{kind}:{id}") })
        })
        .collect()
}

/// Parse `['<Super>space', 'XF86Keyboard']`, keeping accelerators we can express.
fn parse_accel_list(gvariant: &str) -> Vec<Hotkey> {
    gvariant
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .split(',')
        .filter_map(|s| parse_gtk_accel(s.trim().trim_matches('\'')))
        .collect()
}

/// Parse a GTK accelerator such as `<Super>space` or `<Primary><Shift>a`.
fn parse_gtk_accel(accel: &str) -> Option<Hotkey> {
    let mut modifiers = Modifiers::NONE;
    let mut rest = accel;
    while let Some(after) = rest.strip_prefix('<') {
        let (name, tail) = after.split_once('>')?;
        let m = match name.to_ascii_lowercase().as_str() {
            "primary" | "control" | "ctrl" => Modifiers::CTRL,
            "alt" | "mod1" => Modifiers::ALT,
            "shift" => Modifiers::SHIFT,
            "super" | "meta" | "mod4" => Modifiers::SUPER,
            _ => return None,
        };
        modifiers = modifiers.union(m);
        rest = tail;
    }
    let key: Key = rest.parse().ok()?;
    Some(Hotkey::new(modifiers, key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_input_sources() {
        assert_eq!(
            parse_sources("[('xkb', 'us'), ('xkb', 'de+nodeadkeys'), ('ibus', 'mozc-jp')]\n"),
            ["us", "de+nodeadkeys", "ibus:mozc-jp"]
        );
        assert_eq!(parse_sources("@a(ss) []"), Vec::<String>::new());
    }

    #[test]
    fn parses_switch_shortcut() {
        assert_eq!(
            parse_accel_list("['<Super>space', 'XF86Keyboard']\n"),
            [Hotkey::new(Modifiers::SUPER, Key::Space)]
        );
        assert_eq!(
            parse_gtk_accel("<Primary><Shift>a"),
            Some(Hotkey::new(Modifiers::CTRL.union(Modifiers::SHIFT), Key::A))
        );
        assert_eq!(parse_gtk_accel("<Hyper>a"), None);
    }
}
