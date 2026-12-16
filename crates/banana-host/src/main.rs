use banana_host::{HostMode, Router};
use banana_ipc::{Inbound, OpName, Outbound, PROTOCOL_VERSION, RawEnvelope, Sender};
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
    let mut router = Router::new(HostMode::HeadlessTest);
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
        for outbound in router.relay_with_id(id, message) {
            write_message(&mut output, &outbound)?;
        }
        for line in router.drain_log() {
            let _ = writeln!(log, "{line}");
        }
        if router.quit_requested() {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests;
