//! OAuth requests for the SoundCloud broker.
use super::catalog::{Catalog, Results, tracks};
use crate::ApiError;
use banana_core::track::{PlainText, TrackMeta};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};
use url::Url;
use zeroize::{Zeroize, Zeroizing};

const CALLBACK: &str = "banana://soundcloud/callback";
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(10 * 60);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BrokerStatus {
    pub available: bool,
    client_id: Option<String>,
    redirect_uri: Option<String>,
}

pub struct Authorization {
    pub url: Url,
    verifier: Zeroizing<String>,
    state: String,
    started: Instant,
}

#[derive(Deserialize, Serialize)]
pub struct Tokens {
    access_token: String,
    refresh_token: String,
    pub expires_in: u64,
}

impl std::fmt::Debug for Authorization {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Authorization").finish_non_exhaustive()
    }
}

impl std::fmt::Debug for Tokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tokens").finish_non_exhaustive()
    }
}

impl Tokens {
    /// Encodes the token pair into a zeroizing JSON buffer for OS credential storage.
    pub fn to_json_bytes(&self) -> Result<Zeroizing<Vec<u8>>, ApiError> {
        serde_json::to_vec(self)
            .map(Zeroizing::new)
            .map_err(|_| ApiError::Decode)
    }

    /// Decodes a token pair previously stored by [`Tokens::to_json_bytes`].
    pub fn from_json_bytes(bytes: &[u8]) -> Result<Self, ApiError> {
        let tokens: Self = serde_json::from_slice(bytes).map_err(|_| ApiError::Decode)?;
        if tokens.access_token.is_empty() || tokens.refresh_token.is_empty() {
            return Err(ApiError::Decode);
        }
        Ok(tokens)
    }
}

impl Drop for Tokens {
    fn drop(&mut self) {
        self.access_token.zeroize();
        self.refresh_token.zeroize();
    }
}

/// Keeps one signed-in account in memory and replaces its refresh token on rotation.
#[derive(Debug)]
pub struct AccountSession {
    tokens: Tokens,
    received_at: Instant,
}

impl AccountSession {
    pub fn new(tokens: Tokens) -> Self {
        Self {
            tokens,
            received_at: Instant::now(),
        }
    }

    /// Current tokens for persisting to the OS credential store after sign-in or rotation.
    pub fn tokens(&self) -> &Tokens {
        &self.tokens
    }

    pub fn name(&mut self, catalog: &Catalog) -> Result<PlainText, ApiError> {
        self.request(catalog, Catalog::account_name)
    }

    pub fn likes(&mut self, catalog: &Catalog) -> Result<(Vec<TrackMeta>, bool), ApiError> {
        self.request(catalog, Catalog::account_likes)
    }

    pub fn disconnect(mut self, catalog: &Catalog) -> Result<(), ApiError> {
        self.request(catalog, Catalog::disconnect_account)
    }

    fn request<T>(
        &mut self,
        catalog: &Catalog,
        read: impl Fn(&Catalog, &Tokens) -> Result<T, ApiError>,
    ) -> Result<T, ApiError> {
        let refresh_after = Duration::from_secs(self.tokens.expires_in.saturating_sub(30));
        if self.received_at.elapsed() >= refresh_after {
            self.refresh(catalog)?;
            return read(catalog, &self.tokens);
        }
        match read(catalog, &self.tokens) {
            Err(ApiError::Unauthorized) => {
                self.refresh(catalog)?;
                read(catalog, &self.tokens)
            }
            result => result,
        }
    }

    fn refresh(&mut self, catalog: &Catalog) -> Result<(), ApiError> {
        *self = Self::new(catalog.refresh_account(&self.tokens)?);
        Ok(())
    }
}

impl Catalog {
    pub fn begin_sign_in(&self) -> Result<Authorization, ApiError> {
        let status = self.get::<BrokerStatus>("/v1/status", None)?;
        Authorization::new(status)
    }

    pub fn finish_sign_in(
        &self,
        pending: &mut Option<Authorization>,
        callback: &str,
    ) -> Result<Tokens, ApiError> {
        let authorization = pending.as_ref().ok_or(ApiError::Cancelled)?;
        let code = match authorization.code(callback) {
            Ok(code) => code,
            Err(ApiError::Cancelled) => {
                pending.take();
                return Err(ApiError::Cancelled);
            }
            Err(error) => return Err(error),
        };
        // Consume the verified state before making the one-time code exchange.
        let authorization = pending.take().ok_or(ApiError::Cancelled)?;
        #[derive(Serialize)]
        struct Exchange<'a> {
            code: &'a str,
            verifier: &'a str,
        }
        self.post_json(
            "/v1/oauth/exchange",
            &Exchange {
                code: &code,
                verifier: &authorization.verifier,
            },
        )
    }

    pub fn refresh_account(&self, tokens: &Tokens) -> Result<Tokens, ApiError> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Refresh<'a> {
            refresh_token: &'a str,
        }
        self.post_json(
            "/v1/oauth/refresh",
            &Refresh {
                refresh_token: &tokens.refresh_token,
            },
        )
    }

    pub fn account_name(&self, tokens: &Tokens) -> Result<PlainText, ApiError> {
        #[derive(Deserialize)]
        struct Profile {
            username: String,
        }
        let profile: Profile = self.account_request("/v1/me", &tokens.access_token, false)?;
        let name = PlainText::sanitize(&profile.username.chars().take(64).collect::<String>());
        if name.as_str().is_empty() {
            return Err(ApiError::Decode);
        }
        Ok(name)
    }

    pub fn account_likes(&self, tokens: &Tokens) -> Result<(Vec<TrackMeta>, bool), ApiError> {
        let results: Results =
            self.account_request("/v1/me/likes/tracks", &tokens.access_token, false)?;
        let more = results.more;
        Ok((tracks(results, 50), more))
    }

    pub fn disconnect_account(&self, tokens: &Tokens) -> Result<(), ApiError> {
        #[derive(Deserialize)]
        struct Status {
            disconnected: bool,
        }
        let status: Status = self.account_request("/v1/disconnect", &tokens.access_token, true)?;
        if !status.disconnected {
            return Err(ApiError::Decode);
        }
        Ok(())
    }
}

