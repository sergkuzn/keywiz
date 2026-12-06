//! The service: virtual keyboard, keyboard grab threads, agent socket.
//!
//! Every source (keyboards, pointers, hot-plug watch, socket, signals) runs on
//! its own thread and sends a [`Msg`] to one channel; the main loop owns all
//! state ([`Engine`], virtual keyboard, the connected client), so there is no
//! locking and events are handled strictly in order.

use std::collections::HashSet;
use std::fs::{self, Permissions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::thread::{self, sleep};
use std::time::{Duration, Instant};

use anyhow::Context;
use evdev::uinput::VirtualDevice;
use evdev::{AttributeSet, EventType, InputEvent, KeyCode};
use keywiz_core::engine::{Engine, KeyEvent, Output};
use keywiz_core::ipc::{self, Event, Request};
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};

use super::devices::{self, Kind, VIRTUAL_DEVICE_NAME};
use super::keymap::EvdevKeymap;
use super::session::{Session, Step};

/// Longest request line accepted from the agent.
const MAX_LINE: u64 = 64 * 1024;
/// A client that stops reading must not block the service.
const WRITE_TIMEOUT: Duration = Duration::from_secs(1);

pub struct Options {
    pub socket: PathBuf,
    pub allow_uid: u32,
    pub grab: bool,
    /// Pause after each emitted key event, so apps see distinct presses.
    pub key_gap: Duration,
}

pub enum Msg {
    Key(KeyEvent),
    /// A mouse button or touch: the caret may have moved.
    Click,
    NewNode(PathBuf),
    DeviceGone(PathBuf),
    /// A connection from the allowed user.
    Connected(UnixStream),
    Request {
        conn: u64,
        request: Result<Request, String>,
    },
    Disconnected {
        conn: u64,
    },
    Shutdown(&'static str),
}

struct Client {
    id: u64,
    writer: UnixStream,
    session: Session,
}

struct Server {
    options: Options,
    tx: Sender<Msg>,
    engine: Engine<EvdevKeymap>,
    vkbd: VirtualKeyboard,
    devices: HashSet<PathBuf>,
    client: Option<Client>,
    next_conn: u64,
}

pub fn serve(options: Options) -> anyhow::Result<()> {
    tracing::info!(
        socket = %options.socket.display(),
        allow_uid = options.allow_uid,
        grab = options.grab,
        "starting"
    );
    let (tx, rx) = mpsc::channel();
    let vkbd = VirtualKeyboard::new()?;
    let listener = bind_socket(&options.socket, options.allow_uid)?;
    spawn_acceptor(listener, options.allow_uid, tx.clone());
    spawn_signal_handler(tx.clone())?;
    devices::spawn_hotplug_watch(tx.clone())
        .unwrap_or_else(|e| tracing::warn!(error = %e, "no hot-plug support"));

    let mut server = Server {
        engine: Engine::new(EvdevKeymap, options.grab),
        options,
        tx,
        vkbd,
        devices: HashSet::new(),
        client: None,
        next_conn: 0,
    };
    let found = devices::enumerate();
    if !found.iter().any(|(_, _, kind)| *kind == Kind::Keyboard) {
        tracing::warn!("no keyboards found yet");
    }
    for (path, dev, kind) in found {
        server.add_device(path, dev, kind);
    }
    if server.options.grab {
        tracing::info!("panic combo Ctrl+Alt+Shift+Esc releases the keyboards and exits");
    }

    while let Ok(msg) = rx.recv() {
        if !server.handle(msg) {
            break;
        }
    }
    let release = server.engine.release_all();
    server.write_outputs(&release, false);
    let _ = fs::remove_file(&server.options.socket);
    // Exiting closes the devices, which releases the grabs.
    Ok(())
}

impl Server {
    /// Returns `false` to stop.
    fn handle(&mut self, msg: Msg) -> bool {
        match msg {
            Msg::Key(ev) => {
                let outputs = self.engine.on_input(ev);
                if outputs.contains(&Output::Panic) {
                    tracing::warn!("panic combo pressed, exiting");
                    return false;
                }
                self.write_outputs(&outputs, false);
            }
            Msg::Click => self.engine.clear_word(),
            Msg::NewNode(path) => {
                if !self.devices.contains(&path) {
                    // The node may not be ready yet; a later ATTRIB event retries.
                    if let Some((dev, kind)) = devices::probe(&path) {
                        self.add_device(path, dev, kind);
                    }
                }
            }
            Msg::DeviceGone(path) => {
                self.devices.remove(&path);
            }
            Msg::Connected(stream) => self.connect(stream),
            Msg::Request { conn, request } => self.request(conn, request),
            Msg::Disconnected { conn } => {
                if self.client.as_ref().is_some_and(|c| c.id == conn) {
                    self.disconnect("client disconnected");
                }
            }
            Msg::Shutdown(why) => {
                tracing::info!(signal = why, "shutting down");
                return false;
            }
        }
        true
    }

