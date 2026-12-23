//! Background cover downloads: the queue of cover sources, its fair order, and the art threads.

use super::*;

/// Downloads, checks and stores artwork. The real one is the banana-apple fetcher with the desktop's in-memory store.
pub(crate) struct ArtPipe {
    pub(crate) fetcher: Arc<dyn ArtFetcher>,
    pub(crate) store: Arc<MemoryArt>,
}

impl ArtPipe {
    /// The image's `/art/` path, or `None` when it could not be fetched, is not a JPEG or PNG within the size limit, or
    /// the account cleanup epoch moved on while the download ran.
    pub(super) fn fetch(&self, url: &ArtworkUrl, epoch: u64) -> Option<String> {
        self.fetch_with(url, MAX_ART_BYTES, move |store, source, kind, bytes| {
            store.insert_at(epoch, source, kind, bytes)
        })
        .ok()
    }

    /// Like [`ArtPipe::fetch`], for a search, artist or browse cover: the shared cover byte limit and list.
    #[cfg(test)]
    pub(super) fn fetch_thumb(&self, url: &ArtworkUrl, epoch: u64) -> Option<String> {
        match self.fetch_cover(url, epoch, false) {
            ArtFetched::Stored(path) => Some(path),
            _ => None,
        }
    }

    /// Downloads a background cover and says how it ended. A `small` one is a smaller side than usual and is kept under a
    /// name of its own.
    pub(super) fn fetch_cover(&self, url: &ArtworkUrl, epoch: u64, small: bool) -> ArtFetched {
        self.fetch_with(url, COVER_MAX_BYTES, move |store, source, kind, bytes| {
            if small {
                store.insert_thumb_at(epoch, &format!("{source}{SMALL_COVER_SUFFIX}"), kind, bytes)
            } else {
                store.insert_thumb_at(epoch, source, kind, bytes)
            }
        })
        .map_or_else(|ended| ended, ArtFetched::Stored)
    }

    pub(super) fn fetch_with(
        &self,
        url: &ArtworkUrl,
        limit: u64,
        put: impl FnOnce(&MemoryArt, &str, ArtKind, Vec<u8>) -> Option<String>,
    ) -> Result<String, ArtFetched> {
        let bytes = self.fetcher.fetch(url).map_err(|error| match error {
            ArtError::Fetch => ArtFetched::Failed,
            ArtError::TooLarge => ArtFetched::TooBig,
            ArtError::NotAnImage => ArtFetched::Rejected,
        })?;
        if bytes.len() as u64 > limit {
            return Err(ArtFetched::TooBig);
        }
        let kind = match sniff(&bytes).ok_or(ArtFetched::Rejected)? {
            banana_apple::art::ArtKind::Jpeg => ArtKind::Jpeg,
            banana_apple::art::ArtKind::Png => ArtKind::Png,
        };
        // Stored under the canonical source key, so a cover resolved by Rust and a playback URL resolved by the helper
        // find the same image even when their raw URL strings differ. The address it came from is kept beside it, so a
        // large cover can be derived for the path the page shows.
        let path = put(&self.store, &art_source_key(url), kind, bytes).ok_or(ArtFetched::Stale)?;
        self.store.set_origin(&path, url.as_str());
        Ok(path)
    }

    /// A high-resolution cover: its type and bytes, or why there are none. [`ArtError::Fetch`] says nothing about the
    /// image; the others mean it is not a JPEG or PNG within [`MAX_HIRES_ART_BYTES`]. The worker stores it only while the
    /// account that asked is still the current one.
    pub(super) fn fetch_hires(&self, url: &ArtworkUrl) -> Result<(ArtKind, Vec<u8>), ArtError> {
        let bytes = self.fetcher.fetch_hires(url)?;
        if bytes.len() as u64 > MAX_HIRES_ART_BYTES {
            return Err(ArtError::TooLarge);
        }
        let kind = match sniff(&bytes).ok_or(ArtError::NotAnImage)? {
            banana_apple::art::ArtKind::Jpeg => ArtKind::Jpeg,
            banana_apple::art::ArtKind::Png => ArtKind::Png,
        };
        Ok((kind, bytes))
    }
}

