//! Grab every keyboard and forward its events through uinput (the inputd core loop).

use std::path::PathBuf;
use std::sync::mpsc;
use std::thread::{self, sleep};
use std::time::{Duration, Instant, SystemTime};

use anyhow::Context;
use evdev::{AttributeSet, Device, EventType, InputEvent, KeyCode};

use crate::vkbd::{self, VirtualKeyboard};

pub fn list_keyboards() -> Vec<(PathBuf, String)> {
    let found: Vec<_> = keyboards().into_iter().map(|(p, d)| (p, name(&d))).collect();
    if found.is_empty() {
        eprintln!("no keyboards found (run as root)");
    }
    found
}

fn keyboards() -> Vec<(PathBuf, Device)> {
    evdev::enumerate()
        .filter(|(_, dev)| {
            dev.supported_keys().is_some_and(|k| {
                [KeyCode::KEY_A, KeyCode::KEY_Z, KeyCode::KEY_ENTER].iter().all(|&c| k.contains(c))
            })
        })
        .filter(|(_, dev)| dev.name() != Some(vkbd::NAME))
        .collect()
}

fn name(dev: &Device) -> String {
    dev.name().unwrap_or("<unnamed>").to_owned()
}

fn is_button(code: KeyCode) -> bool {
    // BTN_MISC..BTN_GEAR_UP and BTN_TRIGGER_HAPPY*: would make libinput see a mouse/joystick.
    (0x100..0x160).contains(&code.0) || (0x2c0..0x2e8).contains(&code.0)
}

pub fn run(timeout: Duration) -> anyhow::Result<()> {
    let devices = keyboards();
    anyhow::ensure!(!devices.is_empty(), "no keyboards found (run as root)");

    let mut keys = AttributeSet::<KeyCode>::new();
    for (_, dev) in &devices {
        for k in dev.supported_keys().into_iter().flat_map(|s| s.iter()) {
            if !is_button(k) {
                keys.insert(k);
            }
        }
    }
    let mut out = VirtualKeyboard::with_keys(&keys)?;

    // Grabbing while a key is down (e.g. Enter that started us) leaves it stuck in the compositor.
    eprintln!("release all keys…");
    while devices.iter().any(|(_, d)| d.get_key_state().is_ok_and(|s| s.iter().next().is_some())) {
        sleep(Duration::from_millis(20));
    }

    let (tx, rx) = mpsc::channel::<InputEvent>();
    for (path, mut dev) in devices {
        dev.grab().with_context(|| format!("grab {}", path.display()))?;
        eprintln!("grabbed {}\t{}", path.display(), name(&dev));
        let tx = tx.clone();
        thread::spawn(move || {
            loop {
                let Ok(events) = dev.fetch_events() else { return };
                for ev in events {
                    if tx.send(ev).is_err() {
                        return;
                    }
                }
            }
        });
    }
    drop(tx);
    eprintln!(
        "forwarding for {}s; panic combo Ctrl+Alt+Shift+Esc. Type normally, try repeat, CapsLock LED, shortcuts.",
        timeout.as_secs()
    );

    let deadline = Instant::now() + timeout;
    let mut held = AttributeSet::<KeyCode>::new();
    let mut lag = LagStats::default();
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        let ev = match rx.recv_timeout(left) {
            Ok(ev) => ev,
            Err(mpsc::RecvTimeoutError::Timeout) => break,
            Err(mpsc::RecvTimeoutError::Disconnected) => anyhow::bail!("all keyboards gone"),
        };
        // Forward keys only; SYN is added by `emit`, MSC_SCAN etc. are not needed.
        if ev.event_type() != EventType::KEY {
            continue;
        }
        let code = KeyCode::new(ev.code());
        match ev.value() {
            1 => held.insert(code),
            0 => held.remove(code),
            _ => {}
        }
        if is_panic_combo(&held) {
            eprintln!("panic combo: exiting");
            break;
        }
        out.emit(&[InputEvent::new(EventType::KEY.0, ev.code(), ev.value())])?;
        lag.add(ev.timestamp());
    }
    // Leave nothing pressed on the virtual keyboard; dropping the devices ungrabs.
    for k in held.iter() {
        out.emit(&[InputEvent::new(EventType::KEY.0, k.0, 0)])?;
    }
    eprintln!("{lag}");
    Ok(())
}

fn is_panic_combo(held: &AttributeSet<KeyCode>) -> bool {
    let any = |a, b| held.contains(a) || held.contains(b);
    held.contains(KeyCode::KEY_ESC)
        && any(KeyCode::KEY_LEFTCTRL, KeyCode::KEY_RIGHTCTRL)
        && any(KeyCode::KEY_LEFTALT, KeyCode::KEY_RIGHTALT)
        && any(KeyCode::KEY_LEFTSHIFT, KeyCode::KEY_RIGHTSHIFT)
}

/// Kernel timestamp → forwarded, i.e. the latency we add.
#[derive(Default)]
struct LagStats {
    count: u32,
    total: Duration,
    max: Duration,
}

impl LagStats {
    fn add(&mut self, at: SystemTime) {
        let lag = SystemTime::now().duration_since(at).unwrap_or_default();
        self.count += 1;
        self.total += lag;
        self.max = self.max.max(lag);
    }
}

impl std::fmt::Display for LagStats {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.count == 0 {
            return write!(f, "no key events forwarded");
        }
        write!(
            f,
            "forwarded {} key events, added latency avg {:?}, max {:?}",
            self.count,
            self.total / self.count,
            self.max
        )
    }
}
