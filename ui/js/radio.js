/* ---------- Start radio, Similar artists mix and autoplay ----------
   Local radio is built in the page by logic/mix.js from real play counts. Apple's mix is Banana's own documented-read
   blend: one appleMix request gives the host a seed catalog song and its credited artist; the host asks the worker for
   similar artists and top songs, allowlists every track, then answers with the seed first and at most 25 tracks. This
   module keeps one pending mix request at a time, ignores late or foreign answers, drops queued and recently played
   Apple tracks, and starts the seed first. Autoplay only fires when a new last queue entry starts with Repeat off and the
   setting on: it checks the queue is still empty before appending through Add to queue (addToEnd), cancels on manual
   pause, Clear, Repeat or entry change, marks the appended rows as Autoplay picks or related songs, and reports honestly that SoundCloud
   links have no autoplay source. A batch that follows a new start leaves out the picks that start just removed, unless
   there is nothing else. */

import {appleConnected, appleTrackId} from './apple.js';
import {A, PLAY, live, send} from './host.js';
import {APPLE_ID} from './logic/clean.js';
import {WIRE, cleanMix, cleanMixFailed} from './logic/appleWire.js';
import {localMix} from './logic/mix.js';
import {Lib, S, curSong, song, store} from './state.js';
import {appleCredits} from './ui/links.js';
import {toast} from './ui/toast.js';

export const MIX_TIMEOUT_MS = 15000;
export const APPLE_RECENT_MAX = 30;
export const AUTOPLAY_UNAVAILABLE_SC = 'Autoplay isn\'t available for SoundCloud links.';

/* pending: the one appleMix message we are waiting for, {id, mode: 'radio'|'autoplay', seedId, seedCatalog,
   artistId, entryKey, timer}; recent: newest-first Apple catalog ids seen playing or queued by a mix; marks: entry keys
   known to be autoplay picks; expect: song-id counts of autoplay commands waiting for the next snapshot to mark. */
export const RADIO = {
 pending: null,
 recent: [],
 connected: false,
 lastKey: null,
 seenSnapshot: false,
 expect: new Map(),
 marks: new Set(),
 // autos: the marked rows of the last snapshot, entry key to song id. removed: the songs of those rows that left with the
 // last change of the current song.
 autos: new Map(),
 removed: new Set(),
 // The song a search click started and the moment its wait for the first snapshot runs out, and the Up next rows that are
 // related songs (a subset of marks) with the song ids still waiting to be marked as such.
 related: null,
 relatedMarks: new Set(),
 expectRelated: new Set(),
 repaint: null
};
// How long a search pick waits for the host to show it as the current song before the related songs are given up.
export const RELATED_WAIT_MS = 10000;

export function initRadio(opts = {}) {
 RADIO.repaint = typeof opts.repaint === 'function' ? opts.repaint : null;
}
const repaint = () => { if (typeof RADIO.repaint === 'function') RADIO.repaint(); };

export const isAutoplayPick = key => RADIO.marks.has(key);
/* Why Banana added an Up next row: 'autoplay' when the setting did, 'related' when a search pick asked for it, '' for
   the listener's own rows. */
export function pickKind(key) {
 if (!RADIO.marks.has(key)) return '';
 return RADIO.relatedMarks.has(key) ? 'related' : 'autoplay';
}
/* A song picked in search plays on its own; once it is the current song and nothing else is queued, related songs follow it
   one time, whatever the Autoplay setting says. SoundCloud links have no related-song source, so nothing is asked for them. */
export function wantRelated(songId) {
 const s = song(songId);
 RADIO.related = s && !s.sc ? {song: songId, until: performance.now() + RELATED_WAIT_MS} : null;
}

/* Nothing is left to play after this song. Rows that could not play stay in Up next without another turn. */
const nothingNext = () => !S.up.length || (!S.canNext && S.up.every(e => e.unavailable));

/* Up next says why autoplay cannot continue for a last SoundCloud item instead of offering a source it does not have. */
export function autoplayNotice() {
 if (!store.settings.autoplay || PLAY.bounded || S.repeat !== 'off' || !nothingNext() || !S.cur) return '';
 const s = curSong();
 return s && s.sc ? AUTOPLAY_UNAVAILABLE_SC : '';
}

