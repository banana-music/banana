import {HOST_COLLECTION_CAP, hostArtistOrder, hostLibraryEntries, localLibraryIds} from '../logic/libraryOrder.js';
import {reasonShort} from '../logic/availability.js';
import {LOCAL_ID} from '../logic/clean.js';
import {MAC_APPLE_SONG_NOTE} from '../logic/settingsModel.js';
import {clamp, field} from '../logic/util.js';
import {nudgeSkip, renderVolume} from '../player/bar.js';
import {onPlayerChange} from '../player/nowplaying.js';
import {noteSongDirection} from '../player/songTransition.js';
import {route} from '../router.js';
import {Lib, S, album, artist, artistName, isLocal, metaOf, position, save, scTrackLink, song, store} from '../state.js';
import {cancelAdds, cancelRun, cancelWaiting, playLink, playNextLink} from '../soundcloud.js';
import {toast} from '../ui/toast.js';
import {renderView} from '../views/index.js';
import {renderPlaylists} from '../views/sidebar.js';
import {appleNotHere, isSongPlayable} from '../providers.js';
import {cancelAutoplay, wantRelated} from '../radio.js';
import {cancelStation} from '../appleStation.js';
import {spotifyListStarted, stopSpotifyRun} from '../spotifyRun.js';
import {WIRE, cleanMix} from '../logic/appleWire.js';
import {Sim} from './preview.js';
import {live, send, hasOp} from '../host.js';
import {cancelSoundCloudList, lookUpFirst, prepareSoundCloudList} from '../keptSongs.js';

/* The Mash status when this Banana is a guest in one, else null. */
export function mashGuest() {
 const status = typeof window !== 'undefined' && window.__bananaMash ? window.__bananaMash.status() : null;
 return status && status.state === 'together' && status.role === 'guest' ? status : null;
}
/* The most characters of a name that cross in a Mash (MAX_TEXT_CHARS in wire.rs), and the longest song. */
const MASH_TEXT = 200, MASH_LONGEST_MS = 24 * 60 * 60 * 1000;
/* A name as the host takes it: no control characters, and a long one cut between two letters, never inside one (an emoji or
   an accent can be several characters). */
export function mashText(value) {
 const text = String(value ?? '').replace(/[\p{Cc}\p{Cs}]/gu, '').trim();
 const all = Array.from(text);
 if (all.length <= MASH_TEXT) return text;
 let out = '', used = 0;
 for (const {segment} of new Intl.Segmenter(undefined, {granularity: 'grapheme'}).segment(text)) {
  used += Array.from(segment).length;
  if (used > MASH_TEXT) break;
  out += segment;
 }
 return (out || all.slice(0, MASH_TEXT).join('')).trim();
}
/* Which song it is on its service, in the only forms the host takes (ServiceSong in wire.rs). */
const MASH_ID = {soundcloud: id => id.length <= 300, spotify: id => /^spotify:track:[0-9A-Za-z]{22}$/.test(id), apple: id => /^[0-9]{1,20}$/.test(id)};
/* A song as it goes to the host for its queue: names, length, and which song it is on its service. A song from this PC goes
   by its names only, and the host looks for its own copy. `local` says to this side's Banana which song it is, and goes no
   further: a song named after its file is not sent. */
export function mashSong(id) {
 const s = song(id); if (!s) return null;
 const link = scTrackLink(s), m = metaOf(id) || {};
 const ident = m.identity || s.identity || {};
 const local = LOCAL_ID.test(ident.local) ? ident.local : '';
 const service = local ? null : link ? {source: 'soundcloud', id: link}
  : ident.addon && ident.addon.source === 'spotify' ? {source: 'spotify', id: ident.addon.id}
  : typeof ident.spotify === 'string' ? {source: 'spotify', id: ident.spotify}
  : typeof ident.catalog === 'string' ? {source: 'apple', id: ident.catalog} : null;
 const title = mashText(m.title ?? s.title); if (!title) return null;
 const out = {title, artist: mashText(m.artist ?? s.artistName)}, album = mashText(m.album);
 if (album) out.album = album;
 if (m.durationMs > 0 && m.durationMs <= MASH_LONGEST_MS) out.durationMs = Math.round(m.durationMs);
 if (service && MASH_ID[service.source](String(service.id))) out.service = service;
 else if (local) out.local = local;
 return out;
}
export const MASH_ADD_WHY = {
 hostOnly: 'Only the host adds songs now',
 notFound: "The host can't play this song",
 tooMany: 'You added a lot of songs. Try again in a minute',
 untitled: "This song has no title of its own, so it isn't shared",
 unshared: "This song can't be shared",
};
/* What became of the songs of one Add to queue: `taken` of the `of` songs are in the host's queue. */
const MASH_REST = {hostOnly: '. Only the host adds songs now', notFound: ". The host can't play the rest", tooMany: '. Try the rest in a minute', untitled: '. The rest have no title of their own', unshared: ". The rest can't be shared"};
const MASH_NONE = {notFound: "The host can't play these songs", untitled: "These songs have no title of their own, so they aren't shared", unshared: "These songs can't be shared"};
export function mashAddText({of, taken, why}) {
 if (taken >= of) return of === 1 ? "Added to the host's queue" : 'Added ' + of + " songs to the host's queue";
 if (taken > 0) return 'Added ' + taken + ' of ' + of + ' songs' + (MASH_REST[why] || '');
 return of > 1 && MASH_NONE[why] || MASH_ADD_WHY[why] || "The host didn't take " + (of === 1 ? 'this song' : 'these songs');
}
/* The host's answer: the Mash pop-up hands each one over once. */
if (typeof window !== 'undefined' && window.addEventListener) window.addEventListener('banana-mash-added', e => {
 const a = e.detail; if (!a || !(a.of > 0) || !(a.taken >= 0)) return;
 toast(mashAddText(a));
});

