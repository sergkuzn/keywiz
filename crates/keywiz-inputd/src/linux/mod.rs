mod devices;
mod keymap;
mod server;
mod session;

use std::path::PathBuf;
use std::time::Duration;

use clap::{Parser, Subcommand};
use keywiz_core::ipc::DEFAULT_SOCKET_PATH;
use tracing_subscriber::EnvFilter;

#[derive(Parser)]
#[command(version, about = "keywiz input service (run as root)")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// List keyboards that would be grabbed.
    ListDevices,
    /// Serve the agent socket.
    Serve {
        #[arg(long, default_value = DEFAULT_SOCKET_PATH)]
        socket: PathBuf,
        /// The only user id allowed to connect (`id -u`).
        #[arg(long)]
        allow_uid: u32,
        /// Observe keyboards without grabbing them (hotkeys are not swallowed).
        /// Safe mode for development: a hang cannot lock you out of your keyboard.
        #[arg(long)]
        no_grab: bool,
        /// Pause between emitted key events, in milliseconds.
        #[arg(long, default_value_t = 8)]
        key_gap_ms: u64,
    },
}

pub fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    match Cli::parse().command {
        Command::ListDevices => {
            let keyboards = devices::find_keyboards();
            if keyboards.is_empty() {
                println!("No keyboards found (are you root?)");
            }
            for kb in keyboards {
                println!("{}\t{}", kb.path.display(), kb.name);
            }
            Ok(())
        }
        Command::Serve { socket, allow_uid, no_grab, key_gap_ms } => {
            server::serve(server::Options {
                socket,
                allow_uid,
                grab: !no_grab,
                key_gap: Duration::from_millis(key_gap_ms),
            })
        }
    }
}