function catalogOf(s) {
 return s && s.apple && s.identity && typeof s.identity.catalog === 'string' && APPLE_ID.test(s.identity.catalog) ? s.identity.catalog : '';
}
function rememberAppleCatalog(catalog) {
 if (!catalog) return;
 const i = RADIO.recent.indexOf(catalog);
 if (i >= 0) RADIO.recent.splice(i, 1);
 RADIO.recent.unshift(catalog);
 if (RADIO.recent.length > APPLE_RECENT_MAX) RADIO.recent.length = APPLE_RECENT_MAX;
}
function dropPending(mode = null) {
 const p = RADIO.pending;
 if (!p || (mode && p.mode !== mode)) return false;
 clearTimeout(p.timer);
 RADIO.pending = null;
 return true;
}

/* Manual pause, Clear or Repeat stops a waiting autoplay batch from landing after the user changed playback. */
export function cancelAutoplay() {
 RADIO.expect.clear();
 RADIO.expectRelated.clear();
 RADIO.related = null;
 const autoplay = dropPending('autoplay'), related = dropPending('related');
 return autoplay || related;
}

/* Late answers from an earlier account never start a mix: the pending request is dropped when Apple is not connected. */
export function onRadioConnection() {
 const connected = appleConnected();
 if (!connected) {
  dropPending();
  RADIO.recent = [];
  RADIO.expect.clear();
  RADIO.expectRelated.clear();
 } else if (!RADIO.connected) {
  RADIO.recent = [];
  RADIO.expect.clear();
  RADIO.expectRelated.clear();
 }
 RADIO.connected = connected;
}

/* Picks a new start removed would look as if they had never left, so others go first. With no others they are used. */
function preferNew(ids, avoid) {
 const other = ids.filter(id => !avoid.has(id));
 return other.length ? other : ids;
}

function startAppleRequest(seedId, mode) {
 const s = song(seedId);
 const catalog = catalogOf(s);
 if (!catalog) return false;
 const credit = appleCredits(s).find(c => c && typeof c.id === 'string' && APPLE_ID.test(c.id));
 if (!credit) {
  if (mode === 'radio') toast('This song has no credited artist for a mix yet.');
  return false;
 }
 if (RADIO.pending) {
  if ((RADIO.pending.mode === 'autoplay' || RADIO.pending.mode === 'related') && mode === 'radio') cancelAutoplay();
  else {
   if (mode === 'radio') toast('Apple Music is busy. Try again in a moment.');
   return false;
  }
 }
 let rid = null;
 try { rid = send(WIRE.in.mix, {seed: catalog, artist: credit.id}); }
 catch { rid = null; }
 if (!Number.isSafeInteger(rid) || rid < 0) {
  if (mode === 'radio') toast('Apple Music isn\'t available right now.');
  return false;
 }
 const pending = {
  id: rid, mode, seedId, avoid: RADIO.removed, seedCatalog: catalog, artistId: credit.id,
  entryKey: S.cur ? S.cur.key : null, timer: 0
 };
 pending.timer = setTimeout(() => {
  if (RADIO.pending !== pending) return;
  RADIO.pending = null;
  onMixFailure(mode, 'timeout');
 }, MIX_TIMEOUT_MS);
 RADIO.pending = pending;
 return true;
}

/* Manual Similar artists mix from a song menu. The seed's credited host artist is required. */
export function startAppleMix(seedId) {
 return startAppleRequest(seedId, 'radio');
}

function queuedAppleCatalogs() {
 const out = new Set(RADIO.recent);
 const cur = curSong();
 const curCat = catalogOf(cur);
 if (curCat) out.add(curCat);
 for (const e of S.up) {
  const u = song(e.song);
  const cat = catalogOf(u);
  if (cat) out.add(cat);
 }
 return out;
}

/* Host answer is seed first; keep that seed even when it is the current song, then drop queued/recent duplicates and
   anything already seen in this answer. Autoplay drops the seed too, since the seed is the song already ending. */
function mixTrackIds(tracks, mode, seedCatalog) {
 const blocked = queuedAppleCatalogs();
 const kept = [], seen = new Set();
 for (let i = 0; i < tracks.length; i++) {
  const t = tracks[i];
  const catalog = t && t.identity && typeof t.identity.catalog === 'string' ? t.identity.catalog : '';
  if (!catalog || seen.has(catalog)) continue;
  const seedLead = mode === 'radio' && i === 0 && catalog === seedCatalog;
  if (!seedLead && blocked.has(catalog)) continue;
  seen.add(catalog);
  kept.push(t);
 }
 return kept.map(appleTrackId);
}

