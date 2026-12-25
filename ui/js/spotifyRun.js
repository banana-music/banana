/* ---------- Play and Shuffle for a whole Spotify playlist, or all Spotify liked songs ----------
   A playlist page comes with its first 50 songs, Liked songs with its first page of about 30. When the listener presses Play
   or Shuffle, or plays one of the songs, the list starts at once with the songs the page has, and the rest follows in order:
   one page at a time, a second apart, each added to the list that started (`extendList`). With Shuffle on, the host puts
   every song it adds at a random place among those still waiting, so a song from a late page has the same chance to come
   early.
   Reading stops when the listener starts something else or takes the list back, when the library is no longer shown or the
   account changes (the page is let go then), when Spotify refuses, and at the limit. A page that fails for a passing reason
   (busy, slow down, no answer, offline) is asked for again three times, later each time. What was added keeps playing;
   nothing is said in the way. Like the lists themselves, none of it is saved. */
import {feedHasMore, providerCollectionState, providerFeedState, requestProviderArtistTracks} from './addons.js';
import {A, songStarts} from './host.js';
import {isSongPlayable} from './providers.js';
import {SPL, moreSpotifyLikes, spotifyLikesMore} from './spotifyLikes.js';
import {SPP} from './spotifyPlaylists.js';
import {Lib, song, songFromMeta} from './state.js';
import {ctxs} from './views/shared.js';

/* 40 pages of 50: as many as a playlist page reads (the host keeps about 5,000 songs of add-on pages, the add-on reads up
   to 20,000 of a playlist). Liked songs stops earlier, at its own 40 pages. */
export const MAX_RUN_SONGS = 2000;
const PACE_MS = 1000;
/* The waits before a failed page is asked for again. */
const RETRY_MS = [5000, 15000, 30000];
/* Reasons that asking again doesn't change. */
const FINAL = new Set(['signedOut', 'notFound', 'off']);

export const RUN = {run: null};
export const stopSpotifyRun = () => { if (RUN.run) clearTimeout(RUN.run.timer); RUN.run = null; };

const playable = ids => ids.filter(sid => isSongPlayable(null, song(sid)));
const sameList = (a, b) => a.length === b.length && a.every((sid, i) => sid === b[i]);

/* A playlist: its songs come as pages of the playlist's feed. */
const PLAYLIST = {
 // The playlist's own songs in its order, not the shown ones: a filter or a sort plays only what it shows.
 loaded: run => playable(ctxs.get('spotifyPlaylist:' + run.src.id)?.all || []),
 key: () => SPP.key,
 round: () => SPP.round,
 there: run => SPP.round === run.round && !!providerCollectionState('spotify', run.ref),
 state: run => providerFeedState('spotify', run.ref)?.state,
 problem: run => providerFeedState('spotify', run.ref)?.problem ?? null,
 more: run => { const feed = providerFeedState('spotify', run.ref); return !feed || !feed.pages.length || feedHasMore(feed); },
 ask: run => requestProviderArtistTracks('spotify', run.ref),
 songs(run) {
  const out = [];
  for (const page of providerFeedState('spotify', run.ref)?.pages || []) {
   page.tracks.forEach((track, i) => {
    if (!track?.identity?.addon) return;
    const sid = songFromMeta(track), s = Lib.songs.get(sid);
    s.artistName = String(track.artist || '');
    if (page.art[1 + i]) s.art = page.art[1 + i];
    out.push(sid);
   });
  }
  return out;
 },
};
/* Liked songs: its pages are the ones Show more reads (spotifyLikes.js), so they show on the page too. */
const LIKES = {
 loaded: () => playable(SPL.ids),
 key: () => SPL.key,
 round: () => SPL.round,
 there: run => SPL.round === run.round,
 state: () => SPL.state,
 problem: () => SPL.problem,
 more: () => spotifyLikesMore(),
 ask: () => moreSpotifyLikes() || !!SPL.busy,
 songs: () => SPL.ids,
};

