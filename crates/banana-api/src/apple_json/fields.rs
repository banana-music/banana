//! Field and identity checks shared by every Apple parser: text, counts, ids, paths and offsets.

use super::*;

/// A song id that is safe in a request path and in `setQueue`: 1 to [`MAX_CATALOG_ID_BYTES`] of letters, digits, `.`, `_`
/// and `-`, no `..`, and at least one letter or digit, so it can never be `.` or `-` (a `.` segment folds a path into its
/// parent).
pub fn is_catalog_song_id(s: &str) -> bool {
    (1..=MAX_CATALOG_ID_BYTES).contains(&s.len()) && !s.contains("..") && is_path_segment(s)
}

/// One plain path segment: letters, digits, `.`, `_` and `-`, with at least one letter or digit.
pub(super) fn is_path_segment(seg: &str) -> bool {
    seg.bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        && seg.bytes().any(|b| b.is_ascii_alphanumeric())
}

/// A read path the helper accepts, as `/v1/me...` or `/v1/catalog/<two lowercase letters>/...`: at most 256 bytes, plain
/// segments only, no `..`, no query. The same rules as the helper's own request check, plus a letter or digit in every segment.
pub(super) fn is_read_path(p: &str) -> bool {
    if p.len() > 256 || p.contains("..") {
        return false;
    }
    let Some(rest) = p.strip_prefix("/v1/") else {
        return false;
    };
    let tail = if let Some(r) = rest.strip_prefix("me") {
        r
    } else if let Some(r) = rest.strip_prefix("catalog/") {
        match r.get(..2) {
            Some(code) if is_storefront_code(code) => &r[2..],
            _ => return false,
        }
    } else {
        return false;
    };
    (tail.is_empty() || tail.starts_with('/')) && tail.split('/').skip(1).all(is_path_segment)
}

/// The `offset` of an Apple `next` link, or `None` when the link is not a read path the helper accepts followed by a query with
/// exactly one `offset` that is 1 to 9 digits.
pub(super) fn next_offset(next: &str) -> Option<u32> {
    if next.len() > MAX_NEXT_LINK_BYTES {
        return None;
    }
    let (path, query) = next.split_once('?')?;
    if !is_read_path(path) {
        return None;
    }
    let mut offsets = query
        .split('&')
        .filter_map(|pair| pair.strip_prefix("offset="));
    let value = offsets.next()?;
    if offsets.next().is_some()
        || !(1..=9).contains(&value.len())
        || !value.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    value.parse().ok()
}

pub(super) fn decode(text: &str) -> Result<Value, AppleJsonError> {
    if text.len() > MAX_RESPONSE_BYTES {
        return Err(AppleJsonError::TooLarge);
    }
    serde_json::from_str(text).map_err(|_| AppleJsonError::Json)
}

#[expect(
    clippy::large_enum_variant,
    reason = "a parse result lives only until its song is pushed to the bounded list; boxing every song buys nothing"
)]
pub(super) enum Item {
    Playable(AppleSong),
    Unplayable,
    Malformed,
}

/// A field that may be missing: absent or `null` is `Absent`, the wrong type or an oversized string is `Bad`.
pub(super) enum Field<T> {
    Absent,
    Bad,
    Value(T),
}

pub(super) fn text_field<'a>(obj: &'a Map<String, Value>, key: &str) -> Field<&'a str> {
    match obj.get(key) {
        None | Some(Value::Null) => Field::Absent,
        Some(Value::String(s)) if s.len() <= MAX_TEXT_INPUT_BYTES => Field::Value(s),
        Some(_) => Field::Bad,
    }
}

/// Removes what `PlainText::sanitize` leaves: bidirectional marks, embeds, overrides and isolates (a title that flips the text
/// after it), the line and paragraph separators, and the byte order mark.
pub(super) fn is_spoofing(c: char) -> bool {
    matches!(
        c,
        '\u{061C}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{FEFF}'
    )
}

/// The display form of an untrusted text.
pub fn clean_text(s: &str) -> PlainText {
    let kept: String = s.chars().filter(|c| !is_spoofing(*c)).collect();
    PlainText::sanitize(&kept)
}

// ========== Home and Library browse reads ==========