// Commands read the bridge exports only when invoked, after host.js has initialized.
/* The most messages one batch sends: songs for Up next, or parts of a list. A longer action sends the rest in paced
   batches (see queueTracks), so a long list reaches the queue in full without flooding the bridge or blocking the page. */
export const QUEUE_CAP = 60;
// One batch per half second matches the desktop bridge's message refill rate.
const QUEUE_BATCH_MS = 500;
export let Q = null;
const quietGroups = [];
// A bulk action sends many commands; fold the matching host notices into one message per action across every paced batch.
export function quiet(n, kind, text) {
 if (!(n > 0)) { quietGroups.length = 0; Q = null; return null; }
 const batches = Math.max(0, Math.ceil(n / QUEUE_CAP) - 1);
 const group = {left: n, kind, text, until: performance.now() + 4000 + batches * QUEUE_BATCH_MS};
 quietGroups.push(group);
 Q = group;
 return group;
}
/* Host commands for a long list go QUEUE_CAP at a time, one batch per QUEUE_BATCH_MS. Add to queue sends songs in list
   order, each one joining the end. Play next puts the list at the front of Up next, nearest song first, in one of two ways:
   - a list that fits one batch is sent last to first as plain Play next commands, all in one go, so no song can be played
     between them;
   - a longer list is sent first to last as one run (playNextRun): the first song starts the run at the front and every later
     song, in this batch or a later one, lands right behind the last one sent and ahead of any older queue. So the nearest
     songs are queued first and Next plays them in order while the rest of the list is still loading. */
const queueJobs = [];
let queueTimer = 0;
let artistPlay = null;
export const addingArtistSongs = id => artistPlay?.artist === id;
export function onArtistPlay(payload) {
 const page = cleanMix(payload);
 if (!page || page.request !== artistPlay?.request) return;
 const tracks = page.tracks.filter(track => {
  const id = track.identity.catalog;
  if (artistPlay.ids.has(id)) return false;
  artistPlay.ids.add(id);
  return true;
 });
 if (tracks.length) queueListParts(artistPlay.list, listParts(tracks));
 if (payload.done === true) {
  const {artist} = artistPlay;
  artistPlay = null;
  if (route.name === 'appleArtist' && route.id === artist) renderView({keepFocus: true});
 }
}
/* A list the host has no collection for (a playlist made in Banana, Liked songs, a filtered or sorted table, an Apple or
   Spotify list) goes to it as one list, so Repeat all, Shuffle and Undo treat it like an album. startList carries its first
   songs and starts it; extendList adds the rest in order, under the same number, so the host can drop the songs of a list
   that was cleared, undone or replaced meanwhile. The songs before a clicked one go last, marked `earlier`: they do not play
   in the first round, and Repeat all takes them in from the second on. */
