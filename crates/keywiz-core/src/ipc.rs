//! Protocol between the user agent (`keywiz run`) and the root input service
//! (`keywiz-inputd`): newline-delimited JSON over a Unix socket.
//!
//! Security rules enforced by the service (see `PLAN.md`):
//! - only the configured user may connect (`SO_PEERCRED`);
//! - only capture-safe hotkeys may be registered ([`Hotkey::is_capture_safe`]);
//! - `Emit` is accepted only shortly after a hotkey press, so a client cannot
//!   type on its own.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::key::Hotkey;

pub const PROTOCOL_VERSION: u32 = 1;
pub const DEFAULT_SOCKET_PATH: &str = "/run/keywiz/inputd.sock";

/// Agent -> service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    Hello {
        version: u32,
    },
    /// Replace all registered hotkeys. Indexes are reported in [`Event::HotkeyPressed`].
    SetHotkeys {
        hotkeys: Vec<Hotkey>,
    },
    Emit {
        command: EmitCommand,
    },
}

/// Keystrokes the service sends through its virtual keyboard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EmitCommand {
    /// Press and release a combination, e.g. Ctrl+C or Ctrl+V.
    Chord { hotkey: Hotkey },
    /// Hold the modifiers and tap the key `presses` times (GNOME Super+Space switcher).
    CycleChord { hotkey: Hotkey, presses: u8 },
    /// Backspace over the last typed word and retype the same keys.
    RetypeLastWord,
}

/// Service -> agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    Ready { version: u32 },
    HotkeyPressed { index: usize, last_word_len: usize },
    Done,
    Rejected { reason: String },
}

/// Serialize one message as a JSON line (with trailing `\n`).
pub fn encode<T: Serialize>(msg: &T) -> serde_json::Result<String> {
    let mut line = serde_json::to_string(msg)?;
    line.push('\n');
    Ok(line)
}

pub fn decode<T: DeserializeOwned>(line: &str) -> serde_json::Result<T> {
    serde_json::from_str(line.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_round_trip() {
        let msgs = [
            Request::Hello { version: PROTOCOL_VERSION },
            Request::SetHotkeys { hotkeys: vec!["Alt+a".parse().unwrap()] },
            Request::Emit {
                command: EmitCommand::CycleChord {
                    hotkey: "Super+Space".parse().unwrap(),
                    presses: 2,
                },
            },
            Request::Emit { command: EmitCommand::RetypeLastWord },
        ];
        for msg in msgs {
            let line = encode(&msg).unwrap();
            assert!(line.ends_with('\n') && !line[..line.len() - 1].contains('\n'));
            assert_eq!(decode::<Request>(&line).unwrap(), msg);
        }
    }

    #[test]
    fn wire_format_is_readable() {
        let line = encode(&Event::HotkeyPressed { index: 3, last_word_len: 5 }).unwrap();
        assert_eq!(line, "{\"type\":\"hotkey_pressed\",\"index\":3,\"last_word_len\":5}\n");
    }

    #[test]
    fn rejects_invalid_hotkeys_on_the_wire() {
        assert!(decode::<Request>(r#"{"type":"set_hotkeys","hotkeys":["Hyper+a"]}"#).is_err());
    }
}
