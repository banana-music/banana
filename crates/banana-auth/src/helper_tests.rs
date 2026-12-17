//! Tests for the Apple Music helper's developer token check.

use crate::AuthError;
use crate::token::{
    CLOCK_SKEW_S, DeveloperToken, MAX_DEV_TOKEN_LIFETIME_S, MAX_HELPER_TOKEN_BYTES,
    validate_byo_developer_token, validate_helper_developer_token,
};
use banana_core::secret::Secret;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Value, json};

const NOW: u64 = 1_800_000_000;

fn b64(value: &Value) -> String {
    URL_SAFE_NO_PAD.encode(serde_json::to_vec(value).expect("json encodes"))
}

fn token(header: &Value, claims: &Value) -> DeveloperToken {
    DeveloperToken::new(Secret::new(format!(
        "{}.{}.c2lnbmF0dXJl",
        b64(header),
        b64(claims)
    )))
}

fn header() -> Value {
    json!({"alg": "ES256", "kid": "KEY1234567"})
}

fn claims() -> Value {
    json!({"iss": "TEAM123456", "iat": NOW - 100, "exp": NOW + 30 * 86_400})
}

fn check(header: &Value, claims: &Value) -> Result<crate::DeveloperTokenClaims, AuthError> {
    validate_helper_developer_token(&token(header, claims), NOW)
}

#[test]
fn a_token_without_origin_is_valid_for_the_helper() {
    let found = check(&header(), &claims()).expect("valid");
    assert_eq!(found.team_id, "TEAM123456");
    assert_eq!(found.key_id, "KEY1234567");
    assert_eq!(found.issued_at, NOW - 100);
    assert_eq!(found.expires_at, NOW + 30 * 86_400);
    assert!(found.origins.is_empty());
    // The same token is not a valid bring-your-own token: that check still needs an origin.
    assert_eq!(
        validate_byo_developer_token(&token(&header(), &claims()), "app-scheme://player", NOW),
        Err(AuthError::MissingOrigin)
    );
}

#[test]
fn an_origin_claim_is_returned_but_not_matched() {
    let mut c = claims();
    c["origin"] = json!(["https://example.invalid"]);
    assert_eq!(
        check(&header(), &c).expect("valid").origins,
        ["https://example.invalid"]
    );
    c["origin"] = json!("not a list");
    assert_eq!(check(&header(), &c), Err(AuthError::Malformed));
    c["origin"] = json!([1, 2]);
    assert_eq!(check(&header(), &c), Err(AuthError::Malformed));
}

#[test]
fn an_expired_token_is_refused() {
    for exp in [NOW - 1, NOW, NOW + 60] {
        let mut c = claims();
        c["exp"] = json!(exp);
        assert_eq!(check(&header(), &c), Err(AuthError::Expired), "exp {exp}");
    }
    let mut c = claims();
    c["exp"] = json!(NOW + 61);
    assert!(check(&header(), &c).is_ok());
}

#[test]
fn a_wrong_algorithm_is_refused() {
    for alg in [
        json!("HS256"),
        json!("RS256"),
        json!("none"),
        json!("es256"),
        Value::Null,
    ] {
        let h = json!({"alg": alg, "kid": "KEY1234567"});
        assert_eq!(check(&h, &claims()), Err(AuthError::Algorithm), "{alg}");
    }
    assert_eq!(
        check(&json!({"kid": "KEY1234567"}), &claims()),
        Err(AuthError::Algorithm)
    );
}

#[test]
fn a_missing_or_empty_kid_is_refused() {
    assert_eq!(
        check(&json!({"alg": "ES256"}), &claims()),
        Err(AuthError::Malformed)
    );
    assert_eq!(
        check(&json!({"alg": "ES256", "kid": ""}), &claims()),
        Err(AuthError::Malformed)
    );
}

#[test]
fn missing_issuer_or_times_are_refused() {
    for field in ["iss", "iat", "exp"] {
        let mut c = claims();
        c.as_object_mut().expect("object").remove(field);
        assert_eq!(check(&header(), &c), Err(AuthError::Malformed), "{field}");
    }
    let mut c = claims();
    c["iss"] = json!("");
    assert_eq!(check(&header(), &c), Err(AuthError::Malformed));
}

#[test]
fn a_lifetime_over_the_apple_maximum_is_refused() {
    let iat = NOW - 100;
    let mut c = claims();
    c["iat"] = json!(iat);
    c["exp"] = json!(iat + MAX_DEV_TOKEN_LIFETIME_S);
    assert!(check(&header(), &c).is_ok());
    c["exp"] = json!(iat + MAX_DEV_TOKEN_LIFETIME_S + 1);
    assert_eq!(check(&header(), &c), Err(AuthError::LifetimeTooLong));
}

#[test]
fn an_issue_time_in_the_future_is_refused() {
    let mut c = claims();
    c["iat"] = json!(NOW + CLOCK_SKEW_S);
    assert!(check(&header(), &c).is_ok());
    c["iat"] = json!(NOW + CLOCK_SKEW_S + 1);
    assert_eq!(check(&header(), &c), Err(AuthError::NotYetValid));
}

#[test]
fn shape_errors_are_malformed() {
    let good = token(&header(), &claims())
        .secret()
        .expose_secret()
        .to_owned();
    let (head, rest) = good.split_once('.').expect("dot");
    let cases = [
        String::new(),
        "a.b".to_owned(),
        format!("{good}.extra"),
        format!(".{rest}"),
        format!("{head}..c2ln"),
        format!("{good}\n"),
        format!(" {good}"),
        format!("{head}.!!!.c2ln"),
        "x".repeat(MAX_HELPER_TOKEN_BYTES + 1),
    ];
    for raw in cases {
        let t = DeveloperToken::new(Secret::new(raw));
        assert_eq!(
            validate_helper_developer_token(&t, NOW).map(|_| ()),
            Err(AuthError::Malformed)
        );
    }
}

#[test]
fn errors_never_carry_token_text() {
    let mut c = claims();
    c["exp"] = json!(NOW - 1);
    let t = token(&header(), &c);
    let error = validate_helper_developer_token(&t, NOW).expect_err("expired");
    let text = format!("{error} {error:?}");
    let raw = t.secret().expose_secret();
    for part in raw.split('.') {
        assert!(!text.contains(part), "error text carries a token part");
    }
}