/// The thumbnail address of an artwork template, when there is one Banana may fetch.
pub(super) fn thumb_source(template: Option<&ArtworkTemplate>) -> Option<ArtworkUrl> {
    template
        .and_then(|template| template.resolve(THUMB_EDGE))
        .and_then(|url| ArtworkUrl::parse(&url))
}

/// A wide banner or transparent wordmark address from an editorial template, only when the template can be resolved at
/// that box and format without stretching a fixed thumbnail.
pub(super) fn editorial_source(
    template: Option<&ArtworkTemplate>,
    (width, height): (u16, u16),
    png: bool,
) -> Option<ArtworkUrl> {
    template
        .and_then(|template| template.resolve_editorial(width, height, png))
        .and_then(|url| ArtworkUrl::parse(&url))
}

/// The scheduler and store key of an artwork URL. The helper leaves `{c}` in a playback URL while Rust resolves it
/// to `bb`, and either side may name a different edge, so the raw resolved URLs cannot be compared directly. Only a
/// recognised CDN rendition under `/image/thumb/` with filename `<size>x<size>bb.<ext>` or `<size>x<size>{c}.<ext>`
/// has its leading size and crop placeholder normalised; other paths, filename shapes, query strings and fragments
/// stay exact.
pub(super) fn art_source_key(url: &ArtworkUrl) -> String {
    let text = url.as_str();
    let rest = text.strip_prefix("https://").unwrap_or(text);
    let (before_suffix, suffix) = match rest.find(['?', '#']) {
        Some(at) => (&rest[..at], &rest[at..]),
        None => (rest, ""),
    };
    let Some(slash) = before_suffix.find('/') else {
        return rest.to_owned();
    };
    let (origin, path) = before_suffix.split_at(slash);
    let Some(last_slash) = path.rfind('/') else {
        return rest.to_owned();
    };
    let (directories, file) = path.split_at(last_slash + 1);
    let file = if directories.starts_with("/image/thumb/") {
        normalize_art_rendition(file)
    } else {
        file.to_owned()
    };
    format!("{origin}{directories}{file}{suffix}")
}

/// Aliases only the Apple/helper artwork rendition filename shape: digits-x-digits followed by `bb` or `{c}` and a
/// jpg/jpeg/png extension. Anything else, such as `300x300-original.jpg`, stays exact so unrelated assets cannot share
/// cached bytes.
pub(super) fn normalize_art_rendition(file: &str) -> String {
    let bytes = file.as_bytes();
    let mut width = 0;
    while width < bytes.len() && bytes[width].is_ascii_digit() {
        width += 1;
    }
    if width == 0
        || width + 1 >= bytes.len()
        || !bytes[width].eq_ignore_ascii_case(&b'x')
        || !bytes[width + 1].is_ascii_digit()
    {
        return file.to_owned();
    }
    let mut height = width + 1;
    while height < bytes.len() && bytes[height].is_ascii_digit() {
        height += 1;
    }
    let rest = &file[height..];
    let (crop, tail) = if let Some(tail) = rest.strip_prefix("bb") {
        ("bb", tail)
    } else if let Some(tail) = rest.strip_prefix("{c}") {
        ("bb", tail)
    } else {
        return file.to_owned();
    };
    let Some(extension) = tail.strip_prefix('.') else {
        return file.to_owned();
    };
    if !matches!(extension, "jpg" | "jpeg" | "png") {
        return file.to_owned();
    }
    format!("{{w}}x{{h}}{crop}.{extension}")
}

