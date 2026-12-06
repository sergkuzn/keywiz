//! `keywiz-inputd`: the only keywiz component with access to `/dev/input` and
//! `/dev/uinput`. Keep it small; it is the security-critical part.

#[cfg(target_os = "linux")]
mod linux;

#[cfg(target_os = "linux")]
fn main() -> anyhow::Result<()> {
    linux::main()
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("keywiz-inputd is Linux-only; on Windows the agent captures hotkeys itself.");
    std::process::exit(1);
}
