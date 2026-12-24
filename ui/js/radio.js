/* ---------- Start radio, Similar artists mix and autoplay ----------
   Local radio is built in the page by logic/mix.js from real play counts. Apple's mix is Banana's own documented-read
   blend: one appleMix request gives the host a seed catalog song and its credited artist; the host asks the worker for
   similar artists and top songs, allowlists every track, then answers with the seed first and at most 25 tracks. This
   module keeps one pending mix request at a time, ignores late or foreign answers, drops queued and recently played
   Apple tracks, and starts the seed first. Autoplay only fires when a new last queue entry starts with Repeat off and the
   setting on: it checks the queue is still empty before appending through Add to queue (addToEnd), cancels on manual
   pause, Clear, Repeat or entry change, and marks the appended rows as Autoplay picks or related songs. A SoundCloud
   song gets its related songs from an add-on that can name them (`providerRelated`), under the same rules; without such
   an add-on Up next says what is missing. A batch that follows a new start leaves out the picks that start just removed,
   unless there is nothing else. */

import {relatedStatus, requestProviderRelated} from './addons.js';
import {appleConnected, appleTrackId} from './apple.js';
import {A, PLAY, live, send} from './host.js';
import {quiet} from './host/commands.js';
import {SIMILAR_KEEP, isBlocked, similarToBlocked} from './logic/blocks.js';
import {APPLE_ID, scLink} from './logic/clean.js';
import {WIRE, cleanMix, cleanMixFailed} from './logic/appleWire.js';
import {localMix} from './logic/mix.js';
import {Lib, S, curSong, scTrackLink, song, store} from './state.js';
import {appleCredits} from './ui/links.js';
import {toast} from './ui/toast.js';

export const MIX_TIMEOUT_MS = 15000;
export const APPLE_RECENT_MAX = 30;
/* What keeps a SoundCloud song from getting related songs, by the add-on's state. A starting add-on says nothing. */
export const SC_NEEDS = {
 missing: 'Autoplay for SoundCloud songs needs the SoundCloud add-on. You can install it in Settings.',
 off: 'Turn on the SoundCloud add-on in Settings to get Autoplay for SoundCloud songs.',
 old: 'Autoplay for SoundCloud songs needs a newer SoundCloud add-on.'
};
export const SC_NONE = 'SoundCloud has no similar songs for this one.';
export const SC_FAILED = 'Banana couldn\'t get similar songs from SoundCloud.';

/* pending: the one appleMix or providerRelated message we are waiting for, {id, mode: 'radio'|'autoplay'|'related',
   seedId, entryKey, timer}, with seedCatalog and artistId for Apple and source for an add-on; recent: newest-first Apple
   catalog ids seen playing or queued by a mix; recentLinks: the same for SoundCloud links; note: why the entry that plays
   got nothing, {key, text}; marks: entry keys
   known to be autoplay picks; expect: song-id counts of autoplay commands waiting for the next snapshot to mark. */