    fn add_device(&mut self, path: PathBuf, dev: evdev::Device, kind: Kind) {
        self.devices.insert(path.clone());
        let tx = self.tx.clone();
        match kind {
            Kind::Keyboard => devices::spawn_keyboard(path, dev, self.options.grab, tx),
            Kind::Pointer => devices::spawn_pointer(path, dev, tx),
        }
    }

    fn write_outputs(&mut self, outputs: &[Output], emitted: bool) {
        for output in outputs {
            match *output {
                Output::Key(ev) => {
                    if let Err(e) = self.vkbd.write(ev) {
                        tracing::error!(error = %e, "virtual keyboard write failed");
                    }
                    if emitted {
                        sleep(self.options.key_gap);
                    }
                }
                Output::Hotkey { index, last_word_len } => {
                    if let Some(client) = &mut self.client {
                        client.session.hotkey_pressed(Instant::now());
                    }
                    self.send(&Event::HotkeyPressed { index, last_word_len });
                }
                Output::Panic => {}
            }
        }
    }

    fn connect(&mut self, mut stream: UnixStream) {
        let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
        if self.client.is_some() {
            tracing::warn!("rejecting a second client");
            let reject = Event::Rejected { reason: "another client is connected".into() };
            let _ = stream.write_all(encode(&reject).as_bytes());
            return;
        }
        let Ok(reader) = stream.try_clone() else { return };
        let id = self.next_conn;
        self.next_conn += 1;
        spawn_reader(id, reader, self.tx.clone());
        self.client = Some(Client { id, writer: stream, session: Session::default() });
        tracing::info!("client connected");
    }

    fn disconnect(&mut self, why: &str) {
        if let Some(client) = self.client.take() {
            let _ = client.writer.shutdown(std::net::Shutdown::Both);
            // Without a client nothing is captured: hotkeys type as usual.
            self.engine.set_hotkeys(Vec::new());
            tracing::info!(reason = why, "client gone, hotkeys cleared");
        }
    }

    fn request(&mut self, conn: u64, request: Result<Request, String>) {
        let Some(client) = self.client.as_mut().filter(|c| c.id == conn) else { return };
        let request = match request {
            Ok(r) => r,
            Err(e) => {
                self.send(&Event::Rejected { reason: format!("bad request: {e}") });
                self.disconnect("bad request");
                return;
            }
        };
        match client.session.handle(request, Instant::now()) {
            Step::Reply(event) => self.send(&event),
            Step::Close(event) => {
                self.send(&event);
                self.disconnect("handshake failed");
            }
            Step::SetHotkeys(hotkeys) => {
                tracing::info!(count = hotkeys.len(), "hotkeys registered");
                self.engine.set_hotkeys(hotkeys);
                self.send(&Event::Done);
            }
            Step::Emit(command) => {
                tracing::debug!(?command, "emit");
                let outputs = self.engine.emit(&command);
                self.write_outputs(&outputs, true);
                self.send(&Event::Done);
            }
        }
    }

