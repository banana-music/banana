//! Public catalog reads from Banana's SoundCloud broker.
use super::Permalink;
use crate::ApiError;
use banana_core::{
    ids::TrackIdentity,
    track::{PlainText, TrackMeta},
};
use serde::{Deserialize, de::DeserializeOwned};
use std::{io::Read, time::Duration};
use url::Url;

const MAX_RESPONSE: u64 = 64 * 1024;
const MAX_ROWS: usize = 25;

#[derive(Debug)]
pub struct Catalog {
    origin: Url,
    agent: ureq::Agent,
}

impl Catalog {
    pub fn new(origin: &str) -> Result<Self, ApiError> {
        let origin = Url::parse(origin).map_err(|_| ApiError::Decode)?;
        if origin.scheme() != "https"
            || origin.host_str().is_none()
            || !origin.username().is_empty()
            || origin.password().is_some()
            || origin.path() != "/"
            || origin.query().is_some()
            || origin.fragment().is_some()
        {
            return Err(ApiError::Decode);
        }
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(10)))
            .https_only(true)
            .max_redirects(0)
            .max_response_header_size(16 * 1024)
            .http_status_as_error(false)
            .build()
            .new_agent();
        Ok(Self { origin, agent })
    }

    pub fn available(&self) -> Result<bool, ApiError> {
        #[derive(Deserialize)]
        struct Status {
            available: bool,
        }
        Ok(self.get::<Status>("/v1/status", None)?.available)
    }

    pub fn search(&self, query: &str) -> Result<Vec<TrackMeta>, ApiError> {
        let query = query.trim();
        if query.is_empty() || query.len() > 120 {
            return Err(ApiError::Decode);
        }
        let results = self.get("/v1/search", Some(("q", query)))?;
        Ok(tracks(results))
    }

    fn get<T: DeserializeOwned>(
        &self,
        path: &str,
        query: Option<(&str, &str)>,
    ) -> Result<T, ApiError> {
        let mut url = self.origin.clone();
        url.set_path(path);
        if let Some((name, value)) = query {
            url.query_pairs_mut().append_pair(name, value);
        }
        let response = self
            .agent
            .get(url.as_str())
            .call()
            .map_err(|_| ApiError::Offline)?;
        match response.status().as_u16() {
            200 => {}
            429 => {
                let retry_after_ms = response
                    .headers()
                    .get("retry-after")
                    .and_then(|header| header.to_str().ok())
                    .and_then(|seconds| seconds.parse::<u64>().ok())
                    .and_then(|seconds| seconds.checked_mul(1000));
                return Err(ApiError::RateLimited { retry_after_ms });
            }
            status @ 500..=599 => return Err(ApiError::Server { status }),
            _ => return Err(ApiError::Decode),
        }
        let mut bytes = Vec::new();
        response
            .into_body()
            .into_reader()
            .take(MAX_RESPONSE + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| ApiError::Offline)?;
        if bytes.len() as u64 > MAX_RESPONSE {
            return Err(ApiError::Decode);
        }
        serde_json::from_slice(&bytes).map_err(|_| ApiError::Decode)
    }
}

#[derive(Deserialize)]
struct Results {
    items: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Item {
    permalink: Permalink,
    title: PlainText,
    uploader: PlainText,
    duration_ms: u32,
}

fn tracks(results: Results) -> Vec<TrackMeta> {
    let mut seen = std::collections::HashSet::new();
    results
        .items
        .into_iter()
        .take(MAX_ROWS)
        .filter_map(|row| serde_json::from_value::<Item>(row).ok())
        .filter(|row| {
            !row.permalink.is_playlist()
                && !row.title.as_str().is_empty()
                && !row.uploader.as_str().is_empty()
                && seen.insert(row.permalink.clone())
        })
        .map(|row| TrackMeta {
            identity: TrackIdentity::SoundCloud(row.permalink),
            library_id: None,
            title: row_text(&row.title),
            artist: row_text(&row.uploader),
            album: None,
            duration_ms: (row.duration_ms > 0).then_some(row.duration_ms),
        })
        .collect()
}

fn row_text(value: &PlainText) -> PlainText {
    let value = value.as_str();
    let mut end = value.len().min(256);
    while !value.is_char_boundary(end) {
        end -= 1;
    }
    PlainText::sanitize(&value[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_requires_an_https_origin() {
        for origin in [
            "http://example.test",
            "https://user@example.test",
            "https://example.test/path",
            "https://example.test/?q=x",
            "https://example.test/#x",
        ] {
            assert!(Catalog::new(origin).is_err());
        }
        assert!(Catalog::new("https://example.test").is_ok());
    }

    #[test]
    fn search_drops_duplicates_and_entries_without_public_track_credit() {
        let good = serde_json::json!({
            "permalink": "https://soundcloud.com/artist/track",
            "title": "Track", "uploader": "Artist", "durationMs": 48000
        });
        let mut playlist = good.clone();
        playlist["permalink"] = "https://soundcloud.com/artist/sets/mix".into();
        let mut no_credit = good.clone();
        no_credit["permalink"] = "https://soundcloud.com/artist/other".into();
        no_credit["uploader"] = "".into();
        let rows = tracks(Results {
            items: vec![playlist, no_credit, good.clone(), good],
        });
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].title.as_str(), "Track");
        assert_eq!(rows[0].duration_ms, Some(48000));
    }
}
