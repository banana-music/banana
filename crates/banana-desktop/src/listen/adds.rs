//! The songs guests ask for, on their way into the host's queue.
//!
//! A guest names a Spotify, Apple Music or SoundCloud song by its id and brings its title along. The host's own service
//! says which song that id is, so a guest can't put a song in the queue under another name. The guest's words count only
//! when the service gives none: it is off or signed out here, it asked Banana to slow down, or it didn't answer.
//!
//! Playback never waits for any of this, and nothing new goes to the guests: each hears `added` once its song is settled.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::{Duration, Instant};

use banana_core::track::TrackMeta;
use banana_listen::wire::{Refused, Service, Song};

use super::{
    ADDS_PER_GUEST, Ask, LOOKUP_AGAIN, LOOKUP_REST, LOOKUP_REST_MAX, LOOKUP_TRIES, LOOKUP_WAIT,
    LOOKUP_WINDOW, Lookups, lookup_cost, service_cap,
};
use crate::addons::Looked;

/// A song whose service couldn't be asked in this long, because the lookups of the minute were used up, is refused. It never
/// goes in under the guest's words for that: a guest could use the lookups up on purpose.
const ASK_WITHIN: Duration = Duration::from_secs(2 * 60);
/// After a sign-out the service isn't asked for this long.
const SIGNED_OUT_REST: Duration = LOOKUP_WINDOW;
/// The most songs of one guest kept here, refused ones waiting for their turn included.
const KEPT_PER_GUEST: usize = 4 * ADDS_PER_GUEST;

/// What became of a guest's song.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Outcome {
    /// The host's own copy, or the song as the host's service names it.
    Track(TrackMeta),
    /// The host's service gave no words for it, so the guest's have to do.
    AsAsked,
    Refused(Refused),
}

/// One song a guest asked for.
#[derive(Debug)]
pub(super) struct Adding {
    pub(super) room: u8,
    pub(super) ask: u32,
    pub(super) song: Song,
    since: Instant,
    tries: u8,
    first_try: Option<Instant>,
    /// A lookup that failed for a passing reason goes out again then.
    again_at: Option<Instant>,
    /// The lookup out now and when it went.
    out: Option<(u32, Instant)>,
    outcome: Option<Outcome>,
}

/// The songs being settled, oldest first, and what their lookups may still cost. The caps are those of a guest's lookups.
#[derive(Default)]
pub(super) struct Adds {
    songs: VecDeque<Adding>,
    /// Only its count of requests in the last minute is used.
    budget: Lookups,
    /// Services that asked to slow down or are signed out: not asked before then.
    resting: BTreeMap<Service, Instant>,
    /// Slow-downs of each service in this session, for the length of the next rest.
    rests: BTreeMap<Service, u32>,
    /// When each guest last had a lookup, as a count: guests take turns, so one with many songs doesn't use up the lookups
    /// of the others.
    turns: BTreeMap<u8, u64>,
    turn: u64,
}

impl Adds {
    /// Takes a guest's song in. `outcome` is what is known at once: a song from a PC, or a refusal. False when this guest
    /// already has too many here, and the caller answers it itself.
    pub(super) fn push(
        &mut self,
        room: u8,
        ask: u32,
        song: Song,
        outcome: Option<Outcome>,
        now: Instant,
    ) -> bool {
        if self.songs.iter().filter(|kept| kept.room == room).count() >= KEPT_PER_GUEST {
            return false;
        }
        self.songs.push_back(Adding {
            room,
            ask,
            song,
            since: now,
            tries: 0,
            first_try: None,
            again_at: None,
            out: None,
            outcome,
        });
        true
    }

    /// The host lets nobody add now: the songs that wait are refused. A lookup that is out names nothing any more.
    pub(super) fn refuse_waiting(&mut self, why: Refused) {
        for adding in self
            .songs
            .iter_mut()
            .filter(|adding| adding.outcome.is_none())
        {
            adding.out = None;
            adding.outcome = Some(Outcome::Refused(why));
        }
    }

