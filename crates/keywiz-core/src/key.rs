//! Platform-independent key and hotkey model.
//!
//! Keys are named after their position on a US QWERTY keyboard, so a hotkey like
//! `Alt+a` means the same physical key regardless of the active layout.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

macro_rules! keys {
    ($($variant:ident => $name:literal),* $(,)?) => {
        /// A physical key, named after its position on a US QWERTY keyboard.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Key { $($variant),* }

        impl Key {
            /// Every key, in declaration order.
            pub const ALL: &[Key] = &[$(Key::$variant),*];

            /// Canonical name used in config files.
            #[must_use]
            pub fn name(self) -> &'static str {
                match self { $(Key::$variant => $name),* }
            }
        }
    };
}

keys! {
    A => "a", B => "b", C => "c", D => "d", E => "e", F => "f", G => "g", H => "h",
    I => "i", J => "j", K => "k", L => "l", M => "m", N => "n", O => "o", P => "p",
    Q => "q", R => "r", S => "s", T => "t", U => "u", V => "v", W => "w", X => "x",
    Y => "y", Z => "z",
    Digit0 => "0", Digit1 => "1", Digit2 => "2", Digit3 => "3", Digit4 => "4",
    Digit5 => "5", Digit6 => "6", Digit7 => "7", Digit8 => "8", Digit9 => "9",
    F1 => "F1", F2 => "F2", F3 => "F3", F4 => "F4", F5 => "F5", F6 => "F6",
    F7 => "F7", F8 => "F8", F9 => "F9", F10 => "F10", F11 => "F11", F12 => "F12",
    Escape => "Esc", Tab => "Tab", Space => "Space", Enter => "Enter", Backspace => "Backspace",
    Insert => "Insert", Delete => "Delete", Home => "Home", End => "End",
    PageUp => "PageUp", PageDown => "PageDown",
    Up => "Up", Down => "Down", Left => "Left", Right => "Right",
    Minus => "-", Equal => "=", LeftBracket => "[", RightBracket => "]",
    Semicolon => ";", Apostrophe => "'", Grave => "`", Backslash => "\\",
    Comma => ",", Dot => ".", Slash => "/",
}

impl Key {
    /// Function and navigation keys are rarely typed as text, so they are safe to
    /// capture as hotkeys even without a modifier.
    #[must_use]
    pub fn is_function_or_nav(self) -> bool {
        // Relies on declaration order: F1..=F12 and Insert..=Right are contiguous.
        (Key::F1..=Key::F12).contains(&self) || (Key::Insert..=Key::Right).contains(&self)
    }

    /// Letters, digits and punctuation: keys that type part of a word.
    ///
    /// Punctuation counts because on other layouts these keys are letters
    /// (US `,` `;` `[` are Russian `б` `ж` `х`).
    #[must_use]
    pub fn is_word_char(self) -> bool {
        // Relies on declaration order: A..=Digit9 and Minus..=Slash are contiguous.
        (Key::A..=Key::Digit9).contains(&self) || (Key::Minus..=Key::Slash).contains(&self)
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for Key {
    type Err = HotkeyParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let alias = match s.to_ascii_lowercase().as_str() {
            "escape" => Some(Key::Escape),
            "return" => Some(Key::Enter),
            "del" => Some(Key::Delete),
            "pgup" => Some(Key::PageUp),
            "pgdn" => Some(Key::PageDown),
            _ => None,
        };
        alias
            .or_else(|| Key::ALL.iter().copied().find(|k| k.name().eq_ignore_ascii_case(s)))
            .ok_or_else(|| HotkeyParseError::UnknownKey(s.to_owned()))
    }
}

/// Modifier keys (left and right variants are treated the same).
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, PartialOrd, Ord)]
pub struct Modifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub super_: bool,
}

impl Modifiers {
    pub const NONE: Self = Self { ctrl: false, alt: false, shift: false, super_: false };
    pub const CTRL: Self = Self { ctrl: true, ..Self::NONE };
    pub const ALT: Self = Self { alt: true, ..Self::NONE };
    pub const SHIFT: Self = Self { shift: true, ..Self::NONE };
    pub const SUPER: Self = Self { super_: true, ..Self::NONE };

    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self {
            ctrl: self.ctrl || other.ctrl,
            alt: self.alt || other.alt,
            shift: self.shift || other.shift,
            super_: self.super_ || other.super_,
        }
    }
}

/// A key combination such as `Alt+Shift+a`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Hotkey {
    pub modifiers: Modifiers,
    pub key: Key,
}

impl Hotkey {
    #[must_use]
    pub const fn new(modifiers: Modifiers, key: Key) -> Self {
        Self { modifiers, key }
    }

