//! Mapping between `keywiz_core::Key` and evdev key codes.

use evdev::KeyCode;
use keywiz_core::Key;
use keywiz_core::engine::{KeyClass, Keymap, Modifier};

/// evdev implementation of the engine's [`Keymap`].
#[derive(Debug, Clone, Copy, Default)]
pub struct EvdevKeymap;

impl Keymap for EvdevKeymap {
    fn classify(&self, code: u16) -> KeyClass {
        let code = KeyCode::new(code);
        if let Some(m) = modifier_of(code) {
            KeyClass::Modifier(m)
        } else {
            from_evdev(code).map_or(KeyClass::Other, KeyClass::Key)
        }
    }

    fn code(&self, key: Key) -> u16 {
        to_evdev(key).code()
    }

    fn modifier_code(&self, modifier: Modifier) -> u16 {
        match modifier {
            Modifier::Ctrl => KeyCode::KEY_LEFTCTRL,
            Modifier::Alt => KeyCode::KEY_LEFTALT,
            Modifier::Shift => KeyCode::KEY_LEFTSHIFT,
            Modifier::Super => KeyCode::KEY_LEFTMETA,
        }
        .code()
    }

    /// F24 exists in XKB but no keyboard has it and apps don't bind it.
    fn guard_code(&self) -> u16 {
        KeyCode::KEY_F24.code()
    }
}

pub fn to_evdev(key: Key) -> KeyCode {
    use Key as K;
    match key {
        K::A => KeyCode::KEY_A,
        K::B => KeyCode::KEY_B,
        K::C => KeyCode::KEY_C,
        K::D => KeyCode::KEY_D,
        K::E => KeyCode::KEY_E,
        K::F => KeyCode::KEY_F,
        K::G => KeyCode::KEY_G,
        K::H => KeyCode::KEY_H,
        K::I => KeyCode::KEY_I,
        K::J => KeyCode::KEY_J,
        K::K => KeyCode::KEY_K,
        K::L => KeyCode::KEY_L,
        K::M => KeyCode::KEY_M,
        K::N => KeyCode::KEY_N,
        K::O => KeyCode::KEY_O,
        K::P => KeyCode::KEY_P,
        K::Q => KeyCode::KEY_Q,
        K::R => KeyCode::KEY_R,
        K::S => KeyCode::KEY_S,
        K::T => KeyCode::KEY_T,
        K::U => KeyCode::KEY_U,
        K::V => KeyCode::KEY_V,
        K::W => KeyCode::KEY_W,
        K::X => KeyCode::KEY_X,
        K::Y => KeyCode::KEY_Y,
        K::Z => KeyCode::KEY_Z,
        K::Digit0 => KeyCode::KEY_0,
        K::Digit1 => KeyCode::KEY_1,
        K::Digit2 => KeyCode::KEY_2,
        K::Digit3 => KeyCode::KEY_3,
        K::Digit4 => KeyCode::KEY_4,
        K::Digit5 => KeyCode::KEY_5,
        K::Digit6 => KeyCode::KEY_6,
        K::Digit7 => KeyCode::KEY_7,
        K::Digit8 => KeyCode::KEY_8,
        K::Digit9 => KeyCode::KEY_9,
        K::F1 => KeyCode::KEY_F1,
        K::F2 => KeyCode::KEY_F2,
        K::F3 => KeyCode::KEY_F3,
        K::F4 => KeyCode::KEY_F4,
        K::F5 => KeyCode::KEY_F5,
        K::F6 => KeyCode::KEY_F6,
        K::F7 => KeyCode::KEY_F7,
        K::F8 => KeyCode::KEY_F8,
        K::F9 => KeyCode::KEY_F9,
        K::F10 => KeyCode::KEY_F10,
        K::F11 => KeyCode::KEY_F11,
        K::F12 => KeyCode::KEY_F12,
        K::Escape => KeyCode::KEY_ESC,
        K::Tab => KeyCode::KEY_TAB,
        K::Space => KeyCode::KEY_SPACE,
        K::Enter => KeyCode::KEY_ENTER,
        K::Backspace => KeyCode::KEY_BACKSPACE,
        K::Insert => KeyCode::KEY_INSERT,
        K::Delete => KeyCode::KEY_DELETE,
        K::Home => KeyCode::KEY_HOME,
        K::End => KeyCode::KEY_END,
        K::PageUp => KeyCode::KEY_PAGEUP,
        K::PageDown => KeyCode::KEY_PAGEDOWN,
        K::Up => KeyCode::KEY_UP,
        K::Down => KeyCode::KEY_DOWN,
        K::Left => KeyCode::KEY_LEFT,
        K::Right => KeyCode::KEY_RIGHT,
        K::Minus => KeyCode::KEY_MINUS,
        K::Equal => KeyCode::KEY_EQUAL,
        K::LeftBracket => KeyCode::KEY_LEFTBRACE,
        K::RightBracket => KeyCode::KEY_RIGHTBRACE,
        K::Semicolon => KeyCode::KEY_SEMICOLON,
        K::Apostrophe => KeyCode::KEY_APOSTROPHE,
        K::Grave => KeyCode::KEY_GRAVE,
        K::Backslash => KeyCode::KEY_BACKSLASH,
        K::Comma => KeyCode::KEY_COMMA,
        K::Dot => KeyCode::KEY_DOT,
        K::Slash => KeyCode::KEY_SLASH,
    }
}

pub fn from_evdev(code: KeyCode) -> Option<Key> {
    Key::ALL.iter().copied().find(|&k| to_evdev(k) == code)
}

/// Which modifier a key code is, if any (left and right count the same).
pub fn modifier_of(code: KeyCode) -> Option<Modifier> {
    match code {
        KeyCode::KEY_LEFTCTRL | KeyCode::KEY_RIGHTCTRL => Some(Modifier::Ctrl),
        KeyCode::KEY_LEFTALT | KeyCode::KEY_RIGHTALT => Some(Modifier::Alt),
        KeyCode::KEY_LEFTSHIFT | KeyCode::KEY_RIGHTSHIFT => Some(Modifier::Shift),
        KeyCode::KEY_LEFTMETA | KeyCode::KEY_RIGHTMETA => Some(Modifier::Super),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn mapping_is_unique_and_reversible() {
        let codes: HashSet<_> = Key::ALL.iter().map(|&k| to_evdev(k)).collect();
        assert_eq!(codes.len(), Key::ALL.len());
        for &key in Key::ALL {
            assert_eq!(from_evdev(to_evdev(key)), Some(key));
        }
    }

    #[test]
    fn recognises_modifiers() {
        assert_eq!(modifier_of(KeyCode::KEY_RIGHTALT), Some(Modifier::Alt));
        assert_eq!(modifier_of(KeyCode::KEY_A), None);
    }

    #[test]
    fn classifies_codes() {
        let km = EvdevKeymap;
        assert_eq!(km.classify(KeyCode::KEY_A.code()), KeyClass::Key(Key::A));
        assert_eq!(km.classify(KeyCode::KEY_RIGHTMETA.code()), KeyClass::Modifier(Modifier::Super));
        assert_eq!(km.classify(KeyCode::KEY_CAPSLOCK.code()), KeyClass::Other);
        assert_eq!(km.code(Key::Backspace), KeyCode::KEY_BACKSPACE.code());
    }
}
