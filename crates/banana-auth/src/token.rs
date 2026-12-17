//! Token types and the bring-your-own developer token check.

use crate::AuthError;
use banana_core::secret::Secret;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::Deserialize;

/// Identifies the app. Distinct type; no conversion to or from `MusicUserToken`.
#[derive(Clone, Debug)]
pub struct DeveloperToken(Secret);

impl DeveloperToken {
    pub fn new(s: Secret) -> Self {
        Self(s)
    }

    pub fn secret(&self) -> &Secret {
        &self.0
    }
}

/// Authorizes one listener. Distinct type.
#[derive(Clone, Debug)]
pub struct MusicUserToken(Secret);

impl MusicUserToken {
    /// 1..=4096 bytes, no whitespace.
    pub fn new(s: Secret) -> Result<Self, AuthError> {
        let value = s.expose_secret();
        if value.is_empty() || value.len() > 4096 || value.chars().any(char::is_whitespace) {
            return Err(AuthError::BadUserToken);
        }
        Ok(Self(s))
    }

    pub fn secret(&self) -> &Secret {
        &self.0
    }
}

/// Decoded claims of a developer token, for display and diagnostics only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeveloperTokenClaims {
    pub team_id: String,
    pub key_id: String,
    pub issued_at: u64,
    pub expires_at: u64,
    pub origins: Vec<String>,
}

/// Allowed clock skew for the issue time, in seconds.
pub const CLOCK_SKEW_S: u64 = 300;
/// Apple's upper bound for a developer token lifetime, in seconds.
pub const MAX_DEV_TOKEN_LIFETIME_S: u64 = 15_777_000;

#[derive(Deserialize)]
struct JwtHeader {
    alg: Option<String>,
    kid: Option<String>,
}

#[derive(Deserialize)]
struct JwtClaims {
    iss: Option<String>,
    iat: Option<u64>,
    exp: Option<u64>,
    origin: Option<serde_json::Value>,
}

/// Longest developer token the helper check accepts. Apple's tokens are a few
/// hundred bytes; the Windows credential blob limit is 2560 bytes.
pub const MAX_HELPER_TOKEN_BYTES: usize = 2048;

/// The fields every developer token check needs, before any origin rule.
struct Decoded {
    team_id: String,
    key_id: String,
    issued_at: u64,
    expires_at: u64,
    origin: Option<serde_json::Value>,
}

/// Splits and decodes the JWT, then requires alg ES256, a non-empty kid, a
/// non-empty iss, and the iat and exp claims. The signature is not verified.
fn decode(raw: &str) -> Result<Decoded, AuthError> {
    let mut parts = raw.split('.');
    let (Some(header_part), Some(claims_part), Some(signature_part), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(AuthError::Malformed);
    };
    if header_part.is_empty() || claims_part.is_empty() || signature_part.is_empty() {
        return Err(AuthError::Malformed);
    }

    let header_bytes = URL_SAFE_NO_PAD
        .decode(header_part)
        .map_err(|_| AuthError::Malformed)?;
    let claims_bytes = URL_SAFE_NO_PAD
        .decode(claims_part)
        .map_err(|_| AuthError::Malformed)?;

    let header: JwtHeader =
        serde_json::from_slice(&header_bytes).map_err(|_| AuthError::Malformed)?;
    if header.alg.as_deref() != Some("ES256") {
        return Err(AuthError::Algorithm);
    }
    let key_id = header
        .kid
        .filter(|k| !k.is_empty())
        .ok_or(AuthError::Malformed)?;

    let claims: JwtClaims =
        serde_json::from_slice(&claims_bytes).map_err(|_| AuthError::Malformed)?;
    let team_id = claims
        .iss
        .filter(|iss| !iss.is_empty())
        .ok_or(AuthError::Malformed)?;
    let issued_at = claims.iat.ok_or(AuthError::Malformed)?;
    let expires_at = claims.exp.ok_or(AuthError::Malformed)?;
    Ok(Decoded {
        team_id,
        key_id,
        issued_at,
        expires_at,
        origin: claims.origin,
    })
}

