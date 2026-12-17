//! Public SoundCloud permalinks used by the official widget.

mod oembed;

pub use oembed::{HttpOEmbed, Metadata, OEmbedFetcher, metadata};

pub use banana_core::soundcloud::{InvalidPermalink, Permalink};
