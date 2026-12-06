//! Turns hotkey presses into actions. OS access goes through the
//! `keywiz_platform` traits, so the logic is tested with fakes below.

use std::collections::HashMap;
use std::thread::sleep;
use std::time::{Duration, Instant};

use keywiz_core::case::invert_case;
use keywiz_core::config::{General, InsertMethod};
use keywiz_core::convert::{convert_auto, next_index};
use keywiz_core::{Action, Binding, Config, Hotkey, Key, LayoutTable, Modifiers};
use keywiz_platform::{
    Clipboard, Error, HotkeyEvent, InputBridge, LayoutSwitcher, LayoutTables, Result,
};

const CTRL_SHIFT: Modifiers = Modifiers::CTRL.union(Modifiers::SHIFT);
/// Start of GTK/IBus Unicode entry; the hex code and Space follow.
const UNICODE_ENTRY: Hotkey = Hotkey::new(CTRL_SHIFT, Key::U);
const SPACE: Hotkey = Hotkey::new(Modifiers::NONE, Key::Space);
/// Put on the clipboard before copying: still there afterwards = nothing selected.
const NO_SELECTION: &str = "\u{2063}keywiz:no-selection\u{2063}";

/// Copy and paste shortcuts of the focused app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ClipboardKeys {
    copy: Hotkey,
    paste: Hotkey,
}

impl ClipboardKeys {
    const DEFAULT: Self = Self {
        copy: Hotkey::new(Modifiers::CTRL, Key::C),
        paste: Hotkey::new(Modifiers::CTRL, Key::V),
    };
    const TERMINAL: Self =
        Self { copy: Hotkey::new(CTRL_SHIFT, Key::C), paste: Hotkey::new(CTRL_SHIFT, Key::V) };

    fn for_binding(binding: &Binding) -> Self {
        if binding.terminal { Self::TERMINAL } else { Self::DEFAULT }
    }
}

/// Delays that give the focused app time to react to copy / paste.
#[derive(Debug, Clone, Copy)]
pub struct Timings {
    /// How long to wait for the app to put the selection on the clipboard.
    /// Only spent in full when nothing is selected.
    pub copy_timeout: Duration,
    /// How long the app gets to read the clipboard before it is restored.
    pub after_paste: Duration,
}

impl Default for Timings {
    fn default() -> Self {
        Self { copy_timeout: Duration::from_millis(150), after_paste: Duration::from_millis(80) }
    }
}

pub struct Agent {
    general: General,
    bindings: Vec<Binding>,
    input: Box<dyn InputBridge>,
    clipboard: Box<dyn Clipboard>,
    layouts: Box<dyn LayoutSwitcher>,
    tables: Box<dyn LayoutTables>,
    table_cache: HashMap<String, LayoutTable>,
    timings: Timings,
    keys: ClipboardKeys,
}

impl Agent {
    pub fn new(
        config: &Config,
        input: Box<dyn InputBridge>,
        clipboard: Box<dyn Clipboard>,
        layouts: Box<dyn LayoutSwitcher>,
        tables: Box<dyn LayoutTables>,
    ) -> Self {
        Self {
            general: config.general.clone(),
            bindings: config.bindings(),
            input,
            clipboard,
            layouts,
            tables,
            table_cache: HashMap::new(),
            timings: Timings::default(),
            keys: ClipboardKeys::DEFAULT,
        }
    }

    #[cfg(test)]
    fn with_timings(mut self, timings: Timings) -> Self {
        self.timings = timings;
        self
    }

    /// Register hotkeys and handle presses until the input backend fails.
    pub fn run(&mut self) -> Result<()> {
        let hotkeys: Vec<Hotkey> = self.bindings.iter().map(|b| b.hotkey).collect();
        self.input.set_hotkeys(&hotkeys)?;
        tracing::info!(count = hotkeys.len(), "hotkeys registered");
        // TODO(phase 5): reload the config on change (inotify / message from the UI).
        loop {
            let event = self.input.next_event()?;
            if let Err(e) = self.handle(event) {
                tracing::warn!(error = %e, "action failed");
            }
        }
    }

    /// Connect with `connect`, run, and start over whenever the input service
    /// goes away (or is not up yet), waiting `retry` between attempts.
    /// Returns only on a fatal error: the service rejected us (another agent is
    /// connected, bad hotkeys, version mismatch) or setup other than the
    /// connection itself failed.
    // Windows captures hotkeys in-process: there is no service to reconnect to.
    #[cfg_attr(windows, allow(dead_code))]
    pub fn run_reconnecting(mut connect: impl FnMut() -> Result<Self>, retry: Duration) -> Error {
        let mut waiting = false;
        loop {
            match connect() {
                Ok(mut agent) => {
                    tracing::info!("connected to the input service");
                    waiting = false;
                    match agent.run() {
                        Err(e @ Error::Rejected(_)) => return e,
                        Err(e) => {
                            tracing::warn!(error = %e, "lost the input service, reconnecting");
                        }
                        Ok(()) => {}
                    }
                }
                Err(e @ Error::Io(_)) => {
                    // Log once per outage, not every retry.
                    if !waiting {
                        tracing::info!(error = %e, "waiting for the input service");
                        waiting = true;
                    }
                }
                Err(e) => return e,
            }
            sleep(retry);
        }
    }

