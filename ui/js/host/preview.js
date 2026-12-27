import {madeUpId} from '../logic/listenerData.js';
import {RECENT_SONGS} from '../logic/recentSongs.js';
import {shuffleArr} from '../logic/util.js';
import {onPlayerChange} from '../player/nowplaying.js';
import {noteSongDirection} from '../player/songTransition.js';
import {toast} from '../ui/toast.js';
import {S, position, sameSongKey, save, serviceSong, song, songPlays, store} from '../state.js';

// Silent playback for the browser preview. Live snapshots also use played() to record history.
export const Sim = {
 hist: [], list: [], key: 0,
 entry(id) { return {key: ++this.key, song: id}; },
 // Like the host: unshuffled runs forward from the start; shuffled plays the start, then every other song.
 start(ids, at, src) { if (!ids.length) return; noteSongDirection('next'); this.list = ids.slice(); const order = S.shuffle ? shuffleArr(ids.filter((_, i) => i !== at)) : ids.slice(at + 1); if (S.cur) this.hist.push(S.cur.song); S.cur = this.entry(ids[at]); S.up = order.map(id => this.entry(id)); S.source = src; S.posMs = 0; S.playing = true; S.at = performance.now(); this.sync(); played(ids[at]); },
 now(id) { noteSongDirection('next'); if (S.cur) this.hist.push(S.cur.song); S.cur = this.entry(id); S.posMs = 0; S.playing = true; S.at = performance.now(); this.sync(); played(id); },
 next(ids) { S.up = ids.map(id => this.entry(id)).concat(S.up); this.sync(); },
 addEnd(ids) { S.up = S.up.concat(ids.map(id => this.entry(id))); this.sync(); },
 move(key, dir) { const i = S.up.findIndex(e => e.key === key), j = dir === 'up' ? i - 1 : dir === 'down' ? i + 1 : -1; if (i < 0 || j < 0 || j >= S.up.length) return; const row = S.up[i]; S.up[i] = S.up[j]; S.up[j] = row; this.sync(); },
 toggle() { if (!S.cur) { const r = store.recent[0]; if (r && song(r)) this.now(r); return; } S.posMs = position(); S.at = performance.now(); S.playing = !S.playing; this.sync(); },
 skip(auto) {
  noteSongDirection('next');
  if (auto && S.repeat === 'one' && S.cur) { S.posMs = 0; S.at = performance.now(); this.sync(); return; }
  if (!S.up.length && S.repeat === 'all' && this.list.length) { S.up = (S.shuffle ? shuffleArr(this.list) : this.list).map(id => this.entry(id)); }
  if (!S.up.length) { if (S.cur) { S.posMs = 0; S.playing = false; S.at = performance.now(); this.sync(); } return; }
  if (S.cur) this.hist.push(S.cur.song);
  S.cur = S.up.shift(); S.posMs = 0; S.at = performance.now(); if (!auto) S.playing = true; this.sync(); played(S.cur.song);
 },
 prev() { noteSongDirection('prev'); if (position() > 3000 || !this.hist.length) { S.posMs = 0; S.at = performance.now(); this.sync(); return; } if (S.cur) S.up.unshift(S.cur); S.cur = this.entry(this.hist.pop()); S.posMs = 0; S.at = performance.now(); S.playing = true; this.sync(); },
 seek(ms) { S.posMs = ms; S.at = performance.now(); this.sync(); },
 jump(key) { noteSongDirection('next'); const i = S.up.findIndex(e => e.key === key); if (i < 0) return; if (S.cur) this.hist.push(S.cur.song); S.cur = S.up[i]; S.up = S.up.slice(i + 1); S.posMs = 0; S.playing = true; S.at = performance.now(); this.sync(); played(S.cur.song); },
 remove(key) { this.removeMany([key]); },
 removeMany(keys) {
  const gone = new Set(keys), before = S.up, current = S.cur;
  const kept = before.filter(e => !gone.has(e.key));
  if (before.length - kept.length !== keys.length) return;
  S.up = kept.slice();
  this.sync();
  if (keys.length > 1) toast(keys.length + ' songs removed from Up next', () => {
   if (current !== S.cur || kept.length !== S.up.length || kept.some((e, i) => e !== S.up[i])) {
    toast('The queue changed. You can no longer undo this removal.');
    return;
   }
   S.up = before;
   this.sync();
  });
 },
 // Moves queue entry `key` to index `to` of Up next (the drag reorder); insert() puts new songs at an index.
 moveTo(key, to) { const i = S.up.findIndex(e => e.key === key); if (i < 0 || to < 0 || to >= S.up.length) return false; const [e] = S.up.splice(i, 1); S.up.splice(to, 0, e); this.sync(); return true; },
 insert(ids, at) {
  const added = ids.map(id => this.entry(id));
  S.up.splice(Math.max(0, Math.min(at, S.up.length)), 0, ...added);
  this.sync();
  return added;
 },
 clear() { S.up = []; this.sync(); },
 setShuffle(on) { S.shuffle = on; if (on) S.up = shuffleArr(S.up); this.sync(); },
 setRepeat(m) { S.repeat = m; this.sync(); },
 sync() { S.canNext = S.up.length > 0 || (S.repeat === 'all' && this.list.length > 0); S.hasHistory = this.hist.length > 0; persistResume(); onPlayerChange(); }
};
export function persistResume() { if (!store.settings.resume || !S.cur) return; store.resume = {song: S.cur.song, posMs: Math.round(position()), up: S.up.slice(0, 100).map(e => e.song)}; save(); }
/* Recently played keeps local songs and, for this run only, songs an add-on plays (Spotify). An add-on song's id is made up
   for the run (state.js), so the saved list never holds one. Ids that are saved and ids for this run each keep their own
   RECENT_MAX, so a long Spotify session does not push local songs out of the saved list. A SoundCloud or Apple Music item
   lives only in its queue and is not added.
   With recently played from every source switched on (logic/recentSongs.js), songs from Apple Music, SoundCloud and Spotify
   join too, each song once however the page holds it; local songs and service songs each keep RECENT_MAX. The service songs
   are saved only once the listener said Yes (state.js); until then they show for this run only. */
export const RECENT_MAX = 50;
/* `counted`: this play is in the counts already, so the song only joins the list. */
export function played(id, counted = false) {
 const s = song(id); if (!s) return;
 const every = RECENT_SONGS.on;
 if (!every && (s.sc || s.apple)) return;
 const kept = {saved: 0, run: 0}, same = every ? sameSongKey(s) : null;
 const kind = x => every ? (serviceSong(song(x)) ? 'run' : 'saved') : madeUpId(x) ? 'run' : 'saved';
 const other = x => x !== id && !(same && song(x) && sameSongKey(song(x)) === same);
 store.recent = [id].concat(store.recent.filter(other)).filter(x => ++kept[kind(x)] <= RECENT_MAX);
 // Played in this run now, so Home's More from may follow it (state.js restoreRecent).
 delete s.playedBefore;
 // Play counts stay with local songs: nothing of an add-on song is saved.
 if (every ? serviceSong(s) : s.identity?.addon) { if (every && store.settings.keepRecent === true) save(); return; }
 if (!counted) {
  if (s.artistId) store.plays[s.artistId] = (store.plays[s.artistId] || 0) + 1;
  store.songPlays[id] = songPlays(id) + 1;
 }
 save();
}
