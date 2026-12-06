//! Client for the `keywiz-inputd` Unix socket (protocol in `keywiz_core::ipc`).

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;

use keywiz_core::Hotkey;
use keywiz_core::ipc::{self, EmitCommand, Event, PROTOCOL_VERSION, Request};

use crate::{Error, HotkeyEvent, InputBridge, Result};

pub struct InputdClient {
    reader: BufReader<UnixStream>,
    writer: UnixStream,
    /// Hotkey presses that arrived while waiting for a reply.
    pending: VecDeque<HotkeyEvent>,
}

impl InputdClient {
    /// Connect and perform the version handshake.
    pub fn connect(socket: &Path) -> Result<Self> {
        let writer = UnixStream::connect(socket)?;
        let reader = BufReader::new(writer.try_clone()?);
        let mut client = Self { reader, writer, pending: VecDeque::new() };
        client.send(&Request::Hello { version: PROTOCOL_VERSION })?;
        match client.recv()? {
            Event::Ready { version } if version == PROTOCOL_VERSION => Ok(client),
            Event::Rejected { reason } => Err(Error::Rejected(reason)),
            other => Err(Error::Protocol(format!("unexpected handshake reply: {other:?}"))),
        }
    }

    fn send(&mut self, request: &Request) -> Result<()> {
        let line = ipc::encode(request).map_err(|e| Error::Protocol(e.to_string()))?;
        self.writer.write_all(line.as_bytes())?;
        Ok(())
    }

    fn recv(&mut self) -> Result<Event> {
        let mut line = String::new();
        if self.reader.read_line(&mut line)? == 0 {
            return Err(Error::Protocol("input service closed the connection".into()));
        }
        ipc::decode(&line).map_err(|e| Error::Protocol(e.to_string()))
    }

    /// Send a request and wait for `Done`; hotkey presses that arrive in the
    /// meantime are queued for [`InputBridge::next_event`].
    fn call(&mut self, request: &Request) -> Result<()> {
        self.send(request)?;
        loop {
            match self.recv()? {
                Event::Done => return Ok(()),
                Event::Rejected { reason } => return Err(Error::Rejected(reason)),
                Event::HotkeyPressed { index, last_word_len } => {
                    self.pending.push_back(HotkeyEvent { index, last_word_len });
                }
                other @ Event::Ready { .. } => {
                    return Err(Error::Protocol(format!("unexpected reply: {other:?}")));
                }
            }
        }
    }

    fn emit(&mut self, command: EmitCommand) -> Result<()> {
        self.call(&Request::Emit { command })
    }
}

impl InputBridge for InputdClient {
    fn set_hotkeys(&mut self, hotkeys: &[Hotkey]) -> Result<()> {
        self.call(&Request::SetHotkeys { hotkeys: hotkeys.to_vec() })
    }

    fn next_event(&mut self) -> Result<HotkeyEvent> {
        if let Some(event) = self.pending.pop_front() {
            return Ok(event);
        }
        match self.recv()? {
            Event::HotkeyPressed { index, last_word_len } => {
                Ok(HotkeyEvent { index, last_word_len })
            }
            other => Err(Error::Protocol(format!("expected a hotkey event, got {other:?}"))),
        }
    }

    fn chord(&mut self, hotkey: Hotkey) -> Result<()> {
        self.emit(EmitCommand::Chord { hotkey })
    }

    fn cycle_chord(&mut self, hotkey: Hotkey, presses: u8) -> Result<()> {
        self.emit(EmitCommand::CycleChord { hotkey, presses })
    }

    fn retype_last_word(&mut self) -> Result<()> {
        self.emit(EmitCommand::RetypeLastWord)
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use super::*;

    /// A scripted service on the other end of a socket pair.
    fn client_with(
        service: impl FnOnce(BufReader<UnixStream>, UnixStream) + Send + 'static,
    ) -> InputdClient {
        let (ours, theirs) = UnixStream::pair().unwrap();
        thread::spawn(move || service(BufReader::new(theirs.try_clone().unwrap()), theirs));
        let reader = BufReader::new(ours.try_clone().unwrap());
        InputdClient { reader, writer: ours, pending: VecDeque::new() }
    }

    fn reply(stream: &mut UnixStream, event: &Event) {
        stream.write_all(ipc::encode(event).unwrap().as_bytes()).unwrap();
    }

    #[test]
    fn queues_hotkeys_that_arrive_during_a_call() {
        let mut client = client_with(|mut reader, mut writer| {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            assert!(line.contains("emit"), "{line}");
            reply(&mut writer, &Event::HotkeyPressed { index: 3, last_word_len: 0 });
            reply(&mut writer, &Event::Done);
            reply(&mut writer, &Event::HotkeyPressed { index: 4, last_word_len: 2 });
        });
        client.retype_last_word().unwrap();
        assert_eq!(client.next_event().unwrap(), HotkeyEvent { index: 3, last_word_len: 0 });
        assert_eq!(client.next_event().unwrap(), HotkeyEvent { index: 4, last_word_len: 2 });
    }

    #[test]
    fn rejection_is_an_error() {
        let mut client = client_with(|mut reader, mut writer| {
            reader.read_line(&mut String::new()).unwrap();
            reply(&mut writer, &Event::Rejected { reason: "too late".into() });
        });
        assert!(matches!(client.retype_last_word(), Err(Error::Rejected(r)) if r == "too late"));
    }

    #[test]
    fn rejected_handshake_is_a_rejection() {
        let dir = std::env::temp_dir().join(format!("keywiz-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("inputd.sock");
        let _ = std::fs::remove_file(&path);
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            BufReader::new(stream.try_clone().unwrap()).read_line(&mut String::new()).unwrap();
            reply(&mut stream, &Event::Rejected { reason: "busy".into() });
        });
        let result = InputdClient::connect(&path);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(matches!(result, Err(Error::Rejected(r)) if r == "busy"));
    }
}
