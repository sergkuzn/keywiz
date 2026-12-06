//! Phase 0 spikes: verify the risky assumptions from PLAN.md on the real desktop.
//! See `spikes/README.md` for how to run each one and what to record.

mod clip;
mod copy_paste;
mod grab;
mod layout;
mod vkbd;

use std::time::Duration;

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(about = "keywiz Phase 0 spikes")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// List keyboards (root).
    Devices,
    /// Grab all keyboards and forward every event through uinput (root).
    Grab {
        /// Release everything and exit after this many seconds.
        #[arg(long, default_value_t = 30)]
        seconds: u64,
    },
    /// Send one chord through uinput after a delay, e.g. `ctrl+shift+v`.
    Chord {
        combo: String,
        #[arg(long, default_value_t = 3)]
        delay: u64,
    },
    /// Clipboard backends: round trip, cross-visibility and latency, from a windowless process.
    Clipboard,
    /// Select text in an app: copies it with Ctrl+C, then pastes a test string with Ctrl+V.
    CopyPaste {
        /// Seconds to switch to the target app and select text.
        #[arg(long, default_value_t = 4)]
        delay: u64,
        /// Use Ctrl+Shift+C / Ctrl+Shift+V (terminals).
        #[arg(long)]
        terminal: bool,
        #[arg(long, value_enum, default_value_t = clip::Kind::ArboardAuto)]
        clipboard: clip::Kind,
        /// Wait between setting the clipboard and pressing Ctrl+V.
        #[arg(long, default_value_t = 50)]
        before_paste_ms: u64,
        /// Wait between pressing Ctrl+V and restoring the old clipboard.
        #[arg(long, default_value_t = 200)]
        restore_after_ms: u64,
    },
    /// Switch the GNOME layout with Super+Space x N and check `mru-sources`.
    Layout {
        /// Target layout (e.g. `ru`). Without it: try every layout at several tap gaps.
        target: Option<String>,
        /// Pause between Space taps while Super is held.
        #[arg(long, default_value_t = 30)]
        gap_ms: u64,
    },
    /// Internal: serve a clipboard backend over stdin/stdout (used by `clipboard`).
    #[command(hide = true)]
    ClipServe {
        #[arg(value_enum)]
        kind: clip::Kind,
    },
}

fn main() -> anyhow::Result<()> {
    match Cli::parse().command {
        Command::Devices => {
            for (path, name) in grab::list_keyboards() {
                println!("{}\t{name}", path.display());
            }
            Ok(())
        }
        Command::Grab { seconds } => grab::run(Duration::from_secs(seconds)),
        Command::Chord { combo, delay } => {
            let mut kbd = vkbd::VirtualKeyboard::new()?;
            countdown(delay);
            kbd.chord(&vkbd::parse_combo(&combo)?)?;
            Ok(())
        }
        Command::Clipboard => clip::matrix(),
        Command::CopyPaste { delay, terminal, clipboard, before_paste_ms, restore_after_ms } => {
            copy_paste::run(&copy_paste::Options {
                delay,
                terminal,
                clipboard,
                before_paste: Duration::from_millis(before_paste_ms),
                restore_after: Duration::from_millis(restore_after_ms),
            })
        }
        Command::Layout { target, gap_ms } => layout::run(target.as_deref(), gap_ms),
        Command::ClipServe { kind } => clip::serve(kind),
    }
}

fn countdown(seconds: u64) {
    for s in (1..=seconds).rev() {
        eprint!("{s}… ");
        std::thread::sleep(Duration::from_secs(1));
    }
    eprintln!("go");
}