impl Authorization {
    fn new(status: BrokerStatus) -> Result<Self, ApiError> {
        let client_id = status
            .client_id
            .filter(|id| !id.is_empty())
            .ok_or(ApiError::Offline)?;
        if !status.available || status.redirect_uri.as_deref() != Some(CALLBACK) {
            return Err(ApiError::Offline);
        }
        let mut verifier_bytes = Zeroizing::new([0; 32]);
        let mut state_bytes = [0; 32];
        getrandom::fill(&mut *verifier_bytes).map_err(|_| ApiError::Offline)?;
        getrandom::fill(&mut state_bytes).map_err(|_| ApiError::Offline)?;
        let verifier = Zeroizing::new(URL_SAFE_NO_PAD.encode(*verifier_bytes));
        let state = URL_SAFE_NO_PAD.encode(state_bytes);
        let hash = Sha256::digest(verifier.as_bytes());
        let challenge = URL_SAFE_NO_PAD.encode(hash);
        let mut url =
            Url::parse("https://secure.soundcloud.com/authorize").map_err(|_| ApiError::Decode)?;
        url.query_pairs_mut().extend_pairs([
            ("client_id", client_id.as_str()),
            ("redirect_uri", CALLBACK),
            ("response_type", "code"),
            ("code_challenge", challenge.as_str()),
            ("code_challenge_method", "S256"),
            ("state", state.as_str()),
        ]);
        Ok(Self {
            url,
            verifier,
            state,
            started: Instant::now(),
        })
    }

    fn code(&self, callback: &str) -> Result<Zeroizing<String>, ApiError> {
        if self.started.elapsed() >= SIGN_IN_TIMEOUT {
            return Err(ApiError::Cancelled);
        }
        if callback.len() > 8192 {
            return Err(ApiError::Decode);
        }
        let (address, _) = callback.split_once('?').ok_or(ApiError::Decode)?;
        if address != CALLBACK {
            return Err(ApiError::Decode);
        }
        let url = Url::parse(callback).map_err(|_| ApiError::Decode)?;
        if url.fragment().is_some() {
            return Err(ApiError::Decode);
        }
        let mut code = None;
        let mut state = None;
        let mut denial = None;
        for (key, value) in url.query_pairs() {
            match key.as_ref() {
                "code" if code.is_none() && !value.is_empty() => {
                    code = Some(Zeroizing::new(value.into_owned()))
                }
                "state" if state.is_none() => state = Some(value),
                "error" if denial.is_none() && !value.is_empty() => denial = Some(value),
                "code" | "state" | "error" => return Err(ApiError::Unauthorized),
                _ => {}
            }
        }
        if state.as_deref() != Some(self.state.as_str()) {
            return Err(ApiError::Unauthorized);
        }
        if code.is_none() && denial.as_deref() == Some("access_denied") {
            return Err(ApiError::Cancelled);
        }
        if denial.is_some() {
            return Err(ApiError::Unauthorized);
        }
        code.ok_or(ApiError::Unauthorized)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_the_registered_callback_with_one_matching_state_and_code() {
        let authorization = Authorization::new(BrokerStatus {
            available: true,
            client_id: Some("mock-client".into()),
            redirect_uri: Some(CALLBACK.into()),
        })
        .unwrap();
        let good = format!("{CALLBACK}?code=mock-code&state={}", authorization.state);
        assert_eq!(authorization.code(&good).unwrap().as_str(), "mock-code");
        for invalid in [
            good.replace("soundcloud", "other"),
            good.replace(&authorization.state, "other"),
            format!("{good}&code=second-code"),
            format!("{good}&state=second-state"),
            format!("{good}#fragment"),
            format!("{good}&error=access_denied"),
        ] {
            assert!(authorization.code(&invalid).is_err());
        }
        let denied = format!(
            "{CALLBACK}?error=access_denied&state={}",
            authorization.state
        );
        assert_eq!(authorization.code(&denied), Err(ApiError::Cancelled));
        assert_eq!(
            authorization.code(&denied.replace(&authorization.state, "other")),
            Err(ApiError::Unauthorized)
        );
        assert_eq!(authorization.url.host_str(), Some("secure.soundcloud.com"));
        assert!(
            authorization
                .url
                .as_str()
                .contains("code_challenge_method=S256")
        );
        assert!(
            !authorization
                .url
                .as_str()
                .contains(authorization.verifier.as_str())
        );
    }
}
