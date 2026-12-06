//! OS integration used by the keywiz agent.
//!
//! The agent talks to the OS only through the traits below, so its logic can be
//! tested with fakes and the Linux/Windows backends can be swapped.

pub mod clipboard;
#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(windows)]
pub mod windows;

use std::path::PathBuf;

use keywiz_core::{Hotkey, LayoutTable};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("not supported on this platform yet: {0}")]
    Unsupported(&'static str),
    #[error("input service protocol error: {0}")]
    Protocol(String),
    #[error("input service rejected the request: {0}")]
    Rejected(String),
    #[error("clipboard error: {0}")]
    Clipboard(String),
    #[error("unknown keyboard layout \"{0}\"")]
    UnknownLayout(String),
    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// A hotkey press reported by the input backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HotkeyEvent {
    /// Index into the list passed to [`InputBridge::set_hotkeys`].
    pub index: usize,
    /// Keys in the "last word" buffer at the time of the press.
    pub last_word_len: usize,
}

/// Global hotkey capture and synthetic key output.
///
/// Linux: a client of the root `keywiz-inputd` service. Windows: an in-process
/// low-level keyboard hook plus `SendInput`.
pub trait InputBridge {
    fn set_hotkeys(&mut self, hotkeys: &[Hotkey]) -> Result<()>;
    /// Block until the next hotkey press.
    fn next_event(&mut self) -> Result<HotkeyEvent>;
    fn chord(&mut self, hotkey: Hotkey) -> Result<()>;
    /// Hold the modifiers of `hotkey` and tap its key `presses` times.
    fn cycle_chord(&mut self, hotkey: Hotkey, presses: u8) -> Result<()>;
    fn retype_last_word(&mut self) -> Result<()>;
}

pub trait Clipboard {
    /// `None` if the clipboard holds no text.
    fn get_text(&mut self) -> Result<Option<String>>;
    fn set_text(&mut self, text: &str) -> Result<()>;
    /// Snapshot the content (whatever kind it is) so it can be put back.
    fn save(&mut self) -> Result<ClipboardContent>;
    fn restore(&mut self, content: &ClipboardContent) -> Result<()>;
}

/// Clipboard content kept while keywiz borrows the clipboard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipboardContent {
    Empty,
    Text(String),
    /// Rich text, with its plain-text alternative.
    Html {
        html: String,
        alt_text: Option<String>,
    },
    /// RGBA pixels.
    Image {
        width: usize,
        height: usize,
        rgba: Vec<u8>,
    },
    /// Copied files (e.g. from the file manager).
    Files(Vec<PathBuf>),
}

/// Query and change the active keyboard layout.
pub trait LayoutSwitcher {
    /// Configured layouts, e.g. `["us", "de", "ru"]`.
    fn layouts(&self) -> Result<Vec<String>>;
    fn current(&self) -> Result<String>;
    /// Some backends switch by sending the system shortcut, hence `input`.
    fn activate(&mut self, layout: &str, input: &mut dyn InputBridge) -> Result<()>;
}

/// Build character tables for named layouts.
pub trait LayoutTables {
    fn table(&self, layout: &str) -> Result<LayoutTable>;
}
