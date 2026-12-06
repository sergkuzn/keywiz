mod agent;

use std::path::PathBuf;

use anyhow::Context;
use clap::{Parser, Subcommand};
use keywiz_core::Config;
use keywiz_core::config::EXAMPLE_TOML;
use keywiz_core::ipc::DEFAULT_SOCKET_PATH;
use keywiz_platform::LayoutSwitcher;
use tracing_subscriber::EnvFilter;

#[derive(Parser)]
#[command(version, about = "Hotkeys for symbols, layout conversion and case inversion")]
struct Cli {
    /// Config file [default: ~/.config/keywiz/config.toml]
    #[arg(long, short, global = true)]
    config: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the agent (on Linux it connects to keywiz-inputd).
    Run {
        /// keywiz-inputd socket (Linux only).
        #[arg(long, default_value = DEFAULT_SOCKET_PATH)]
        socket: PathBuf,
    },
    /// Open the settings editor.
    Ui,
    /// Validate the config file.
    Check,
    /// Print an example config.
    DefaultConfig,
    /// Show the system's keyboard layouts.
    Layouts,
}

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let cli = Cli::parse();
    let config_path = match cli.config {
        Some(path) => path,
        None => default_config_path()?,
    };

    match cli.command {
        Command::Run { socket } => {
            let config = load(&config_path)?;
            backends::run(&config, &socket)
        }
        Command::Ui => keywiz_ui::run(&config_path),
        Command::Check => {
            let config = load(&config_path)?;
            println!("{}: OK, {} bindings", config_path.display(), config.bindings().len());
            Ok(())
        }
        Command::DefaultConfig => {
            print!("{EXAMPLE_TOML}");
            Ok(())
        }
        Command::Layouts => {
            let switcher = backends::layout_switcher();
            println!("layouts: {}", switcher.layouts()?.join(", "));
            println!("current: {}", switcher.current()?);
            Ok(())
        }
    }
}

fn default_config_path() -> anyhow::Result<PathBuf> {
    let dirs = directories::ProjectDirs::from("", "", "keywiz")
        .context("cannot determine the home directory")?;
    Ok(dirs.config_dir().join("config.toml"))
}

fn load(path: &std::path::Path) -> anyhow::Result<Config> {
    Config::load(path).with_context(|| {
        format!("cannot load {} (create one with `keywiz default-config > {0}`)", path.display())
    })
}

#[cfg(target_os = "linux")]
mod backends {
    use std::path::Path;
    use std::time::Duration;

    use keywiz_core::Config;
    use keywiz_platform::clipboard::SystemClipboard;
    use keywiz_platform::linux::{GnomeLayoutSwitcher, InputdClient, XkbLayoutTables};

    use crate::agent::Agent;

    /// How often to try reaching keywiz-inputd while it is down.
    const RETRY: Duration = Duration::from_secs(1);

    /// Run the agent, reconnecting whenever keywiz-inputd (re)starts.
    pub fn run(config: &Config, socket: &Path) -> anyhow::Result<()> {
        tracing::info!(socket = %socket.display(), "agent starting");
        let connect = || {
            Ok(Agent::new(
                config,
                Box::new(InputdClient::connect(socket)?),
                Box::new(SystemClipboard::new()?),
                Box::new(GnomeLayoutSwitcher),
                Box::new(XkbLayoutTables),
            ))
        };
        Err(Agent::run_reconnecting(connect, RETRY).into())
    }

    pub fn layout_switcher() -> GnomeLayoutSwitcher {
        GnomeLayoutSwitcher
    }
}

#[cfg(windows)]
mod backends {
    use std::path::Path;

    use keywiz_core::Config;
    use keywiz_platform::clipboard::SystemClipboard;
    use keywiz_platform::windows::{HookInputBridge, WinLayoutSwitcher, WinLayoutTables};

    use crate::agent::Agent;

    pub fn run(config: &Config, _socket: &Path) -> anyhow::Result<()> {
        let mut agent = Agent::new(
            config,
            Box::new(HookInputBridge),
            Box::new(SystemClipboard::new()?),
            Box::new(WinLayoutSwitcher),
            Box::new(WinLayoutTables),
        );
        agent.run()?;
        Ok(())
    }

    pub fn layout_switcher() -> WinLayoutSwitcher {
        WinLayoutSwitcher
    }
}
