//! Windows backend (Phase 6). Planned APIs:
//! - hotkeys: `SetWindowsHookExW(WH_KEYBOARD_LL)` in-process, no service needed;
//! - output: `SendInput` (`KEYEVENTF_UNICODE` types any character directly);
//! - layouts: `GetKeyboardLayoutList` / `ActivateKeyboardLayout` /
//!   `WM_INPUTLANGCHANGEREQUEST`; tables via `ToUnicodeEx`.

use keywiz_core::{Hotkey, LayoutTable};

use crate::{Error, HotkeyEvent, InputBridge, LayoutSwitcher, LayoutTables, Result};

const TODO: Error = Error::Unsupported("Windows backend is not implemented yet");

#[derive(Debug, Default)]
pub struct HookInputBridge;

impl InputBridge for HookInputBridge {
    fn set_hotkeys(&mut self, _hotkeys: &[Hotkey]) -> Result<()> {
        Err(TODO)
    }
    fn next_event(&mut self) -> Result<HotkeyEvent> {
        Err(TODO)
    }
    fn chord(&mut self, _hotkey: Hotkey) -> Result<()> {
        Err(TODO)
    }
    fn cycle_chord(&mut self, _hotkey: Hotkey, _presses: u8) -> Result<()> {
        Err(TODO)
    }
    fn retype_last_word(&mut self) -> Result<()> {
        Err(TODO)
    }
}

#[derive(Debug, Default)]
pub struct WinLayoutSwitcher;

impl LayoutSwitcher for WinLayoutSwitcher {
    fn layouts(&self) -> Result<Vec<String>> {
        Err(TODO)
    }
    fn current(&self) -> Result<String> {
        Err(TODO)
    }
    fn activate(&mut self, _layout: &str, _input: &mut dyn InputBridge) -> Result<()> {
        Err(TODO)
    }
}

#[derive(Debug, Default)]
pub struct WinLayoutTables;

impl LayoutTables for WinLayoutTables {
    fn table(&self, _layout: &str) -> Result<LayoutTable> {
        Err(TODO)
    }
}
