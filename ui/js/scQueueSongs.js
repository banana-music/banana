/* Every SoundCloud queue entry makes a page song ('sc.' and the entry id). The ones that left the queue are only kept for
   a while, so a long session does not hold every song it ever queued. An open menu, a dialog or a toast may still name
   a recent one; Undo and Previous send the entry again, which makes its song again. */
import {Lib, S, store} from './state.js';

export const SC_KEPT = 100;
const queued = new Set();
/* Oldest departure first. */
const left = new Set();

/* Call after a queue snapshot has been applied and drawn. */
export function trimScQueueSongs() {
 const now = new Set([S.cur, ...S.up].filter(e => e && String(e.song).startsWith('sc.')).map(e => e.song));
 for (const id of queued) if (!now.has(id)) left.add(id);
 queued.clear();
 for (const id of now) { queued.add(id); left.delete(id); }
 if (left.size <= SC_KEPT) return;
 const held = new Set([...store.recent, ...store.library, ...store.likes, ...store.playlists.flatMap(p => p.songIds || [])]);
 for (const row of document.querySelectorAll('[data-song], [data-id]')) { held.add(row.dataset.song); held.add(row.dataset.id); }
 for (const id of left) {
  if (left.size <= SC_KEPT) break;
  if (held.has(id)) continue;
  left.delete(id);
  Lib.songs.delete(id);
 }
}
