//! Public SoundCloud permalinks used by the official widget.

mod oembed;

pub(crate) use oembed::typed_artwork;
pub use oembed::{
    Artwork, ArtworkFetcher, ArtworkKind, HttpOEmbed, MAX_ARTWORK_BYTES, Metadata, OEmbedFetcher,
    artwork, banner_url, cover_url, large_cover_url, metadata, public_thumbnail,
};

pub use banana_core::soundcloud::{InvalidPermalink, Permalink};
/// The address type of [`OEmbedFetcher`] and [`ArtworkFetcher`], so a fetcher can be written without another dependency.
pub use url::Url;