    fn send(&mut self, event: &Event) {
        let Some(client) = &mut self.client else { return };
        if let Err(e) = client.writer.write_all(encode(event).as_bytes()) {
            tracing::warn!(error = %e, "cannot write to client");
            self.disconnect("write failed");
        }
    }
}

fn encode(event: &Event) -> String {
    ipc::encode(event).expect("events always serialize")
}

/// Create the socket: mode 0600, owned by the allowed user.
fn bind_socket(path: &Path, uid: u32) -> anyhow::Result<UnixListener> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    }
    match fs::remove_file(path) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e).with_context(|| format!("remove stale {}", path.display())),
    }
    // The default umask (022) already denies others write access, i.e. connect.
    let listener = UnixListener::bind(path).with_context(|| format!("bind {}", path.display()))?;
    fs::set_permissions(path, Permissions::from_mode(0o600))?;
    std::os::unix::fs::chown(path, Some(uid), None)
        .with_context(|| format!("chown {} to uid {uid}", path.display()))?;
    Ok(listener)
}

fn spawn_acceptor(listener: UnixListener, allow_uid: u32, tx: Sender<Msg>) {
    thread::spawn(move || {
        for stream in listener.incoming() {
            let stream = match stream {
                Ok(s) => s,
                Err(e) => {
                    tracing::warn!(error = %e, "accept failed");
                    continue;
                }
            };
            match peer_uid(&stream) {
                Ok(uid) if uid == allow_uid => {
                    if tx.send(Msg::Connected(stream)).is_err() {
                        return;
                    }
                }
                Ok(uid) => tracing::warn!(uid, "refused connection from another user"),
                Err(e) => tracing::warn!(error = %e, "cannot read peer credentials"),
            }
        }
    });
}

fn peer_uid(stream: &UnixStream) -> nix::Result<u32> {
    use nix::sys::socket::{getsockopt, sockopt::PeerCredentials};
    Ok(getsockopt(stream, PeerCredentials)?.uid())
}

/// Read request lines from the client until it disconnects.
fn spawn_reader(conn: u64, stream: UnixStream, tx: Sender<Msg>) {
    thread::spawn(move || {
        let mut reader = BufReader::new(stream);
        loop {
            let mut line = String::new();
            let request = match reader.by_ref().take(MAX_LINE).read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) if !line.ends_with('\n') => Err("line too long".to_owned()),
                Ok(_) => ipc::decode::<Request>(&line).map_err(|e| e.to_string()),
            };
            let fatal = request.is_err();
            if tx.send(Msg::Request { conn, request }).is_err() || fatal {
                return;
            }
        }
        let _ = tx.send(Msg::Disconnected { conn });
    });
}

fn spawn_signal_handler(tx: Sender<Msg>) -> anyhow::Result<()> {
    let mut signals = signal_hook::iterator::Signals::new([SIGTERM, SIGINT, SIGHUP])?;
    thread::spawn(move || {
        if let Some(signal) = signals.forever().next() {
            let name = match signal {
                SIGTERM => "SIGTERM",
                SIGINT => "SIGINT",
                _ => "SIGHUP",
            };
            let _ = tx.send(Msg::Shutdown(name));
        }
    });
    Ok(())
}

struct VirtualKeyboard {
    dev: VirtualDevice,
}

impl VirtualKeyboard {
    fn new() -> anyhow::Result<Self> {
        // Every keyboard key, but no mouse/joystick buttons.
        let keys: AttributeSet<KeyCode> =
            (1..=0x2ff).filter(|&c| !devices::is_button(c)).map(KeyCode::new).collect();
        let dev = VirtualDevice::builder()
            .context("open /dev/uinput (are you root?)")?
            .name(VIRTUAL_DEVICE_NAME)
            .with_keys(&keys)?
            .build()?;
        // The compositor needs a moment to pick up a new input device.
        sleep(Duration::from_millis(300));
        Ok(Self { dev })
    }

    fn write(&mut self, ev: KeyEvent) -> io::Result<()> {
        // `emit` appends SYN_REPORT.
        self.dev.emit(&[InputEvent::new(EventType::KEY.0, ev.code, ev.state.value())])
    }
}
