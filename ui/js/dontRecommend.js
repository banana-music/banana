/* "Don't recommend this song" and "this artist": the menu and Settings actions. The list and its matching are in
   logic/blocks.js; radio.js leaves the listed songs out of what Banana picks. */

import {activeBlocks, addBlockEntry, blockEntry, blockedBy} from './logic/blocks.js';
import {blockFacts, dropBlockedPicks} from './radio.js';
import {undoQuiet} from './host/commands.js';
import {addonSong, save, song, store} from './state.js';
import {toast} from './ui/toast.js';

export const LENGTH_WORDS = {'1w': 'for 1 week', '1m': 'for 1 month', '3m': 'for 3 months', forever: 'until you undo it'};
const found = (kind, s) => blockedBy(store.blocked, kind, s, blockFacts(s), Date.now());

/* The line a song's menu offers, with its own list. Banana never picks an add-on's songs, so those get none. */
export function blockMenuItems(id, icon) {
 const s = song(id);
 if (!s || addonSong(s)) return [];
 const items = [];
 for (const [kind, pick, mark] of [['song', 'blockSong', 'note'], ['artist', 'blockArtist', 'artist']]) {
  if (found(kind, s)) items.push({id: 'un' + pick, label: 'Recommend this ' + kind + ' again', icon: icon('undo')});
  else if (blockEntry(kind, s, blockFacts(s), '1w', 0)) items.push({id: pick, label: 'This ' + kind, icon: icon(mark)});
 }
 const title = 'Don\'t recommend';
 return items.length ? [{id: 'block', label: title, icon: icon('noPick'), sub: {title, items}}] : [];
}

export function unblock(entryId) {
 const before = store.blocked.length;
 store.blocked = store.blocked.filter(e => e.id !== entryId);
 if (store.blocked.length === before) return false;
 save();
 return true;
}

/* Runs one of the items above; false for any other pick. */
export function runBlockPick(id, pick) {
 const kind = pick.endsWith('Song') ? 'song' : 'artist';
 const s = song(id);
 if (!s || !/^(un)?block(Song|Artist)$/.test(pick)) return false;
 if (pick.startsWith('un')) {
  // Several entries can hold one song, such as the same artist blocked from two services.
  let entry, any = false;
  while ((entry = found(kind, s)) && unblock(entry.id)) any = true;
  if (any) toast('Banana can pick this ' + kind + ' again.');
  return any;
 }
 const length = store.settings.blockFor;
 const entry = blockEntry(kind, s, blockFacts(s), length, Date.now());
 if (!entry) return false;
 store.blocked = addBlockEntry(store.blocked, entry, Date.now());
 save();
 const dropped = dropBlockedPicks();
 const what = kind === 'song' ? '“' + entry.title + '”' : 'songs by ' + entry.artist;
 // Undo also puts back the picks that left Up next.
 toast('Banana won\'t pick ' + what + ' ' + (LENGTH_WORDS[length] || LENGTH_WORDS['1w']) + '.', () => { unblock(entry.id); undoQuiet(dropped); });
 return true;
}

/* The Settings list, newest first. */
export const blockList = () => activeBlocks(store.blocked, Date.now());
export function untilWords(entry, now = new Date()) {
 if (!entry.until) return 'until you undo it';
 const end = new Date(entry.until);
 return 'until ' + end.toLocaleDateString('en-US', {month: 'short', day: 'numeric', ...(end.getFullYear() !== now.getFullYear() && {year: 'numeric'})});
}
