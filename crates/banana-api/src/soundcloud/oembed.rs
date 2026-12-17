use super::Permalink;
use crate::ApiError;
use banana_core::track::PlainText;
use serde::Deserialize;
use std::{io::Read, time::Duration};
use ureq::Agent;
use url::Url;

const MAX_RESPONSE_BYTES: u64 = 64 * 1024;
const TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Metadata {
    pub title: PlainText,
    pub author: PlainText,
    pub thumbnail_url: Option<String>,
}

/// Even test fetchers receive only a constructed, canonical endpoint URL.
pub trait OEmbedFetcher {
    fn fetch(&self, url: &Url) -> Result<Vec<u8>, ApiError>;
}

#[derive(Debug)]
pub struct HttpOEmbed(Agent);

impl HttpOEmbed {
    pub fn new() -> Self {
        Self(
            Agent::config_builder()
                .timeout_global(Some(TIMEOUT))
                .https_only(true)
                .max_redirects(0)
                .max_response_header_size(16 * 1024)
                .http_status_as_error(false)
                .build()
                .new_agent(),
        )
    }
}

impl Default for HttpOEmbed {
    fn default() -> Self {
        Self::new()
    }
}

impl OEmbedFetcher for HttpOEmbed {
    fn fetch(&self, url: &Url) -> Result<Vec<u8>, ApiError> {
        if url.scheme() != "https"
            || url.host_str() != Some("soundcloud.com")
            || url.path() != "/oembed"
            || url.port().is_some()
            || url.fragment().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err(ApiError::Decode);
        }
        let response = self
            .0
            .get(url.as_str())
            .call()
            .map_err(|_| ApiError::Offline)?;
        match response.status().as_u16() {
            200 => {}
            401 => return Err(ApiError::Unauthorized),
            403 => return Err(ApiError::Forbidden),
            404 => return Err(ApiError::NotFound),
            429 => {
                return Err(ApiError::RateLimited {
                    retry_after_ms: None,
                });
            }
            status @ 500..=599 => return Err(ApiError::Server { status }),
            _ => return Err(ApiError::Decode),
        }
        if response
            .body()
            .content_length()
            .is_some_and(|len| len > MAX_RESPONSE_BYTES)
        {
            return Err(ApiError::Decode);
        }
        let mut bytes = Vec::new();
        response
            .into_body()
            .into_reader()
            .take(MAX_RESPONSE_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| ApiError::Offline)?;
        Ok(bytes)
    }
}

pub fn metadata(fetcher: &impl OEmbedFetcher, permalink: &Permalink) -> Result<Metadata, ApiError> {
    let mut url = Url::parse("https://soundcloud.com/oembed").expect("static oEmbed URL");
    url.query_pairs_mut()
        .append_pair("format", "json")
        .append_pair("url", permalink.as_str());
    let bytes = fetcher.fetch(&url)?;
    if bytes.len() as u64 > MAX_RESPONSE_BYTES {
        return Err(ApiError::Decode);
    }
    // Keep literal credit text and validate the optional artwork URL.
    #[derive(Deserialize)]
    struct Response {
        title: PlainText,
        author_name: PlainText,
        thumbnail_url: Option<String>,
    }
    let response: Response = serde_json::from_slice(&bytes).map_err(|_| ApiError::Decode)?;
    if response.title.as_str().is_empty() || response.author_name.as_str().is_empty() {
        return Err(ApiError::Decode);
    }
    Ok(Metadata {
        title: response.title,
        author: response.author_name,
        thumbnail_url: response.thumbnail_url.as_deref().and_then(thumbnail_url),
    })
}

// Only a public SoundCloud artwork URL reaches the snapshot. The host never
// fetches it or forwards arbitrary embed markup.
fn thumbnail_url(value: &str) -> Option<String> {
    if value.len() > 512 {
        return None;
    }
    let url = Url::parse(value).ok()?;
    let domain = url.host_str()?.strip_suffix(".sndcdn.com")?;
    let edge = domain.strip_prefix('i')?;
    (url.scheme() == "https"
        && !edge.is_empty()
        && edge.bytes().all(|b| b.is_ascii_digit())
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none())
    .then(|| url.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Response(Vec<u8>);
    impl OEmbedFetcher for Response {
        fn fetch(&self, url: &Url) -> Result<Vec<u8>, ApiError> {
            assert_eq!(
                url.as_str(),
                "https://soundcloud.com/oembed?format=json&url=https%3A%2F%2Fsoundcloud.com%2Fartist%2Fsets%2Flist"
            );
            Ok(self.0.clone())
        }
    }

    #[test]
    fn maps_literal_metadata_and_discards_default_embed_markup() {
        let permalink = Permalink::parse("https://www.soundcloud.com/artist/sets/list").unwrap();
        let response = Response(br#"{"title":" <mix> ","author_name":"A\u0000B","html":"<iframe src='https://example.test/'>","thumbnail_url":"file:///secret"}"#.to_vec());
        let result = metadata(&response, &permalink).unwrap();
        assert_eq!(result.title.as_str(), "<mix>");
        assert_eq!(result.author.as_str(), "AB");
        assert_eq!(result.thumbnail_url, None);
        let with_art = Response(br#"{"title":"Mix","author_name":"Artist","thumbnail_url":"https://i1.sndcdn.com/artworks-mix.jpg"}"#.to_vec());
        assert_eq!(
            metadata(&with_art, &permalink)
                .unwrap()
                .thumbnail_url
                .as_deref(),
            Some("https://i1.sndcdn.com/artworks-mix.jpg")
        );
    }

    #[test]
    fn rejects_oversize_and_missing_or_empty_credits() {
        let permalink = Permalink::parse("https://soundcloud.com/artist/sets/list").unwrap();
        for invalid in [
            vec![b' '; 64 * 1024 + 1],
            br#"{"title":"Track"}"#.to_vec(),
            br#"{"title":" ","author_name":"Artist"}"#.to_vec(),
        ] {
            assert_eq!(
                metadata(&Response(invalid), &permalink),
                Err(ApiError::Decode)
            );
        }
    }
}
