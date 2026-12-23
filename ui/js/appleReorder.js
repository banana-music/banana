/* ---------- The order of an Apple Music playlist ----------
   A song the listener drags, or moves with Alt+Arrow or its menu, stands in its new place at once. Apple hears of it as "this row
   behind that row": the host reads the whole playlist first and sends the new order only when Apple still has the list shown here.
   One move of a list is on its way at a time. The ones made meanwhile wait, and several of the same song become one. When a move
   fails, it and the waiting ones are taken back, so the list never shows an order that Apple did not confirm. */

import {applePlaylistRights, ask, liveCard, rereadLater} from './appleLibraryWrites.js';
import {AB, colOf, regOf} from './browse/collections.js';
import {listQueryOf, sortStateOf} from './logic/listTools.js';
import {WIRE} from './logic/appleWire.js';
import {hasOp} from './host.js';
import {route} from './router.js';
import {store} from './state.js';
import {$} from './ui/dom.js';
import {toast} from './ui/toast.js';
import {renderView} from './views/index.js';

/* The longest playlist whose order the host can send back whole. */
export const ORDER_MAX = 500;
export const SORTED_BLOCK = 'Choose Original order to move songs.';

/* The moves of a list, by its entry: {base: the rows as Apple has them, waiting: [{key, after}], sent: whether the first of them is
   on its way}. */
const MOVES = new WeakMap();

const arranged = entry => !!(sortStateOf(store.listSort, entry.key).key || listQueryOf(entry.key));
const ownPlaylist = entry => !!entry && entry.view === 'playlistTracks' && entry.state === 'done' && hasOp(WIRE.in.libraryWrite) && applePlaylistRights(entry.detail).edit;
const tooLong = entry => entry.items.length > ORDER_MAX || liveCard(entry.detail)?.trackCount > ORDER_MAX;
/* Whether the rows of this list can be moved now: a list sorted or filtered here does not show Apple's order. */
export const appleReorderable = entry => ownPlaylist(entry) && !tooLong(entry) && !arranged(entry) && entry.items.length > 1 && entry.items.every(it => it.kind === 'song');
/* Why the rows of this list can't be moved right now, for a listener who tries to. Empty when they can, or are not theirs to move. */
export function appleOrderBlock(entry) {
 if (!ownPlaylist(entry) || entry.items.length < 2) return '';
 if (tooLong(entry)) return 'Banana can\'t reorder playlists with more than ' + ORDER_MAX + ' songs.';
 const sorted = sortStateOf(store.listSort, entry.key).key, filtered = listQueryOf(entry.key);
 return sorted && filtered ? 'Choose Original order and clear the filter to move songs.' : sorted ? SORTED_BLOCK : filtered ? 'Clear the filter to move songs.' : '';
}

/* `items` with the row `key` right behind the row `after`, or first. The same array when a row is missing or nothing moves. */
export function placeRow(items, key, after) {
 const from = items.findIndex(it => it.key === key);
 if (from < 0 || key === after) return items;
 const rest = items.filter((_, i) => i !== from);
 const at = after === null ? 0 : rest.findIndex(it => it.key === after) + 1;
 if ((after !== null && at === 0) || at === from) return items;
 rest.splice(at, 0, items[from]);
 return rest;
}
/* The moves of this list, with `base` brought up to date: songs may have left the list, and more may have loaded behind it. */
function movesOf(entry) {
 let m = MOVES.get(entry);
 if (!m) { m = {base: entry.items, waiting: [], sent: false}; MOVES.set(entry, m); }
 if (!m.waiting.length) { m.base = entry.items; return m; }
 const now = new Set(entry.items), had = new Set(m.base);
 m.base = m.base.filter(it => now.has(it)).concat(entry.items.filter(it => !had.has(it)));
 return m;
}
function show(entry, m) {
 entry.items = m.waiting.reduce((items, move) => placeRow(items, move.key, move.after), m.base);
 if (route.name === 'appleList' && route.id === entry.key) renderView({keepFocus: true});
}

