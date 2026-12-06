# keywiz — design and plan

## Goals

1. **Symbols on hotkeys**: `Alt+a` → `ä`, `Alt+Shift+a` → `Ä`, etc. Loaded from a
   TOML config, editable in a settings UI, which can also export the config.
2. **Fix wrong-layout text**: select `ghbdtn`, press `Alt+End` → `привет`.
   - Two layouts: the direction is detected from the text.
   - More than two: cycle in the order given in the config.
   - Optionally switch the system layout to the target layout.
   - Nothing selected → convert the last typed word.
3. **Invert case** of the selection: `hELLO` → `Hello`.
4. Linux first (Ubuntu 26.04, GNOME 50, Wayland), Windows later.

## Why it is shaped like this

On Wayland, ordinary apps cannot see global keys, type into other windows or
switch layouts. The only universal approach is working at the kernel input
level, the way keyd, kanata and espanso do:

- read the physical keyboards (`/dev/input/event*`, evdev) and **grab** them;
- forward every event through a **virtual keyboard** (`/dev/uinput`), except
  hotkeys, which are swallowed.

That needs device access, which is equivalent to keylogging rights. To avoid
giving those rights to your user account (and so to every app you run), the
privileged part is a **separate, small root service**.

```
 physical keyboards                     focused app
        │ evdev (grabbed)                    ▲ uinput
        ▼                                    │
 ┌──────────────────────── keywiz-inputd (root, sandboxed) ─────┐
 │ modifier state → hotkey matcher → swallow / forward          │
 │ WordBuffer (key codes of the last word, never leaves here)   │
 └──────────────▲───────────────────────────┬───────────────────┘
                │ Emit (Ctrl+C/V, …)        │ HotkeyPressed{index}
                │   /run/keywiz/inputd.sock (JSON lines, uid-checked)
 ┌──────────────┴───────────────────────────▼──── keywiz run (user) ┐
 │ Agent: actions ← config bindings                                 │
 │ clipboard (arboard) · layouts (gsettings) · tables (xkbcommon)   │
 └──────────────────────────────────────────────────────────────────┘
 keywiz ui  → edits ~/.config/keywiz/config.toml
```

On **Windows** none of this is needed: a low-level keyboard hook and
`SendInput` work for a normal user, so the agent does everything in-process
(`keywiz-platform::windows`).

## Crates

| Crate | Role | Tested by |
|---|---|---|
| `keywiz-core` | Config, `Hotkey`/`Key`, layout conversion, case, `WordBuffer`, IPC types, input `Engine` (matcher) | unit + proptest |
| `keywiz-platform` | Traits `InputBridge`, `Clipboard`, `LayoutSwitcher`, `LayoutTables`; Linux/Windows impls | parsers unit-tested, xkb integration tests |
| `keywiz-inputd` | Root service: devices, grab loop, uinput, socket server | key mapping + session protocol tests |
| `keywiz-ui` | egui settings editor (`Form` ↔ `Config`) | form round-trip tests |
| `keywiz` | Agent binary + CLI | agent logic tested with fake desktop |

## Security model (inputd)

- Runs as root, sandboxed by systemd (`DevicePolicy=closed`, no network,
  read-only filesystem, see `packaging/systemd/keywiz-inputd.service`).
- Socket is mode 0600, owned by `--allow-uid`; every connection is checked with
  `SO_PEERCRED`. One client at a time.
- Clients can only register **capture-safe** hotkeys (Ctrl/Alt/Super or F-/nav
  keys; `Hotkey::is_capture_safe`), so they can't watch normal typing.
- `Emit` is honoured only within ~2 s of a hotkey press, so a client cannot
  type on its own.
- The last-word buffer stores key codes only and is never sent out.
- **Panic combo** `Ctrl+Alt+Shift+Esc` releases all grabs; `--no-grab` dev mode.
- Later hardening: `DynamicUser=` + `SupplementaryGroups=input` + systemd
  socket activation (`SocketUser=you`), so the service isn't root at all.

## Key flows

- **Symbol** (`InsertMethod::Clipboard`): save clipboard → set text → `Ctrl+V`
  → restore clipboard. Alternative `UnicodeInput`: `Ctrl+Shift+U`, hex, Space
  (GTK/IBus apps only).
- **Convert selection**: put a sentinel on the clipboard → `Ctrl+C` → if the
  sentinel is still there, nothing is selected → else `detect_source` →
  `convert_text` → paste → switch layout → restore clipboard.
- **Convert last word**: switch layout first, then inputd sends Backspace × N and
  replays the same key codes, which now produce the other layout's letters.
- **Invert case**: copy selection → `invert_case` → paste.
- **Switch layout (GNOME)**: `mru-sources[0]` is the active layout. Hold the
  `switch-input-source` modifiers (Super) and tap Space N times, where N = the
  target's index in the MRU list. Fallback: a tiny GNOME Shell extension with a
  D-Bus `Activate(layout)` method.

## Tooling

- `make ci`: `cargo fmt --check`, `clippy -D warnings` (pedantic, Linux + Windows target),
  `cargo nextest`, `cargo deny`. Same in `.github/workflows/ci.yml` (Ubuntu + Windows).
- `make cov`: `cargo llvm-cov` HTML report.
- Workspace lints: `unsafe_code = "deny"`, so each unsafe block needs a reviewed `allow`.
- Logging: `tracing`; `RUST_LOG=debug keywiz run`.

## Roadmap