export const RADIO = {
 pending: null,
 recent: [],
 recentLinks: [],
 note: null,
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
 // A SoundCloud entry that is current but not playing yet, {key, related}: its batch is asked for once it plays.
 held: null,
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
   one time, whatever the Autoplay setting says. A SoundCloud pick plays by its link, so the link finds it again. */
export function wantRelated(songId) {
 const s = song(songId);
 RADIO.related = s ? {song: songId, link: scTrackLink(s), until: performance.now() + RELATED_WAIT_MS} : null;
}

/* An add-on came, went or changed: the Up next line may say something else now. */
export function radioAddonsChanged() { repaint(); }

/* Nothing is left to play after this song. Rows that could not play stay in Up next without another turn. */
const nothingNext = () => !S.up.length || (!S.canNext && S.up.every(e => e.unavailable));

/* Up next says why autoplay cannot continue for a last SoundCloud item. */
export function autoplayNotice() {
 if (!store.settings.autoplay || PLAY.bounded || S.repeat !== 'off' || !nothingNext() || !S.cur) return '';
 const s = curSong();
 if (!s || !s.sc) return '';
 return SC_NEEDS[relatedStatus('soundcloud')] || (RADIO.note && RADIO.note.key === S.cur.key ? RADIO.note.text : '');
}

/* What logic/blocks.js needs to know about a song beyond the song itself. */
export const blockFacts = s => ({
 albumArtist: (s && s.artistId && Lib.artists.get(s.artistId)?.name) || '', link: s && s.sc ? scTrackLink(s) : '',
 genre: (s && ((s.albumId && Lib.albums.get(s.albumId)?.genre) || s.genre)) || ''
});
/* A song the listener asked Banana not to pick. Only Banana's own picks are asked about. */
const blocked = s => isBlocked(store.blocked, s, blockFacts(s), Date.now());

/* For one batch, asked in the batch's order: true for the similar songs to leave out, when the setting wants fewer. */
function thinSimilar() {
 let n = 0;
 return s => store.settings.blockSimilar === true && similarToBlocked(store.blocked, s, blockFacts(s), Date.now()) && n++ % SIMILAR_KEEP !== 0;
}

/* The songs of a station's answer that Banana may queue: Apple picks them, so the same rule as for a mix applies. */
export function stationPicks(tracks) {
 const thinned = thinSimilar();
 return tracks.filter(t => { const s = song(appleTrackId(t)); return !blocked(s) && !thinned(s); });
}
/* The zone of a row that came with a station's list, also after a restart of Banana. */
const STATION_ROW = /^[lt]:[^:]*:station:/;

/* Picks already waiting in Up next leave it when their song or artist is blocked. The listener's own rows stay. Returns the
   quiet() group whose Undo brings them back, or null. */
export function dropBlockedPicks() {
 const keys = S.up.filter(e => (RADIO.marks.has(e.key) || STATION_ROW.test(e.zone)) && blocked(song(e.song))).map(e => e.key);
 if (!keys.length) return null;
 // The caller says what happened; the queue's own "removed" message would cover it.
 const group = live ? quiet(1, keys.length === 1 ? 'removed' : 'removedMany', '') : null;
 A.removeMany(keys);
 return group;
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
 RADIO.held = null;
 const autoplay = dropPending('autoplay'), related = dropPending('related');
 return autoplay || related;
}

/* Late answers from an earlier account never start a mix: the pending request is dropped when Apple is not connected. */
export function onRadioConnection() {
 const connected = appleConnected();
 if (!connected) {
  if (RADIO.pending && !RADIO.pending.source) dropPending();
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

/* The one place a source's answer is filtered: no song without a key, none twice, none queued or just played. */
function freshPicks(tracks, keyOf, skip) {
 const seen = new Set();
 return tracks.filter(t => {
  const key = keyOf(t);
  if (!key || seen.has(key) || skip(key, t)) return false;
  seen.add(key);
  return true;
 });
}

/* Host answer is seed first; keep that seed even when it is the current song, then drop queued/recent duplicates and
   anything already seen in this answer. Autoplay drops the seed too, since the seed is the song already ending. */
function mixTrackIds(tracks, mode, seedCatalog) {
 const queued = queuedAppleCatalogs();
 const catalogKey = t => t && t.identity && typeof t.identity.catalog === 'string' ? t.identity.catalog : '';
 const seedLead = (catalog, t) => mode === 'radio' && t === tracks[0] && catalog === seedCatalog;
 const thinned = thinSimilar();
 // The seed of a mix is the song the listener asked for, so it stays.
 return freshPicks(tracks, catalogKey, (catalog, t) => !seedLead(catalog, t) && queued.has(catalog))
  .map(t => ({t, id: appleTrackId(t)})).filter(x => seedLead(catalogKey(x.t), x.t) || (!blocked(song(x.id)) && !thinned(song(x.id)))).map(x => x.id);
}

const linkKey = t => scLink(t && t.identity && t.identity.soundCloud) || '';
/* What a queued or removed pick is compared by: its SoundCloud link, or else its song id. */
const pickKey = id => scTrackLink(song(id)) || id;

/* An add-on's related songs as the host takes them. The host keeps its own copy of the rest of what the add-on said. */
function relatedPicks(tracks) {
 const queued = new Set(RADIO.recentLinks);
 for (const id of [S.cur && S.cur.song, ...S.up.map(e => e.song)]) if (id) queued.add(pickKey(id));
 const thinned = thinSimilar();
 const unwanted = t => {
  const s = {title: String(t.title ?? ''), artistName: String(t.artist ?? ''), sc: {link: linkKey(t)}};
  return blocked(s) || thinned(s);
 };
 return freshPicks(tracks, linkKey, (link, t) => queued.has(link) || unwanted(t)).map(t =>
  ({identity: {soundCloud: linkKey(t)}, title: String(t.title ?? ''), artist: String(t.artist ?? ''), album: null, durationMs: null}));
}

/* One more row that the next snapshots should mark as Banana's, and as a related song after a search pick. */
function expectPick(key, related) {
 RADIO.expect.set(key, (RADIO.expect.get(key) || 0) + 1);
 if (related) RADIO.expectRelated.add(key);
}

function setNote(text) {
 RADIO.note = S.cur ? {key: S.cur.key, text} : null;
 repaint();
}

function startRelatedRequest(seedId, mode) {
 const link = scTrackLink(song(seedId));
 if (!link || RADIO.pending) return false;
 const rid = requestProviderRelated('soundcloud', link);
 if (!Number.isSafeInteger(rid) || rid < 0) return false;
 const pending = {id: rid, mode, source: 'soundcloud', seedId, avoid: RADIO.removed, entryKey: S.cur ? S.cur.key : null, timer: 0};
 pending.timer = setTimeout(() => {
  if (RADIO.pending !== pending) return;
  RADIO.pending = null;
  setNote(SC_FAILED);
 }, MIX_TIMEOUT_MS);
 RADIO.pending = pending;
 return true;
}

/* The host's answer to providerRelated. Only the request this page is still waiting for is accepted. */
export function onProviderRelated(p) {
 const pending = RADIO.pending;
 if (!pending || !pending.source || !p || p.query_id !== pending.id || p.source !== pending.source) return;
 dropPending();
 const related = pending.mode === 'related';
 if (!canAutoplayNow(pending.entryKey, related)) return;
 if (p.failed === true || !Array.isArray(p.tracks)) { setNote(SC_FAILED); return; }
 const picks = relatedPicks(p.tracks);
 if (!picks.length) { setNote(SC_NONE); return; }
 const other = picks.filter(t => !pending.avoid.has(t.identity.soundCloud));
 const list = (other.length ? other : picks).slice(0, 25);
 // A SoundCloud row is known again by its link: its song id is made only when the host shows it.
 for (const t of list) expectPick(t.identity.soundCloud, related);
 A.appendRelated(list, related);
}

function mixFailureMessage(code) {
 if (code === 'appleBusy') return 'Apple Music is busy. Try again in a moment.';
 if (code === 'notFound') return 'Apple Music has no top songs for this artist.';
 if (code === 'notListed') return 'Banana can’t start this mix right now. Search for the artist by name, then try again.';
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
 for (const id of list) expectPick(id, related);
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
  const pick = pickKey(e.song), left = RADIO.expect.get(pick) || 0;
  if (left <= 0) continue;
  RADIO.marks.add(e.key);
  if (RADIO.expectRelated.has(pick)) RADIO.relatedMarks.add(e.key);
  if (left > 1) RADIO.expect.set(pick, left - 1); else { RADIO.expect.delete(pick); RADIO.expectRelated.delete(pick); }
 }
}

/* Local radio starts immediately, seed first, from the pure localMix scoring. */
export function startLocalRadio(seedId) {
 const s = song(seedId);
 if (!s || s.sc || s.apple) return false;
 const ids = localMix(seedId, {songs: Lib.songs, albums: Lib.albums, artists: Lib.artists, likes: store.likes, plays: store.songPlays, recent: store.recent, blocked, thinned: thinSimilar()});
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
  recent: store.recent, includeSeed: false, blocked
 };
 // Each mix counts its similar songs from the start.
 const mix = from => localMix(seedId, {...opts, ...from, thinned: thinSimilar()});
 const other = avoid.size ? mix({songs: new Map([...Lib.songs].filter(([id]) => !avoid.has(id)))}) : [];
 return other.length ? other : mix({});
}

/* One batch of similar songs after the song that plays. */
function startBatch(cur, related, autoplay) {
 if (cur && cur.sc) {
  const status = relatedStatus('soundcloud');
  if (status === 'ready') startRelatedRequest(S.cur.song, related ? 'related' : 'autoplay');
  else if (autoplay && SC_NEEDS[status]) toast(SC_NEEDS[status]);
 } else if (cur && cur.apple) {
  startAppleRequest(S.cur.song, related ? 'related' : 'autoplay');
 } else if (cur) {
  const ids = localAutoplayBatch(S.cur.song, RADIO.removed);
  if (ids.length) appendAutoplay(ids, related);
 }
}
/* A station that gives no more songs ends while its last one plays, after onQueueSnapshot looked at that song. */
export function autoplayAfterStation() {
 if (S.cur && !RADIO.pending && canAutoplayNow(S.cur.key)) startBatch(curSong(), false, true);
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
 const link = cur && cur.sc ? scTrackLink(cur) : null;
 if (newEntry && link) {
  RADIO.recentLinks = [link, ...RADIO.recentLinks.filter(other => other !== link)].slice(0, APPLE_RECENT_MAX);
 }

 const upKeys = new Set(S.up.map(e => e.key));
 for (const key of [...RADIO.marks]) if (!upKeys.has(key)) { RADIO.marks.delete(key); RADIO.relatedMarks.delete(key); }
 const prevKeys = new Set(Array.isArray(prev.upKeys) ? prev.upKeys : []);
 markExpected(S.up, prevKeys);
 // The host knows which songs are Banana's and why, also after a restart and after the listener moves one.
 if (live) for (const e of S.up) {
  if (e.auto || e.related) RADIO.marks.add(e.key); else RADIO.marks.delete(e.key);
  if (e.related) RADIO.relatedMarks.add(e.key); else RADIO.relatedMarks.delete(e.key);
 }
 if (newEntry) {
  const playing = pickKey(S.cur.song);
  RADIO.removed = new Set([...RADIO.autos].filter(([key, pick]) => !upKeys.has(key) && pick !== playing).map(([, pick]) => pick));
 }
 RADIO.autos = new Map(S.up.filter(e => RADIO.marks.has(e.key)).map(e => [e.key, pickKey(e.song)]));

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
  else if (newEntry && S.cur && (S.cur.song === RADIO.related.song || (link && link === RADIO.related.link))) { RADIO.related = null; related = true; }
 }
 const autoplay = store.settings.autoplay && !PLAY.bounded;
 // The host shows a SoundCloud entry before its player says that it plays.
 const playing = !!(S.playing || S.playPending);
 if (newEntry) RADIO.held = cur && cur.sc && !playing ? {key: nowKey, related} : null;
 const held = !newEntry && playing && RADIO.held && RADIO.held.key === nowKey ? RADIO.held : null;
 if (held) { related = held.related; RADIO.held = null; }
 if ((newEntry || held) && nowKey && playing && nothingNext() && S.repeat === 'off' && (autoplay || related)) {
  startBatch(cur, related, autoplay);
 }
 RADIO.lastKey = nowKey;
 RADIO.seenSnapshot = true;
}

export function resetRadioState() {
 dropPending();
 RADIO.recent = [];
 RADIO.recentLinks = [];
 RADIO.note = null;
 RADIO.connected = false;
 RADIO.lastKey = null;
 RADIO.seenSnapshot = false;
 RADIO.expect.clear();
 RADIO.marks.clear();
 RADIO.autos = new Map();
 RADIO.removed = new Set();
 RADIO.related = null;
 RADIO.held = null;
 RADIO.relatedMarks.clear();
 RADIO.expectRelated.clear();
}