impl<P: HelperPort> Worker<P> {
    /// The playing item `entry` was waiting for a thumbnail download of `source`. With the thumbnail it takes a copy of
    /// it; without one (too big for a thumbnail, or a failed download) it fetches the image itself, as it always did.
    pub(super) fn play_art_after_thumb(
        &mut self,
        entry: EntryId,
        source: &str,
        url: &ArtworkUrl,
        have_image: bool,
        out: &mut Vec<WorkerOut>,
    ) {
        if self.engine.current_item().map(|(current, _)| current) != Some(entry) {
            return;
        }
        if have_image && let Some(path) = self.art.store.adopt(source) {
            out.push(WorkerOut::Event(AppleEvent::Art { entry, path }));
        } else {
            self.fetch_art(entry, url.clone(), out);
        }
    }

    /// Downloads an artist picture for the Discord preview, on its own thread, into the art store like any picture of the
    /// account. An address that is no Apple picture, or a failed download, answers with none.
    pub(super) fn preview_picture(&mut self, address: String, out: &mut Vec<WorkerOut>) {
        let none = |address| {
            WorkerOut::Event(AppleEvent::PreviewPicture {
                address,
                path: None,
            })
        };
        let Some(url) = ArtworkUrl::parse(&address) else {
            out.push(none(address));
            return;
        };
        let (art, tx) = (Arc::clone(&self.art), self.tx.clone());
        let epoch = art.store.epoch();
        let asked = address.clone();
        let spawned = std::thread::Builder::new()
            .name("apple-preview-art".into())
            .spawn(move || {
                let path = art.fetch(&url, epoch);
                let _ = tx.send(WorkerMsg::PreviewPicture {
                    address: asked,
                    path,
                });
            });
        if spawned.is_err() {
            out.push(none(address));
        }
    }

    /// Which queued source leaves a full queue: the oldest one nothing on screen needs, else the newest of the least urgent
    /// ones.
    pub(super) fn art_queue_victim(&self) -> Option<usize> {
        let mut last: Option<(ArtPriority, usize)> = None;
        for (index, url) in self.art_queue.iter().enumerate() {
            match self.art_registry.priority(&art_source_key(url)) {
                None | Some(ArtPriority::Prefetch) => return Some(index),
                Some(priority) => {
                    if last.is_none_or(|(worst, _)| priority >= worst) {
                        last = Some((priority, index));
                    }
                }
            }
        }
        last.map(|(_, index)| index)
    }

    /// Keeps the shared queue inside its cap. What finds no room stays demanded and comes back when the queue is half empty
    /// ([`Worker::refill_art_queue`]). Then starts what can start.
    pub(super) fn finish_art_queue(&mut self, out: &mut Vec<WorkerOut>) {
        while self.art_queue.len() > MAX_BACKGROUND_ART_QUEUE {
            let Some(url) = self
                .art_queue_victim()
                .and_then(|index| self.art_queue.remove(index))
            else {
                break;
            };
            let source = art_source_key(&url);
            if self.art_registry.priority(&source).is_some() {
                self.art_registry.defer(&source);
            }
        }
        self.start_background_art(out);
    }

    /// Takes deferred covers up again once the queue is half empty, the most urgent first.
    pub(super) fn refill_art_queue(&mut self) {
        if self.art_queue.len() > MAX_BACKGROUND_ART_QUEUE / 2 {
            return;
        }
        while self.art_queue.len() < MAX_BACKGROUND_ART_QUEUE {
            let Some(url) = self.art_registry.next_deferred() else {
                break;
            };
            self.enqueue_art(url);
        }
    }

    /// Queues one source unless a download of it is already queued or running.
    pub(super) fn enqueue_art(&mut self, url: ArtworkUrl) -> bool {
        let source = art_source_key(&url);
        if self.art_running.contains(&source)
            || self.art_in_flight.contains_key(&source)
            || self
                .art_queue
                .iter()
                .any(|queued| art_source_key(queued) == source)
        {
            return false;
        }
        self.art_queue.push_back(url);
        true
    }