    /// The songs that still wait for an answer, by place: the guest whose last lookup is longest ago first, and each
    /// guest's oldest song first.
    fn in_turn(&self) -> Vec<usize> {
        let mut waiting: Vec<usize> = (0..self.songs.len())
            .filter(|at| self.songs[*at].outcome.is_none())
            .collect();
        waiting.sort_by_key(|at| self.turns.get(&self.songs[*at].room).copied());
        waiting
    }

    /// Whether `source` itself still has requests left in this minute, so that only the total is used up.
    fn own_room(&self, source: Service, cost: u32) -> bool {
        let own: u32 = self
            .budget
            .spent
            .iter()
            .filter(|(_, spent_on, _)| *spent_on == source)
            .map(|(_, _, cost)| cost)
            .sum();
        own + cost <= service_cap(source)
    }

    /// The lookup to send now, if any. One is out at a time, as an add-on takes only one.
    pub(super) fn step(&mut self, now: Instant, next_id: &mut u32) -> Option<Ask> {
        if let Some((lookup, sent)) = self.songs.iter().find_map(|song| song.out) {
            if now.saturating_duration_since(sent) < LOOKUP_WAIT {
                return None;
            }
            self.answer(lookup, Looked::Failed, now);
        }
        // Songs that no lookup can help don't wait for a turn.
        for adding in self
            .songs
            .iter_mut()
            .filter(|adding| adding.outcome.is_none())
        {
            match &adding.song.service {
                // Only a service's song waits for an answer.
                None => adding.outcome = Some(Outcome::Refused(Refused::NotFound)),
                Some(service)
                    if self
                        .resting
                        .get(&service.source)
                        .is_some_and(|until| now < *until) =>
                {
                    adding.outcome = Some(Outcome::AsAsked);
                }
                Some(_) => {}
            }
        }
        // Set once a song waits only for the total of a minute. No song behind it goes first then, or cheaper lookups would
        // take every free request before an Apple Music song gets its two.
        let mut held = false;
        for at in self.in_turn() {
            let adding = &mut self.songs[at];
            let Some(service) = &adding.song.service else {
                continue;
            };
            let source = service.source;
            if adding.again_at.is_some_and(|at| now < at) {
                continue;
            }
            let cost = lookup_cost(source);
            if held || !self.budget.room(now, source, cost) {
                if now.saturating_duration_since(adding.since) >= ASK_WITHIN {
                    adding.outcome = Some(Outcome::Refused(Refused::TooMany));
                } else {
                    held = held || self.own_room(source, cost);
                }
                continue;
            }
            self.budget.spent.push_back((now, source, cost));
            self.turn += 1;
            self.turns.insert(adding.room, self.turn);
            let lookup = *next_id;
            *next_id = lookup.wrapping_add(1);
            adding.tries += 1;
            adding.first_try.get_or_insert(now);
            adding.again_at = None;
            adding.out = Some((lookup, now));
            return Some(Ask::Song {
                lookup,
                source: source.source(),
                id: service.id.clone(),
            });
        }
        None
    }

    /// What the host's own service said to lookup `lookup`. An answer nobody waits for changes nothing.
    pub(super) fn answer(&mut self, lookup: u32, looked: Looked, now: Instant) {
        let Some(adding) = self
            .songs
            .iter_mut()
            .find(|adding| adding.out.is_some_and(|(out, _)| out == lookup))
        else {
            return;
        };
        adding.out = None;
        let Some(source) = adding.song.service.as_ref().map(|service| service.source) else {
            return;
        };
        adding.outcome = Some(match looked {
            Looked::Found(track) => Outcome::Track(track),
            // The service knows no such song that plays here: the host can't play it.
            Looked::NotHere | Looked::Candidates(_) => Outcome::Refused(Refused::NotFound),
            Looked::NoService => {
                // Off here, so nothing went out.
                self.budget.refund(source);
                Outcome::AsAsked
            }
            Looked::SignedOut => {
                self.resting.insert(source, now + SIGNED_OUT_REST);
                Outcome::AsAsked
            }
            Looked::Limited => {
                let rests = self.rests.entry(source).or_default();
                let rest = LOOKUP_REST
                    .saturating_mul(1 << (*rests).min(4))
                    .min(LOOKUP_REST_MAX);
                *rests = rests.saturating_add(1);
                self.resting.insert(source, now + rest);
                Outcome::AsAsked
            }
            // Busy, offline or slow: a few more tries, all within the time one lookup may take.
            Looked::Failed => {
                let again = now + LOOKUP_AGAIN;
                let in_time = adding
                    .first_try
                    .is_some_and(|first| again.saturating_duration_since(first) < LOOKUP_WAIT);
                if adding.tries < LOOKUP_TRIES && in_time {
                    adding.again_at = Some(again);
                    return;
                }
                Outcome::AsAsked
            }
        });
    }

