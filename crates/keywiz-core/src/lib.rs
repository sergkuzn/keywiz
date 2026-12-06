//! Platform-independent core of keywiz.
//!
//! Everything here is pure logic with no OS access, so it is where most of the
//! unit and property tests live.

pub mod case;
pub mod config;
pub mod convert;
pub mod engine;
pub mod ipc;
pub mod key;
pub mod word_buffer;

pub use config::{Action, Binding, Config, ConfigError};
pub use convert::{KeyPos, LayoutTable};
pub use key::{Hotkey, Key, Modifiers};
