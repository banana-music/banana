//! Redacted diagnostics bundle. Every string passes through a fixed sequence
//! of redaction passes and the result fails closed if a registered secret
//! still appears anywhere.

use crate::OsError;
use banana_core::secret::Secret;
use std::fmt;

/// Token written wherever redaction removes something.
pub const REDACTED: &str = "[REDACTED]";
/// Minimum length of a base64, base64url or hex run that gets redacted.
const LONG_RUN_MIN: usize = 32;
/// Minimum total length of a three-part JWT-shaped string that gets redacted.
const JWT_MIN_TOTAL: usize = 40;

/// Accumulates diagnostics sections and registered secrets.
pub struct DiagnosticsBuilder {
    sections: Vec<(String, String)>,
    secrets: Vec<String>,
}

impl Default for DiagnosticsBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for DiagnosticsBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DiagnosticsBuilder")
            .field("sections", &self.sections.len())
            .field("registered_secrets", &self.secrets.len())
            .finish()
    }
}

/// Finished diagnostics text with secrets removed.
#[derive(Debug)]
pub struct DiagnosticsBundle {
    pub text: String,
}

impl DiagnosticsBuilder {
    pub fn new() -> Self {
        Self {
            sections: Vec::new(),
            secrets: Vec::new(),
        }
    }

    /// Registers a live credential value for exact-match redaction.
    pub fn register_secret(&mut self, s: &Secret) {
        let value = s.expose_secret();
        if !value.is_empty() && !self.secrets.iter().any(|existing| existing == value) {
            self.secrets.push(value.to_owned());
        }
    }

    /// Appends a named section. Redaction happens in `build`.
    pub fn section(&mut self, name: &str, body: &str) {
        self.sections.push((name.to_owned(), body.to_owned()));
    }

    /// Redacts registered secrets, JWT-shaped strings (3 base64url parts, 40+
    /// chars), `Bearer ...`, e-mail addresses, `C:\Users\<name>` and
    /// `/home/<name>` paths, and base64 or hex runs of 32+ chars. Then re-scans;
    /// any registered secret still present -> Err(SecretInDiagnostics). Fail closed.
    pub fn build(self) -> Result<DiagnosticsBundle, OsError> {
        let mut secrets = self.secrets;
        // Longest first so a secret that contains another is removed whole.
        secrets.sort_by_key(|secret| std::cmp::Reverse(secret.len()));

        let mut text = String::new();
        for (name, body) in &self.sections {
            let clean_name = redact(name, &secrets);
            let clean_body = redact(body, &secrets);
            text.push('[');
            text.push_str(&clean_name);
            text.push_str("]\n");
            text.push_str(&clean_body);
            text.push_str("\n\n");
        }

        for secret in &secrets {
            if !secret.is_empty() && text.contains(secret.as_str()) {
                return Err(OsError::SecretInDiagnostics);
            }
        }
        // Fail closed if any pattern would survive a second redaction pass.
        if redact(&text, &secrets) != text {
            return Err(OsError::SecretInDiagnostics);
        }
        Ok(DiagnosticsBundle { text })
    }
}

fn redact(input: &str, secrets: &[String]) -> String {
    let mut text = input.to_owned();
    for secret in secrets {
        if !secret.is_empty() {
            text = text.replace(secret.as_str(), REDACTED);
        }
    }
    let text = redact_bearer(&text);
    let text = redact_jwt(&text);
    let text = redact_emails(&text);
    let text = redact_paths(&text);
    redact_long_runs(&text)
}

fn is_b64url(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')
}

fn is_long_run_byte(byte: u8) -> bool {
    is_b64url(byte) || matches!(byte, b'+' | b'/' | b'=')
}

fn is_local_email_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'%' | b'+' | b'-')
}

fn is_domain_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-')
}

fn push_char(input: &str, index: usize, out: &mut String) -> usize {
    let ch = input[index..]
        .chars()
        .next()
        .expect("index sits on a char boundary");
    out.push(ch);
    index + ch.len_utf8()
}

fn redact_bearer(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < bytes.len() {
        if i + 7 <= bytes.len()
            && bytes[i..i + 6].eq_ignore_ascii_case(b"bearer")
            && bytes[i + 6].is_ascii_whitespace()
            && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric())
        {
            let mut j = i + 6;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            let start = j;
            if input[start..].starts_with(REDACTED) {
                out.push_str(&input[i..start + REDACTED.len()]);
                i = start + REDACTED.len();
                continue;
            }
            while j < bytes.len()
                && !bytes[j].is_ascii_whitespace()
                && !matches!(
                    bytes[j],
                    b'"' | b'\'' | b'<' | b'>' | b')' | b']' | b'}' | b',' | b';'
                )
            {
                j += 1;
            }
            if j > start {
                out.push_str("Bearer ");
                out.push_str(REDACTED);
                i = j;
                continue;
            }
        }
        i = push_char(input, i, &mut out);
    }
    out
}