    /// The settled songs, taken out. A guest's songs keep the order it asked for them, so one that is settled waits for that
    /// guest's earlier ones; other guests' songs don't wait for it.
    pub(super) fn settled(&mut self) -> Vec<(Adding, Outcome)> {
        let mut waits = BTreeSet::new();
        let mut settled = Vec::new();
        for mut adding in std::mem::take(&mut self.songs) {
            match adding.outcome.take() {
                Some(outcome) if !waits.contains(&adding.room) => settled.push((adding, outcome)),
                outcome => {
                    waits.insert(adding.room);
                    adding.outcome = outcome;
                    self.songs.push_back(adding);
                }
            }
        }
        settled
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use banana_core::ids::{AddonTrackRef, CatalogId, TrackIdentity};
    use banana_listen::wire::ServiceSong;

    fn spotify(n: u32, title: &str) -> Song {
        Song::bounded(title, "Guest's Words", None, Some(1_000)).on(ServiceSong::new(
            Service::Spotify,
            &format!("spotify:track:{n:0>22}"),
        ))
    }

    fn apple(n: u32) -> Song {
        Song::bounded("Guest's Title", "Guest's Words", None, None)
            .on(ServiceSong::new(Service::Apple, &format!("{}", 1000 + n)))
    }

    fn soundcloud(n: u32) -> Song {
        Song::bounded("Guest's Title", "Guest's Words", None, None).on(ServiceSong::new(
            Service::Soundcloud,
            &format!("https://soundcloud.com/someone/song-{n}"),
        ))
    }

    fn real(n: u32) -> TrackMeta {
        TrackMeta {
            identity: TrackIdentity::Addon(
                AddonTrackRef::new("spotify", &format!("spotify:track:{n:0>22}")).unwrap(),
            ),
            library_id: None,
            title: format!("Real {n}").into(),
            artist: "Real Artist".to_owned().into(),
            album: None,
            duration_ms: Some(200_000),
        }
    }

    fn lookup(ask: Option<Ask>) -> u32 {
        match ask {
            Some(Ask::Song { lookup, .. }) => lookup,
            other => panic!("a lookup of the song by its id: {other:?}"),
        }
    }

    fn asks(settled: &[(Adding, Outcome)]) -> Vec<(u8, u32)> {
        settled
            .iter()
            .map(|(adding, _)| (adding.room, adding.ask))
            .collect()
    }

    const SECOND: Duration = Duration::from_secs(1);

    #[test]
    fn a_song_takes_the_name_its_service_gives_and_waits_for_it() {
        let (mut adds, mut id, now) = (Adds::default(), 7, Instant::now());
        assert!(adds.push(0, 1, spotify(1, "Not This Song"), None, now));
        assert!(adds.settled().is_empty(), "nothing is known yet");
        let ask = adds.step(now, &mut id);
        assert_eq!(
            ask,
            Some(Ask::Song {
                lookup: 7,
                source: "spotify",
                id: format!("spotify:track:{:0>22}", 1),
            })
        );
        assert_eq!(adds.step(now, &mut id), None, "one lookup is out at a time");
        adds.answer(99, Looked::NotHere, now);
        assert!(adds.settled().is_empty(), "another lookup's answer");
        adds.answer(7, Looked::Found(real(1)), now);
        let settled = adds.settled();
        assert_eq!(settled.len(), 1);
        assert_eq!(settled[0].1, Outcome::Track(real(1)));
        assert!(adds.settled().is_empty(), "each song is settled once");
        adds.answer(7, Looked::NotHere, now);
        assert!(adds.settled().is_empty(), "a second answer changes nothing");
    }

    #[test]
    fn a_song_its_service_doesnt_know_is_refused_and_the_guests_words_count_only_without_a_service()
    {
        for (looked, outcome) in [
            (Looked::NotHere, Outcome::Refused(Refused::NotFound)),
            (
                Looked::Candidates(vec![crate::addons::FoundSong {
                    track: real(2),
                    isrc: None,
                    verified: false,
                }]),
                Outcome::Refused(Refused::NotFound),
            ),
            (Looked::NoService, Outcome::AsAsked),
            (Looked::SignedOut, Outcome::AsAsked),
            (Looked::Limited, Outcome::AsAsked),
        ] {
            for song in [spotify(1, "x"), apple(1), soundcloud(1)] {
                let (mut adds, mut id, now) = (Adds::default(), 1, Instant::now());
                adds.push(0, 1, song, None, now);
                let out = lookup(adds.step(now, &mut id));
                adds.answer(out, looked.clone(), now);
                let settled = adds.settled();
                assert_eq!(settled.len(), 1, "{looked:?}");
                assert_eq!(settled[0].1, outcome, "{looked:?}");
            }
        }
    }

    #[test]
    fn a_passing_failure_is_tried_again_within_the_time_of_one_lookup() {
        let (mut adds, mut id, start) = (Adds::default(), 1, Instant::now());
        adds.push(0, 1, apple(1), None, start);
        let mut now = start;
        for _ in 1..LOOKUP_TRIES {
            let out = lookup(adds.step(now, &mut id));
            adds.answer(out, Looked::Failed, now);
            assert!(adds.settled().is_empty(), "it is asked again");
            assert_eq!(adds.step(now + LOOKUP_AGAIN - SECOND, &mut id), None);
            now += LOOKUP_AGAIN;
        }
        let out = lookup(adds.step(now, &mut id));
        adds.answer(out, Looked::Failed, now);
        assert_eq!(adds.settled()[0].1, Outcome::AsAsked);
        assert!(now - start < LOOKUP_WAIT);

        // No answer at all: the guest's words have to do after the wait, without another one.
        adds.push(0, 2, soundcloud(1), None, now);
        lookup(adds.step(now, &mut id));
        assert_eq!(adds.step(now + LOOKUP_WAIT - SECOND, &mut id), None);
        assert!(adds.settled().is_empty());
        assert_eq!(adds.step(now + LOOKUP_WAIT, &mut id), None);
        assert_eq!(adds.settled()[0].1, Outcome::AsAsked);
    }

    #[test]
    fn a_service_that_slows_down_or_is_signed_out_rests_and_the_others_dont() {
        let (mut adds, mut id, start) = (Adds::default(), 1, Instant::now());
        let limited = |adds: &mut Adds, id: &mut u32, now| {
            adds.push(0, 1, spotify(1, "x"), None, now);
            let out = lookup(adds.step(now, id));
            adds.answer(out, Looked::Limited, now);
            assert_eq!(adds.settled().len(), 1);
        };
        limited(&mut adds, &mut id, start);
        // Nothing goes to Spotify while it rests, and SoundCloud is asked as before.
        adds.push(0, 2, spotify(2, "x"), None, start);
        adds.push(1, 1, soundcloud(1), None, start);
        let ask = adds.step(start + SECOND, &mut id);
        assert!(matches!(&ask, Some(Ask::Song { source, .. }) if *source == "soundcloud"));
        assert_eq!(adds.settled()[0].1, Outcome::AsAsked);
        adds.answer(lookup(ask), Looked::SignedOut, start + SECOND);
        assert_eq!(adds.settled().len(), 1);
        // A second slow-down rests twice as long.
        let again = start + LOOKUP_REST;
        limited(&mut adds, &mut id, again);
        adds.push(0, 3, spotify(3, "x"), None, again + LOOKUP_REST);
        assert_eq!(adds.step(again + LOOKUP_REST, &mut id), None);
        assert_eq!(adds.settled()[0].1, Outcome::AsAsked);
        adds.push(0, 4, spotify(4, "x"), None, again + LOOKUP_REST * 2);
        lookup(adds.step(again + LOOKUP_REST * 2, &mut id));
    }

    #[test]
    fn the_lookups_of_a_minute_are_capped_and_a_flood_never_gets_the_guests_words_in() {
        let (mut adds, mut id, start) = (Adds::default(), 1, Instant::now());
        for n in 0..30 {
            assert!(adds.push(
                u8::try_from(n % 3).unwrap(),
                n,
                spotify(n, "x"),
                None,
                start
            ));
        }
        let mut sent = Vec::new();
        let mut settled = Vec::new();
        for second in 0..=130 {
            let now = start + SECOND * second;
            while let Some(ask) = adds.step(now, &mut id) {
                sent.push(second);
                adds.answer(lookup(Some(ask)), Looked::Found(real(1)), now);
            }
            settled.extend(adds.settled());
        }
        assert_eq!(settled.len(), 30, "every guest hears about every song");
        for from in 0..130 {
            let in_a_minute = sent.iter().filter(|at| (from..from + 60).contains(*at));
            assert!(
                in_a_minute.count() <= 10,
                "Spotify's cap from second {from}"
            );
        }
        assert!(
            settled
                .iter()
                .all(|(_, outcome)| *outcome != Outcome::AsAsked)
        );
        // An Apple Music lookup can cost two requests.
        let mut adds = Adds::default();
        for n in 0..12 {
            adds.push(0, n, apple(n), None, start);
        }
        let mut count = 0;
        while let Some(ask) = adds.step(start, &mut id) {
            count += 1;
            adds.answer(lookup(Some(ask)), Looked::NotHere, start);
        }
        assert_eq!(count, 10);
        // A song that can't be asked about in time is refused.
        assert_eq!(adds.settled().len(), 10);
        adds.budget
            .spent
            .push_back((start + ASK_WITHIN, Service::Apple, 20));
        assert_eq!(adds.step(start + ASK_WITHIN, &mut id), None);
        assert!(
            adds.settled()
                .iter()
                .all(|(_, outcome)| *outcome == Outcome::Refused(Refused::TooMany))
        );
    }

    /// A guest who adds `press` songs at once every minute, from second `from` on.
    struct Guest {
        press: u32,
        from: u32,
        song: fn(u32) -> Song,
    }

    /// An hour of `guests` with one lookup a second: for each the songs that were named, those that were refused, and the
    /// longest wait in seconds.
    fn an_hour(guests: &[Guest]) -> Vec<(u32, u32, u64)> {
        let (mut adds, mut id, start) = (Adds::default(), 1, Instant::now());
        let mut seen = vec![(0, 0, 0); guests.len()];
        for second in 0..3_600 {
            let now = start + SECOND * second;
            for (room, guest) in guests.iter().enumerate() {
                if second % 60 == guest.from {
                    for n in 0..guest.press {
                        let room = u8::try_from(room).unwrap();
                        assert!(adds.push(room, n, (guest.song)(n), None, now));
                    }
                }
            }
            if let Some(ask) = adds.step(now, &mut id) {
                adds.answer(lookup(Some(ask)), Looked::Found(real(1)), now);
            }
            for (adding, outcome) in adds.settled() {
                let seen = &mut seen[usize::from(adding.room)];
                match outcome {
                    Outcome::Track(_) => seen.0 += 1,
                    _ => seen.1 += 1,
                }
                seen.2 = seen.2.max((now - adding.since).as_secs());
            }
        }
        seen
    }

    #[test]
    fn a_guest_with_many_songs_leaves_room_for_the_others() {
        fn on_spotify(n: u32) -> Song {
            spotify(n, "x")
        }
        let guest = |press, from, song| Guest { press, from, song };
        // One guest adds as many as the limit allows, another one song a minute.
        let seen = an_hour(&[guest(10, 0, on_spotify), guest(1, 30, on_spotify)]);
        // Two guests who fill Spotify and SoundCloud, and a third whose Apple Music songs need two free requests each.
        let three = an_hour(&[
            guest(10, 0, on_spotify),
            guest(10, 5, soundcloud),
            guest(1, 30, apple),
        ]);
        for (named, refused, longest) in [seen[1], three[2]] {
            // The song of the last minute may still wait when the hour is over.
            assert!(named >= 59, "{seen:?} {three:?}");
            assert_eq!(refused, 0, "{seen:?} {three:?}");
            assert!(longest <= LOOKUP_WINDOW.as_secs(), "{seen:?} {three:?}");
        }
    }

    #[test]
    fn when_only_the_host_adds_the_waiting_songs_are_refused_and_a_late_answer_is_dropped() {
        let (mut adds, mut id, now) = (Adds::default(), 1, Instant::now());
        adds.push(0, 1, spotify(1, "x"), None, now);
        adds.push(1, 1, soundcloud(1), None, now);
        let out = lookup(adds.step(now, &mut id));
        adds.refuse_waiting(Refused::HostOnly);
        adds.answer(out, Looked::Found(real(1)), now);
        assert_eq!(adds.step(now, &mut id), None);
        let settled = adds.settled();
        assert_eq!(settled.len(), 2);
        assert!(
            settled
                .iter()
                .all(|(_, outcome)| *outcome == Outcome::Refused(Refused::HostOnly))
        );
    }

    #[test]
    fn a_service_that_is_off_costs_nothing() {
        let (mut adds, mut id, now) = (Adds::default(), 1, Instant::now());
        for n in 0..30 {
            adds.push(0, n, spotify(n, "x"), None, now);
            let out = lookup(adds.step(now, &mut id));
            adds.answer(out, Looked::NoService, now);
            assert_eq!(adds.settled()[0].1, Outcome::AsAsked);
        }
        assert!(adds.budget.spent.is_empty());
    }

    #[test]
    fn each_guests_songs_keep_their_order_and_no_guest_waits_for_another() {
        let (mut adds, mut id, now) = (Adds::default(), 1, Instant::now());
        let from_the_pc = || Some(Outcome::Track(real(9)));
        adds.push(0, 1, spotify(1, "x"), None, now);
        adds.push(0, 2, spotify(2, "x"), from_the_pc(), now);
        adds.push(1, 1, spotify(3, "x"), from_the_pc(), now);
        adds.push(
            0,
            3,
            spotify(4, "x"),
            Some(Outcome::Refused(Refused::TooMany)),
            now,
        );
        assert_eq!(asks(&adds.settled()), [(1, 1)]);
        let out = lookup(adds.step(now, &mut id));
        adds.answer(out, Looked::Found(real(1)), now);
        assert_eq!(asks(&adds.settled()), [(0, 1), (0, 2), (0, 3)]);
    }

    #[test]
    fn one_guest_holds_only_so_many_songs_here() {
        let (mut adds, now) = (Adds::default(), Instant::now());
        for n in 0..u32::try_from(KEPT_PER_GUEST).unwrap() {
            assert!(adds.push(0, n, spotify(n, "x"), None, now));
        }
        assert!(!adds.push(0, 99, spotify(99, "x"), None, now));
        assert!(adds.push(1, 1, spotify(99, "x"), None, now));
    }

    #[test]
    fn an_apple_music_answer_under_another_id_is_taken_as_it_is() {
        let (mut adds, mut id, now) = (Adds::default(), 1, Instant::now());
        adds.push(0, 1, apple(1), None, now);
        let out = lookup(adds.step(now, &mut id));
        let here = TrackMeta {
            identity: TrackIdentity::Catalog(CatalogId::new("2002").unwrap()),
            ..real(1)
        };
        adds.answer(out, Looked::Found(here.clone()), now);
        assert_eq!(adds.settled()[0].1, Outcome::Track(here));
    }
}