    pub fn handle(&mut self, event: HotkeyEvent) -> Result<()> {
        let binding = self
            .bindings
            .get(event.index)
            .cloned()
            .ok_or_else(|| Error::Protocol(format!("unknown hotkey index {}", event.index)))?;
        tracing::debug!(hotkey = %binding.hotkey, "hotkey pressed");
        self.keys = ClipboardKeys::for_binding(&binding);
        match binding.action {
            Action::InsertText(text) => self.insert_text(&text),
            Action::InvertCase => self.with_clipboard_restored(|a| match a.copy_selection()? {
                Some(selection) => a.paste(&invert_case(&selection)),
                None => Ok(()),
            }),
            Action::Convert { layouts, switch_layout } => {
                self.convert(&layouts, switch_layout, event.last_word_len)
            }
        }
    }

    fn insert_text(&mut self, text: &str) -> Result<()> {
        match self.general.insert_method {
            InsertMethod::Clipboard => self.with_clipboard_restored(|a| a.paste(text)),
            InsertMethod::UnicodeInput => {
                for c in text.chars() {
                    self.input.chord(UNICODE_ENTRY)?;
                    for key in hex_keys(c) {
                        self.input.chord(Hotkey::new(Modifiers::NONE, key))?;
                    }
                    self.input.chord(SPACE)?;
                }
                Ok(())
            }
        }
    }

    fn convert(
        &mut self,
        layouts: &[String],
        switch_layout: bool,
        last_word_len: usize,
    ) -> Result<()> {
        let converted_to = self.with_clipboard_restored(|a| {
            let Some(selection) = a.copy_selection()? else { return Ok(None) };
            let (text, target) = convert_auto(&selection, &a.load_tables(layouts)?);
            a.paste(&text)?;
            Ok(Some(target))
        })?;

        match converted_to {
            Some(target) => {
                if switch_layout {
                    self.activate(&layouts[target])?;
                }
                Ok(())
            }
            None if self.general.convert_last_word_fallback && last_word_len > 0 => {
                // Retyping the same keys only works after switching, so this always switches.
                let current = self.layouts.current()?;
                let from = layouts.iter().position(|l| *l == current).unwrap_or(layouts.len() - 1);
                self.activate(&layouts[next_index(from, layouts.len())])?;
                self.input.retype_last_word()
            }
            None => Ok(()),
        }
    }

    fn activate(&mut self, layout: &str) -> Result<()> {
        self.layouts.activate(layout, self.input.as_mut())
    }

    fn load_tables(&mut self, layouts: &[String]) -> Result<Vec<&LayoutTable>> {
        for name in layouts {
            if !self.table_cache.contains_key(name) {
                let table = self.tables.table(name)?;
                self.table_cache.insert(name.clone(), table);
            }
        }
        Ok(layouts.iter().map(|name| &self.table_cache[name]).collect())
    }

    /// Run `f`, then put the user's clipboard back, whatever it held.
    fn with_clipboard_restored<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        let saved = self.clipboard.save()?;
        let result = f(self);
        self.clipboard.restore(&saved)?;
        result
    }

    fn copy_selection(&mut self) -> Result<Option<String>> {
        self.clipboard.set_text(NO_SELECTION)?;
        self.input.chord(self.keys.copy)?;
        let deadline = Instant::now() + self.timings.copy_timeout;
        loop {
            match self.clipboard.get_text()? {
                Some(text) if text != NO_SELECTION => {
                    return Ok(Some(text).filter(|t| !t.is_empty()));
                }
                _ if Instant::now() >= deadline => return Ok(None),
                _ => sleep(Duration::from_millis(5)),
            }
        }
    }

    fn paste(&mut self, text: &str) -> Result<()> {
        self.clipboard.set_text(text)?;
        self.input.chord(self.keys.paste)?;
        sleep(self.timings.after_paste);
        Ok(())
    }
}

