//! Public SoundCloud permalinks used by the official widget.

mod account;
mod catalog;

pub use account::{AccountSession, Authorization, Tokens};
mod oembed;

pub use catalog::Catalog;

pub use oembed::{
    Artwork, ArtworkFetcher, ArtworkKind, HttpOEmbed, MAX_ARTWORK_BYTES, Metadata, OEmbedFetcher,
    artwork, metadata,
};

pub use banana_core::soundcloud::{InvalidPermalink, Permalink};
