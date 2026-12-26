import {field} from '../logic/util.js';
import {tickProgress} from '../player/bar.js';
import {onPlayerChange} from '../player/nowplaying.js';
import {syncBlend} from '../player/crossfadeBlend.js';
import {hintSongDirection} from '../player/songTransition.js';
import {S, curSong, knownSongOf, noteDuration, position, seekDrag, songFromMeta} from '../state.js';
import {$} from '../ui/dom.js';
import {onLinkQueued, runPump, scSong} from '../soundcloud.js';
import {trimScQueueSongs} from '../scQueueSongs.js';
import {appleEntrySong, beginQueueArt, endQueueArt, refreshSearchArt} from '../apple.js';
import {onQueueSnapshot} from '../radio.js';
import {stationPump} from '../appleStation.js';
import {settleQueueArt} from '../ui/artRegistry.js';
import {played} from './preview.js';
import {askAppleEqualizer} from '../appleEqualizer.js';

export const L = {prompt: null, query: 0, results: null};
/* Availability is internally tagged on the wire: {state:"queued"|"checking"|"confirmed"} or
   {state:"unavailable", reason:"fileMissing"|...}. Anything malformed reads as available. */
export function entryOf(v) {
 const e = v && v.entry; if (!e) return null;
 const av = v.availability, state = av && typeof av === 'object' ? av.state : av;
 const unavailable = state === 'unavailable' ? (typeof av.reason === 'string' && av.reason ? av.reason : 'unavailable') : null;
 const song = scSong(e, v.artUrl) || appleEntrySong(v) || songFromMeta(e.track);
 // Apple moved the song to another id since it was queued: rows that still list the old one show it as this entry.
 const was = knownSongOf(v.movedFrom);
 return {key: e.id, song, was: was && was !== song ? was : null, movedFrom: v.movedFrom && typeof v.movedFrom === 'object' ? v.movedFrom : null, unavailable, checking: state === 'checking', auto: e.origin === 'auto', related: e.origin === 'related'};
}
/* The last place the core named for the current queue entry, to tell news of the clock from a snapshot that came for something
   else, such as Shuffle, and only repeats that place. `at` is when the clock was set to it. */
let sample = {key: null, ms: null, at: 0};
/* A playing song names a place at least about once a second, so an older one than this says little. A repeated place counts again
   by then, because places are missing: the page was minimized and the song began anew, or the sound stalled. */
const OLDEST_PLACE_MS = 2000;
/* Up next is one flat list, but the core only reorders inside a group: Play next picks, one collection source, and the
   Add to queue tail. Each live entry remembers its zone so the row arrows disable exactly where Move would be refused. */
function upEntry(v, zone) { const e = entryOf(v); if (e) e.zone = zone; return e; }
function collectionSourceZone(v) {
 const origin = v?.entry?.origin;
 const src = origin?.source?.source || origin?.inserted?.source;
 return src && typeof src === 'object' ? String(src.kind) + ':' + String(src.id) : '';
}
function laneZone(v) { const src = collectionSourceZone(v); return src ? 'l:' + src : 'l'; }
/* A Keep your queue Add all can put collection rows after the Add to queue tail; their own source is their zone there too. */
function tailZone(v) { const src = collectionSourceZone(v); return src ? 't:' + src : 't'; }
/* The host names a place in the song. `was` is what the page showed before: whether it was the same Apple item, playing or
   still starting, waiting for its sound, and where its clock stood. `snapshot`: the place came with the whole queue. */
function setClock(ms, was, now, snapshot = false) {
 const key = S.cur ? S.cur.key : null, repeats = sample.key === key && sample.ms === ms;
 const plays = S.playing && !S.playPending, ran = was.playing && !was.pending;
 // The clock ran on since the page heard this very place, and the place is as old as that by now. A new place, back or forward,
 // always counts. So does the same place in a `position`, when the sound stands still; Apple's player says that with `held`.
 if (plays && ran && repeats && (was.apple || snapshot && (was.held || now - sample.at <= OLDEST_PLACE_MS))) return;
 sample = {key, ms, at: now};
 // Apple's first confirmation after pending, or Play after a pause: start from the held position, never a stale zero.
 // While Apple Music starts, the clock does not rise before confirmation, and a new occurrence of the same item may start
 // again from zero.
 S.posMs = was.apple && plays && !ran ? Math.max(ms, was.pos) : ms;
 S.at = now;
}
/* Only the place in the song that plays moved: a few times a second while it plays, and as the seek bar is dragged. A message
   about another song is out of date, since a new song always comes in a snapshot. */
