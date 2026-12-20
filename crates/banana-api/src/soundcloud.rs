//! Public SoundCloud permalinks used by the official widget.

mod catalog;
mod oembed;

pub use catalog::Catalog;

pub use oembed::{
    Artwork, ArtworkFetcher, ArtworkKind, HttpOEmbed, MAX_ARTWORK_BYTES, Metadata, OEmbedFetcher,
    artwork, metadata,
};

pub use banana_core::soundcloud::{InvalidPermalink, Permalink};