/// Keys that type the lowercase hex code of `c` (`ä` -> `e`, `4`).
fn hex_keys(c: char) -> Vec<Key> {
    format!("{:x}", u32::from(c))
        .chars()
        .map(|digit| digit.to_string().parse().expect("hex digits are key names"))
        .collect()
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use keywiz_core::KeyPos;
    use keywiz_platform::ClipboardContent;

    use super::*;

    /// A pretend desktop: one focused text field plus the clipboard.
    struct Desktop {
        clipboard: ClipboardContent,
        selection: Option<String>,
        /// The focused app is a terminal (copies/pastes only with Ctrl+Shift).
        terminal: bool,
        pasted: Vec<String>,
        chords: Vec<Hotkey>,
        layout: String,
        retyped: usize,
    }

    type Shared = Rc<RefCell<Desktop>>;

    struct FakeInput(Shared);
    struct FakeClipboard(Shared);
    struct FakeLayouts(Shared);
    struct FakeTables;

    impl InputBridge for FakeInput {
        fn set_hotkeys(&mut self, _: &[Hotkey]) -> Result<()> {
            Ok(())
        }
        fn next_event(&mut self) -> Result<HotkeyEvent> {
            Err(Error::Protocol("input service closed the connection".into()))
        }
        fn chord(&mut self, hotkey: Hotkey) -> Result<()> {
            let mut d = self.0.borrow_mut();
            d.chords.push(hotkey);
            let keys = if d.terminal { ClipboardKeys::TERMINAL } else { ClipboardKeys::DEFAULT };
            if hotkey == keys.copy {
                if let Some(sel) = d.selection.clone() {
                    d.clipboard = ClipboardContent::Text(sel);
                }
            } else if hotkey == keys.paste {
                let text = match &d.clipboard {
                    ClipboardContent::Text(t) => t.clone(),
                    other => panic!("pasting {other:?}"),
                };
                d.pasted.push(text);
            }
            Ok(())
        }
        fn cycle_chord(&mut self, _: Hotkey, _: u8) -> Result<()> {
            unreachable!("FakeLayouts switches directly")
        }
        fn retype_last_word(&mut self) -> Result<()> {
            self.0.borrow_mut().retyped += 1;
            Ok(())
        }
    }

    impl Clipboard for FakeClipboard {
        fn get_text(&mut self) -> Result<Option<String>> {
            Ok(match &self.0.borrow().clipboard {
                ClipboardContent::Text(t) => Some(t.clone()),
                ClipboardContent::Html { alt_text, .. } => alt_text.clone(),
                _ => None,
            })
        }
        fn set_text(&mut self, text: &str) -> Result<()> {
            self.0.borrow_mut().clipboard = ClipboardContent::Text(text.to_owned());
            Ok(())
        }
        fn save(&mut self) -> Result<ClipboardContent> {
            Ok(self.0.borrow().clipboard.clone())
        }
        fn restore(&mut self, content: &ClipboardContent) -> Result<()> {
            self.0.borrow_mut().clipboard = content.clone();
            Ok(())
        }
    }

    impl LayoutSwitcher for FakeLayouts {
        fn layouts(&self) -> Result<Vec<String>> {
            Ok(vec!["us".into(), "ru".into()])
        }
        fn current(&self) -> Result<String> {
            Ok(self.0.borrow().layout.clone())
        }
        fn activate(&mut self, layout: &str, _: &mut dyn InputBridge) -> Result<()> {
            self.0.borrow_mut().layout = layout.to_owned();
            Ok(())
        }
    }

    impl LayoutTables for FakeTables {
        fn table(&self, layout: &str) -> Result<LayoutTable> {
            let chars = match layout {
                "us" => "ghbdtn",
                "ru" => "привет",
                other => return Err(Error::UnknownLayout(other.into())),
            };
            let entries = chars
                .chars()
                .enumerate()
                .map(|(i, c)| (KeyPos { code: u16::try_from(i).unwrap(), level: 0 }, c));
            Ok(LayoutTable::from_entries(layout, entries))
        }
    }

    const CONFIG: &str = r#"
        [[symbol]]
        hotkey = "Alt+a"
        text = "ä"

        [[convert]]
        hotkey = "Alt+End"
        layouts = ["us", "ru"]

        [invert_case]
        hotkey = "Alt+Insert"

        [[convert]]
        hotkey = "Ctrl+Alt+End"
        layouts = ["us", "ru"]
        terminal = true
    "#;
    const SYMBOL: usize = 0;
    const CONVERT: usize = 1;
    const CONVERT_TERMINAL: usize = 2;
    const INVERT: usize = 3;

    fn agent_with(desktop: &Shared, toml: &str) -> Agent {
        Agent::new(
            &Config::from_toml_str(toml).unwrap(),
            Box::new(FakeInput(desktop.clone())),
            Box::new(FakeClipboard(desktop.clone())),
            Box::new(FakeLayouts(desktop.clone())),
            Box::new(FakeTables),
        )
        .with_timings(Timings { copy_timeout: Duration::ZERO, after_paste: Duration::ZERO })
    }

    fn press(agent: &mut Agent, index: usize, last_word_len: usize) {
        agent.handle(HotkeyEvent { index, last_word_len }).unwrap();
    }

    fn desktop(selection: Option<&str>) -> Shared {
        Rc::new(RefCell::new(Desktop {
            clipboard: ClipboardContent::Text("user data".into()),
            selection: selection.map(Into::into),
            terminal: false,
            pasted: Vec::new(),
            chords: Vec::new(),
            layout: "us".into(),
            retyped: 0,
        }))
    }

    fn user_data() -> ClipboardContent {
        ClipboardContent::Text("user data".into())
    }

    #[test]
    fn reconnects_until_rejected() {
        let d = desktop(None);
        let mut attempts = 0;
        let connect = || {
            attempts += 1;
            match attempts {
                // Service not up yet, then up and gone again, then another agent holds it.
                1 => Err(Error::Io(std::io::ErrorKind::NotFound.into())),
                2 => Ok(agent_with(&d, CONFIG)),
                _ => Err(Error::Rejected("another client is connected".into())),
            }
        };
        let error = Agent::run_reconnecting(connect, Duration::ZERO);
        assert!(matches!(error, Error::Rejected(_)), "{error}");
        assert_eq!(attempts, 3);
    }

    #[test]
    fn inserts_symbol_and_restores_clipboard() {
        let d = desktop(None);
        press(&mut agent_with(&d, CONFIG), SYMBOL, 0);
        assert_eq!(d.borrow().pasted, ["ä"]);
        assert_eq!(d.borrow().clipboard, user_data());
    }

    #[test]
    fn restores_non_text_clipboard() {
        let image = ClipboardContent::Image { width: 1, height: 1, rgba: vec![1, 2, 3, 4] };
        let d = desktop(Some("hELLO"));
        d.borrow_mut().clipboard = image.clone();
        press(&mut agent_with(&d, CONFIG), INVERT, 0);
        assert_eq!(d.borrow().pasted, ["Hello"]);
        assert_eq!(d.borrow().clipboard, image);
    }

    #[test]
    fn inserts_symbol_with_unicode_input() {
        let d = desktop(None);
        let toml = format!("[general]\ninsert_method = \"unicode-input\"\n{CONFIG}");
        press(&mut agent_with(&d, &toml), SYMBOL, 0);
        let plain = |k| Hotkey::new(Modifiers::NONE, k);
        // ä = U+00E4
        assert_eq!(d.borrow().chords, [UNICODE_ENTRY, plain(Key::E), plain(Key::Digit4), SPACE]);
        assert_eq!(d.borrow().clipboard, user_data(), "clipboard untouched");
    }

    #[test]
    fn hex_keys_for_any_char() {
        assert_eq!(hex_keys('€'), [Key::Digit2, Key::Digit0, Key::A, Key::C]);
        assert_eq!(hex_keys('🙂').len(), 5);
    }

    #[test]
    fn converts_selection_and_switches_layout() {
        let d = desktop(Some("ghbdtn"));
        press(&mut agent_with(&d, CONFIG), CONVERT, 0);
        assert_eq!(d.borrow().pasted, ["привет"]);
        assert_eq!(d.borrow().layout, "ru");
        assert_eq!(d.borrow().clipboard, user_data());
    }

    #[test]
    fn terminal_bindings_use_ctrl_shift() {
        let d = desktop(Some("ghbdtn"));
        d.borrow_mut().terminal = true;
        let mut agent = agent_with(&d, CONFIG);
        press(&mut agent, CONVERT, 0);
        assert_eq!(d.borrow().pasted, [] as [String; 0], "Ctrl+C does not copy in a terminal");
        press(&mut agent, CONVERT_TERMINAL, 0);
        assert_eq!(d.borrow().pasted, ["привет"]);
        assert!(d.borrow().chords.contains(&ClipboardKeys::TERMINAL.paste));
    }

    #[test]
    fn converts_last_word_without_selection() {
        let d = desktop(None);
        press(&mut agent_with(&d, CONFIG), CONVERT, 6);
        assert_eq!(d.borrow().pasted, [] as [String; 0]);
        assert_eq!(d.borrow().layout, "ru");
        assert_eq!(d.borrow().retyped, 1);
        assert_eq!(d.borrow().clipboard, user_data());
    }

    #[test]
    fn does_nothing_without_selection_or_word() {
        let d = desktop(None);
        press(&mut agent_with(&d, CONFIG), CONVERT, 0);
        press(&mut agent_with(&d, CONFIG), INVERT, 0);
        assert_eq!(d.borrow().pasted, [] as [String; 0]);
        assert_eq!(d.borrow().layout, "us");
    }

    #[test]
    fn inverts_case_of_selection() {
        let d = desktop(Some("hELLO"));
        press(&mut agent_with(&d, CONFIG), INVERT, 0);
        assert_eq!(d.borrow().pasted, ["Hello"]);
    }
}