function mixFailureMessage(code) {
 if (code === 'appleBusy') return 'Apple Music is busy. Try again in a moment.';
 if (code === 'notFound') return 'Apple Music has no top songs for this artist.';
 if (code === 'notListed') return 'This artist link is out of date. Search for one of their songs again.';
 if (code === 'empty') return 'No songs were found for this mix.';
 if (code === 'timeout') return 'Apple Music didn\'t answer. Try again in a moment.';
 return 'Apple Music isn\'t available right now.';
}
function onMixFailure(mode, code) {
 if (mode === 'radio') toast(mixFailureMessage(code));
}

/* Apple's host answer to appleMix. Only the request this page is still waiting for is accepted; the seed stays first. */
export function onAppleMix(p) {
 const pending = RADIO.pending;
 if (!pending) return;
 const m = cleanMix(p);
 if (!m || m.request !== pending.id) return;
 dropPending();
 if (!appleConnected()) return;
 if (pending.mode === 'radio') {
  const ids = mixTrackIds(m.tracks, 'radio', pending.seedCatalog);
  if (!ids.length) { onMixFailure('radio', 'empty'); return; }
  A.playList(ids, 0, null, false);
  return;
 }
 const related = pending.mode === 'related';
 if (!canAutoplayNow(pending.entryKey, related)) return;
 const ids = mixTrackIds(m.tracks, 'autoplay', pending.seedCatalog);
 if (ids.length) appendAutoplay(preferNew(ids, pending.avoid), related);
}
export function onAppleMixFailed(p) {
 const pending = RADIO.pending;
 if (!pending) return;
 const f = cleanMixFailed(p);
 if (!f || f.request !== pending.id) return;
 dropPending();
 if (!appleConnected()) return;
 onMixFailure(pending.mode, f.code);
}

/* Autoplay needs its setting and music Banana was not told to stop after; related songs after a search pick need neither. */
function mayAdd(related) {
 return related || (store.settings.autoplay === true && !PLAY.bounded);
}
function canAutoplayNow(entryKey, related = false) {
 return mayAdd(related) && S.repeat === 'off' && nothingNext() &&
  !!S.cur && S.cur.key === entryKey && !!(S.playing || S.playPending);
}

/* Appends autoplay picks only through Add to queue (addToEnd) after the queue-empty guard. Expect marks let the next
   snapshot label exactly the new Up next rows, including rows a live host answers one command at a time. */
function appendAutoplay(ids, related = false) {
 const list = (Array.isArray(ids) ? ids : []).filter(id => id && song(id)).slice(0, 25);
 if (!list.length || !mayAdd(related) || S.repeat !== 'off' || !nothingNext() || !S.cur) return 0;
 const before = new Set(S.up.map(e => e.key));
 for (const id of list) {
  RADIO.expect.set(id, (RADIO.expect.get(id) || 0) + 1);
  if (related) RADIO.expectRelated.add(id);
 }
 A.appendAutoplay(list, related);
 if (!live) {
  markExpected(S.up, before);
  repaint();
 }
 return list.length;
}
function markExpected(up, beforeKeys) {
 for (const e of up) {
  if (beforeKeys.has(e.key)) continue;
  const left = RADIO.expect.get(e.song) || 0;
  if (left <= 0) continue;
  RADIO.marks.add(e.key);
  if (RADIO.expectRelated.has(e.song)) RADIO.relatedMarks.add(e.key);
  if (left > 1) RADIO.expect.set(e.song, left - 1); else { RADIO.expect.delete(e.song); RADIO.expectRelated.delete(e.song); }
 }
}

/* Local radio starts immediately, seed first, from the pure localMix scoring. */
export function startLocalRadio(seedId) {
 const s = song(seedId);
 if (!s || s.sc || s.apple) return false;
 const ids = localMix(seedId, {songs: Lib.songs, albums: Lib.albums, artists: Lib.artists, likes: store.likes, plays: store.songPlays, recent: store.recent});
 if (!ids.length) return false;
 A.playList(ids, 0, null, false);
 return true;
}

/* One pick for the song menu: local starts local radio, Apple asks the host for the Similar artists mix; SoundCloud
   has no source and never offers the item. */
