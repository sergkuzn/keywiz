# Manual test checklist (Phase 3)

Run on the real desktop (Ubuntu 26.04, GNOME 50, Wayland) with layouts `us`,
`de`, `ru` configured in GNOME and the example config
(`keywiz default-config > ~/.config/keywiz/config.toml`).

```zsh
make inputd-nograb   # terminal 1: safe first run, hotkeys are seen but not swallowed
make inputd          # terminal 1: real mode (grabs keyboards)
make run             # terminal 2: the agent (RUST_LOG=debug for details)
```

If the keyboard misbehaves: **Ctrl+Alt+Shift+Esc** releases the grab and stops
the service.

## Service

- [ ] Typing, key repeat, CapsLock (+ LED), shortcuts (Alt+Tab, Super, Ctrl+Alt+T) behave as without keywiz.
- [ ] Unbound combos still reach apps (Ctrl+C/V, Alt+F4, Super+Space).
- [ ] Holding Alt, pressing `Alt+a` twice, then Tab: two `ä`, then Alt+Tab works.
- [ ] After `Alt+a`, releasing Alt does not open the Firefox menu bar; after a Super hotkey, no overview.
- [ ] Unplug and re-plug a USB keyboard: it is grabbed again (log: `keyboard added`).
- [ ] `systemctl stop` / Ctrl+C on the service: keyboard works normally, no stuck keys.
- [ ] Agent stopped: `Alt+a` types as usual (hotkeys are cleared on disconnect).
- [ ] A second `keywiz run` is rejected while the first is connected.
- [ ] As another user: `socat - UNIX-CONNECT:/run/keywiz/inputd.sock` is refused.

## Agent, per app

Apps: GTK (Text Editor), Firefox, Chrome, VS Code (Electron), QGIS (Qt),
terminal (Ptyxis; use `terminal = true` bindings).

| Check | GTK | Firefox | Chrome | VS Code | QGIS | Terminal |
|---|---|---|---|---|---|---|
| `Alt+a` → `ä`, `Alt+Shift+a` → `Ä`, `Alt+e` → `€` | | | | | | |
| Select `ghbdtn`, `Alt+End` → `привет`, layout becomes `ru` | | | | | | |
| Select `привет`, `Alt+End` → `ghbdtn`, layout becomes `us` | | | | | | |
| `Alt+Shift+End` cycles `us` → `de` → `ru` | | | | | | |
| Nothing selected: type `ghbdtn`, `Alt+End` → `привет` (last word) | | | | | | |
| Last word after a mouse click elsewhere: nothing happens | | | | | | |
| Select `hELLO`, `Alt+Insert` → `Hello` | | | | | | |
| Clipboard text is unchanged afterwards | | | | | | |
| Clipboard image (screenshot) survives a conversion | | | | | | |
| Copied files (Files app) survive a conversion | | | | | | |
| `insert_method = "unicode-input"`: `Alt+a` → `ä` (GTK/IBus apps; `us` layout active) | | | | | | |

Record failures and the timings that fixed them (`Timings` in
`crates/keywiz/src/agent.rs`, `--key-gap-ms` of the service).
