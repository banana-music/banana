//! The account storefront and the library fingerprint.

use super::*;

/// `GET /v1/me/storefront`: the account's storefront, a two letter lowercase code.
pub fn parse_storefront(value: &Value) -> Result<StorefrontId, AppleJsonError> {
    let root = value.as_object().ok_or(AppleJsonError::NotAnObject)?;
    let data = root
        .get("data")
        .and_then(Value::as_array)
        .ok_or(AppleJsonError::WrongShape)?;
    let first = data
        .first()
        .and_then(Value::as_object)
        .ok_or(AppleJsonError::BadStorefront)?;
    if first.get("type").and_then(Value::as_str) != Some("storefronts") {
        return Err(AppleJsonError::BadStorefront);
    }
    let code = first
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| is_storefront_code(s))
        .ok_or(AppleJsonError::BadStorefront)?;
    StorefrontId::new(code).map_err(|_| AppleJsonError::BadStorefront)
}

/// `GET /v1/me/library/songs`: the account fingerprint of the listener's library, from the library ids of its first songs
/// in API order (see [`crate::library_fingerprint_of`]). `None` for an empty library. An item that is not a library song
/// with a plain id refuses the whole answer: a fingerprint over part of the list could match another account.
pub fn parse_library_fingerprint(value: &Value) -> Result<Option<String>, AppleJsonError> {
    let root = value.as_object().ok_or(AppleJsonError::NotAnObject)?;
    let data = root
        .get("data")
        .and_then(Value::as_array)
        .ok_or(AppleJsonError::WrongShape)?;
    if data.len() > MAX_ITEMS {
        return Err(AppleJsonError::TooLarge);
    }
    let mut ids = Vec::with_capacity(data.len());
    for item in data.iter().take(crate::FINGERPRINT_SONGS) {
        let item = item.as_object().ok_or(AppleJsonError::WrongShape)?;
        let id = item
            .get("id")
            .and_then(Value::as_str)
            .filter(|_| item.get("type").and_then(Value::as_str) == Some("library-songs"))
            .filter(|id| banana_core::ids::LibraryId::new(*id).is_ok() && is_path_segment(id))
            .ok_or(AppleJsonError::WrongShape)?;
        ids.push(id);
    }
    Ok(crate::library_fingerprint_of(ids))
}

/// [`parse_storefront`] for raw text, with the size limit applied first.
pub fn parse_storefront_str(text: &str) -> Result<StorefrontId, AppleJsonError> {
    parse_storefront(&decode(text)?)
}

/// Two lowercase ASCII letters, the only storefront form a helper request path accepts.
pub fn is_storefront_code(s: &str) -> bool {
    s.len() == 2 && s.bytes().all(|b| b.is_ascii_lowercase())
}