const LIST_PART_SONGS = 200;
// Leaves room for the envelope, the source and the number in a 64 KiB frame.
const LIST_PART_BYTES = 60000;
const LIST_KINDS = {playlist: 'playlist', album: 'album', spotifyAlbum: 'album', spotifyPlaylist: 'playlist', library: 'library', liked: 'liked', artist: 'artist', appleArtist: 'artist', spotifyArtist: 'artist', scArtist: 'artist', scAlbum: 'album', scPlaylist: 'playlist', scLiked: 'liked'};
let listNumber = 0;
let savedSoundCloudList = null;
function listParts(tracks) {
 const parts = [], encoder = new TextEncoder();
 let part = null, bytes = 0;
 for (const track of tracks) {
  const size = encoder.encode(JSON.stringify(track)).length + 1;
  if (!part || part.length >= LIST_PART_SONGS || bytes + size > LIST_PART_BYTES) { parts.push(part = []); bytes = 0; }
  part.push(track); bytes += size;
 }
 return parts;
}
// The host takes a source id of up to 128 printable ASCII characters without spaces.
function listSource(src) {
 const id = String(src?.id ?? '');
 return {kind: LIST_KINDS[src?.kind] || 'search', id: /^[\x21-\x7e]{1,128}$/.test(id) ? id : 'list', title: src?.title || ''};
}
function startList(tracks, src, earlier = [], picked = false, startedNotice = null) {
 const list = listNumber = listNumber % 0xffffffff + 1;
 const [first, ...rest] = listParts(tracks);
 // A selection has no name to show. Saved SoundCloud lists coordinate this with their loading and skip messages.
 if (!src?.title || startedNotice) quiet(1, 'started', '').startedNotice = startedNotice;
 send('startList', {list, source: listSource(src), tracks: first, ...(picked && {picked})});
 queueListParts(list, rest);
 queueListParts(list, listParts(earlier), true);
 return list;
}
function queueListParts(list, parts, earlier = false) {
 if (!parts.length) return;
 queueJobs.push({op: 'extendList', tracks: parts, list, earlier, group: null, sent: 0, reverse: false, atomic: false});
 pumpQueueJobs();
}
function queueTracks(op, tracks, group = null) {
 if (!tracks.length) return;
 const job = {op, tracks, group, sent: 0, reverse: false, atomic: false};
 if (op === 'playNext' && tracks.length > QUEUE_CAP) job.op = 'playNextRun';
 else if (op === 'playNext') { job.reverse = true; job.atomic = true; }
 queueJobs.push(job);
 pumpQueueJobs();
}
function pumpQueueJobs() {
 if (queueTimer) return;
 let budget = QUEUE_CAP;
 while (budget > 0 && queueJobs.length) {
  const job = queueJobs[0];
  // A short Play next is never split across two batches: its songs would reach the queue in the wrong order.
  if (job.atomic && job.sent === 0 && job.tracks.length > budget && budget < QUEUE_CAP) break;
  const take = Math.min(budget, job.tracks.length - job.sent);
  for (let n = 0; n < take; n++) {
   const track = job.tracks[job.reverse ? job.tracks.length - 1 - job.sent : job.sent];
   // Of a list, one message carries many songs.
   if (job.op === 'extendList') send(job.op, job.earlier ? {list: job.list, tracks: track, earlier: true} : {list: job.list, tracks: track});
   else send(job.op, job.op === 'playNextRun' ? {track, join: job.sent > 0} : {track});
   job.sent++;
  }
  budget -= take;
  if (job.sent >= job.tracks.length) queueJobs.shift();
 }
 if (queueJobs.length) queueTimer = setTimeout(() => { queueTimer = 0; pumpQueueJobs(); }, QUEUE_BATCH_MS);
}
/* Starting playback or clearing the queue drops songs still waiting from an earlier bulk action, so they cannot land in
   the new queue after the user already moved on. The folded toast of a dropped action no longer counts the songs that were
   never sent, says nothing, and only waits briefly for the notices of the songs that did go out, so a later action's notices
   and Undo are never swallowed by it. */
function cancelQueueJobs() {
 cancelSoundCloudList();
 savedSoundCloudList = null;
 if (artistPlay) {
  const {artist} = artistPlay;
  artistPlay = null;
  if (route.name === 'appleArtist' && route.id === artist) renderView({keepFocus: true});
 }
 const now = performance.now();
 for (const job of queueJobs) {
  const g = job.group;
  if (!g) continue;
  g.left -= job.tracks.length - job.sent;
  g.text = '';
  g.until = Math.min(g.until, now + CANCELLED_QUIET_MS);
  if (g.left <= 0) { const at = quietGroups.indexOf(g); if (at >= 0) quietGroups.splice(at, 1); }
 }
 if (Q && !quietGroups.includes(Q)) Q = quietGroups[quietGroups.length - 1] || null;
 queueJobs.length = 0;
 if (queueTimer) { clearTimeout(queueTimer); queueTimer = 0; }
}
function stopSavedSoundCloudList() {
 cancelSoundCloudList();
 if (savedSoundCloudList === null) return;
 for (let i = queueJobs.length - 1; i >= 0; i--) if (queueJobs[i].list === savedSoundCloudList) queueJobs.splice(i, 1);
 if (!queueJobs.length && queueTimer) { clearTimeout(queueTimer); queueTimer = 0; }
 savedSoundCloudList = null;
}
// How long a dropped action keeps folding the notices of the songs it already sent.
const CANCELLED_QUIET_MS = 1500;

/* Where the music that is playing came from decides whether Banana may add songs of its own after it. A list the user chose
   on purpose (an artist page, a playlist, an album) plays only that music: no Autoplay and no related songs after its last
   song. Anything else (a single song, a mix, the library) may still be followed by Autoplay when the setting is on. The
   page keeps this for the play that is running; a queue restored from an earlier run is treated as not bounded. */