    /// The next background download: the most urgent first, and every [`ART_FAIR_TURN`]th time the one that has waited
    /// longest, so visible covers come through while songs are skipped. Prefetch runs only when nothing else waits. A cover
    /// nobody needs any more leaves the queue; whoever asks for it again has it queued again.
    pub(super) fn next_art(&mut self) -> Option<ArtworkUrl> {
        let registry = &self.art_registry;
        self.art_queue
            .retain(|url| registry.priority(&art_source_key(url)).is_some());
        self.art_turn = self.art_turn.wrapping_add(1);
        let fair = self.art_turn.is_multiple_of(ART_FAIR_TURN);
        let mut best: Option<(ArtPriority, usize)> = None;
        for (index, url) in self.art_queue.iter().enumerate() {
            let Some(priority) = self.art_registry.priority(&art_source_key(url)) else {
                continue;
            };
            if fair && priority <= ArtPriority::Visible {
                best = Some((priority, index));
                break;
            }
            if best.is_none_or(|(found, _)| priority < found) {
                best = Some((priority, index));
            }
        }
        best.and_then(|(_, index)| self.art_queue.remove(index))
    }

    /// Starts queued background cover downloads while there are free shared slots.
    pub(super) fn start_background_art(&mut self, out: &mut Vec<WorkerOut>) {
        while self.art_running.len() < MAX_BACKGROUND_ART_DOWNLOADS {
            self.refill_art_queue();
            let Some(url) = self.next_art() else {
                return;
            };
            let source = art_source_key(&url);
            let (url, small) = self.art_registry.rendition(&source, url);
            let epoch = self.art.store.epoch();
            let art = Arc::clone(&self.art);
            let tx = self.tx.clone();
            let thread_source = source.clone();
            let started = self.spawn("apple-thumb", move || {
                let fetched = art.fetch_cover(&url, epoch, small);
                let _ = tx.send(WorkerMsg::Thumb {
                    source: thread_source,
                    epoch,
                    fetched,
                });
            });
            if !started {
                let now = self.now();
                self.art_registry.settle(&source, &ArtFetched::Failed, now);
                out.push(WorkerOut::Log("apple thumbnail fetch not started".into()));
                if let Some((entry, url)) = self.play_after_thumb.remove(&source) {
                    self.play_art_after_thumb(entry, &source, &url, false, out);
                }
            } else {
                self.art_running.insert(source);
            }
        }
    }

    pub(super) fn fetch_art(&mut self, entry: EntryId, url: ArtworkUrl, out: &mut Vec<WorkerOut>) {
        let source = art_source_key(&url);
        // A cover of the same image is reused: no second download.
        if let Some(path) = self.art.store.adopt(&source) {
            out.push(WorkerOut::Event(AppleEvent::Art { entry, path }));
            return;
        }
        if let Some(asked) = self.art_in_flight.get_mut(&source) {
            *asked = entry;
            return;
        }
        // The same image is already downloading as a background cover: wait for that download instead of starting
        // another. When it cannot be used (too big for a cover), the playing item fetches the image itself afterwards.
        if self.art_running.contains(&source) {
            self.play_after_thumb.insert(source, (entry, url));
            return;
        }
        // The same image is waiting for a free background slot: the playing item is more urgent, so it takes the image
        // over, and the pages that show it get it from this fetch.
        self.art_queue
            .retain(|queued| art_source_key(queued) != source);
        self.art_in_flight.insert(source.clone(), entry);
        let key = source.clone();
        let epoch = self.art.store.epoch();
        let art = Arc::clone(&self.art);
        let tx = self.tx.clone();
        let retry = url.clone();
        let started = self.spawn("apple-art", move || {
            let path = art.fetch(&url, epoch);
            let _ = tx.send(WorkerMsg::Art {
                source,
                epoch,
                path,
            });
        });
        if !started {
            self.art_in_flight.remove(&key);
            out.push(WorkerOut::Log("apple art fetch not started".into()));
            // A queued cover the song took over goes back in the queue, so it is not left behind with nobody downloading
            // it.
            if self.art_registry.priority(&key).is_some() {
                self.art_queue.push_front(retry);
                self.start_background_art(out);
            }
        }
    }
}
