//! Copy the selection with a synthetic Ctrl+C, paste a test string with Ctrl+V.
//! This is the core of "convert selection"; it also measures the `Timings`.

use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime};

use crate::clip::{self, Kind};
use crate::vkbd::{VirtualKeyboard, parse_combo};

pub struct Options {
    pub delay: u64,
    pub terminal: bool,
    pub clipboard: Kind,
    pub before_paste: Duration,
    pub restore_after: Duration,
}

const TEST_TEXT: &str = "keywiz✓ äÄ ß привет 🙂";

pub fn run(o: &Options) -> anyhow::Result<()> {
    let mut kbd = VirtualKeyboard::new()?;
    let mut clip = clip::open(o.clipboard)?;
    let (copy, paste) =
        if o.terminal { ("ctrl+shift+c", "ctrl+shift+v") } else { ("ctrl+c", "ctrl+v") };
    let (copy, paste) = (parse_combo(copy)?, parse_combo(paste)?);
    let original = clip.get()?;

    println!("Switch to the target app and select some text.");
    crate::countdown(o.delay);

    // 1. Copy: the sentinel tells "nothing selected" apart from "copied".
    let stamp = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH)?.as_nanos();
    let sentinel = format!("keywiz-sentinel-{stamp}");
    clip.set(&sentinel)?;
    if let Err(saw) = clip::wait_for(clip.as_mut(), &sentinel, Duration::from_secs(1)) {
        anyhow::bail!("our own clipboard write is not visible (saw {saw})");
    }
    kbd.chord(&copy)?;
    let t0 = Instant::now();
    let copied = loop {
        match clip.get()? {
            Some(t) if t != sentinel => break Some(t),
            _ if t0.elapsed() > Duration::from_secs(1) => break None,
            _ => sleep(Duration::from_millis(5)),
        }
    };
    match &copied {
        Some(t) => println!("copy:  OK after {:.1?}: {t:?}", t0.elapsed()),
        None => println!("copy:  nothing within 1s (no selection, or the app ignored the chord)"),
    }

    // 2. Paste.
    clip.set(TEST_TEXT)?;
    sleep(o.before_paste);
    kbd.chord(&paste)?;
    sleep(o.restore_after);
    match original {
        Some(t) => clip.set(&t)?,
        None => clip.set("")?,
    }
    println!(
        "paste: expected {TEST_TEXT:?} in the app.\n       \
         If it shows the old clipboard, or nothing, raise --before-paste-ms / --restore-after-ms \
         (now {:?} / {:?}).",
        o.before_paste, o.restore_after
    );
    Ok(())
}
