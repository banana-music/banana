//! High-resolution covers for the page: one download at a time, at most one waiting.

use super::*;

/// How many high-resolution sources that could not be used are remembered, so the page asking again does not download
/// them again. Cleared with the account.
pub(crate) const MAX_HIRES_FAILED: usize = 64;

impl<P: HelperPort> Worker<P> {
    // ---------- high-resolution covers ----------

    /// The page shows the cover at `path` large and asks for its high-resolution form. Only a cover the worker downloaded
    /// from a checked Apple address has one: the address is derived from it ([`hires_url`]), never taken from the page.
    /// One held already answers at once; one that failed before ends at once; otherwise the request waits for its
    /// download, which starts now or after the one running.
    pub(super) fn hires_art(&mut self, request: u32, path: String, out: &mut Vec<WorkerOut>) {
        let failed = |out: &mut Vec<WorkerOut>| {
            out.push(WorkerOut::Event(AppleEvent::HiResArtFailed { request }));
        };
        if !self.signed_in {
            return failed(out);
        }
        let Some(hi) = self
            .art
            .store
            .origin_of(&path)
            .and_then(|origin| ArtworkUrl::parse(&origin))
            .or_else(|| self.art_registry.origin_of(&path).cloned())
            .and_then(|origin| hires_url(&origin))
        else {
            return failed(out);
        };
        let key = hi.as_str().to_owned();
        if let Some(hires_path) = self.art.store.find_hires(&key) {
            out.push(WorkerOut::Event(AppleEvent::HiResArt {
                request,
                path,
                hires_path,
            }));
            return;
        }
        if self.hires_failed.contains(&key) {
            return failed(out);
        }
        let known = self.hires_waiters.contains_key(&key);
        self.hires_waiters
            .entry(key.clone())
            .or_default()
            .push((request, path));
        if known {
            return;
        }
        if self.hires_running.is_none() {
            self.start_hires(hi, out);
        } else if let Some(old) = self.hires_queued.replace(hi) {
            // Only the newest large cover waits: the one it pushes out ends its requests, and the page keeps its thumbnail.
            for (request, _) in self.hires_waiters.remove(old.as_str()).unwrap_or_default() {
                out.push(WorkerOut::Event(AppleEvent::HiResArtFailed { request }));
            }
        }
    }

    pub(super) fn start_hires(&mut self, hi: ArtworkUrl, out: &mut Vec<WorkerOut>) {
        let key = hi.as_str().to_owned();
        let generation = self.account_gen;
        let epoch = self.art.store.epoch();
        let art = Arc::clone(&self.art);
        let tx = self.tx.clone();
        let source = key.clone();
        let started = self.spawn("apple-hires", move || {
            let image = art.fetch_hires(&hi);
            let _ = tx.send(WorkerMsg::HiRes(HiResDone {
                generation,
                epoch,
                source,
                image,
            }));
        });
        if started {
            self.hires_running = Some(key);
        } else {
            out.push(WorkerOut::Log("apple hires fetch not started".into()));
            for (request, _) in self.hires_waiters.remove(&key).unwrap_or_default() {
                out.push(WorkerOut::Event(AppleEvent::HiResArtFailed { request }));
            }
            if let Some(next) = self.hires_queued.take() {
                self.start_hires(next, out);
            }
        }
    }

    /// A high-resolution download ended. It is kept and reported only for the account that asked, under the store epoch it
    /// started in: one that finishes after a sign-out or a new sign-in is dropped without a word. One that could not be
    /// used is remembered, so it is not asked again in a loop.
    pub(super) fn hires_done(&mut self, done: HiResDone, out: &mut Vec<WorkerOut>) {
        let HiResDone {
            generation,
            epoch,
            source,
            image,
        } = done;
        if self.hires_running.as_deref() == Some(source.as_str()) {
            self.hires_running = None;
        }
        if generation == self.account_gen {
            let waiters = self.hires_waiters.remove(&source).unwrap_or_default();
            let stored =
                image.map(|(kind, bytes)| self.art.store.insert_hires(epoch, &source, kind, bytes));
            match stored {
                // The store epoch moved under the same account (a browse reset): nothing is kept or reported, and the
                // source is not marked failed, so the page may ask again.
                Some(None) => {
                    for (request, _) in waiters {
                        out.push(WorkerOut::Event(AppleEvent::HiResArtFailed { request }));
                    }
                }
                Some(Some(hires_path)) => {
                    for (request, path) in waiters {
                        out.push(WorkerOut::Event(AppleEvent::HiResArt {
                            request,
                            path,
                            hires_path: hires_path.clone(),
                        }));
                    }
                }
                None => {
                    if self.hires_failed.len() >= MAX_HIRES_FAILED {
                        self.hires_failed.clear();
                    }
                    self.hires_failed.insert(source);
                    for (request, _) in waiters {
                        out.push(WorkerOut::Event(AppleEvent::HiResArtFailed { request }));
                    }
                }
            }
        }
        if self.hires_running.is_none()
            && let Some(next) = self.hires_queued.take()
        {
            self.start_hires(next, out);
        }
    }
}
