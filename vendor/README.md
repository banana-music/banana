# Changed copies of published crates

## symphonia-metadata

The crates.io release 0.6.1 with one commit from Symphonia on top, unchanged: [617c5a6](https://github.com/pdeljanov/Symphonia/commit/617c5a6e8c51da5387357a2d0774de50e3f9e32c), "meta (id3v2): Skip nested CHAP and CTOC frames". The root `Cargo.toml` uses it through `[patch.crates-io]`.

It also carries one change of our own, in `src/id3v2/mod.rs`: when the chapter list is put together, tables of contents are followed 16 levels deep and no further.

Remove it when a Symphonia release contains that commit and has such a limit.

## lofty

The crates.io release 0.26.0 with a change of our own that follows Symphonia's [617c5a6](https://github.com/pdeljanov/Symphonia/commit/617c5a6e8c51da5387357a2d0774de50e3f9e32c): a `CHAP` or `CTOC` frame inside another one is skipped. Other changes of our own keep a tag from taking all the memory or time: compressed ID3v2 frames of one tag are unpacked to 16 MiB in all (those inside a chapter not at all), 2,000 frames of a tag (100 inside a chapter), 2,000 items of an APE tag and 2,000 items of a WAV file's INFO lists are kept, a field that holds several values gives the first 100, and in MPEG, AAC, WAV, AIFF and DFF files only the first four ID3v2 tags are read. They are in `src/id3/v2/` (`read.rs`, `tag.rs`, `frame/`, `items/`), `src/ape/tag/`, `src/iff/wav/tag/read.rs`, `src/tag/mod.rs` and the `read.rs` of `aac`, `mpeg`, `iff/wav`, `iff/aiff` and `iff/dff`. `LICENSE-APACHE` and `LICENSE-MIT` come from Lofty's repository at the 0.26.0 tag, because the package has none.

Remove it when a Lofty release fixes all of this ([#753](https://github.com/Serial-ATA/lofty-rs/pull/753), [#784](https://github.com/Serial-ATA/lofty-rs/issues/784)).