export const PLAY = {bounded: false};
const BOUNDED_KINDS = new Set(['artist', 'appleArtist', 'spotifyArtist', 'spotifyAlbum', 'spotifyPlaylist', 'scArtist', 'scAlbum', 'scPlaylist', 'scLiked', 'playlist', 'album']);
export const isBoundedSource = src => !!src && (BOUNDED_KINDS.has(src.kind) || src.bounded === true);

/* Actions: one surface for the UI, two engines behind it */
export const A = {
 playList(ids, at = 0, src = null, shuffle = false, pick = false) {
  const contextPlaylist = src && src.kind === 'playlist' ? Lib.playlists.get(src.id) : null;
  const playable = [];
  let pickedAt = -1;
  for (const [index, id] of ids.entries()) {
   if (!isSongPlayable(contextPlaylist, song(id))) continue;
   if (index === at) pickedAt = playable.length;
   playable.push(id);
  }
  if (!playable.length || (pick && pickedAt < 0)) { if (ids.some(id => appleNotHere(song(id)))) toast(MAC_APPLE_SONG_NOTE); return; }
  noteSongDirection('next');
  PLAY.bounded = isBoundedSource(src);
  // A batch still on its way for the old song must not land in the new queue.
  cancelAutoplay();
  // The host only accepts a position in its full playlist. A subset goes as a list of its own.
  const wholePlaylist = contextPlaylist && playable.length === contextPlaylist.songIds.length &&
   playable.every((id, index) => id === contextPlaylist.songIds[index]);
  ids = playable;
  at = Math.max(0, pickedAt);
  if (shuffle) at = Math.floor(Math.random() * ids.length);
  if (src && src.kind === 'playlist') { store.plPlayed[src.id] = Date.now(); save(); renderPlaylists(); }
  if (!live) { if (shuffle !== S.shuffle && shuffle) Sim.setShuffle(true); Sim.start(ids, at, src); return; }
  cancelQueueJobs();
  if (ids.some(id => song(id)?.sc)) {
   cancelRun();
   cancelAdds();
   cancelStation();
   const mixed = shuffle || S.shuffle;
   const rows = ids.map((id, index) => {
    const s = song(id), earlier = index < at && !mixed, picked = pick && index === at;
    if (!s.sc) return {track: metaOf(id), earlier, picked};
    const link = scTrackLink(s);
    return {link, title: s.title, earlier, picked, track: link && s.providerSource === 'soundcloud'
     ? {identity: {soundCloud: link}, title: s.title, artist: artistName(s), album: null, durationMs: s.durationMs || null}
     : null};
   });
   // One saved link can still play directly without the add-on.
   if (rows.length === 1 && rows[0].link && !rows[0].track) return playLink(rows[0].link);
   let list = null, skipped = false, undo = null;
   prepareSoundCloudList(rows.slice(at).concat(rows.slice(0, at)), (tracks, earlier, picked) => {
    if (list === null) {
     if (shuffle && !S.shuffle) send('setShuffle', {on: true});
     list = savedSoundCloudList = startList(tracks, src, [], picked, (p, k) => {
      if (savedSoundCloudList !== list) return;
      if (p.undo != null) undo = () => {
       if (savedSoundCloudList === list) stopSavedSoundCloudList();
       send('undo', {scope: {kind: 'notice', token: p.undo}});
      };
      if (!skipped && src?.title) toast(NOTICE.started(k), undo);
     });
    } else queueListParts(list, listParts(tracks), earlier);
   }, text => { skipped = true; toast(text, undo); }, () => A.playSong(ids[at]));
   return;
  }
  if (shuffle && !S.shuffle) send('setShuffle', {on: true});
  // A song the listener clicked stays with its error when it can't play. After Play or Shuffle the host goes on to the next.
  const start = (source, startAt) => send('startCollection', {source, startAt, ...(pick && {picked: true})});
  if (wholePlaylist && !contextPlaylist.local) { start({kind: 'playlist', id: src.id, title: src.title}, at); return; }
  // Albums the host library marks as collections start on the host, which fills the tracks itself. A filtered or
  // reordered table keeps the explicit track path so the queue matches what is on screen.
  const al = src && src.kind === 'album' ? album(src.id) : null;
  const wholeAlbum = al && al.collection === true && ids.length === al.songIds.length && ids.every((id, index) => id === al.songIds[index]);
  if (wholeAlbum) { start({kind: 'album', id: src.id, title: src.title}, at); return; }
  // A local library host fills an artist from its albums in library order, each album in track order.
  // Play starts at the top of that order; a picked song starts at its own place in it. An artist with
  // an unplayable file plays the playable ones explicitly, so the host collection never queues it.
  const ar = src && src.kind === 'artist' && isLocal() ? artist(src.id) : null;
  if (ar) {
   const order = hostArtistOrder(Lib, ar.id), playableOrder = order.filter(id => isSongPlayable(null, song(id)));
   if (!playableOrder.length) return;
   if (playableOrder.length === order.length) {
    const startAt = shuffle ? Math.floor(Math.random() * order.length) : pick ? Math.max(0, order.indexOf(ids[at])) : 0;
    start({kind: 'artist', id: ar.id, title: ar.name}, startAt);
    return;
   }
   at = shuffle ? Math.floor(Math.random() * playableOrder.length) : pick ? Math.max(0, playableOrder.indexOf(ids[at])) : 0;
   ids = playableOrder;
  }
  // A local library host plays the whole library in its own order, up to its first HOST_COLLECTION_CAP
  // playable songs, and takes the start as a place in the album lists it sent. Shuffle starts at a random playable
  // song inside the cap. A filtered or reordered view sends its visible tracks instead.
  if (src && src.kind === 'library' && isLocal()) {
   const full = localLibraryIds(Lib).filter(id => isSongPlayable(null, song(id)));
   const wholeLibrary = ids.length === full.length && ids.every((id, index) => id === full[index]);
   if (wholeLibrary) {
    const ok = hostLibraryEntries(Lib).filter(e => e.full < HOST_COLLECTION_CAP && isSongPlayable(null, song(e.id)));
    const e = shuffle ? ok[Math.floor(Math.random() * ok.length)] : pick ? ok.find(x => x.id === ids[at]) : ok[0];
    if (e) { start({kind: 'library', id: 'library', title: 'Library'}, e.at); return; }
   }
  }
  // Every other list goes to the host from its start to its end. With Shuffle on, the host mixes what follows the first
  // song with the songs before it. Otherwise those wait for the second round of Repeat all.
  const mixed = shuffle || S.shuffle;
  const metas = list => list.map(metaOf).filter(Boolean);
  const before = metas(ids.slice(0, at)), tracks = metas(ids.slice(at)).concat(mixed ? before : []);
  if (!tracks.length) return;
  const list = startList(tracks, src, mixed ? [] : before, pick);
  // A Spotify playlist, or the Spotify liked songs, can be longer than the songs the page has: the rest follows this list
  // (spotifyRun.js).
  if (src?.kind === 'spotifyPlaylist' || src?.spotifyLikes === true) spotifyListStarted(list, src, ids);
  if (src?.kind === 'appleArtist' && !shuffle && !pick) {
   const request = send(WIRE.in.artistPlay, {artist: src.id});
   if (Number.isSafeInteger(request)) {
    // What is left of the list before this one gives way to it; only the listener's own songs still wait.
    const queued = S.up.filter(entry => !String(entry.zone).startsWith('l')).map(entry => metaOf(entry.song)?.identity?.catalog);
    artistPlay = {request, list, artist: src.id, ids: new Set([...queued, ...ids.map(id => metaOf(id)?.identity?.catalog)])};
    if (route.name === 'appleArtist' && route.id === src.id) renderView({keepFocus: true});
   }
  }
 },
 /* The songs of a SoundCloud page, as the add-on listed them: the host has its own copy of each. They start like any other
    list, the first one playing, or the one at `at` when the listener clicked it: then the songs before it wait as in
    playList. Returns the list's number, for the songs of later pages. */
 startTracks(tracks, src, shuffle = false, at = null) {
  noteSongDirection('next');
  PLAY.bounded = isBoundedSource(src);
  cancelAutoplay();
  cancelQueueJobs();
  if (shuffle && !S.shuffle) send('setShuffle', {on: true});
  if (at === null) return startList(tracks, src);
  const before = tracks.slice(0, at), rest = tracks.slice(at);
  return S.shuffle ? startList(rest.concat(before), src, [], true) : startList(rest, src, before, true);
 },
 // Whether the list that plays, or waits behind the listener's own songs, came from `src`.
 playsFrom(src) { return !!S.source && S.source.id === listSource(src).id; },
 extendTracks(list, tracks) { queueListParts(list, listParts(tracks)); },
 // The same for songs the page has: the list number of a list that started from a page, and more of its songs in order.
 extendIds(list, ids) { queueListParts(list, listParts(ids.map(metaOf).filter(Boolean))); },
 /* The same songs at the end of the queue, in one step with one Undo. A later part of a list says nothing. */
 addTracks(tracks, later = false) {
  for (const [i, part] of listParts(tracks).entries()) {
   if (later || i) quiet(1, 'inserted', '');
   send('insertBefore', {tracks: part, before: null});
  }
 },
 playSong(id, ctx, rowIndex) {
  const playlist = ctx && ctx.src && ctx.src.kind === 'playlist' ? Lib.playlists.get(ctx.src.id) : null;
  if (appleNotHere(song(id))) { toast(MAC_APPLE_SONG_NOTE); return; }
  if (!isSongPlayable(playlist, song(id))) return;
  stopSavedSoundCloudList();
  // A song kept from an earlier run, pressed on its own, plays once its service gave it again (keptSongs.js).
  if (live && !(ctx && ctx.ids) && lookUpFirst(id, found => A.playSong(found))) return;
  // A search result plays on its own: the other results are not queued. Related songs follow it instead (see radio.js).
  if (ctx && ctx.ids && !ctx.solo) {
   const i = ctx.ids[rowIndex] === id ? rowIndex : ctx.ids.indexOf(id);
   if (i >= 0) return A.playList(ctx.ids, i, ctx.src, false, true);
  }
  noteSongDirection('next');
  PLAY.bounded = false;
  cancelAutoplay();
  if (!live) return Sim.now(id);
  cancelQueueJobs();
  const link = scTrackLink(song(id));
  // Playing a link drops any waiting wish, so the wish for related songs follows it.
  if (link) { const sent = playLink(link); if (ctx && ctx.solo) wantRelated(id); return sent; }
  const m = metaOf(id);
  if (m) { send('playNow', {track: m, origin: 'pick'}); if (ctx && ctx.solo) wantRelated(id); }
 },
 queueNext(ids, playlist = null) {
  ids = ids.filter(id => isSongPlayable(playlist, song(id)));
  if (!ids.length) return;
  if (live && ids.length === 1 && lookUpFirst(ids[0], found => A.queueNext([found], playlist), {queue: true})) return;
  if (!live) {
   Sim.next(ids);
   toast(ids.length === 1 ? 'Playing ' + song(ids[0]).title + ' next' : ids.length + ' songs will play next');
   return;
  }
  const link = ids.length === 1 && scTrackLink(song(ids[0]));
  if (link) return playNextLink(link);
  const tracks = ids.map(metaOf).filter(Boolean);
  if (!tracks.length) return;
  const group = tracks.length > 1 ? quiet(tracks.length, 'added', tracks.length + ' songs will play next') : null;
  queueTracks('playNext', tracks, group);
 },
 /* Add to queue appends after every Play next pick and the collection lane. Host commands are sent in list order because each
    one joins the end. */
 addToQueue(ids, playlist = null) {
  ids = ids.filter(id => isSongPlayable(playlist, song(id)));
  if (!ids.length) return;
  // A guest in a Mash adds to the host's queue, when the host lets guests add songs. While it plays a song of its own, Up
  // next is its own queue, so the song goes there.
  const mash = mashGuest();
  if (live && mash && mash.own !== true) {
   if (!mash.can || !mash.can.add) { toast(MASH_ADD_WHY.hostOnly); return; }
   const songs = ids.map(mashSong).filter(Boolean);
   if (songs.length) window.__bananaMash.add(songs); else toast(mashAddText({of: ids.length, taken: 0, why: 'unshared'}));
   return;
  }
  if (live && ids.length === 1 && lookUpFirst(ids[0], found => A.addToQueue([found], playlist), {queue: true})) return;
  if (!live) {
   Sim.addEnd(ids);
   toast(ids.length === 1 ? 'Added ' + song(ids[0]).title + ' to the end of the queue' : ids.length + ' songs added to the end of the queue');
   return;
  }
  const tracks = ids.map(metaOf).filter(Boolean);
  if (!tracks.length) return;
  const group = tracks.length > 1 ? quiet(tracks.length, 'addedAtEnd', tracks.length + ' songs added to the end of the queue') : null;
  queueTracks('addToEnd', tracks, group);
 },
 /* Songs Banana chose itself (radio.js). The host marks them, and takes them out again when the listener starts something
    else; they come without a toast and without Undo steps of their own. */
 appendAutoplay(ids, related = false) {
  if (!live) return A.addToQueue(ids);
  for (const track of ids.map(metaOf).filter(Boolean)) send('appendAutoplay', related ? {track, related: true} : {track});
 },
 // The same for songs an add-on named (radio.js), which the host takes only from its own copy of that answer.
 appendRelated(tracks, related = false) { for (const track of tracks) send('appendAutoplay', related ? {track, related: true} : {track}); },
 toggle() { if (S.cur && S.playing) cancelAutoplay(); if (live) send('togglePlay'); else Sim.toggle(); },
 next() { noteSongDirection('next'); nudgeSkip('next'); if (live) send('next'); else Sim.skip(false); },
 // Previous after more than 3 s into a song only restarts it: no nudge, and no cover motion since the song does not change.
 prev() { noteSongDirection('prev'); if (position() <= 3000) nudgeSkip('prev'); if (live) send('previous'); else Sim.prev(); },
 seekPreview(ms) { if (live) send('seekPreview', {position_ms: Math.round(ms)}); },
 seek(ms) { ms = Math.round(ms); if (live) { send('seekCommit', {position_ms: ms}); S.posMs = ms; S.at = performance.now(); } else Sim.seek(ms); },
 seekCancel() { if (live) send('seekCancel'); },
 jump(key) { noteSongDirection('next'); if (live) send('jump', {entry: key}); else Sim.jump(key); },
 move(key, direction) { if (direction !== 'up' && direction !== 'down') return; if (live) send('move', {entry: key, direction}); else Sim.move(key, direction); },
 remove(key) { if (live) send('remove', {entry: key}); else Sim.remove(key); },
 removeMany(keys) {
  if (!keys.length) return;
  if (keys.length === 1) return A.remove(keys[0]);
  if (!live) { Sim.removeMany(keys); return; }
  // One command gives the whole selection one Undo token. Leave room for the envelope in a 64 KiB frame.
  if (!hasOp('removeMany')) { toast('This version can only remove one song at a time.'); return false; }
  if (JSON.stringify(keys).length > 65000) { toast('Select fewer songs to remove at once.'); return false; }
  send('removeMany', {entries: keys});
 },
 // Moves a queue entry so it sits just before entry `beforeKey` (null: at the end of its own zone), for the drag reorder and the
 // keyboard step. The core moves entries only inside a zone (Play next picks, one collection source, the Add to queue tail). A live
 // host with the moveTo op does the whole move in ONE command: one Undo step and one notice however far the song travels (a
 // command per place would fill the five-step Undo stack and Undo would move it back one place). A move that would leave its
 // zone is refused here, before anything is sent, so the page never shows an order the host will not have. A host without
 // moveTo still takes the one-place step. A.move(key, 'up' | 'down') is the row arrow.
 canMove() { return !live || hasOp('moveTo') || hasOp('move'); },
 reorder(key, beforeKey = null) {
  const from = S.up.findIndex(e => e.key === key);
  if (from < 0 || !A.canMove()) return false;
  let before = beforeKey, to = before === null ? S.up.length - 1 : S.up.findIndex(e => e.key === before);
  if (to < 0) return false;
  const zone = S.up[from].zone;
  if (live && zone) {
   // The last entry of its own zone: "the end" and a drop on the edge of the next zone both mean just after it.
   let last = from; S.up.forEach((e, i) => { if (e.zone === zone) last = i; });
   if (before !== null && S.up[to].zone !== zone) { if (to === last + 1 && last > from) { before = null; to = last; } else return false; }
   else if (before === null) to = last;
  }
  if (before !== null && from < to) to--;
  if (to === from) return false;
  if (!live) return Sim.moveTo(key, to);
  if (!hasOp('moveTo') && Math.abs(to - from) !== 1) return false;
  // The page shows the new order at once; the host's next queue snapshot confirms it or puts the entry back.
  const [e] = S.up.splice(from, 1); S.up.splice(to, 0, e); onPlayerChange();
  if (hasOp('moveTo')) send('moveTo', {entry: key, before});
  else send('move', {entry: key, direction: to < from ? 'up' : 'down'});
  return true;
 },
 // Keep a drop anchored to the occurrence that was shown, even if playback advances.
 canInsert() { return !live || hasOp('insertBefore'); },
 queueAt(ids, at, before = S.up[at]?.key ?? null) {
  ids = ids.filter(id => isSongPlayable(null, song(id)));
  if (!ids.length) return false;
  if (live && ids.length === 1 && lookUpFirst(ids[0], found => A.queueAt([found], at, before), {queue: true})) return true;
  if (!A.canInsert()) { A.addToQueue(ids); return true; }
  const index = before === null ? S.up.length : S.up.findIndex(e => e.key === before);
  if (index < 0) { toast('Up next changed. Choose a position again.'); return false; }
  if (live) {
   const tracks = ids.map(metaOf).filter(Boolean);
   if (!tracks.length) return false;
   const payload = {tracks, before};
   // Leave space for the envelope inside the 64 KiB bridge frame. Never split an Undo step.
   if (new TextEncoder().encode(JSON.stringify(payload)).length > 65000) {
    toast('Select fewer songs to add at once.');
    return false;
   }
   send('insertBefore', payload);
  } else {
   const added = new Set(Sim.insert(ids, index));
   toast(ids.length === 1 ? 'Added ' + song(ids[0]).title + ' to the queue' : ids.length + ' songs added to the queue', () => {
    S.up = S.up.filter(e => !added.has(e));
    Sim.sync();
   });
  }
  return true;
 },
 // A long Play or Add to queue still loading, or a SoundCloud song still waiting its turn, would fill Up next again, so Clear ends both, even while it looks empty.
 clear() { stopSavedSoundCloudList(); cancelAutoplay(); cancelRun(); stopSpotifyRun(); cancelStation(); cancelAdds(); cancelWaiting(); if (!S.up.length && !artistPlay) return; if (!live) { Sim.clear(); toast('Up next cleared'); return; } cancelQueueJobs(); send('clearQueue'); },
 shuffle() { const on = !S.shuffle; if (live) send('setShuffle', {on}); else Sim.setShuffle(on); },
 repeat() { const m = {off: 'all', all: 'one', one: 'off'}[S.repeat] || 'off'; if (m !== 'off') cancelAutoplay(); if (live) send('setRepeat', {mode: m}); else Sim.setRepeat(m); },
 // `silent` updates the page only (a slider drag between two sends); the release sends the final value.
 volume(v, muted, silent = false) {
  S.volume = clamp(Math.round(v), 0, 100);
  S.muted = !!muted || S.volume === 0;
  S.volumeEdited = true;
  if (live && !silent) send('setVolume', {percent: S.volume, muted: S.muted});
  renderVolume();
 },
 skipUnavailable(key) { noteSongDirection('next'); if (live) send('skipUnavailable', {entry: key}); },
 retry(key) { if (live) send('retryEntry', {entry: key}); }
};

