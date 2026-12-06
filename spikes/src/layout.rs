//! Assumption under test: in GNOME, `mru-sources[0]` is the active layout, and
//! holding Super while tapping Space N times activates `mru-sources[N]`.

use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};

use anyhow::{bail, ensure};
use evdev::KeyCode;

use crate::vkbd::VirtualKeyboard;

const SCHEMA: &str = "org.gnome.desktop.input-sources";

fn gsettings(schema: &str, key: &str) -> anyhow::Result<String> {
    let out = Command::new("gsettings").args(["get", schema, key]).output()?;
    ensure!(out.status.success(), "gsettings get {schema} {key} failed");
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// `[('xkb', 'us'), ('xkb', 'ru')]` → `["us", "ru"]`.
fn sources(key: &str) -> anyhow::Result<Vec<String>> {
    Ok(gsettings(SCHEMA, key)?
        .split('(')
        .skip(1)
        .filter_map(|c| c.split(')').next()?.split(',').nth(1))
        .map(|id| id.trim().trim_matches('\'').to_owned())
        .collect())
}

fn active() -> anyhow::Result<String> {
    sources("mru-sources")?.into_iter().next().ok_or_else(|| anyhow::anyhow!("empty mru-sources"))
}

/// Switch and return (taps, time until `mru-sources` reported it).
fn switch(
    kbd: &mut VirtualKeyboard,
    target: &str,
    gap: Duration,
) -> anyhow::Result<(usize, Duration)> {
    let mru = sources("mru-sources")?;
    let Some(taps) = mru.iter().position(|l| l == target) else {
        bail!("{target} not in mru-sources {mru:?}");
    };
    if taps == 0 {
        return Ok((0, Duration::ZERO));
    }
    kbd.cycle(&[KeyCode::KEY_LEFTMETA], KeyCode::KEY_SPACE, taps, gap)?;
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(2) {
        if active()? == target {
            return Ok((taps, t0.elapsed()));
        }
        sleep(Duration::from_millis(10));
    }
    bail!("after {taps} taps: active is {}, mru {:?}", active()?, sources("mru-sources")?)
}

pub fn run(target: Option<&str>, gap_ms: u64) -> anyhow::Result<()> {
    println!("sources:             {:?}", sources("sources")?);
    println!("mru-sources:         {:?}", sources("mru-sources")?);
    println!("per-window:          {}", gsettings(SCHEMA, "per-window")?);
    let shortcut = gsettings("org.gnome.desktop.wm.keybindings", "switch-input-source")?;
    println!("switch-input-source: {shortcut}");
    ensure!(shortcut.contains("'<Super>space'"), "spike only drives <Super>space");

    let mut kbd = VirtualKeyboard::new()?;
    let original = active()?;

    let report = |kbd: &mut VirtualKeyboard, to: &str, gap: Duration| match switch(kbd, to, gap) {
        Ok((taps, d)) => println!("  → {to:<8} gap {gap:>6.0?}: OK, {taps} tap(s), visible after {d:.0?}"),
        Err(e) => println!("  → {to:<8} gap {gap:>6.0?}: FAIL {e:#}"),
    };

    if let Some(to) = target {
        report(&mut kbd, to, Duration::from_millis(gap_ms));
    } else {
        // Every layout from every MRU position, at several tap gaps.
        let all = sources("sources")?;
        for gap in [0, 10, 30, 80].map(Duration::from_millis) {
            for to in all.iter().cycle().skip(1).take(all.len() * 2) {
                report(&mut kbd, to, gap);
                sleep(Duration::from_millis(150));
            }
        }
    }

    sleep(Duration::from_millis(300));
    switch(&mut kbd, &original, Duration::from_millis(30))?;
    println!("restored {original}");
    Ok(())
}