export function applyPosition(p) {
 const ms = +field(p || {}, 'positionMs', 'position_ms');
 if (S.locked || !S.cur || !p || S.cur.key !== p.entry || !(ms >= 0) || seekDrag) return;
 // A local song's report can wait up to a quarter second before it gets here, and a place that waited for the window longer. It
 // says how long, and the clock counts from then.
 const age = Math.min(Math.max(+field(p, 'ageMs', 'age_ms') || 0, 0), OLDEST_PLACE_MS);
 setClock(ms, {apple: !!(curSong() && curSong().apple), playing: S.playing, pending: S.playPending, pos: position()}, performance.now() - age);
 tickProgress();
 // A cover that fades with the sound follows the same clock.
 syncBlend();
}
/* A play counts once, when the song starts. Two songs that are new to this page started before it: the one that is on when the
   page loads, as after a reload, and the one Banana puts back paused after a restart. The paused one waits for Play. Then it
   counts only from its beginning, as when the song that was on is gone and the next one takes its place. */
let loaded = false, waiting = null;
function countPlay(prevKey) {
 const on = S.playing || S.playPending;
 if (S.cur.key !== prevKey) {
  if (prevKey == null && !on) { waiting = S.cur.key; return; }
  played(S.cur.song, !loaded);
 } else if (on && S.cur.key === waiting) played(S.cur.song, S.posMs >= 1000);
 else return;
 waiting = null;
}
export function applySnapshot(p) {
 const open = !!p && p.state === 'open';
 const prevKey = S.cur && S.cur.key, prevFailed = !!(S.cur && S.cur.unavailable);
 const prevSong = curSong();
 const prevSongId = prevSong ? prevSong.id : null;
 const prevPlaying = S.playing, prevPending = S.playPending, prevHeld = S.held;
 const prevUpKeys = S.up.map(e => e.key);
 const heldPos = position();
 S.locked = !open;
 beginQueueArt();
 S.cur = open && p.current ? entryOf(p.current) : null;
 if (S.cur) noteDuration(S.cur.song, p.current.entry.track);
 S.up = open ? [].concat(
  (p.picks || []).map(v => upEntry(v, 'p')),
  (p.lane || []).map(v => upEntry(v, laneZone(v))),
  (p.tail || []).map(v => upEntry(v, tailZone(v)))
 ).filter(Boolean) : [];
 // One message holds only so many songs. The count is of all of them.
 S.upMore = open ? Math.max(0, (+field(p, 'upcomingCount', 'upcoming_count') || 0) - S.up.length) : 0;
 // Previous puts the old current queue entry back at the front of its queue group; that exact entry id (not
 // the song identity, which may repeat later in the queue) tells a media-key Previous from any other snapshot
 // that changes the song (those default to Next). A song that could not play goes back there too, now with its reason, and
 // the music went on past it.
 const back = open && prevKey != null && prevSongId && S.cur && S.cur.song !== prevSongId ? S.up.find(e => e.key === prevKey) : null;
 if (back) hintSongDirection(back.unavailable && !prevFailed ? 'next' : 'prev');
 const queueArtChanged = endQueueArt(), artChanged = settleQueueArt() || queueArtChanged;
 if (open) onLinkQueued([p.current].concat(p.picks || [], p.lane || [], p.tail || []).map(v => v && v.entry));
 S.playing = open && !!p.playing;
 S.playPending = open && !!field(p, 'playPending', 'play_pending');
 S.held = open && !!p.held;
 S.fadeMs = open && +field(p, 'crossfadeMs', 'crossfade_ms') || 0;
 const now = performance.now();
 if (!seekDrag) {
  const snapMs = open ? +field(p, 'positionMs', 'position_ms') || 0 : 0;
  const sameApple = !!(open && prevSong && prevSong.apple && S.cur && S.cur.key === prevKey && curSong() && curSong().apple);
  const posBefore = S.posMs, atBefore = S.at;
  setClock(snapMs, {apple: sameApple, playing: prevPlaying, pending: prevPending, held: prevHeld, pos: heldPos}, now, true);
  const moved = S.posMs !== posBefore || S.at !== atBefore;
  // The sound of the same song started to wait: the clock stops where it stood, with no jump back to the last sample. When
  // the sound goes on, the clock goes on from there, not from where it stopped plus the wait.
  if (S.cur && S.cur.key === prevKey && S.held !== prevHeld && !moved) {
   if (S.held && prevPlaying && !prevPending) S.posMs = heldPos;
   S.at = now;
  }
 }
 S.shuffle = open && !!p.shuffle; S.repeat = open ? (p.repeat || 'off') : 'off';
 S.canNext = open && !!field(p, 'canNext', 'can_next'); S.hasHistory = open && !!field(p, 'hasHistory', 'has_history');
 S.undo = open ? p.undo || null : null;
 const src = open ? field(p, 'laneSource', 'lane_source') : null; S.source = src || null;
 if (S.cur) countPlay(prevKey);
 if (open) loaded = true;
 if (!open && $('#keep').open) { L.prompt = null; $('#keep').close(); }
 if (!open) { const clearQDialog = $('#clearQ'); if (clearQDialog && clearQDialog.open) clearQDialog.close(); }
 runPump();
 stationPump();
 onQueueSnapshot({upKeys: prevUpKeys});
 onPlayerChange();
 trimScQueueSongs();
 if (artChanged) refreshSearchArt();
 askAppleEqualizer();
}
