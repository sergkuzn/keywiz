//! The input service's key handling as a pure state machine: modifier
//! tracking, hotkey matching and swallowing, the last-word buffer, and the key
//! sequences for [`EmitCommand`]s.
//!
//! The service feeds every physical key event to [`Engine::on_input`] and
//! writes the returned [`Output::Key`] events to its virtual keyboard. Key codes
//! are platform codes (evdev on Linux); a [`Keymap`] gives them meaning.
//!
//! Modifier handling:
//! - Modifiers are forwarded as they are pressed, so the app sees Alt held
//!   while the user holds it.
//! - When a hotkey matches, a harmless "guard" key is tapped, so that releasing
//!   the modifiers later is not a lone tap (Alt alone opens menus, Super alone
//!   the GNOME overview).
//! - Before emitting a chord, held modifiers are released on the virtual
//!   keyboard (otherwise `Alt` + emitted `Ctrl+V` = `Ctrl+Alt+V`). They are
//!   pressed again just before the next forwarded key, and their physical
//!   release is swallowed if they are not down on the virtual keyboard.

use std::collections::{BTreeMap, BTreeSet};

use crate::ipc::EmitCommand;
use crate::key::{Hotkey, Key, Modifiers};
use crate::word_buffer::{TypedKey, WordBuffer};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Modifier {
    Ctrl,
    Alt,
    Shift,
    Super,
}

impl Modifier {
    #[must_use]
    pub const fn mask(self) -> Modifiers {
        match self {
            Modifier::Ctrl => Modifiers::CTRL,
            Modifier::Alt => Modifiers::ALT,
            Modifier::Shift => Modifiers::SHIFT,
            Modifier::Super => Modifiers::SUPER,
        }
    }

    /// The modifiers set in `m`, in the order they are pressed.
    fn in_mask(m: Modifiers) -> impl Iterator<Item = Modifier> {
        [(m.ctrl, Modifier::Ctrl), (m.alt, Modifier::Alt), (m.shift, Modifier::Shift)]
            .into_iter()
            .chain([(m.super_, Modifier::Super)])
            .filter_map(|(on, m)| on.then_some(m))
    }
}

/// What a platform key code is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyClass {
    Modifier(Modifier),
    Key(Key),
    /// Anything else (`CapsLock`, numpad, media keys, ...): forwarded, never a hotkey.
    Other,
}

/// Mapping between platform key codes and keywiz keys.
pub trait Keymap {
    fn classify(&self, code: u16) -> KeyClass;
    fn code(&self, key: Key) -> u16;
    /// Code used when emitting a modifier (the left one).
    fn modifier_code(&self, modifier: Modifier) -> u16;
    /// A key that apps ignore, tapped to "use up" held modifiers (e.g. F24).
    fn guard_code(&self) -> u16;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyState {
    Up,
    Down,
    Repeat,
}

impl KeyState {
    /// From an evdev-style value: 0 = up, 1 = down, 2 = autorepeat.
    #[must_use]
    pub fn from_value(value: i32) -> Option<Self> {
        match value {
            0 => Some(Self::Up),
            1 => Some(Self::Down),
            2 => Some(Self::Repeat),
            _ => None,
        }
    }