/// A language tag for Apple's `l` parameter: two or three lowercase letters followed by up to a few 1 to 8 character
/// subtags, at most [`MAX_LANGUAGE_TAG_BYTES`]. Never a locale with an underscore or punctuation beyond `-`.
pub fn is_language_tag(s: &str) -> bool {
    if s.len() > MAX_LANGUAGE_TAG_BYTES {
        return false;
    }
    let mut parts = s.split('-');
    let Some(first) = parts.next() else {
        return false;
    };
    (2..=3).contains(&first.len())
        && first.bytes().all(|b| b.is_ascii_lowercase())
        && parts.all(|p| (1..=8).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// An id safe in a request path segment or as a typed identity: 1 to 128 ASCII letters, digits, `.`, `_` or `-`, no `..`,
/// and at least one letter or digit. Library playlist, album, recommendation and genre ids use this; catalog song ids use the
/// stricter [`is_catalog_song_id`].
pub fn is_apple_resource_id(s: &str) -> bool {
    (1..=128).contains(&s.len())
        && !s.contains("..")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        && s.bytes().any(|b| b.is_ascii_alphanumeric())
}

/// An id of an Apple Music station. Every one starts with `ra.`.
pub fn is_station_id(s: &str) -> bool {
    s.starts_with("ra.") && is_apple_resource_id(s)
}

pub(super) fn clean_required(attrs: &Map<String, Value>, key: &str) -> Option<PlainText> {
    match text_field(attrs, key) {
        Field::Value(s) => {
            let text = clean_text(s);
            (!text.as_str().is_empty()).then_some(text)
        }
        _ => None,
    }
}

pub(super) fn clean_optional(
    attrs: &Map<String, Value>,
    key: &str,
) -> Result<Option<PlainText>, ()> {
    match text_field(attrs, key) {
        Field::Absent => Ok(None),
        Field::Value(s) => {
            let text = clean_text(s);
            Ok((!text.as_str().is_empty()).then_some(text))
        }
        Field::Bad => Err(()),
    }
}

pub(super) fn optional_bool_field(
    attrs: &Map<String, Value>,
    key: &str,
) -> Result<Option<bool>, ()> {
    match attrs.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(value)) => Ok(Some(*value)),
        Some(_) => Err(()),
    }
}

pub(super) fn optional_count(attrs: &Map<String, Value>, key: &str) -> Result<Option<u32>, ()> {
    match attrs.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => n
            .as_u64()
            .filter(|v| *v <= 1_000_000)
            .and_then(|v| u32::try_from(v).ok())
            .map(Some)
            .ok_or(()),
        Some(_) => Err(()),
    }
}

/// A count for an optional library card field: a missing, null, non-integral or out-of-range value becomes `None` rather
/// than discarding the card. An integer or decimal integer string is kept.
pub(super) fn optional_count_lenient(attrs: &Map<String, Value>, key: &str) -> Option<u32> {
    match attrs.get(key)? {
        Value::Number(n) => n
            .as_u64()
            .or_else(|| {
                n.as_f64()
                    .filter(|v| v.fract() == 0.0 && *v >= 0.0)
                    .map(|v| v as u64)
            })
            .filter(|v| *v <= 1_000_000)
            .and_then(|v| u32::try_from(v).ok()),
        Value::String(s) => s.trim().parse::<u32>().ok().filter(|v| *v <= 1_000_000),
        _ => None,
    }
}

pub(super) fn optional_duration(attrs: &Map<String, Value>) -> Result<Option<u32>, ()> {
    match attrs.get("durationInMillis") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => n
            .as_u64()
            .filter(|ms| *ms <= MAX_DURATION_MS)
            .and_then(|ms| u32::try_from(ms).ok())
            .map(Some)
            .ok_or(()),
        Some(_) => Err(()),
    }
}

/// The optional `meta.total` count several library responses carry. Missing or malformed stays `None`.
pub(super) fn meta_total(root: &Map<String, Value>) -> Option<u32> {
    root.get("meta")
        .and_then(Value::as_object)
        .and_then(|meta| meta.get("total"))
        .and_then(Value::as_u64)
        .filter(|n| *n <= 1_000_000)
        .and_then(|n| u32::try_from(n).ok())
}

pub(super) fn resource_types(attrs: &Map<String, Value>) -> Result<Vec<String>, ()> {
    match attrs.get("resourceTypes") {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) if items.len() <= 16 => items
            .iter()
            .map(|v| match v {
                Value::String(s)
                    if (1..=32).contains(&s.len())
                        && s.bytes()
                            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') =>
                {
                    Ok(s.clone())
                }
                _ => Err(()),
            })
            .collect(),
        _ => Err(()),
    }
}
