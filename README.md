# keywiz

> **Work in progress.** keywiz is in early development: a working prototype on
> Linux, not yet packaged or released.

A keyboard helper that runs in the background and does three things:

- **Custom symbols on hotkeys:** bind any character or string to a key
  combination and type it anywhere, e.g. `Alt+a` → `ä`, `Alt+e` → `€`.
- **Wrong-layout fix:** select text typed on the wrong layout (or just press the
  hotkey right after the word) to convert it, e.g. `ghbdtn` → `привет`.
  Optionally switches the active layout too.
- **Case inversion:** flip the letter case of the selection, e.g.
  `hELLO wORLD` → `Hello World`.

All hotkeys are set in a TOML config (see [config/example.toml](config/example.toml))
or in the settings editor.

Linux (GNOME/Wayland, X11) first, Windows later. See [PLAN.md](PLAN.md) for
design and roadmap.

## Layout

| Path | What |
|---|---|
| `crates/keywiz-core` | Pure logic: config, hotkeys, conversion, case, IPC protocol |
| `crates/keywiz-platform` | OS integration for the agent (clipboard, layouts, input bridge) |
| `crates/keywiz-inputd` | Root input service (Linux): keyboard grab + virtual keyboard |
| `crates/keywiz-ui` | Settings editor (egui) |
| `crates/keywiz` | Agent binary: `run`, `ui`, `check`, `default-config`, `layouts` |
| `config/example.toml` | Example config |
| `packaging/systemd` | Service units |
| `docs/manual-tests.md` | Checklist for testing on the real desktop |

## Development

```zsh
make help          # list targets
make ci            # fmt-check, clippy (Linux + Windows), tests, cargo-deny
make test
make ui            # settings editor
make devices       # keyboards the service would grab (sudo)
make inputd-nograb # input service, observe only (sudo); `make inputd` grabs
make run           # agent, connects to the service

keywiz default-config > ~/.config/keywiz/config.toml
```

Requirements: Rust ≥ 1.95, `libxkbcommon-dev libwayland-dev libxcb-render0-dev
libxcb-shape0-dev libxcb-xfixes0-dev`, `cargo-nextest cargo-deny cargo-llvm-cov`.
