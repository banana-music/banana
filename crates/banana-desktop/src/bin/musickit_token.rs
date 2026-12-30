//! `banana-musickit-token`: stores the Apple Music developer token in Windows Credential Manager, or on a Mac in
//! Banana's data folder, or removes it.
//!
//!   <mint script> | banana-musickit-token        reads one token from stdin, checks it, stores it
//!   banana-musickit-token --remove               deletes the stored token
//!
//! The token is read only from a pipe, never from the keyboard (it would show on screen) or the command line (other
//! processes can read it). On success the only output is `stored, expires <date>`. Nothing prints the token.

use std::io::{self, IsTerminal, Write};
use std::process::ExitCode;

use banana_desktop::apple::token::{self, CredentialVault, TokenVault};

const USAGE: &str =
    "usage: <mint script> | banana-musickit-token\n       banana-musickit-token --remove";

fn say(line: &str) {
    let _ = writeln!(io::stdout().lock(), "{line}");
}

fn complain(line: &str) {
    let _ = writeln!(io::stderr().lock(), "banana-musickit-token: {line}");
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let vault = CredentialVault::new();
    match args.as_slice() {
        [] => store(&vault),
        [flag] if flag == "--remove" => match vault.remove() {
            Ok(true) => {
                say("removed");
                ExitCode::SUCCESS
            }
            Ok(false) => {
                say("nothing was stored");
                ExitCode::SUCCESS
            }
            Err(_) => {
                complain(&format!(
                    "{} refused to remove the token",
                    token::TOKEN_KEEPER
                ));
                ExitCode::from(3)
            }
        },
        _ => {
            complain(USAGE);
            ExitCode::from(64)
        }
    }
}

fn store(vault: &dyn TokenVault) -> ExitCode {
    let stdin = io::stdin();
    if stdin.is_terminal() {
        complain("pipe the token in from the mint script; it is not read from the keyboard");
        return ExitCode::from(64);
    }
    let Ok(input) = token::read_bounded(stdin.lock()) else {
        complain("could not read standard input");
        return ExitCode::from(2);
    };
    match token::import(vault, &input, token::unix_now()) {
        Ok(expires_at) => {
            say(&format!(
                "stored, expires {}",
                token::format_utc(expires_at)
            ));
            ExitCode::SUCCESS
        }
        Err(error @ token::ImportError::Store) => {
            complain(&format!("not stored: {error}"));
            ExitCode::from(3)
        }
        Err(error) => {
            complain(&format!("not stored: {error}"));
            ExitCode::from(2)
        }
    }
}
