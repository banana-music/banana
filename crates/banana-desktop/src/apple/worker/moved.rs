//! Songs that Apple's catalog does not have under the id that Banana asked for.
//!
//! Apple withdraws an id when a label delivers a release again. The listener's library keeps the old id, and Apple itself plays
//! the song under the new one. So Apple is asked once for each such song which other ids it offers. One of them may be another
//! version, so only a song with the same title, artist and length is taken. The queue then goes on with its id.

use super::*;

/// How far the lengths of two deliveries of the same recording may be apart.
const SAME_LENGTH_MS: u32 = 2_000;
/// The storefronts asked whether they have a song that the listener's does not have. Between them they have most of what is
/// sold in only some countries.
const OTHER_STOREFRONTS: [&str; 3] = ["us", "gb", "jp"];
/// Answers kept for the session. At the limit they are asked for again.
const MAX_KNOWN: usize = 1_000;

/// What Apple said about an id it does not have here.
enum Known {
    Moved(TrackMeta),
    Not(CatalogAnswer),
}

/// What is asked next about such an id.
enum Step {
    Equivalents,
    /// Whether this one of [`OTHER_STOREFRONTS`] has the song.
    Elsewhere(usize),
}

struct Ask {
    id: CatalogId,
    /// The song as the queue names it.
    song: Option<TrackMeta>,
    waits: Vec<(WindowRev, EntryId)>,
    /// What the lookup said.
    answer: CatalogAnswer,
    step: Step,
    pending: Option<Pending<SongList>>,
}

#[derive(Default)]
pub(super) struct Moved {
    known: HashMap<CatalogId, Known>,
    asks: Vec<Ask>,
    /// The songs of the newest window.
    window: Vec<TrackMeta>,
}

/// The same recording, as far as Apple's answer can show it.
fn same_song(ours: &TrackMeta, theirs: &TrackMeta) -> bool {
    let same =
        |a: &PlainText, b: &PlainText| a.as_str().to_lowercase() == b.as_str().to_lowercase();
    same(&ours.title, &theirs.title)
        && same(&ours.artist, &theirs.artist)
        && matches!((ours.duration_ms, theirs.duration_ms),
            (Some(a), Some(b)) if a.abs_diff(b) <= SAME_LENGTH_MS)
}

impl<P: HelperPort> Worker<P> {
    /// Remembers the songs of a new window, and names the new id of one that is known to have moved.
    pub(super) fn note_window(&mut self, window: &PlayerWindow, out: &mut Vec<WorkerOut>) {
        self.moved.window = (window.current.iter())
            .chain(window.next.iter().flatten())
            .map(|slot| slot.track.clone())
            .collect();
        for song in &self.moved.window {
            if let TrackIdentity::Catalog(id) = &song.identity
                && let Some(Known::Moved(track)) = self.moved.known.get(id)
            {
                out.push(song_moved(id, track));
            }
        }
    }

    /// A lookup did not find this id playable here, and said why.
    pub(super) fn not_under_this_id(
        &mut self,
        rev: WindowRev,
        entry: EntryId,
        id: String,
        answer: CatalogAnswer,
        out: &mut Vec<WorkerOut>,
    ) {
        let Ok(id) = CatalogId::new(id) else {
            return self.confirm_all(&[(rev, entry)], answer, out);
        };
        match self.moved.known.get(&id) {
            Some(Known::Moved(track)) => return out.push(song_moved(&id, track)),
            Some(Known::Not(known)) => {
                let known = *known;
                return self.confirm_all(&[(rev, entry)], known, out);
            }
            None => {}
        }
        if let Some(ask) = self.moved.asks.iter_mut().find(|ask| ask.id == id) {
            ask.waits.push((rev, entry));
            return;
        }
        let identity = TrackIdentity::Catalog(id.clone());
        let song = (self.moved.window.iter()).find(|song| song.identity == identity);
        self.moved.asks.push(Ask {
            song: song.cloned(),
            id,
            waits: vec![(rev, entry)],
            answer,
            step: Step::Equivalents,
            pending: None,
        });
    }

    /// Asks the next question about each such song, as soon as the catalog has room, and takes the answers.
    pub(super) fn drive_moved(&mut self, out: &mut Vec<WorkerOut>) {
        for mut ask in std::mem::take(&mut self.moved.asks) {
            let Some(pending) = ask.pending.take() else {
                self.ask_moved(ask, out);
                continue;
            };
            match (pending.try_result(), &ask.step) {
                (None, _) => {
                    ask.pending = Some(pending);
                    self.moved.asks.push(ask);
                }
                (Some(Ok(list)), Step::Equivalents) => self.equivalents(ask, list, out),
                (Some(Ok(list)), Step::Elsewhere(at)) => {
                    let there = list.songs.iter().any(
                        |song| matches!(&song.track.identity, TrackIdentity::Catalog(id) if *id == ask.id),
                    );
                    if there {
                        self.not_moved(ask, CatalogAnswer::Missing, out);
                    } else {
                        ask.step = Step::Elsewhere(at + 1);
                        self.ask_moved(ask, out);
                    }
                }
                (Some(Err(error)), _) => self.moved_failed(ask, &error, out),
            }
        }
    }

