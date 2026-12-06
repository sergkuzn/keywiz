//! Discover input devices under `/dev/input` and read them on their own threads.

use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::thread::{self, sleep};
use std::time::{Duration, Instant};

use evdev::{Device, EventType, KeyCode, RelativeAxisCode};
use keywiz_core::engine::{KeyEvent, KeyState};

use super::server::Msg;

/// Name of our own uinput device, which must never be grabbed (feedback loop).
pub const VIRTUAL_DEVICE_NAME: &str = "keywiz virtual keyboard";

/// How long to wait for keys held at startup to be released before grabbing.
const RELEASE_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Grabbed and forwarded through the virtual keyboard.
    Keyboard,
    /// Only watched (never grabbed): a click may move the caret, ending the word.
    Pointer,
}

pub struct Keyboard {
    pub path: PathBuf,
    pub name: String,
}

/// Devices that would be grabbed (for `list-devices`).
pub fn find_keyboards() -> Vec<Keyboard> {
    evdev::enumerate()
        .filter(|(_, dev)| classify(dev) == Some(Kind::Keyboard))
        .map(|(path, dev)| Keyboard { path, name: name(&dev) })
        .collect()
}

/// All current keyboards and pointers.
pub fn enumerate() -> Vec<(PathBuf, Device, Kind)> {
    evdev::enumerate()
        .filter_map(|(path, dev)| classify(&dev).map(|kind| (path, dev, kind)))
        .collect()
}

/// Open a newly appeared `/dev/input/event*` node.
pub fn probe(path: &Path) -> Option<(Device, Kind)> {
    let dev = Device::open(path).ok()?;
    classify(&dev).map(|kind| (dev, kind))
}

pub fn name(dev: &Device) -> String {
    dev.name().unwrap_or("<unnamed>").to_owned()
}

fn classify(dev: &Device) -> Option<Kind> {
    if dev.name() == Some(VIRTUAL_DEVICE_NAME) {
        return None;
    }
    let keys = dev.supported_keys();
    let has = |k: KeyCode| keys.is_some_and(|keys| keys.contains(k));
    let moves =
        dev.supported_relative_axes().is_some_and(|axes| axes.contains(RelativeAxisCode::REL_X));
    let clicks = has(KeyCode::BTN_LEFT) || has(KeyCode::BTN_TOUCH);
    let types = [KeyCode::KEY_A, KeyCode::KEY_Z, KeyCode::KEY_ENTER].into_iter().all(has);
    // A keyboard with a built-in pointer is not grabbed: the virtual keyboard
    // cannot forward motion or buttons.
    if types && !moves && !clicks {
        Some(Kind::Keyboard)
    } else if moves || clicks {
        Some(Kind::Pointer)
    } else {
        None
    }
}

/// Codes that libinput treats as mouse/joystick buttons; the virtual keyboard
/// must not have them or it would no longer look like a keyboard.
pub fn is_button(code: u16) -> bool {
    (0x100..0x160).contains(&code) || (0x2c0..0x2e8).contains(&code)
}

/// Read a keyboard until it disappears; send its key events to the server.
pub fn spawn_keyboard(path: PathBuf, mut dev: Device, grab: bool, tx: Sender<Msg>) {
    thread::spawn(move || {
        if grab {
            // Grabbing while a key is down (e.g. the Enter that started us) leaves
            // it stuck in the compositor.
            let deadline = Instant::now() + RELEASE_TIMEOUT;
            while dev.get_key_state().is_ok_and(|s| s.iter().next().is_some())
                && Instant::now() < deadline
            {
                sleep(Duration::from_millis(20));
            }
            if let Err(e) = dev.grab() {
                tracing::warn!(path = %path.display(), error = %e, "cannot grab keyboard");
                let _ = tx.send(Msg::DeviceGone(path));
                return;
            }
        }
        tracing::info!(path = %path.display(), name = %name(&dev), grab, "keyboard added");
        'read: loop {
            let Ok(events) = dev.fetch_events() else { break };
            for ev in events {
                if ev.event_type() != EventType::KEY {
                    continue;
                }
                let Some(state) = KeyState::from_value(ev.value()) else { continue };
                if tx.send(Msg::Key(KeyEvent { code: ev.code(), state })).is_err() {
                    break 'read;
                }
            }
        }
        tracing::info!(path = %path.display(), "keyboard removed");
        let _ = tx.send(Msg::DeviceGone(path));
        // Dropping `dev` releases the grab.
    });
}

/// Watch a pointer for button presses (never grabbed).
pub fn spawn_pointer(path: PathBuf, mut dev: Device, tx: Sender<Msg>) {
    thread::spawn(move || {
        tracing::debug!(path = %path.display(), name = %name(&dev), "pointer added");
        'read: loop {
            let Ok(events) = dev.fetch_events() else { break };
            for ev in events {
                let pressed = ev.event_type() == EventType::KEY && ev.value() == 1;
                if pressed && is_button(ev.code()) && tx.send(Msg::Click).is_err() {
                    break 'read;
                }
            }
        }
        let _ = tx.send(Msg::DeviceGone(path));
    });
}

/// Report new `/dev/input/event*` nodes (hot-plug).
pub fn spawn_hotplug_watch(tx: Sender<Msg>) -> anyhow::Result<()> {
    use nix::sys::inotify::{AddWatchFlags, InitFlags, Inotify};

    let dir = Path::new("/dev/input");
    let inotify = Inotify::init(InitFlags::IN_CLOEXEC)?;
    // udev fixes permissions after creating the node, hence ATTRIB as well.
    inotify.add_watch(dir, AddWatchFlags::IN_CREATE | AddWatchFlags::IN_ATTRIB)?;
    thread::spawn(move || {
        while let Ok(events) = inotify.read_events() {
            for ev in events {
                let Some(name) = ev.name else { continue };
                if name.to_string_lossy().starts_with("event")
                    && tx.send(Msg::NewNode(dir.join(name))).is_err()
                {
                    return;
                }
            }
        }
        tracing::warn!("hot-plug watch stopped");
    });
    Ok(())
}
