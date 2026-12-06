//! Protocol state of one agent connection: handshake, hotkey validation and
//! the emit window (security rules in `keywiz_core::ipc`).

use std::time::{Duration, Instant};

use keywiz_core::Hotkey;
use keywiz_core::ipc::{EmitCommand, Event, PROTOCOL_VERSION, Request};

/// `Emit` is accepted only this long after a hotkey press.
pub const EMIT_WINDOW: Duration = Duration::from_secs(2);
const MAX_HOTKEYS: usize = 256;

/// What the server should do with a request.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    Reply(Event),
    /// Apply, then reply `Done`.
    SetHotkeys(Vec<Hotkey>),
    /// Emit, then reply `Done`.
    Emit(EmitCommand),
    /// Reply, then close the connection.
    Close(Event),
}

#[derive(Debug, Default)]
pub struct Session {
    greeted: bool,
    last_hotkey: Option<Instant>,
}

impl Session {
    pub fn hotkey_pressed(&mut self, now: Instant) {
        self.last_hotkey = Some(now);
    }

    pub fn handle(&mut self, request: Request, now: Instant) -> Step {
        let reject = |reason: &str| Step::Reply(Event::Rejected { reason: reason.to_owned() });
        if !self.greeted {
            return match request {
                Request::Hello { version } if version == PROTOCOL_VERSION => {
                    self.greeted = true;
                    Step::Reply(Event::Ready { version: PROTOCOL_VERSION })
                }
                Request::Hello { version } => Step::Close(Event::Rejected {
                    reason: format!(
                        "protocol version {version} unsupported, need {PROTOCOL_VERSION}"
                    ),
                }),
                _ => Step::Close(Event::Rejected { reason: "say hello first".into() }),
            };
        }
        match request {
            Request::Hello { .. } => reject("already greeted"),
            Request::SetHotkeys { hotkeys } => {
                if hotkeys.len() > MAX_HOTKEYS {
                    return reject(&format!("at most {MAX_HOTKEYS} hotkeys"));
                }
                if let Some(hk) = hotkeys.iter().find(|hk| !hk.is_capture_safe()) {
                    return reject(&format!("hotkey {hk} is not capture-safe"));
                }
                Step::SetHotkeys(hotkeys)
            }
            Request::Emit { command } => {
                let recent = self.last_hotkey.is_some_and(|t| now.duration_since(t) <= EMIT_WINDOW);
                if recent {
                    Step::Emit(command)
                } else {
                    reject("emit is only allowed right after a hotkey press")
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn greeted() -> Session {
        let mut s = Session::default();
        s.handle(Request::Hello { version: PROTOCOL_VERSION }, Instant::now());
        s
    }

    fn is_rejected(step: &Step) -> bool {
        matches!(step, Step::Reply(Event::Rejected { .. }))
    }

    #[test]
    fn handshake_first() {
        let now = Instant::now();
        let mut s = Session::default();
        let step = s.handle(Request::SetHotkeys { hotkeys: vec![] }, now);
        assert!(matches!(step, Step::Close(Event::Rejected { .. })));
        let step = Session::default().handle(Request::Hello { version: 999 }, now);
        assert!(matches!(step, Step::Close(Event::Rejected { .. })));
        let step = s.handle(Request::Hello { version: PROTOCOL_VERSION }, now);
        assert_eq!(step, Step::Reply(Event::Ready { version: PROTOCOL_VERSION }));
        assert!(is_rejected(&s.handle(Request::Hello { version: PROTOCOL_VERSION }, now)));
    }

    #[test]
    fn only_capture_safe_hotkeys() {
        let mut s = greeted();
        let now = Instant::now();
        let ok = vec!["Alt+a".parse().unwrap(), "End".parse().unwrap()];
        assert_eq!(
            s.handle(Request::SetHotkeys { hotkeys: ok.clone() }, now),
            Step::SetHotkeys(ok)
        );
        let bad = vec!["Alt+a".parse().unwrap(), "Shift+a".parse().unwrap()];
        assert!(is_rejected(&s.handle(Request::SetHotkeys { hotkeys: bad }, now)));
        let many = vec!["Alt+a".parse().unwrap(); MAX_HOTKEYS + 1];
        assert!(is_rejected(&s.handle(Request::SetHotkeys { hotkeys: many }, now)));
    }

    #[test]
    fn emit_only_shortly_after_a_hotkey() {
        let mut s = greeted();
        let t0 = Instant::now();
        let emit = || Request::Emit { command: EmitCommand::RetypeLastWord };
        assert!(is_rejected(&s.handle(emit(), t0)), "no hotkey yet");
        s.hotkey_pressed(t0);
        assert_eq!(
            s.handle(emit(), t0 + Duration::from_millis(500)),
            Step::Emit(EmitCommand::RetypeLastWord)
        );
        assert!(is_rejected(&s.handle(emit(), t0 + EMIT_WINDOW + Duration::from_millis(1))));
    }
}
