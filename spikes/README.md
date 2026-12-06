# Phase 0 spikes

Throwaway experiments that check the risky assumptions in `PLAN.md` on the
real desktop (Ubuntu 26.04, GNOME 50, Wayland). Separate Cargo workspace: not
built, linted or tested by CI.

```sh
make spikes                      # or: cd spikes && cargo build
S=spikes/target/debug/spike
```

Everything except `devices` and `grab` needs write access to `/dev/uinput`, but
must run as **your user** (clipboard and gsettings live in your session). Grant
it temporarily, and revoke it when done:

```sh
sudo setfacl -m u:$USER:rw /dev/uinput     # spike only!
sudo setfacl -b /dev/uinput                # revoke (also reset on reboot)
```

## 1. Keyboards are found

```sh
make devices        # or: sudo $S devices
```

## 2. Grab + forward through uinput

```sh
sudo $S grab --seconds 30
```

Exits by itself after the timeout, or on **Ctrl+Alt+Shift+Esc**. While it runs,
check: normal typing, key repeat, CapsLock + LED, shortcuts (Super, Alt+Tab,
Ctrl+Alt+T), typing in the `ru`/`de` layouts, layout switching with Super+Space.
On exit it prints the latency it added.

## 3. Synthetic Ctrl+C / Ctrl+V in real apps

Select some text in the app, run, switch back within the countdown:

```sh
$S copy-paste                 # GTK (gedit/Text Editor), Firefox, Chrome, VS Code, QGIS
$S copy-paste --terminal      # Ptyxis / GNOME Terminal: Ctrl+Shift+C/V
```

It reports whether the copy reached the clipboard and how long it took, then
pastes `keywiz✓ äÄ ß привет 🙂` over the selection and restores the clipboard.
To find the minimal `Timings`, lower `--before-paste-ms` / `--restore-after-ms`
until the wrong text gets pasted, then keep a margin.

## 4. Clipboard from a windowless process

```sh
$S clipboard
```

## 5. Layout switching (Super+Space × N)

```sh
$S layout            # every layout from every MRU position, tap gaps 0/10/30/80 ms
$S layout ru --gap-ms 30
```

## Results

| Spike | Result |
|---|---|
| 1. devices | _todo_ |
| 2. grab + forward | _todo_ |
| 3. copy/paste: GTK | _todo_ |
| 3. copy/paste: Firefox | _todo_ |
| 3. copy/paste: Chrome | _todo_ |
| 3. copy/paste: VS Code (Electron) | _todo_ |
| 3. copy/paste: QGIS (Qt) | _todo_ |
| 3. copy/paste: terminal | _todo_ |
| 4. clipboard | **Done (2026-10-15).** Mutter offers no data-control protocol (`ext-`/`wlr-data-control` missing), so `arboard` with `wayland-data-control` silently falls back to X11. Plain `arboard` over XWayland works from a windowless process and syncs both ways with the Wayland clipboard (read-after-write ≤ 2 ms). `wl-copy`/`wl-paste` work too but cost 35–75 ms per call. **Pick: `arboard`, default features (X11).** |
| 5. layout switching | _todo_ |
| Timings (after copy / after paste) | _todo_ |