    /// Whether this combination may be captured globally.
    ///
    /// Plain or Shift-only letters would let a client of the input service observe
    /// ordinary typing, so they are refused (see `PLAN.md`, "Security model").
    #[must_use]
    pub fn is_capture_safe(&self) -> bool {
        let m = self.modifiers;
        m.ctrl || m.alt || m.super_ || self.key.is_function_or_nav()
    }
}

impl fmt::Display for Hotkey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let m = self.modifiers;
        for (on, name) in
            [(m.ctrl, "Ctrl"), (m.alt, "Alt"), (m.shift, "Shift"), (m.super_, "Super")]
        {
            if on {
                write!(f, "{name}+")?;
            }
        }
        write!(f, "{}", self.key)
    }
}

impl FromStr for Hotkey {
    type Err = HotkeyParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let mut parts: Vec<&str> = s.split('+').map(str::trim).collect();
        let key_part = parts.pop().filter(|p| !p.is_empty()).ok_or(HotkeyParseError::MissingKey)?;
        let mut modifiers = Modifiers::NONE;
        for part in parts {
            let flag = match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => &mut modifiers.ctrl,
                "alt" => &mut modifiers.alt,
                "shift" => &mut modifiers.shift,
                "super" | "win" | "meta" => &mut modifiers.super_,
                _ => return Err(HotkeyParseError::UnknownModifier(part.to_owned())),
            };
            if *flag {
                return Err(HotkeyParseError::DuplicateModifier(part.to_owned()));
            }
            *flag = true;
        }
        Ok(Self { modifiers, key: key_part.parse()? })
    }
}

impl TryFrom<String> for Hotkey {
    type Error = HotkeyParseError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
    }
}

impl From<Hotkey> for String {
    fn from(value: Hotkey) -> Self {
        value.to_string()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HotkeyParseError {
    #[error("hotkey has no key (e.g. \"Alt+a\")")]
    MissingKey,
    #[error("unknown key \"{0}\"")]
    UnknownKey(String),
    #[error("unknown modifier \"{0}\" (expected Ctrl, Alt, Shift or Super)")]
    UnknownModifier(String),
    #[error("modifier \"{0}\" given twice")]
    DuplicateModifier(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_modifiers_and_key() {
        let hk: Hotkey = "Alt+Shift+a".parse().unwrap();
        assert_eq!(hk, Hotkey::new(Modifiers::ALT.union(Modifiers::SHIFT), Key::A));
    }

    #[test]
    fn parsing_is_case_insensitive_and_trims() {
        let hk: Hotkey = " ctrl + ALT + end ".parse().unwrap();
        assert_eq!(hk, Hotkey::new(Modifiers::CTRL.union(Modifiers::ALT), Key::End));
    }

    #[test]
    fn display_is_canonical_and_round_trips() {
        let hk: Hotkey = "Shift+Super+Ctrl+F5".parse().unwrap();
        assert_eq!(hk.to_string(), "Ctrl+Shift+Super+F5");
        assert_eq!(hk.to_string().parse::<Hotkey>().unwrap(), hk);
    }

    #[test]
    fn every_key_name_round_trips() {
        for &key in Key::ALL {
            assert_eq!(key.name().parse::<Key>().unwrap(), key, "{key:?}");
        }
    }

    #[test]
    fn rejects_bad_input() {
        assert_eq!("Alt+".parse::<Hotkey>(), Err(HotkeyParseError::MissingKey));
        assert_eq!("".parse::<Hotkey>(), Err(HotkeyParseError::MissingKey));
        assert!(matches!("Hyper+a".parse::<Hotkey>(), Err(HotkeyParseError::UnknownModifier(_))));
        assert!(matches!(
            "Alt+alt+a".parse::<Hotkey>(),
            Err(HotkeyParseError::DuplicateModifier(_))
        ));
        assert!(matches!("Alt+foo".parse::<Hotkey>(), Err(HotkeyParseError::UnknownKey(_))));
    }

    #[test]
    fn capture_safety() {
        let safe = |s: &str| s.parse::<Hotkey>().unwrap().is_capture_safe();
        assert!(safe("Alt+a"));
        assert!(safe("Super+Space"));
        assert!(safe("End"));
        assert!(safe("Shift+F3"));
        assert!(!safe("a"));
        assert!(!safe("Shift+a"));
        assert!(!safe("Space"));
    }

    #[test]
    fn word_chars() {
        assert!(Key::A.is_word_char() && Key::Digit9.is_word_char() && Key::Slash.is_word_char());
        assert!(Key::Comma.is_word_char() && Key::Minus.is_word_char());
        assert!(!Key::Space.is_word_char() && !Key::F1.is_word_char());
        assert!(!Key::Backspace.is_word_char() && !Key::Right.is_word_char());
    }
}