export const NOTICE = {
 added: k => 'Added ' + k.title + (k.then ? ' · Then ' + k.then : ' · Next in queue'),
 inserted: k => 'Added ' + k.count + (k.count === 1 ? ' song' : ' songs') + ' at position ' + k.position,
 addedToEnd: k => k.added + ' added to the end', addedAtEnd: k => 'Added ' + k.title + ' · At the end of the queue',
 cleared: k => 'Cleared ' + k.count + (k.count === 1 ? ' song' : ' songs') + ' from Up next',
 removedMany: k => k.count + ' songs removed from Up next',
 nothingNew: () => 'All songs already queued',
 autoplayCleared: k => 'Removed ' + k.count + (k.count === 1 ? ' autoplay song' : ' autoplay songs') + ' from Up next',
 removed: k => k.title + ' removed', moved: k => k.title + ' moved to ' + k.position, jumped: k => 'Jumped to ' + k.title,
 started: k => 'Started ' + field(k, 'sourceTitle', 'source_title'),
 undoApplied: () => 'Undone', undoUnavailable: () => 'That change can no longer be undone', nothingToUndo: () => 'Nothing to undo',
 endOfQueue: () => 'End of queue', passedOver: k => 'Skipped ' + k.title + ': ' + reasonShort(k.reason), playbackCorrected: k => 'Now playing ' + field(k, 'nowTitle', 'now_title') + '. The queue was updated to match.',
 playerRestarted: () => 'The player restarted. Your queue is intact. Press play to continue.',
 accountSuspended: () => 'Sign in again to keep listening. Your queue is paused.',
 accountCleared: () => 'Signed out. This session was cleared.',
 appleSetAside: () => 'Sign in to Apple Music again to get its songs back. Your other songs stay.',
 appleCleared: k => k.reason === 'accountChanged' ? 'A different Apple Music account signed in.' + (k.removed ? ' The earlier account\'s songs were removed from your queue.' : '')
  : k.reason === 'accountUnmatched' ? 'Banana could not confirm this is the same Apple Music account' + (k.removed ? ', so the earlier Apple songs were removed from your queue.' : '.')
  : k.removed ? 'Signed out of Apple Music. Its songs were removed from your queue.' : 'Signed out of Apple Music.'
};
/* Takes back the change of a group from quiet(), once its notice has come. False when there is nothing to take back yet. */
export function undoQuiet(group) {
 if (!live || !group || group.undo == null) return false;
 send('undo', {scope: {kind: 'notice', token: group.undo}});
 return true;
}
export function onNotice(p) {
 const k = p && p.kind; if (!k || !NOTICE[k.kind]) return;
 const now = performance.now();
 for (let i = quietGroups.length - 1; i >= 0; i--) if (now >= quietGroups[i].until) quietGroups.splice(i, 1);
 if (Q && !quietGroups.includes(Q)) Q = quietGroups[quietGroups.length - 1] || null;
 for (let i = 0; i < quietGroups.length; i++) {
  const q = quietGroups[i];
  if (k.kind !== q.kind) continue;
  // Kept for an Undo the caller offers itself.
  if (p.undo != null) q.undo = p.undo;
  if (--q.left <= 0) {
   quietGroups.splice(i, 1); Q = quietGroups[quietGroups.length - 1] || null;
   if (q.startedNotice) q.startedNotice(p, k);
   else if (q.text) toast(q.text);
  }
  return;
 }
 toast(NOTICE[k.kind](k), p.undo != null ? () => {
  // Songs of a page taken back with Undo are not followed by the ones still loading.
  if (k.kind === 'inserted') cancelAdds();
  send('undo', {scope: {kind: 'notice', token: p.undo}});
 } : null);
}