export function startRadio(seedId) {
 const s = song(seedId);
 if (!s || s.sc) return false;
 if (s.apple) return startAppleMix(seedId);
 return startLocalRadio(seedId);
}

// The removed songs are left out before the mix is cut to length, so other songs can take their places.
function localAutoplayBatch(seedId, avoid) {
 const opts = {
  songs: Lib.songs, albums: Lib.albums, artists: Lib.artists, likes: store.likes, plays: store.songPlays,
  recent: store.recent, includeSeed: false
 };
 const other = avoid.size ? localMix(seedId, {...opts, songs: new Map([...Lib.songs].filter(([id]) => !avoid.has(id)))}) : [];
 return other.length ? other : localMix(seedId, opts);
}

/* Called by host.applySnapshot after S holds the new snapshot and before its player redraw. Detects a new current
   entry, tracks autoplay pick marks and recent Apple plays, cancels stale requests, and starts one batch when a new last
   entry starts play with Repeat off and Autoplay on. Manual clear or pause does not change the entry key, so it cannot
   start a new batch; manual actions also cancel pending work explicitly. */
export function onQueueSnapshot(prev = {}) {
 const nowKey = S.cur ? S.cur.key : null;
 const cur = curSong();
 const catalog = catalogOf(cur);
 const newEntry = !!nowKey && nowKey !== RADIO.lastKey;
 if (newEntry && catalog) rememberAppleCatalog(catalog);

 const upKeys = new Set(S.up.map(e => e.key));
 for (const key of [...RADIO.marks]) if (!upKeys.has(key)) { RADIO.marks.delete(key); RADIO.relatedMarks.delete(key); }
 const prevKeys = new Set(Array.isArray(prev.upKeys) ? prev.upKeys : []);
 markExpected(S.up, prevKeys);
 // The host knows which songs are Banana's and why, also after a restart and after the listener moves one.
 if (live) for (const e of S.up) {
  if (e.auto || e.related) RADIO.marks.add(e.key); else RADIO.marks.delete(e.key);
  if (e.related) RADIO.relatedMarks.add(e.key); else RADIO.relatedMarks.delete(e.key);
 }
 if (newEntry) RADIO.removed = new Set([...RADIO.autos].filter(([key, id]) => !upKeys.has(key) && id !== S.cur.song).map(([, id]) => id));
 RADIO.autos = new Map(S.up.filter(e => RADIO.marks.has(e.key)).map(e => [e.key, e.song]));

 if (RADIO.pending) {
  const p = RADIO.pending;
  if (!nowKey || p.entryKey !== nowKey) dropPending();
  else if (p.mode === 'autoplay' && (!store.settings.autoplay || PLAY.bounded || S.repeat !== 'off' || (!S.playing && !S.playPending))) dropPending('autoplay');
  else if (p.mode === 'related' && (S.repeat !== 'off' || (!S.playing && !S.playPending))) dropPending('related');
 }

 // A search pick asked for related songs: they follow once, when it shows up as the current song. Its wait ends otherwise.
 let related = false;
 if (RADIO.related) {
  if (performance.now() > RADIO.related.until) RADIO.related = null;
  else if (newEntry && S.cur && S.cur.song === RADIO.related.song) { RADIO.related = null; related = true; }
 }
 const autoplay = store.settings.autoplay && !PLAY.bounded;
 if (newEntry && nowKey && (S.playing || S.playPending) && nothingNext() && S.repeat === 'off' && (autoplay || related)) {
  if (cur && cur.sc) {
   if (autoplay) toast(AUTOPLAY_UNAVAILABLE_SC);
  } else if (cur && cur.apple) {
   startAppleRequest(S.cur.song, related ? 'related' : 'autoplay');
  } else if (cur) {
   const ids = localAutoplayBatch(S.cur.song, RADIO.removed);
   if (ids.length) appendAutoplay(ids, related);
  }
 }
 RADIO.lastKey = nowKey;
 RADIO.seenSnapshot = true;
}

export function resetRadioState() {
 dropPending();
 RADIO.recent = [];
 RADIO.connected = false;
 RADIO.lastKey = null;
 RADIO.seenSnapshot = false;
 RADIO.expect.clear();
 RADIO.marks.clear();
 RADIO.autos = new Map();
 RADIO.removed = new Set();
 RADIO.related = null;
 RADIO.relatedMarks.clear();
 RADIO.expectRelated.clear();
}
