# Third-party notices

- [Symphonia](https://github.com/pdeljanov/Symphonia) is used under the [Mozilla Public License 2.0](https://www.mozilla.org/MPL/2.0/). Banana uses the published Symphonia crates unmodified, except `symphonia-metadata` 0.6.1: it is a changed copy that carries Symphonia's [fix for nested chapter tags](https://github.com/pdeljanov/Symphonia/commit/617c5a6e8c51da5387357a2d0774de50e3f9e32c) and a change of our own that limits how deep tables of contents are followed. Its source is in [vendor/symphonia-metadata](https://github.com/banana-music/banana/tree/main/vendor/symphonia-metadata).
- [Lofty](https://github.com/Serial-ATA/lofty-rs) is available under the MIT license or the Apache License 2.0. Banana uses a changed copy of the published 0.26.0, which skips chapter frames that sit inside other chapter frames, and limits what compressed frames may unpack to, how many frames, items and values it keeps from a tag, and how many tags it reads from one file. Its source is in [vendor/lofty](https://github.com/banana-music/banana/tree/main/vendor/lofty).
- The SoundCloud logos in `ui/img/` are SoundCloud's attribution assets from its [buttons and logos page](https://developers.soundcloud.com/docs/api/buttons-logos), shipped unaltered and shown only to credit SoundCloud items, linked to the work. SoundCloud and its logo are trademarks of SoundCloud.
- The word in the logo shown for GTA VI songs (`ui/img/gta-logo.svg`) is artwork made with Pricedown by [Typodermic Fonts](https://typodermicfonts.com). Banana ships no font file for it.
- [chardetng](https://github.com/hsivonen/chardetng) and [encoding_rs](https://github.com/hsivonen/encoding_rs) read `.lrc` files saved in older encodings. Both are available under the MIT license or the Apache License 2.0; encoding_rs also includes data under the BSD 3-Clause license. Banana uses the published, unmodified crates.
- [walkdir](https://github.com/BurntSushi/walkdir) is available under the Unlicense or MIT license. The source distribution includes both license texts.
- [symphonia-adapter-libopus](https://github.com/aschey/symphonia-adapters) is available under the MIT license or the Apache License 2.0. Banana uses the published, unmodified crate.
- [libopus](https://opus-codec.org/) 1.6.1 decodes Opus files. It is built into Banana from the sources in the [opusic-sys](https://github.com/DoumanAsh/opusic-sys) crate, which has the same license:

```text
Copyright 2001-2023 Xiph.Org, Skype Limited, Octasic,
                    Jean-Marc Valin, Timothy B. Terriberry,
                    CSIRO, Gregory Maxwell, Mark Borgerding,
                    Erik de Castro Lopo, Mozilla, Amazon

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:

- Redistributions of source code must retain the above copyright
notice, this list of conditions and the following disclaimer.

- Redistributions in binary form must reproduce the above copyright
notice, this list of conditions and the following disclaimer in the
documentation and/or other materials provided with the distribution.

- Neither the name of Internet Society, IETF or IETF Trust, nor the
names of specific contributors, may be used to endorse or promote
products derived from this software without specific prior written
permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
``AS IS'' AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT OWNER
OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF
LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING
NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS
SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

Opus is subject to the royalty-free patent licenses which are
specified at:

Xiph.Org Foundation:
https://datatracker.ietf.org/ipr/1524/

Microsoft Corporation:
https://datatracker.ietf.org/ipr/1914/

Broadcom Corporation:
https://datatracker.ietf.org/ipr/1526/
```