/* Moves one row right behind another, or to the start with `after` null. True when the list shows it. */
export function moveAppleRow(entry, key, after) {
 if (!appleReorderable(entry) || placeRow(entry.items, key, after) === entry.items) return false;
 const m = movesOf(entry), last = m.waiting.at(-1);
 if (last && last.key === key && !(m.sent && m.waiting.length === 1)) last.after = after;
 else m.waiting.push({key, after});
 if (!m.sent && !sendNext(entry, m)) { m.waiting = []; return false; }
 show(entry, m);
 return true;
}
function sendNext(entry, m) {
 const move = m.waiting[0], ref = entry.detail, list = liveCard(ref)?.title || 'the playlist';
 m.sent = ask({action: 'reorderPlaylist', playlist: ref, row: move.key, after: move.after}, (result, current) => {
  movesOf(entry);
  m.sent = false;
  if (result === 'moved') {
   m.base = placeRow(m.base, move.key, move.after);
   m.waiting.shift();
   const known = entry.items.some(it => it.key === move.key);
   if (current && m.waiting.length && !sendNext(entry, m)) m.waiting = [];
   show(entry, m);
   if (!m.sent) toast('Saved the new order of ' + list + ' on Apple Music');
   // The list was read again while the move was on its way, so it may show the old order.
   if (current && !known) rereadLater(() => [colOf('playlistTracks', ref)]);
   return;
  }
  m.waiting = [];
  show(entry, m);
  toast({
   refused: 'Apple Music did not accept the new order of ' + list + ', so it stays as it was.',
   cannotReorder: 'Banana can\'t change the order of ' + list + '. It is too long, or Apple Music did not show all of it. Nothing was changed.',
   notListed: list + ' has changed on Apple Music, so nothing was moved. Banana is loading it again.',
   appleBusy: 'Apple Music is not ready for this yet, so nothing was moved. Try again in a minute or two.',
   appleUnavailable: 'Apple Music isn\'t connected, so nothing was moved.'
  }[result] || 'Apple Music did not confirm the new order of ' + list + '. Banana is loading it again to show what is there.');
  if (current && !['refused', 'cannotReorder', 'appleBusy', 'appleUnavailable'].includes(result)) rereadLater(() => [colOf('playlistTracks', ref)]);
 }, {all: true});
 return m.sent;
}

/* ---------- Rows on the page ---------- */
/* The list on screen when its rows can be moved. */
export function appleOrderList() {
 const entry = route.name === 'appleList' ? AB.cols.get(route.id) : null;
 return entry && appleReorderable(entry) ? entry : null;
}
export function isAppleOrderRow(row) {
 const x = regOf(row);
 return !!x && !!x.item && x.entry === appleOrderList() && x.item.kind === 'song';
}
const announce = text => { const a = $('#announce'); if (a) a.textContent = text; };
const told = (entry, item) => announce(item.track.title + ' moved to position ' + (entry.items.indexOf(item) + 1) + ' of ' + entry.items.length);
/* The end of a drag: `ids` are the row tokens in their new order. */
export function dropAppleRow(ids, info) {
 const at = id => regOf({dataset: {ai: id}});
 const x = at(info.id), before = info.to > 0 ? at(ids[info.to - 1]) : null;
 if (!x || !x.item || (info.to > 0 && !(before && before.item))) return false;
 if (!moveAppleRow(x.entry, x.item.key, before ? before.item.key : null)) return false;
 told(x.entry, x.item);
 return true;
}
/* Which way a row can go by one step: {up, down}. */
export function appleSteps(row) {
 if (!row || !row.entry || !row.item || !appleReorderable(row.entry)) return {up: false, down: false};
 const i = row.entry.items.indexOf(row.item);
 return {up: i > 0, down: i >= 0 && i < row.entry.items.length - 1};
}
/* One place up (-1) or down (1). The moved row keeps the focus. */
export function stepAppleRow(row, delta) {
 const can = appleSteps(row);
 if (!(delta < 0 ? can.up : can.down)) return false;
 const {entry, item} = row, i = entry.items.indexOf(item);
 const after = delta < 0 ? (i > 1 ? entry.items[i - 2].key : null) : entry.items[i + 1].key;
 if (!moveAppleRow(entry, item.key, after)) return false;
 $('#view [data-fk="i' + (i + delta) + '"]')?.focus?.();
 told(entry, item);
 return true;
}