/// The time rules shared by both checks: an expiry more than 60 seconds ahead,
/// an issue time no more than `CLOCK_SKEW_S` ahead, and a lifetime within
/// `MAX_DEV_TOKEN_LIFETIME_S`.
fn check_times(decoded: &Decoded, now_s: u64) -> Result<(), AuthError> {
    if decoded.expires_at <= now_s.saturating_add(60) {
        return Err(AuthError::Expired);
    }
    if decoded.issued_at > now_s.saturating_add(CLOCK_SKEW_S) {
        return Err(AuthError::NotYetValid);
    }
    if decoded.expires_at.saturating_sub(decoded.issued_at) > MAX_DEV_TOKEN_LIFETIME_S {
        return Err(AuthError::LifetimeTooLong);
    }
    Ok(())
}

/// Developer token check for the Apple Music helper. The helper page runs on a
/// private custom scheme, which is not a web origin, so the token carries no
/// `origin` claim and this check has no origin rule. Everything else matches
/// [`validate_byo_developer_token`]: alg ES256, a non-empty kid and iss, iat and
/// exp, an expiry more than 60 seconds ahead, an issue time no more than
/// `CLOCK_SKEW_S` ahead and a lifetime within `MAX_DEV_TOKEN_LIFETIME_S`. On
/// top of that the token is at most [`MAX_HELPER_TOKEN_BYTES`] long and has no
/// whitespace. An `origin` claim, if present, must still be a list of strings;
/// it is returned in the claims and not matched. The signature is not verified.
pub fn validate_helper_developer_token(
    token: &DeveloperToken,
    now_s: u64,
) -> Result<DeveloperTokenClaims, AuthError> {
    let raw = token.secret().expose_secret();
    if raw.len() > MAX_HELPER_TOKEN_BYTES || raw.chars().any(char::is_whitespace) {
        return Err(AuthError::Malformed);
    }
    let decoded = decode(raw)?;
    let origins: Vec<String> = match &decoded.origin {
        None => Vec::new(),
        Some(value) => serde_json::from_value(value.clone()).map_err(|_| AuthError::Malformed)?,
    };
    check_times(&decoded, now_s)?;
    Ok(DeveloperTokenClaims {
        team_id: decoded.team_id,
        key_id: decoded.key_id,
        issued_at: decoded.issued_at,
        expires_at: decoded.expires_at,
        origins,
    })
}

/// Bring-your-own developer token check. Decodes header and claims without
/// verifying the signature. Requires alg ES256 and a non-empty kid, an expiry
/// more than 60 seconds ahead, an issue time no more than `CLOCK_SKEW_S`
/// ahead, a lifetime within `MAX_DEV_TOKEN_LIFETIME_S`, and an `origin` claim
/// that contains `expected_origin` exactly.
pub fn validate_byo_developer_token(
    token: &DeveloperToken,
    expected_origin: &str,
    now_s: u64,
) -> Result<DeveloperTokenClaims, AuthError> {
    let raw = token.secret().expose_secret();
    let decoded = decode(raw)?;

    let origin_value = decoded.origin.clone().ok_or(AuthError::MissingOrigin)?;
    let origins: Vec<String> =
        serde_json::from_value(origin_value).map_err(|_| AuthError::Malformed)?;
    if origins.is_empty() {
        return Err(AuthError::MissingOrigin);
    }

    check_times(&decoded, now_s)?;
    if expected_origin.is_empty()
        || expected_origin == "*"
        || !origins.iter().any(|origin| origin == expected_origin)
    {
        return Err(AuthError::OriginMismatch);
    }

    Ok(DeveloperTokenClaims {
        team_id: decoded.team_id,
        key_id: decoded.key_id,
        issued_at: decoded.issued_at,
        expires_at: decoded.expires_at,
        origins,
    })
}