    fn ask_moved(&mut self, mut ask: Ask, out: &mut Vec<WorkerOut>) {
        let Some(here) = self.storefront.clone() else {
            return self.moved_failed(ask, &CatalogError::Stopped, out);
        };
        let sent = match &mut ask.step {
            Step::Equivalents => self.catalog.equivalents(&here, &ask.id),
            Step::Elsewhere(at) => {
                if OTHER_STOREFRONTS.get(*at) == Some(&here.as_str()) {
                    *at += 1;
                }
                let Some(other) = OTHER_STOREFRONTS.get(*at) else {
                    return self.not_moved(ask, CatalogAnswer::Gone, out);
                };
                let other = StorefrontId::new(*other).expect("a fixed valid storefront");
                self.catalog.songs(&other, std::slice::from_ref(&ask.id))
            }
        };
        match sent {
            Ok(pending) => {
                ask.pending = Some(pending);
                self.moved.asks.push(ask);
            }
            Err(CatalogError::TooManyInFlight) => self.moved.asks.push(ask),
            Err(error) => self.moved_failed(ask, &error, out),
        }
    }

    fn equivalents(&mut self, mut ask: Ask, list: SongList, out: &mut Vec<WorkerOut>) {
        let known = &self.moved.known;
        let fits = |song: &&AppleSong| {
            let TrackIdentity::Catalog(id) = &song.track.identity else {
                return false;
            };
            // Never back to an id that Apple did not have a moment ago, or the two would take turns.
            *id != ask.id
                && !known.contains_key(id)
                && (ask.song.as_ref()).is_some_and(|ours| same_song(ours, &song.track))
        };
        let album = ask.song.as_ref().and_then(|song| song.album.as_ref());
        let song = (list.songs.iter())
            .filter(fits)
            .min_by_key(|song| song.track.album.as_ref() != album)
            .cloned();
        if let Some(song) = song {
            out.push(WorkerOut::Log(
                "apple lookup: song goes on under its new id".into(),
            ));
            let songs = std::slice::from_ref(&song);
            self.register_songs(songs);
            self.remember_albums(songs);
            self.remember_artists(&artist_pairs(songs));
            out.push(song_moved(&ask.id, &song.track));
            self.artist_links_for(catalog_ids([&song.track]), out);
            self.remember_moved(ask.id, Known::Moved(song.track));
        } else if ask.answer == CatalogAnswer::Missing {
            ask.step = Step::Elsewhere(0);
            self.ask_moved(ask, out);
        } else {
            let answer = ask.answer;
            self.not_moved(ask, answer, out);
        }
    }

    fn not_moved(&mut self, ask: Ask, answer: CatalogAnswer, out: &mut Vec<WorkerOut>) {
        self.remember_moved(ask.id, Known::Not(answer));
        self.confirm_all(&ask.waits, answer, out);
    }

    /// Nothing is known, so the engine may ask again a few times.
    fn moved_failed(&mut self, ask: Ask, error: &CatalogError, out: &mut Vec<WorkerOut>) {
        out.push(WorkerOut::Log(format!(
            "apple lookup of another id failed: {}",
            error_name(error)
        )));
        let entries: Vec<EntryId> = ask.waits.iter().map(|(_, entry)| *entry).collect();
        self.engine.lookup_failed(self.now(), &entries);
    }

    fn confirm_all(
        &mut self,
        waits: &[(WindowRev, EntryId)],
        answer: CatalogAnswer,
        out: &mut Vec<WorkerOut>,
    ) {
        for (rev, entry) in waits {
            let engine_out = self.engine.confirmed(*rev, *entry, answer);
            self.engine_out(engine_out, out);
        }
    }

    fn remember_moved(&mut self, id: CatalogId, known: Known) {
        if self.moved.known.len() >= MAX_KNOWN {
            self.moved.known.clear();
        }
        self.moved.known.insert(id, known);
    }

    /// Another account may have another storefront.
    pub(super) fn forget_moved(&mut self) {
        let old = std::mem::take(&mut self.moved);
        self.moved.window = old.window;
        let entries: Vec<EntryId> = (old.asks.iter())
            .flat_map(|ask| ask.waits.iter().map(|(_, entry)| *entry))
            .collect();
        self.engine.lookup_failed(self.now(), &entries);
    }
}

fn song_moved(from: &CatalogId, track: &TrackMeta) -> WorkerOut {
    WorkerOut::Event(AppleEvent::SongMoved {
        from: from.clone(),
        track: Box::new(track.clone()),
    })
}