    #[must_use]
    pub fn value(self) -> i32 {
        match self {
            Self::Up => 0,
            Self::Down => 1,
            Self::Repeat => 2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyEvent {
    pub code: u16,
    pub state: KeyState,
}

impl KeyEvent {
    #[must_use]
    pub const fn down(code: u16) -> Self {
        Self { code, state: KeyState::Down }
    }

    #[must_use]
    pub const fn up(code: u16) -> Self {
        Self { code, state: KeyState::Up }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Output {
    /// Write this event to the virtual keyboard.
    Key(KeyEvent),
    /// A registered hotkey was pressed (its key is swallowed).
    Hotkey { index: usize, last_word_len: usize },
    /// The panic combo `Ctrl+Alt+Shift+Esc`: release everything and exit.
    Panic,
}

pub struct Engine<K> {
    keymap: K,
    /// Forward physical keys (the keyboards are grabbed). Off in observe-only mode.
    forward: bool,
    hotkeys: Vec<Hotkey>,
    /// Physically held modifier keys.
    held_mods: BTreeMap<u16, Modifier>,
    /// Keys currently down on the virtual keyboard.
    virtual_down: BTreeSet<u16>,
    /// Keys whose press was a hotkey: their repeats and release are swallowed.
    swallowed: BTreeSet<u16>,
    word: WordBuffer,
}

impl<K: Keymap> Engine<K> {
    #[must_use]
    pub fn new(keymap: K, forward: bool) -> Self {
        Self {
            keymap,
            forward,
            hotkeys: Vec::new(),
            held_mods: BTreeMap::new(),
            virtual_down: BTreeSet::new(),
            swallowed: BTreeSet::new(),
            word: WordBuffer::default(),
        }
    }

    pub fn set_hotkeys(&mut self, hotkeys: Vec<Hotkey>) {
        self.hotkeys = hotkeys;
    }

    #[must_use]
    pub fn last_word_len(&self) -> usize {
        self.word.len()
    }

    /// The caret may have moved (mouse click, focus change): forget the word.
    pub fn clear_word(&mut self) {
        self.word.clear();
    }

    /// Modifiers that are physically held.
    #[must_use]
    pub fn modifiers(&self) -> Modifiers {
        self.held_mods.values().fold(Modifiers::NONE, |acc, m| acc.union(m.mask()))
    }

    /// Handle one physical key event.
    pub fn on_input(&mut self, ev: KeyEvent) -> Vec<Output> {
        let mut out = Vec::new();
        match self.keymap.classify(ev.code) {
            KeyClass::Modifier(m) => {
                match ev.state {
                    KeyState::Down => {
                        self.held_mods.insert(ev.code, m);
                    }
                    KeyState::Up => {
                        self.held_mods.remove(&ev.code);
                    }
                    KeyState::Repeat => {}
                }
                // A modifier released for an emitted chord stays released until needed.
                if ev.state == KeyState::Down || self.virtual_down.contains(&ev.code) {
                    self.forward(&mut out, ev);
                }
            }
            class => self.on_key(&mut out, ev, class),
        }
        out
    }

    fn on_key(&mut self, out: &mut Vec<Output>, ev: KeyEvent, class: KeyClass) {
        let mods = self.modifiers();
        match ev.state {
            KeyState::Down => {
                if class == KeyClass::Key(Key::Escape) && mods.ctrl && mods.alt && mods.shift {
                    out.push(Output::Panic);
                    return;
                }
                let matched = match class {
                    KeyClass::Key(key) => {
                        self.hotkeys.iter().position(|h| h.key == key && h.modifiers == mods)
                    }
                    _ => None,
                };
                if let Some(index) = matched {
                    self.swallowed.insert(ev.code);
                    if self.forward && !self.held_mods.is_empty() {
                        let guard = self.keymap.guard_code();
                        self.emit_tap(out, guard);
                    }
                    out.push(Output::Hotkey { index, last_word_len: self.word.len() });
                    return;
                }
                self.track_word(class, mods, ev.code);
                self.restore_modifiers(out);
                self.forward(out, ev);
            }
            KeyState::Repeat => {
                if self.virtual_down.contains(&ev.code) {
                    self.track_word(class, mods, ev.code);
                    self.forward(out, ev);
                }
            }
            KeyState::Up => {
                if !self.swallowed.remove(&ev.code) && self.virtual_down.contains(&ev.code) {
                    self.forward(out, ev);
                }
            }
        }
    }

    /// Letters and punctuation extend the word; Backspace shortens it; anything
    /// else (space, Enter, arrows, shortcuts) ends it.
    fn track_word(&mut self, class: KeyClass, mods: Modifiers, code: u16) {
        let shortcut = mods.ctrl || mods.alt || mods.super_;
        match class {
            KeyClass::Key(Key::Backspace) if !shortcut => self.word.backspace(),
            KeyClass::Key(k) if !shortcut && k.is_word_char() => {
                self.word.push(TypedKey { code, shift: mods.shift });
            }
            _ => self.word.clear(),
        }
    }

    /// Press held modifiers that were released for an emitted chord.
    fn restore_modifiers(&mut self, out: &mut Vec<Output>) {
        let missing: Vec<u16> =
            self.held_mods.keys().filter(|c| !self.virtual_down.contains(c)).copied().collect();
        for code in missing {
            self.forward(out, KeyEvent::down(code));
        }
    }

    fn forward(&mut self, out: &mut Vec<Output>, ev: KeyEvent) {
        if self.forward {
            self.write(out, ev);
        }
    }

    fn write(&mut self, out: &mut Vec<Output>, ev: KeyEvent) {
        match ev.state {
            KeyState::Down => {
                self.virtual_down.insert(ev.code);
            }
            KeyState::Up => {
                self.virtual_down.remove(&ev.code);
            }
            KeyState::Repeat => {}
        }
        out.push(Output::Key(ev));
    }

    fn emit_tap(&mut self, out: &mut Vec<Output>, code: u16) {
        self.write(out, KeyEvent::down(code));
        self.write(out, KeyEvent::up(code));
    }

    /// Key events for an [`EmitCommand`], to be written with a short gap between them.
    pub fn emit(&mut self, command: &EmitCommand) -> Vec<Output> {
        let mut out = Vec::new();
        let held: Vec<u16> =
            self.held_mods.keys().filter(|c| self.virtual_down.contains(c)).copied().collect();
        for code in held {
            self.write(&mut out, KeyEvent::up(code));
        }
        match *command {
            EmitCommand::Chord { hotkey } => self.emit_chord(&mut out, hotkey, 1),
            EmitCommand::CycleChord { hotkey, presses } => {
                self.emit_chord(&mut out, hotkey, presses);
            }
            EmitCommand::RetypeLastWord => {
                let backspace = self.keymap.code(Key::Backspace);
                let shift = self.keymap.modifier_code(Modifier::Shift);
                for _ in 0..self.word.len() {
                    self.emit_tap(&mut out, backspace);
                }
                for key in self.word.keys().to_vec() {
                    if key.shift {
                        self.write(&mut out, KeyEvent::down(shift));
                    }
                    self.emit_tap(&mut out, key.code);
                    if key.shift {
                        self.write(&mut out, KeyEvent::up(shift));
                    }
                }
            }
        }
        out
    }

    fn emit_chord(&mut self, out: &mut Vec<Output>, hotkey: Hotkey, presses: u8) {
        let mods: Vec<u16> =
            Modifier::in_mask(hotkey.modifiers).map(|m| self.keymap.modifier_code(m)).collect();
        for &code in &mods {
            self.write(out, KeyEvent::down(code));
        }
        let key = self.keymap.code(hotkey.key);
        for _ in 0..presses {
            self.emit_tap(out, key);
        }
        for &code in mods.iter().rev() {
            self.write(out, KeyEvent::up(code));
        }
    }

    /// Key-up for everything still down on the virtual keyboard (on shutdown).
    pub fn release_all(&mut self) -> Vec<Output> {
        let mut out = Vec::new();
        for code in std::mem::take(&mut self.virtual_down) {
            out.push(Output::Key(KeyEvent::up(code)));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Codes: keys are `100 + index in Key::ALL`; modifiers 1..=4, right Alt 5;
    /// guard 99; `CapsLock` (Other) 50.
    struct TestKeymap;

    const CTRL: u16 = 1;
    const ALT: u16 = 2;
    const SHIFT: u16 = 3;
    const SUPER: u16 = 4;
    const RIGHT_ALT: u16 = 5;
    const GUARD: u16 = 99;
    const CAPS: u16 = 50;

    impl Keymap for TestKeymap {
        fn classify(&self, code: u16) -> KeyClass {
            match code {
                CTRL => KeyClass::Modifier(Modifier::Ctrl),
                ALT | RIGHT_ALT => KeyClass::Modifier(Modifier::Alt),
                SHIFT => KeyClass::Modifier(Modifier::Shift),
                SUPER => KeyClass::Modifier(Modifier::Super),
                c if c >= 100 => Key::ALL
                    .get(usize::from(c - 100))
                    .map_or(KeyClass::Other, |&k| KeyClass::Key(k)),
                _ => KeyClass::Other,
            }
        }
        fn code(&self, key: Key) -> u16 {
            100 + u16::try_from(Key::ALL.iter().position(|&k| k == key).unwrap()).unwrap()
        }
        fn modifier_code(&self, modifier: Modifier) -> u16 {
            match modifier {
                Modifier::Ctrl => CTRL,
                Modifier::Alt => ALT,
                Modifier::Shift => SHIFT,
                Modifier::Super => SUPER,
            }
        }
        fn guard_code(&self) -> u16 {
            GUARD
        }
    }

    fn code(key: Key) -> u16 {
        TestKeymap.code(key)
    }

    fn engine(hotkeys: &[&str]) -> Engine<TestKeymap> {
        let mut engine = Engine::new(TestKeymap, true);
        engine.set_hotkeys(hotkeys.iter().map(|h| h.parse().unwrap()).collect());
        engine
    }

    /// Feed `(code, down)` pairs, collect all outputs.
    fn feed(engine: &mut Engine<TestKeymap>, events: &[(u16, bool)]) -> Vec<Output> {
        events
            .iter()
            .flat_map(|&(c, down)| {
                engine.on_input(if down { KeyEvent::down(c) } else { KeyEvent::up(c) })
            })
            .collect()
    }

    fn type_key(engine: &mut Engine<TestKeymap>, key: Key) {
        feed(engine, &[(code(key), true), (code(key), false)]);
    }

    fn k(code: u16, down: bool) -> Output {
        Output::Key(if down { KeyEvent::down(code) } else { KeyEvent::up(code) })
    }

    #[test]
    fn forwards_ordinary_typing_unchanged() {
        let mut e = engine(&["Alt+a"]);
        let a = code(Key::A);
        let out = feed(&mut e, &[(SHIFT, true), (a, true), (a, false), (SHIFT, false)]);
        assert_eq!(out, [k(SHIFT, true), k(a, true), k(a, false), k(SHIFT, false)]);
    }

    #[test]
    fn swallows_hotkey_press_repeat_and_release() {
        let mut e = engine(&["Alt+a", "Alt+Shift+a"]);
        let a = code(Key::A);
        let mut out = feed(&mut e, &[(ALT, true), (a, true)]);
        out.extend(e.on_input(KeyEvent { code: a, state: KeyState::Repeat }));
        out.extend(feed(&mut e, &[(a, false), (ALT, false)]));
        assert_eq!(
            out,
            [
                k(ALT, true),
                k(GUARD, true),
                k(GUARD, false),
                Output::Hotkey { index: 0, last_word_len: 0 },
                k(ALT, false),
            ]
        );
    }

    #[test]
    fn modifiers_must_match_exactly() {
        let mut e = engine(&["Alt+a", "Alt+Shift+a"]);
        let a = code(Key::A);
        let out = feed(&mut e, &[(RIGHT_ALT, true), (SHIFT, true), (a, true)]);
        assert!(out.contains(&Output::Hotkey { index: 1, last_word_len: 0 }));
        let out = feed(&mut e, &[(a, false), (SHIFT, false), (RIGHT_ALT, false)]);
        assert_eq!(out, [k(SHIFT, false), k(RIGHT_ALT, false)]);

        let out = feed(&mut e, &[(CTRL, true), (ALT, true), (a, true)]);
        assert!(out.iter().all(|o| matches!(o, Output::Key(_))), "Ctrl+Alt+a is not bound");
    }

    #[test]
    fn left_and_right_modifiers_are_tracked_separately() {
        let mut e = engine(&["Alt+a"]);
        let a = code(Key::A);
        feed(&mut e, &[(ALT, true), (RIGHT_ALT, true), (ALT, false)]);
        assert_eq!(e.modifiers(), Modifiers::ALT, "right Alt still held");
        assert!(
            feed(&mut e, &[(a, true)]).contains(&Output::Hotkey { index: 0, last_word_len: 0 })
        );
    }

    #[test]
    fn hotkey_without_modifiers_needs_no_guard() {
        let mut e = engine(&["End"]);
        let end = code(Key::End);
        assert_eq!(
            feed(&mut e, &[(end, true), (end, false)]),
            [Output::Hotkey { index: 0, last_word_len: 0 }]
        );
    }

    #[test]
    fn panic_combo() {
        let mut e = engine(&[]);
        let out =
            feed(&mut e, &[(CTRL, true), (ALT, true), (SHIFT, true), (code(Key::Escape), true)]);
        assert_eq!(out.last(), Some(&Output::Panic));
    }

    #[test]
    fn tracks_the_last_word() {
        let mut e = engine(&["Alt+End"]);
        for key in [Key::H, Key::E, Key::Space, Key::G, Key::H, Key::X, Key::Backspace] {
            type_key(&mut e, key);
        }
        feed(&mut e, &[(SHIFT, true)]);
        type_key(&mut e, Key::B);
        feed(&mut e, &[(SHIFT, false)]);
        type_key(&mut e, Key::Comma);
        assert_eq!(
            e.word.keys(),
            [
                TypedKey { code: code(Key::G), shift: false },
                TypedKey { code: code(Key::H), shift: false },
                TypedKey { code: code(Key::B), shift: true },
                TypedKey { code: code(Key::Comma), shift: false },
            ]
        );
        let end = code(Key::End);
        let out = feed(&mut e, &[(ALT, true), (end, true)]);
        assert_eq!(out.last(), Some(&Output::Hotkey { index: 0, last_word_len: 4 }));
    }

    #[test]
    fn shortcuts_and_navigation_end_the_word() {
        for keys in [
            vec![(CTRL, true), (code(Key::V), true)],
            vec![(code(Key::Left), true)],
            vec![(code(Key::Enter), true)],
            vec![(CAPS, true)],
        ] {
            let mut e = engine(&[]);
            type_key(&mut e, Key::Q);
            feed(&mut e, &keys);
            assert_eq!(e.last_word_len(), 0, "{keys:?}");
        }
        let mut e = engine(&[]);
        type_key(&mut e, Key::Q);
        e.clear_word();
        assert_eq!(e.last_word_len(), 0);
    }

    #[test]
    fn hotkey_does_not_change_the_word() {
        let mut e = engine(&["Alt+a"]);
        type_key(&mut e, Key::Q);
        feed(&mut e, &[(ALT, true), (code(Key::A), true), (code(Key::A), false), (ALT, false)]);
        assert_eq!(e.last_word_len(), 1);
    }

    #[test]
    fn emitted_chord_releases_held_modifiers_and_restores_them_lazily() {
        let mut e = engine(&["Alt+Shift+a"]);
        let (a, v, tab) = (code(Key::A), code(Key::V), code(Key::Tab));
        feed(&mut e, &[(ALT, true), (SHIFT, true), (a, true)]);

        let out = e.emit(&EmitCommand::Chord { hotkey: "Ctrl+v".parse().unwrap() });
        assert_eq!(
            out,
            [
                k(ALT, false),
                k(SHIFT, false),
                k(CTRL, true),
                k(v, true),
                k(v, false),
                k(CTRL, false)
            ]
        );
        // Shift released physically: already up on the virtual keyboard, so swallowed.
        assert_eq!(feed(&mut e, &[(a, false), (SHIFT, false)]), []);
        // Alt still held and Tab pressed: Alt goes down again first.
        assert_eq!(feed(&mut e, &[(tab, true)]), [k(ALT, true), k(tab, true)]);
        assert_eq!(feed(&mut e, &[(tab, false), (ALT, false)]), [k(tab, false), k(ALT, false)]);
    }

    #[test]
    fn cycle_chord_holds_modifiers() {
        let mut e = engine(&[]);
        let space = code(Key::Space);
        let out =
            e.emit(&EmitCommand::CycleChord { hotkey: "Super+Space".parse().unwrap(), presses: 2 });
        assert_eq!(
            out,
            [
                k(SUPER, true),
                k(space, true),
                k(space, false),
                k(space, true),
                k(space, false),
                k(SUPER, false)
            ]
        );
    }

    #[test]
    fn retypes_last_word_with_shift() {
        let mut e = engine(&["Alt+End"]);
        let (g, h, bs) = (code(Key::G), code(Key::H), code(Key::Backspace));
        feed(
            &mut e,
            &[(SHIFT, true), (g, true), (g, false), (SHIFT, false), (h, true), (h, false)],
        );
        feed(&mut e, &[(ALT, true), (code(Key::End), true)]);
        let out = e.emit(&EmitCommand::RetypeLastWord);
        assert_eq!(
            out,
            [
                k(ALT, false),
                k(bs, true),
                k(bs, false),
                k(bs, true),
                k(bs, false),
                k(SHIFT, true),
                k(g, true),
                k(g, false),
                k(SHIFT, false),
                k(h, true),
                k(h, false),
            ]
        );
        assert_eq!(e.last_word_len(), 2, "the same keys are typed again");
    }

    #[test]
    fn observe_mode_forwards_nothing_but_reports_hotkeys() {
        let mut e = Engine::new(TestKeymap, false);
        e.set_hotkeys(vec!["Alt+a".parse().unwrap()]);
        let a = code(Key::A);
        let out =
            feed(&mut e, &[(code(Key::Q), true), (ALT, true), (a, true), (a, false), (ALT, false)]);
        assert_eq!(out, [Output::Hotkey { index: 0, last_word_len: 1 }]);
        let chord = e.emit(&EmitCommand::Chord { hotkey: "Ctrl+v".parse().unwrap() });
        assert_eq!(chord.len(), 4, "emits still go out: {chord:?}");
    }

    #[test]
    fn release_all_lifts_every_virtual_key() {
        let mut e = engine(&[]);
        feed(&mut e, &[(CTRL, true), (code(Key::Q), true)]);
        let mut out = e.release_all();
        out.sort_by_key(|o| match o {
            Output::Key(ev) => ev.code,
            _ => 0,
        });
        assert_eq!(out, [k(CTRL, false), k(code(Key::Q), false)]);
        assert_eq!(e.release_all(), []);
    }
}
