//! Core-thread router: owns the session and turns decoded messages into
//! outbound messages, without touching any I/O.

use banana_core::account::{AccountMatch, WipeReason};
use banana_core::queue::Origin;
use banana_core::session::{AccountEvent, Command, Effect, Input, QueueSnapshot, Session};
use banana_ipc::{Inbound, IpcError, Outbound, Sender};

/// Demo starts with an authorized session. Live stays locked until sign-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostMode {
    Demo,
    Live,
}

#[derive(Debug)]
pub struct Router {
    session: Session,
    mode: HostMode,
    wiped: Vec<WipeReason>,
}

impl Router {
    pub fn new(mode: HostMode) -> Self {
        let mut session = Session::default();
        if mode == HostMode::Demo {
            // The setup effects are not part of any client conversation.
            let _ = session.handle(Input::Account(AccountEvent::Reauthorized {
                result: AccountMatch::Confirmed,
            }));
        }
        Self {
            session,
            mode,
            wiped: Vec::new(),
        }
    }

    pub fn mode(&self) -> HostMode {
        self.mode
    }

    pub fn snapshot(&self) -> QueueSnapshot {
        self.session.snapshot()
    }

    /// Decodes one frame (length prefix plus JSON body) from `sender`'s channel.
    pub fn handle(&mut self, sender: Sender, frame: &[u8]) -> Vec<Outbound> {
        match banana_ipc::decode(frame, sender) {
            Ok((_id, message)) => self.relay(message),
            Err(code) => vec![Outbound::Error { code }],
        }
    }

    pub fn relay(&mut self, message: Inbound) -> Vec<Outbound> {
        let (input, needs_snapshot) = match message {
            Inbound::Command(command) => {
                // UI metadata never assigns a core lane position.
                let command = match command {
                    Command::PlayNow { track, .. } => Command::PlayNow {
                        track,
                        origin: Origin::Pick,
                    },
                    command => command,
                };
                (Input::Command(command), true)
            }
            Inbound::PlayerReport(report) => (Input::Player(report), false),
            Inbound::SignOut => (Input::Account(AccountEvent::SignedOut), true),
            Inbound::Activate => return vec![Outbound::Snapshot(self.session.snapshot())],
            Inbound::WindowClosed | Inbound::Quit => return Vec::new(),
            Inbound::Search { .. }
            | Inbound::Authorized { .. }
            | Inbound::AuthFailed { .. }
            | Inbound::RequestDiagnostics
            | Inbound::TrayAction(_) => {
                return vec![Outbound::Error {
                    code: IpcError::NotAllowed,
                }];
            }
        };

        let (mut outbound, sent_snapshot) = self.apply(input);
        if needs_snapshot && !sent_snapshot {
            outbound.push(Outbound::Snapshot(self.session.snapshot()));
        }
        outbound
    }

    /// Feeds the clock to the session so a pending handoff can complete.
    pub fn tick(&mut self, now_ms: u64) -> Vec<Outbound> {
        self.apply(Input::Tick { now_ms }).0
    }

    /// Wipe completions since the last call, for the app to coordinate.
    pub fn take_wiped(&mut self) -> Vec<WipeReason> {
        std::mem::take(&mut self.wiped)
    }

    /// Runs one input and maps its effects. The flag says a snapshot was sent.
    fn apply(&mut self, input: Input) -> (Vec<Outbound>, bool) {
        let mut outbound = Vec::new();
        let mut sent_snapshot = false;
        for effect in self.session.handle(input) {
            outbound.push(match effect {
                Effect::State(snapshot) => {
                    sent_snapshot = true;
                    Outbound::Snapshot(snapshot)
                }
                Effect::Player(command) => Outbound::Player(command),
                Effect::Prompt(prompt) => Outbound::Prompt(prompt),
                Effect::Notice(notice) => Outbound::Notice(notice),
                Effect::Wiped(reason) => {
                    self.wiped.push(reason);
                    continue;
                }
            });
        }
        (outbound, sent_snapshot)
    }
}
