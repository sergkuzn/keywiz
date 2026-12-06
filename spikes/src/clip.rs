//! Clipboard backends for a windowless background process on GNOME Wayland.
//!
//! - `arboard-auto`: arboard with `wayland-data-control`; uses ext/wlr-data-control
//!   when the compositor offers it, else falls back to X11 (`XWayland`).
//! - `arboard-x11`: arboard forced onto X11 (child process without `WAYLAND_DISPLAY`).
//! - `wl-clipboard`: `wl-copy` / `wl-paste` subprocesses.

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, anyhow, bail};
use clap::ValueEnum;

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Kind {
    ArboardAuto,
    ArboardX11,
    WlClipboard,
}

pub trait Clip {
    fn get(&mut self) -> anyhow::Result<Option<String>>;
    fn set(&mut self, text: &str) -> anyhow::Result<()>;
}

pub fn open(kind: Kind) -> anyhow::Result<Box<dyn Clip>> {
    Ok(match kind {
        Kind::ArboardAuto => Box::new(Arboard::new()?),
        Kind::ArboardX11 => Box::new(ChildClip::spawn(true)?),
        Kind::WlClipboard => Box::new(WlCmd),
    })
}

struct Arboard(arboard::Clipboard);

impl Arboard {
    fn new() -> anyhow::Result<Self> {
        Ok(Self(arboard::Clipboard::new()?))
    }
}