/* A list started (A.playList): `ids` are the songs it started with. A filtered or sorted table plays what it shows, as other
   lists do: no more follow. */
export function spotifyListStarted(list, src, ids) {
 stopSpotifyRun();
 let kind, total = MAX_RUN_SONGS, ref = '';
 if (src?.kind === 'spotifyPlaylist') {
  kind = PLAYLIST;
  ref = 'spotify:playlist:' + src.id;
  const entry = providerCollectionState('spotify', ref);
  if (!entry || entry.state !== 'done') return;
  total = Math.min(MAX_RUN_SONGS, Number.isSafeInteger(entry.collection?.trackCount) ? entry.collection.trackCount : 0);
 } else if (src?.spotifyLikes === true) {
  kind = LIKES;
  if (!spotifyLikesMore() && !SPL.busy) return;
 } else return;
 const run = {kind, list, src, ref, key: kind.key(), round: kind.round(), chosen: songStarts.chosen, seen: false, added: new Set(ids), count: ids.length, timer: 0, retries: 0};
 if (!run.key || ids.length >= total || !sameList(ids, kind.loaded(run))) return;
 RUN.run = run;
 run.timer = setTimeout(() => step(run), PACE_MS);
}

function alive(run) {
 if (RUN.run !== run || run.kind.key() !== run.key || songStarts.chosen !== run.chosen) return false;
 // The account or the choice to show the library changed since, even back to the same name; the page went with them; or
 // Liked songs started again from the top.
 if (!run.kind.there(run)) return false;
 // Once its songs reached the queue, the list must still be there: Clear or Undo takes it back.
 if (A.playsFrom(run.src)) run.seen = true;
 return !run.seen || A.playsFrom(run.src);
}

/* Adds the songs that came and are not in the list yet, in order, up to the limit. */
function take(run) {
 const fresh = [];
 for (const sid of run.kind.songs(run)) {
  if (run.count + fresh.length >= MAX_RUN_SONGS) break;
  if (run.added.has(sid) || !isSongPlayable(null, song(sid))) continue;
  run.added.add(sid);
  fresh.push(sid);
 }
 if (fresh.length) { A.extendIds(run.list, fresh); run.count += fresh.length; }
}

function step(run) {
 if (!alive(run)) { if (RUN.run === run) stopSpotifyRun(); return; }
 const state = run.kind.state(run);
 if (state === 'loading') return;
 take(run);
 if (state === 'failed') { again(run); return; }
 // Everything is there, or the limit is reached.
 if (!run.kind.more(run) || run.count >= MAX_RUN_SONGS) { stopSpotifyRun(); return; }
 if (!run.kind.ask(run)) stopSpotifyRun();
}

/* A page failed: it is asked for again later, unless asking again can't help or it was tried enough. */
function again(run) {
 if (FINAL.has(run.kind.problem(run)) || run.retries >= RETRY_MS.length) { stopSpotifyRun(); return; }
 run.timer = setTimeout(() => {
  if (!alive(run)) { if (RUN.run === run) stopSpotifyRun(); return; }
  if (!run.kind.ask(run)) stopSpotifyRun();
 }, RETRY_MS[run.retries++]);
}

/* A page came, or failed. */
function arrived(run) {
 clearTimeout(run.timer);
 if (!alive(run)) { stopSpotifyRun(); return; }
 take(run);
 if (run.kind.state(run) === 'failed') { again(run); return; }
 run.retries = 0;
 run.timer = setTimeout(() => step(run), PACE_MS);
}
/* A page of a playlist's songs. */
export function onSpotifyPlaylistPage(ref) {
 const run = RUN.run;
 if (run?.kind === PLAYLIST && run.ref === ref) arrived(run);
}
/* A page of the liked songs (after spotifyLikes.js took it). */
export function onSpotifyLikesPage() {
 const run = RUN.run;
 if (run?.kind === LIKES) arrived(run);
}