### Phase 0: spikes on GNOME 50 (verify the risky assumptions first)
Tooling and results: `spikes/README.md` (`make spikes`, binary `spikes/target/debug/spike`).
- [ ] `make devices`: keyboards are found.
- [ ] Throwaway example: grab the keyboard, forward through uinput, type stays normal (`spike grab`).
- [ ] uinput `Ctrl+C`/`Ctrl+V` work in GTK, Firefox, Chrome, Electron (VS Code), Qt (QGIS), terminal (`spike copy-paste`).
- [x] Agent clipboard: **`arboard` over XWayland** (default features). Mutter has no
      data-control protocol, so the `wayland-data-control` feature just falls back to X11;
      `wl-clipboard` works but costs 35–75 ms per call. X11 ↔ Wayland sync ≤ 2 ms.
- [ ] Layout switching: confirm the Super+Space-N-times MRU behaviour; otherwise write the extension (`spike layout`).
- [ ] Measure the delays needed after copy/paste (`Timings`, `spike copy-paste --before-paste-ms/--restore-after-ms`).

### Phase 1: core (mostly done in the skeleton)
- [x] Hotkey parsing, config load/validate/save, conversion, case, word buffer, IPC types.
- [x] Move the hotkey **matcher state machine** (modifier tracking, key-down/up
      pairing, swallowing the key-up of a matched hotkey) into core and test it with event sequences
      (`keywiz_core::engine`).
- [x] Decide which keys feed or clear the `WordBuffer`: letters, digits and punctuation
      extend it, Backspace shortens it; everything else (space, Enter, arrows, any
      Ctrl/Alt/Super combo, mouse buttons and touches) clears it.
- [ ] `AltGr` levels in layout tables (optional).

### Phase 2: keywiz-inputd
Code done and unit-tested; needs the Phase 0 spikes and `docs/manual-tests.md` on the real desktop.
- [x] uinput virtual keyboard (`evdev::uinput::VirtualDevice`), named `VIRTUAL_DEVICE_NAME`.
- [x] Grab loop over all keyboards (one thread per device, one channel), pass-through, panic combo.
- [x] Socket server: 0600 + chown, `SO_PEERCRED` (`nix`), handshake, `SetHotkeys`, `Emit`.
- [x] Emit window, `CycleChord`, `RetypeLastWord`.
- [x] Hot-plug (inotify on `/dev/input`), release grabs on `SIGTERM`.
- [x] Agent side: queue hotkey events that arrive while waiting for `Done`.
- [x] Agent reconnects automatically when inputd (re)starts; it exits only if the service rejects it.
- [x] Modifier guard: a hotkey taps F24 so releasing its Alt/Super is not a lone tap
      (Firefox menu bar, GNOME overview); held modifiers are lifted on the virtual
      keyboard before an emitted chord and pressed again before the next forwarded key.
- [x] Pointers are watched (not grabbed): a click or touch clears the last word.
- [ ] Forward the CapsLock/NumLock LEDs from the virtual keyboard to the physical ones.
- [ ] Release keys that were held on a keyboard when it is unplugged.

### Phase 3: agent features end-to-end (Linux)
- [ ] Symbols, conversion, invert case, last-word fallback against the real service
      (code done and tested with fakes; run `docs/manual-tests.md`).
- [x] Terminals: per-binding `terminal = true` uses `Ctrl+Shift+C/V` (GNOME Wayland offers
      no way to detect the focused app without a Shell extension).
- [x] `UnicodeInput` insert method (`Ctrl+Shift+U`, hex, Space; needs a Latin layout active,
      since IBus reads the hex digits as keysyms).
- [x] Preserve non-text clipboard content (files, image, HTML, text; `ClipboardContent`).
- [x] Copy polls the clipboard instead of a fixed delay (`Timings::copy_timeout`).
- [x] Manual test checklist across the apps listed in Phase 0: `docs/manual-tests.md` (not run yet).

### Phase 4: install and autostart
- [ ] `make install` (binaries to `/usr/local/bin`, units to systemd).
- [ ] System unit for inputd, user unit for the agent; `systemd-analyze security` review.
- [ ] Optional `.deb` via `cargo-deb`.
- [ ] Hardening: DynamicUser + socket activation (see Security model).

### Phase 5: UI polish
- [ ] "Record hotkey" button, inline validation, native file dialog (`rfd`) for import/export.
- [ ] Notify the running agent to reload (or the agent watches the file).
- [ ] Tray icon (`tray-icon` crate; needs `libgtk-3-dev libayatana-appindicator3-dev`).
- [ ] Show detected layouts (from `keywiz layouts`) as choices.

### Phase 6: Windows
- [ ] `HookInputBridge`: `WH_KEYBOARD_LL` hook thread + channel; `SendInput`.
- [ ] Symbols via `KEYEVENTF_UNICODE` (no clipboard needed).
- [ ] Layouts: `GetKeyboardLayoutList`, `WM_INPUTLANGCHANGEREQUEST`; tables via `ToUnicodeEx`.
- [ ] Autostart (Startup folder / `HKCU\…\Run`), installer or zip.

## Alternatives considered

- **X11 session**: no privileges needed, but every app can keylog everything,
  and GNOME 50 has no X11 session anyway.
- **User in the `input` group**: simpler, but every user process could read all keystrokes.
- **xdg-desktop-portal** (GlobalShortcuts + RemoteDesktop): no extra permissions, but
  consent dialogs, can't swallow keys reliably, uncertain Unicode injection. Worth re-checking later.
- **IBus input-method engine**: the proper Wayland way to insert text, no
  privileges, but selection access is unreliable across apps. A possible future
  backend for symbols only.
- **Python + PySide6**: faster prototyping, worse packaging and Windows hooks.
