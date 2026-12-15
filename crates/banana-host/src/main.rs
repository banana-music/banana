use banana_core::queue::Origin;
use banana_core::session::{AccountEvent, Command, Effect, Input, Session};
use banana_ipc::{Inbound, IpcError, OpName, Outbound, PROTOCOL_VERSION, RawEnvelope, Sender};
use serde::{Deserialize, de::IgnoredAny};
use std::io::{self, Read, Write};
use std::process::ExitCode;

mod transport;

use transport::{TransportError, read_frame, write_message};

#[derive(Deserialize)]
struct LogOperation {
    op: OpName,
    #[serde(rename = "payload")]
    _payload: IgnoredAny,
}

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    if !args.next().is_some_and(|arg| arg == "--stdio") || args.next().is_some() {
        return ExitCode::from(2);
    }

    match run(io::stdin().lock(), io::stdout().lock(), io::stderr().lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(TransportError::Protocol) => ExitCode::from(3),
        Err(TransportError::Io) => ExitCode::FAILURE,
    }
}

fn run(
    mut input: impl Read,
    mut output: impl Write,
    mut log: impl Write,
) -> Result<(), TransportError> {
    let mut session = Session::default();
    loop {
        let frame = match read_frame(&mut input) {
            Ok(Some(frame)) => frame,
            Ok(None) => return Ok(()),
            Err(error) => {
                if error == TransportError::Protocol {
                    // Version zero marks a host-generated transport failure.
                    // A partial or invalid header has no trusted IPC metadata.
                    let marker = RawEnvelope {
                        v: 0,
                        id: 0,
                        sender: Sender::Shell,
                        op: OpName::Quit,
                        payload: serde_json::Value::Null,
                    };
                    let _ = writeln!(log, "{}", banana_ipc::log_line(&marker, 0));
                }
                return Err(error);
            }
        };

        let (id, message) = match banana_ipc::decode(&frame.bytes, frame.sender) {
            Ok(decoded) => decoded,
            Err(code) => {
                drop(frame);
                write_message(&mut output, &Outbound::Error { code })?;
                continue;
            }
        };
        let body = &frame.bytes[4..];
        let op = if matches!(message, Inbound::Authorized { .. }) {
            OpName::Authorized
        } else {
            serde_json::from_slice::<LogOperation>(body)
                .map_err(|_| TransportError::Protocol)?
                .op
        };
        let body_len = body.len();
        // Use only validated metadata. log_line does not inspect the payload.
        let envelope = RawEnvelope {
            v: PROTOCOL_VERSION,
            id,
            sender: frame.sender,
            op,
            payload: serde_json::Value::Null,
        };
        drop(frame);
        let _ = writeln!(log, "{}", banana_ipc::log_line(&envelope, body_len));
        if matches!(message, Inbound::Quit) {
            return Ok(());
        }
        relay(&mut session, message, &mut output)?;
    }
}

fn relay(
    session: &mut Session,
    message: Inbound,
    output: &mut impl Write,
) -> Result<(), TransportError> {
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
        Inbound::Activate => return write_message(output, &Outbound::Snapshot(session.snapshot())),
        Inbound::WindowClosed | Inbound::Quit => return Ok(()),
        Inbound::Search { .. }
        | Inbound::Authorized { .. }
        | Inbound::AuthFailed { .. }
        | Inbound::RequestDiagnostics
        | Inbound::TrayAction(_) => {
            return write_message(
                output,
                &Outbound::Error {
                    code: IpcError::NotAllowed,
                },
            );
        }
    };

    let mut sent_snapshot = false;
    for effect in session.handle(input) {
        let message = match effect {
            Effect::State(snapshot) => {
                sent_snapshot = true;
                Outbound::Snapshot(snapshot)
            }
            Effect::Player(command) => Outbound::Player(command),
            Effect::Prompt(prompt) => Outbound::Prompt(prompt),
            Effect::Notice(notice) => Outbound::Notice(notice),
            Effect::Wiped(_) => continue,
        };
        write_message(output, &message)?;
    }
    if needs_snapshot && !sent_snapshot {
        write_message(output, &Outbound::Snapshot(session.snapshot()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