impl Clip for Arboard {
    fn get(&mut self) -> anyhow::Result<Option<String>> {
        match self.0.get_text() {
            Ok(t) => Ok(Some(t)),
            Err(arboard::Error::ContentNotAvailable) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn set(&mut self, text: &str) -> anyhow::Result<()> {
        Ok(self.0.set_text(text)?)
    }
}

struct WlCmd;

impl Clip for WlCmd {
    fn get(&mut self) -> anyhow::Result<Option<String>> {
        let out = Command::new("wl-paste").args(["--no-newline", "--type", "text"]).output()?;
        if out.status.success() {
            Ok(Some(String::from_utf8_lossy(&out.stdout).into_owned()))
        } else {
            Ok(None)
        }
    }

    fn set(&mut self, text: &str) -> anyhow::Result<()> {
        let mut child = Command::new("wl-copy").stdin(Stdio::piped()).spawn()?;
        child.stdin.take().context("stdin")?.write_all(text.as_bytes())?;
        // wl-copy forks a server and the parent exits once it has taken the selection.
        anyhow::ensure!(child.wait()?.success(), "wl-copy failed");
        Ok(())
    }
}

/// `spike clip-serve` child; the line protocol uses hex so any text fits on one line.
struct ChildClip {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl ChildClip {
    fn spawn(force_x11: bool) -> anyhow::Result<Self> {
        let mut cmd = Command::new(std::env::current_exe()?);
        cmd.args(["clip-serve", "arboard-auto"]).stdin(Stdio::piped()).stdout(Stdio::piped());
        if force_x11 {
            cmd.env_remove("WAYLAND_DISPLAY");
        }
        let mut child = cmd.spawn()?;
        let stdin = child.stdin.take().context("stdin")?;
        let stdout = BufReader::new(child.stdout.take().context("stdout")?);
        Ok(Self { child, stdin, stdout })
    }

    fn call(&mut self, request: &str) -> anyhow::Result<String> {
        writeln!(self.stdin, "{request}")?;
        let mut line = String::new();
        self.stdout.read_line(&mut line)?;
        let line = line.trim_end();
        match line.strip_prefix("err ") {
            Some(e) => bail!("{e}"),
            None => Ok(line.to_owned()),
        }
    }
}

impl Clip for ChildClip {
    fn get(&mut self) -> anyhow::Result<Option<String>> {
        let reply = self.call("get")?;
        Ok(reply.strip_prefix("some ").map(unhex).transpose()?)
    }

    fn set(&mut self, text: &str) -> anyhow::Result<()> {
        self.call(&format!("set {}", hex(text))).map(drop)
    }
}

impl Drop for ChildClip {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn serve(kind: Kind) -> anyhow::Result<()> {
    let mut clip = open(kind)?;
    let mut out = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        let reply = match line.split_once(' ').unwrap_or((&line, "")) {
            ("get", _) => clip.get().map(|t| t.map_or("none".into(), |t| format!("some {}", hex(&t)))),
            ("set", h) => unhex(h).and_then(|t| clip.set(&t)).map(|()| "ok".into()),
            _ => Err(anyhow!("bad request")),
        };
        let reply = reply.unwrap_or_else(|e| format!("err {e:#}"));
        writeln!(out, "{reply}")?;
        out.flush()?;
    }
    Ok(())
}

fn hex(s: &str) -> String {
    s.bytes().map(|b| format!("{b:02x}")).collect()
}

fn unhex(h: &str) -> anyhow::Result<String> {
    let bytes = (0..h.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&h[i..i + 2], 16))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(String::from_utf8(bytes)?)
}

/// Does the compositor offer a data-control protocol (clipboard access without focus)?
fn probe_data_control() -> String {
    use wl_clipboard_rs::paste::{ClipboardType, Error, MimeType, Seat, get_contents};
    match get_contents(ClipboardType::Regular, Seat::Unspecified, MimeType::Text) {
        Ok((mut pipe, mime)) => {
            let mut buf = Vec::new();
            let _ = pipe.read_to_end(&mut buf);
            format!("yes (current: {mime}, {} bytes)", buf.len())
        }
        Err(Error::NoSeats | Error::ClipboardEmpty | Error::NoMimeType) => "yes (empty)".into(),
        Err(Error::MissingProtocol { name, version }) => format!("NO: missing {name} v{version}"),
        Err(e) => format!("error: {e}"),
    }
}

/// Poll `clip` until it holds `want`. Returns how long that took.
pub fn wait_for(clip: &mut dyn Clip, want: &str, timeout: Duration) -> Result<Duration, String> {
    let t0 = Instant::now();
    let mut last = None;
    while t0.elapsed() < timeout {
        match clip.get() {
            Ok(Some(t)) if t == want => return Ok(t0.elapsed()),
            Ok(other) => last = Some(format!("{other:?}")),
            Err(e) => last = Some(format!("error: {e:#}")),
        }
        sleep(Duration::from_millis(5));
    }
    Err(last.unwrap_or_default())
}

const KINDS: [Kind; 3] = [Kind::ArboardAuto, Kind::ArboardX11, Kind::WlClipboard];

pub fn matrix() -> anyhow::Result<()> {
    println!("WAYLAND_DISPLAY={:?}", std::env::var("WAYLAND_DISPLAY").ok());
    println!("data-control protocol: {}", probe_data_control());

    let mut clips = Vec::new();
    for kind in KINDS {
        match open(kind) {
            Ok(c) => clips.push((kind, c)),
            Err(e) => println!("{kind:?}: cannot open: {e:#}"),
        }
    }
    let original = clips[0].1.get().ok().flatten();

    println!("\nset by ↓ / read by → (time until the reader sees the new text)");
    for i in 0..clips.len() {
        let stamp = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH)?.as_nanos();
        let text = format!("keywiz {stamp} äÄ ß привет 🙂");
        let t0 = Instant::now();
        let set = clips[i].1.set(&text);
        let set_time = t0.elapsed();
        print!("{:<14}", format!("{:?}", clips[i].0));
        if let Err(e) = set {
            println!(" set failed: {e:#}");
            continue;
        }
        print!(" set {set_time:>9.1?} |");
        for (kind, reader) in &mut clips {
            match wait_for(reader.as_mut(), &text, Duration::from_secs(1)) {
                Ok(d) => print!(" {kind:?}: {d:.1?} |"),
                Err(last) => print!(" {kind:?}: FAIL (saw {last}) |"),
            }
        }
        println!();
    }

    if let Some(text) = original {
        clips[0].1.set(&text)?;
    }
    println!("\nAlso check: paste into a real app (Ctrl+V) after each `set` — run `spike copy-paste`.");
    Ok(())
}