fn redact_jwt(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < bytes.len() {
        if is_b64url(bytes[i]) && (i == 0 || !is_b64url(bytes[i - 1])) {
            let mut parts_end = [0usize; 3];
            let mut cursor = i;
            let mut ok = true;
            for (slot_index, slot) in parts_end.iter_mut().enumerate() {
                let start = cursor;
                while cursor < bytes.len() && is_b64url(bytes[cursor]) {
                    cursor += 1;
                }
                if cursor == start {
                    ok = false;
                    break;
                }
                *slot = cursor;
                if slot_index < 2 {
                    if cursor < bytes.len() && bytes[cursor] == b'.' {
                        cursor += 1;
                    } else {
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                let total = parts_end[2] - i;
                if total >= JWT_MIN_TOTAL {
                    out.push_str(REDACTED);
                    i = parts_end[2];
                    continue;
                }
            }
        }
        i = push_char(input, i, &mut out);
    }
    out
}

fn redact_emails(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < bytes.len() {
        // Find the next '@' at or after i.
        let Some(offset) = bytes[i..].iter().position(|&b| b == b'@') else {
            out.push_str(&input[i..]);
            break;
        };
        let at = i + offset;
        let mut local_start = at;
        while local_start > i && is_local_email_byte(bytes[local_start - 1]) {
            local_start -= 1;
        }
        let mut domain_end = at + 1;
        while domain_end < bytes.len() && is_domain_byte(bytes[domain_end]) {
            domain_end += 1;
        }
        while domain_end > at + 1 && matches!(bytes[domain_end - 1], b'.' | b'-') {
            domain_end -= 1;
        }
        let local = &input[local_start..at];
        let domain = &input[at + 1..domain_end];
        let valid_domain = domain.len() >= 3
            && !domain.starts_with('.')
            && !domain.ends_with('.')
            && !domain.contains("..")
            && domain.rfind('.').is_some_and(|dot| {
                domain[dot + 1..].len() >= 2
                    && domain[dot + 1..].bytes().all(|b| b.is_ascii_alphabetic())
            });
        if !local.is_empty() && valid_domain {
            out.push_str(&input[i..local_start]);
            out.push_str(REDACTED);
            i = domain_end;
        } else {
            out.push_str(&input[i..=at]);
            i = at + 1;
        }
    }
    out
}

/// A profile component ends at a separator, a closing quote, or the end of
/// the line. A terminal unquoted path is ambiguous, so redact through the line.
///
/// Inside a single-quoted path, an apostrophe after a letter stays in the
/// profile name when any of these holds:
/// - it is followed directly by a letter (`Zoë d'Arcy`, `Sean O'Connor`);
/// - it is a one-word possessive: followed by a space and one word that runs
///   straight to a path separator, a closing single quote, or the end of input
///   (`Chris Jones' Laptop\...`, `Chris Jones' Laptop'`, EOF);
/// - it starts a multi-word or non-letter possessive: before the next single
///   quote or the end of the line, a path separator follows a non-space
///   character, with no `:`, `"`, or control character in between. That case
///   is ambiguous, so redaction stays inside the quote through its closing
///   quote and covers the whole quoted path (`Chris Jones' Big Laptop\x'`,
///   `Chris Jones' 2\x'`).
///
/// Any other apostrophe closes the quote, so prose after a quoted name such as
/// `single 'D:\Users\Chris' and keep this` stays visible. The lookahead stops
/// at the next single quote, the end of the line, `:`, `"`, or a separator
/// preceded by whitespace, so it never reaches across prose or a separate
/// quoted path later on the same line. The scan is one forward pass with at
/// most one pending apostrophe, so it stays linear and never backtracks.
fn profile_name_end(input: &str, start: usize, quote: Option<char>) -> Option<usize> {
    let tail = &input[start..];
    let quoted = quote == Some('\'');
    let mut through_quote = false;
    let mut pending_apostrophe: Option<usize> = None;
    let mut pos = 0usize;
    while pos < tail.len() {
        let ch = tail[pos..]
            .chars()
            .next()
            .expect("position sits on a char boundary");
        let len = ch.len_utf8();
        if let Some(apostrophe) = pending_apostrophe {
            if ch == '\'' && quoted {
                // A letter-following apostrophe such as `O'Connor` can sit in
                // the middle of the pending phrase; any other quote ends the
                // lookahead before a separator was found.
                let before_letter = tail[..pos]
                    .chars()
                    .next_back()
                    .is_some_and(char::is_alphabetic);
                let after_letter = tail[pos + len..]
                    .chars()
                    .next()
                    .is_some_and(char::is_alphabetic);
                if before_letter && after_letter {
                    pos += len;
                    continue;
                }
                return (apostrophe > 0).then_some(start + apostrophe);
            }
            if ch == ':' || ch == '"' || ch.is_control() {
                return (apostrophe > 0).then_some(start + apostrophe);
            }
            if matches!(ch, '\\' | '/') {
                let attached = tail[..pos]
                    .chars()
                    .next_back()
                    .is_some_and(|previous| !previous.is_whitespace());
                if attached {
                    pending_apostrophe = None;
                    through_quote = true;
                    pos += len;
                    continue;
                }
                return (apostrophe > 0).then_some(start + apostrophe);
            }
            pos += len;
            continue;
        }
        if matches!(ch, '\\' | '/') {
            if through_quote {
                pos += len;
                continue;
            }
            return (pos > 0).then_some(start + pos);
        }
        if ch == '"' || ch.is_control() {
            return (pos > 0).then_some(start + pos);
        }
        if quoted && ch == '\'' {
            match apostrophe_role(tail, pos) {
                ApostropheRole::Internal => {
                    pos += len;
                    continue;
                }
                ApostropheRole::Closing => return (pos > 0).then_some(start + pos),
                ApostropheRole::QuotedPathCandidate => {
                    pending_apostrophe = Some(pos);
                    pos += len;
                    continue;
                }
            }
        }
        pos += len;
    }
    if let Some(apostrophe) = pending_apostrophe {
        return (apostrophe > 0).then_some(start + apostrophe);
    }
    (!tail.is_empty()).then_some(start + tail.len())
}

/// How an apostrophe inside a single-quoted profile component is classified
/// by the local rules. See [`profile_name_end`] for the full rule.
enum ApostropheRole {
    /// Part of the name under the letter-following or one-word possessive rule.
    Internal,
    /// Closes the quoted profile component at this apostrophe.
    Closing,
    /// Needs the forward lookahead for a longer or non-letter possessive.
    QuotedPathCandidate,
}

/// Classifies the apostrophe at `offset` in `tail` using the local rules.
fn apostrophe_role(tail: &str, offset: usize) -> ApostropheRole {
    let Some(previous) = tail[..offset].chars().next_back() else {
        return ApostropheRole::Closing;
    };
    if !previous.is_alphabetic() {
        return ApostropheRole::Closing;
    }
    // The apostrophe is ASCII, so its UTF-8 length is one byte.
    let after = &tail[offset + 1..];
    let mut chars = after.chars();
    match chars.next() {
        Some(next) if next.is_alphabetic() => ApostropheRole::Internal,
        Some(' ') => {
            if let Some(first) = chars.next().filter(|ch| ch.is_alphabetic()) {
                let word_tail = &after[' '.len_utf8() + first.len_utf8()..];
                let terminator = word_tail
                    .char_indices()
                    .find(|&(_, ch)| ch.is_whitespace() || matches!(ch, '\\' | '/' | '\''));
                match terminator {
                    None => return ApostropheRole::Internal,
                    Some((_, '\\' | '/' | '\'')) => return ApostropheRole::Internal,
                    Some(_) => {}
                }
            }
            ApostropheRole::QuotedPathCandidate
        }
        _ => ApostropheRole::QuotedPathCandidate,
    }
}

fn redact_paths(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < bytes.len() {
        let quote = match i.checked_sub(1).map(|previous| bytes[previous]) {
            Some(b'\'') => Some('\''),
            _ => None,
        };
        // Windows profile prefix: <drive>:\Users\<name> or with forward slashes.
        if i + 9 <= bytes.len()
            && bytes[i].is_ascii_alphabetic()
            && bytes[i + 1] == b':'
            && matches!(bytes[i + 2], b'\\' | b'/')
            && bytes[i + 3..i + 8].eq_ignore_ascii_case(b"Users")
            && matches!(bytes[i + 8], b'\\' | b'/')
        {
            if let Some(name_end) = profile_name_end(input, i + 9, quote) {
                out.push_str(REDACTED);
                i = name_end;
                continue;
            }
        }
        // Unix home prefix: /home/<name>.
        if bytes[i..].starts_with(b"/home/") {
            if let Some(name_end) = profile_name_end(input, i + 6, quote) {
                out.push_str(REDACTED);
                i = name_end;
                continue;
            }
        }
        i = push_char(input, i, &mut out);
    }
    out
}

fn redact_long_runs(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < bytes.len() {
        if is_long_run_byte(bytes[i]) && (i == 0 || !is_long_run_byte(bytes[i - 1])) {
            let mut end = i;
            while end < bytes.len() && is_long_run_byte(bytes[end]) {
                end += 1;
            }
            if end - i >= LONG_RUN_MIN {
                out.push_str(REDACTED);
            } else {
                out.push_str(&input[i..end]);
            }
            i = end;
            continue;
        }
        i = push_char(input, i, &mut out);
    }
    out
}
