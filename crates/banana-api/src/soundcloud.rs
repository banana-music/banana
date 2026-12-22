//! Public SoundCloud permalinks used by the official widget.

mod oembed;

pub(crate) use oembed::typed_artwork;
pub use oembed::{
    Artwork, ArtworkFetcher, ArtworkKind, HttpOEmbed, MAX_ARTWORK_BYTES, Metadata, OEmbedFetcher,
    artwork, cover_url, large_cover_url, metadata,
};

pub use banana_core::soundcloud::{InvalidPermalink, Permalink};
