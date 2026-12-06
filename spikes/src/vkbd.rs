//! Minimal uinput virtual keyboard for sending chords.

use std::thread::sleep;
use std::time::Duration;

use anyhow::{Context, bail};
use evdev::uinput::VirtualDevice;
use evdev::{AttributeSet, EventType, InputEvent, KeyCode};

pub const NAME: &str = "keywiz spike keyboard";

/// Gap between synthetic key events, so apps see distinct presses.
const KEY_GAP: Duration = Duration::from_millis(8);

pub struct VirtualKeyboard {
    dev: VirtualDevice,
}

impl VirtualKeyboard {
    /// All ordinary keyboard keys (no mouse/joystick buttons, so libinput treats it as a keyboard).
    pub fn new() -> anyhow::Result<Self> {
        let keys: AttributeSet<KeyCode> = (1..0x100).map(KeyCode::new).collect();
        Self::with_keys(&keys)
    }

    pub fn with_keys(keys: &AttributeSet<KeyCode>) -> anyhow::Result<Self> {
        let dev = VirtualDevice::builder()
            .context("open /dev/uinput (root, or `sudo setfacl -m u:$USER:rw /dev/uinput`)")?
            .name(NAME)
            .with_keys(keys)?
            .build()?;
        // The compositor needs a moment to pick up a new input device.
        sleep(Duration::from_millis(500));
        Ok(Self { dev })
    }

    pub fn emit(&mut self, events: &[InputEvent]) -> anyhow::Result<()> {
        // `emit` appends SYN_REPORT.
        self.dev.emit(events)?;
        Ok(())
    }

    pub fn key(&mut self, code: KeyCode, down: bool) -> anyhow::Result<()> {
        self.emit(&[InputEvent::new(EventType::KEY.0, code.0, i32::from(down))])?;
        sleep(KEY_GAP);
        Ok(())
    }

    /// Press all keys in order, release in reverse.
    pub fn chord(&mut self, keys: &[KeyCode]) -> anyhow::Result<()> {
        for &k in keys {
            self.key(k, true)?;
        }
        for &k in keys.iter().rev() {
            self.key(k, false)?;
        }
        Ok(())
    }

    /// Hold `modifiers`, tap `key` `taps` times with `gap` between taps, release.
    pub fn cycle(
        &mut self,
        modifiers: &[KeyCode],
        key: KeyCode,
        taps: usize,
        gap: Duration,
    ) -> anyhow::Result<()> {
        for &m in modifiers {
            self.key(m, true)?;
        }
        for i in 0..taps {
            if i > 0 {
                sleep(gap);
            }
            self.key(key, true)?;
            self.key(key, false)?;
        }
        for &m in modifiers.iter().rev() {
            self.key(m, false)?;
        }
        Ok(())
    }
}

/// `ctrl+shift+v` → `[KEY_LEFTCTRL, KEY_LEFTSHIFT, KEY_V]`.
pub fn parse_combo(combo: &str) -> anyhow::Result<Vec<KeyCode>> {
    combo
        .split('+')
        .map(|part| {
            let name = match part.trim().to_ascii_lowercase().as_str() {
                "ctrl" | "control" => "KEY_LEFTCTRL".to_owned(),
                "shift" => "KEY_LEFTSHIFT".to_owned(),
                "alt" => "KEY_LEFTALT".to_owned(),
                "super" | "meta" | "win" => "KEY_LEFTMETA".to_owned(),
                "" => bail!("empty key in {combo:?}"),
                other => format!("KEY_{}", other.to_ascii_uppercase()),
            };
            name.parse::<KeyCode>().map_err(|_| anyhow::anyhow!("unknown key {name}"))
        })
        .collect()
}
