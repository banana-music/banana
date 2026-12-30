// Multi-select, the count bar and batch actions (backlog item 37). All data here is synthetic.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { installEnv, onMac } from './env.mjs';

const env = installEnv();
// The page runs against its built-in demo player (no host bridge).
delete globalThis.window.banana;
globalThis.innerWidth = 1366; globalThis.innerHeight = 900;
const { A, Sim } = await import('../../ui/js/host.js');
const state = await import('../../ui/js/state.js');
const { Lib, S, store, loadLibrary, isLikedSong } = state;
const { DEMO } = await import('../../ui/js/demo.js');
loadLibrary(DEMO);
const logic = await import('../../ui/js/logic/selection.js');
const selection = await import('../../ui/js/selection.js');
const batch = await import('../../ui/js/batch.js');
const actions = await import('../../ui/js/actions.js');
const { setRoute } = await import('../../ui/js/router.js');

const read = rel => readFileSync(new URL('../../' + rel, import.meta.url), 'utf8');
const ids = ['a', 'b', 'c', 'd', 'e', 'f'];
const sel = (list, anchor = -1) => ({ ids: new Set(list), anchor });
const has = s => [...s.ids].sort().join('');

test('click selection: plain selects one, Ctrl or Cmd toggles, Shift selects the range from the anchor', () => {
 let s = logic.clickSelect(sel([]), ids, 2);
 assert.equal(has(s), 'c'); assert.equal(s.anchor, 2);
 s = logic.clickSelect(s, ids, 4, { ctrl: true });
 assert.equal(has(s), 'ce'); assert.equal(s.anchor, 4, 'the toggled row becomes the anchor');
 s = logic.clickSelect(s, ids, 2, { ctrl: true });
 assert.equal(has(s), 'e', 'Ctrl on a selected row removes it');
 s = logic.clickSelect(s, ids, 1, { shift: true });
 assert.equal(has(s), 'bc', 'Shift selects anchor..row (the last row toggled) and replaces the rest'); assert.equal(s.anchor, 2, 'the anchor stays for the next Shift click');
 s = logic.clickSelect(s, ids, 5, { shift: true });
 assert.equal(has(s), 'cdef');
 s = logic.clickSelect(sel(['a'], 0), ids, 3, { ctrl: true, shift: true });
 assert.equal(has(s), 'abcd', 'Ctrl+Shift adds the range to what was selected');
 s = logic.clickSelect(sel([]), ids, 3, { shift: true });
 assert.equal(has(s), 'd', 'Shift with no anchor selects just that row');
 assert.equal(logic.clickSelect(s, ids, 99), s, 'a row that is not there changes nothing');
 const upward = logic.clickSelect(sel(['e'], 4), ids, 1, { shift: true });
 assert.equal(has(upward), 'bcde', 'ranges run either way');
});

test('Shift+Arrow extends from the anchor, Ctrl+A selects every row, the count reads in words', () => {
 const r = logic.extendSelect(sel(['c'], 2), ids, 2, 1);
 assert.equal(has(r.sel), 'cd'); assert.equal(r.to, 3);
 const back = logic.extendSelect(r.sel, ids, 3, -1);
 assert.equal(has(back.sel), 'c', 'Shift+Up from the end of a range shrinks it');
 assert.equal(logic.extendSelect(sel(['a'], 0), ids, 0, -1), null, 'nothing past the top');
 assert.equal(logic.extendSelect(sel(['f'], 5), ids, 5, 1), null, 'nothing past the bottom');
 assert.equal(has(logic.selectAll(ids)), 'abcdef');
 assert.equal(logic.selectAll([]).anchor, -1);
 assert.equal(logic.countLabel(1), '1 song selected');
 assert.equal(logic.countLabel(3), '3 songs selected');
});

test('moveItems: one item moves to its place; a selected group gathers at the drop in its own order', () => {
 const list = ['a', 'b', 'c', 'd', 'e', 'f'];
 assert.deepEqual(logic.moveItems(list, 0, 3).list, ['b', 'c', 'd', 'a', 'e', 'f']);
 assert.deepEqual(logic.moveItems(list, 4, 1).list, ['a', 'e', 'b', 'c', 'd', 'f']);
 // b (1) and d (3) selected, b dragged to the end: both land there, b before d.
 const g = logic.moveItems(list, 1, 5, new Set([1, 3]));
 assert.deepEqual(g.list, ['a', 'c', 'e', 'f', 'b', 'd']); assert.deepEqual(g.at, [4, 5]);
 // d dragged to the top: they gather at the top.
 assert.deepEqual(logic.moveItems(list, 3, 0, new Set([1, 3])).list, ['b', 'd', 'a', 'c', 'e', 'f']);
 // Dropped where it was: the group still gathers around it.
 assert.deepEqual(logic.moveItems(list, 3, 3, new Set([1, 3])).list, ['a', 'c', 'b', 'd', 'e', 'f']);
 // A group of one, or one the dragged item is not in, moves just the item.
 assert.deepEqual(logic.moveItems(list, 1, 2, new Set([1])).list, ['a', 'c', 'b', 'd', 'e', 'f']);
 assert.deepEqual(logic.moveItems(list, 1, 2, new Set([3, 4])).list, ['a', 'c', 'b', 'd', 'e', 'f']);
 assert.equal(list.join(''), 'abcdef', 'the input is not changed');
});

test('stepItems: one place by the keyboard for an item or the whole group, null at the ends', () => {
 const list = ['a', 'b', 'c', 'd', 'e', 'f'];
 assert.deepEqual(logic.stepItems(list, 2, -1).list, ['a', 'c', 'b', 'd', 'e', 'f']);
 assert.deepEqual(logic.stepItems(list, 2, 1).list, ['a', 'b', 'd', 'c', 'e', 'f']);
 assert.equal(logic.stepItems(list, 0, -1), null); assert.equal(logic.stepItems(list, 5, 1), null);
 const up = logic.stepItems(list, 3, -1, new Set([2, 3]));
 assert.deepEqual(up.list, ['a', 'c', 'd', 'b', 'e', 'f']); assert.deepEqual(up.at, [1, 2]);
 const down = logic.stepItems(list, 2, 1, new Set([2, 3]));
 assert.deepEqual(down.list, ['a', 'b', 'e', 'c', 'd', 'f']); assert.deepEqual(down.at, [3, 4]);
 assert.equal(logic.stepItems(list, 1, -1, new Set([0, 1])), null, 'a group at the top cannot go up');
 assert.equal(logic.stepItems(list, 5, 1, new Set([4, 5])), null);
 // Members that are not neighbours gather as they step.
 assert.deepEqual(logic.stepItems(list, 1, -1, new Set([1, 3])).list, ['b', 'd', 'a', 'c', 'e', 'f']);
});

/* ---------- The rows, with stand-ins ---------- */
function mkRow(song, i, off = false) {
 const classes = new Set(), attrs = {};
 return { dataset: { song, i: String(i), ...(off ? { unavailable: 'true' } : {}) }, classes, attrs,
  classList: { toggle: (c, on) => { if (on) classes.add(c); else classes.delete(c); }, add: c => classes.add(c), remove: c => classes.delete(c), contains: c => classes.has(c) },
  setAttribute: (k, v) => { attrs[k] = v; }, removeAttribute: k => { delete attrs[k]; }, focus() { this.focused = true; }, closest() { return null; } };
}
function page(songIds, offIds = []) {
 const rows = songIds.map((s, i) => mkRow(s, i, offIds.includes(s)));
 const view = env.el('#view');
 view.querySelectorAll = sel => /data-song/.test(sel) ? rows : [];
 view.classList = { toggle() {}, contains: () => false, add() {}, remove() {} };
 return rows;
}
const picks = (rows) => rows.filter(r => r.classes.has('selected')).map(r => r.dataset.song);
const demoIds = DEMO.songs.slice(0, 8).map(s => s.id);

test('the page keeps the selection across a redraw of the same page, prunes songs that left it, and starts empty on another page', () => {
 let rows = page(demoIds);
 selection.afterRender({ name: 'library', source: 'pc' });
 assert.equal(selection.count(), 0);
 selection.selectRow(rows[1], { ctrl: true });
 selection.selectRow(rows[3], { ctrl: true });
 assert.deepEqual(picks(rows), [demoIds[1], demoIds[3]]);
 assert.equal(rows[1].attrs['aria-selected'], 'true');
 assert.equal(rows[0].attrs['aria-selected'], undefined);
 // The same page redrawn (a like, a late cover): new row elements, same songs: the marks come back.
 rows = page(demoIds);
 selection.afterRender({ name: 'library', source: 'pc' });
 assert.deepEqual(picks(rows), [demoIds[1], demoIds[3]]);
 // A song that left the page leaves the selection.
 rows = page(demoIds.filter(id => id !== demoIds[1]));
 selection.afterRender({ name: 'library', source: 'pc' });
 assert.deepEqual(picks(rows), [demoIds[3]]); assert.equal(selection.count(), 1);
 // Another page starts with nothing selected.
 rows = page(demoIds);
 selection.afterRender({ name: 'liked', filter: 'all' });
 assert.equal(selection.count(), 0); assert.deepEqual(picks(rows), []);
 selection.afterRender({ name: 'liked', filter: 'all' });
});

test('click, Shift and Ctrl+A act on the rows in screen order; Escape and clear empty the selection; ids come back top to bottom', () => {
 const rows = page(demoIds);
 selection.afterRender({ name: 'library', source: 'pc' });
 selection.selectRow(rows[5], {});
 selection.selectRow(rows[2], { shift: true });
 assert.deepEqual(selection.selectedIds(), [demoIds[2], demoIds[3], demoIds[4], demoIds[5]], 'a Shift range from row 5 back to row 2, in screen order');
 assert.equal(selection.selectEvery(), true);
 assert.equal(selection.count(), demoIds.length);
 assert.equal(selection.clearSel(), true);
 assert.equal(selection.count(), 0); assert.deepEqual(picks(rows), []);
 assert.equal(selection.clearSel(), false, 'nothing to clear');
 assert.equal(selection.extendFrom(rows[0], -1), false);
 selection.selectRow(rows[1], {});
 assert.equal(selection.extendFrom(rows[1], 1), true);
 assert.deepEqual(picks(rows), [demoIds[1], demoIds[2]]);
 assert.equal(rows[2].focused, true, 'focus follows the extended row');
 selection.clearSel();
});

/* ---------- The bar and the actions ---------- */
const bar = env.el('#selbar');
const buttons = () => [...bar.innerHTML.matchAll(/<button class="selbtn[^"]*" data-sel="(\w+)"[^>]*?(disabled)?[^>]*>/g)].map(m => m[1] + (/disabled/.test(m[0]) ? ':off' : ''));

test('the bar shows the count and only offers what the selected songs and the page can do', () => {
 setRoute({ name: 'library', source: 'pc' });
 const rows = page(demoIds);
 selection.afterRender({ name: 'library', source: 'pc' });
 batch.drawBar();
 assert.equal(bar.hidden, true, 'hidden with nothing selected');
 selection.selectRow(rows[0], {});
 selection.selectRow(rows[2], { ctrl: true });
 batch.drawBar();
 assert.equal(bar.hidden, false);
 assert.match(bar.innerHTML, /<span class="selcount" id="selcount">2 selected<\/span>/);
 assert.deepEqual(buttons(), ['play', 'queue', 'like', 'playlist', 'remove'], 'the PC library page can remove from the library (demo is not Local mode)');
 assert.match(bar.innerHTML, /title="Remove from library"/);
 assert.match(bar.innerHTML, /aria-label="Clear selection"/);
 for (const k of ['Play', 'Add to queue', 'Like', 'Add to playlist']) assert.match(bar.innerHTML, new RegExp('aria-label="' + k + '"'), 'icon-only widths keep an accessible name for ' + k);
 // No Remove on a page songs cannot be removed from, or on a provider playlist.
 setRoute({ name: 'album', id: 'x' }); assert.equal(batch.removeKind(), null);
 setRoute({ name: 'search', q: 'x' }); assert.equal(batch.removeKind(), null);
 setRoute({ name: 'liked', filter: 'all' }); assert.equal(batch.removeKind(), 'liked');
 const demoPl = [...Lib.playlists.values()].find(p => !p.local);
 setRoute({ name: 'playlist', id: demoPl.id }); assert.equal(batch.removeKind(), null, 'a provider playlist is never written');
 setRoute({ name: 'library', source: 'apple', section: 'songs' }); assert.equal(batch.removeKind(), null, 'Apple Music library is read-only');
 selection.clearSel(); batch.drawBar();
 assert.equal(bar.hidden, true);
});

test('songs a button cannot act on are left out of it: SoundCloud and Apple rows, unavailable rows', () => {
 Lib.songs.set('sc.one', { id: 'sc.one', title: 'SC', artistName: 'U', durationMs: 1000, sc: { sound: 'x' } });
 Lib.songs.set('ap.cat', { id: 'ap.cat', title: 'AM', artistName: 'U', durationMs: 1000, apple: true, identity: { catalog: '111' } });
 Lib.songs.set('ap.up', { id: 'ap.up', title: 'AU', artistName: 'U', durationMs: 1000, apple: true, identity: {} });
 try {
  setRoute({ name: 'search', q: 'x' });
  const list = [demoIds[0], demoIds[1], 'sc.one', 'ap.cat', 'ap.up'];
  const rows = page(list, [demoIds[1]]);
  selection.afterRender({ name: 'search', q: 'x' });
  selection.selectEvery();
  const k = batch.selectionInfo();
  assert.deepEqual(k.ids, list);
  assert.deepEqual(k.play, [demoIds[0], 'sc.one', 'ap.cat', 'ap.up'], 'an unavailable row is not played or queued');
  assert.deepEqual(k.like, [demoIds[0], demoIds[1], 'ap.cat'], 'no like for a SoundCloud item or an Apple row with no catalog id');
  assert.deepEqual(k.pl, [demoIds[0], demoIds[1]], 'only local songs go in a local playlist');
  selection.clearSel();
  selection.selectRow(rows[2], {});
  batch.drawBar();
  assert.deepEqual(buttons(), ['play', 'queue', 'like:off', 'playlist:off'], 'a lone SoundCloud item can only play and queue');
  selection.clearSel();
 } finally { for (const id of ['sc.one', 'ap.cat', 'ap.up']) Lib.songs.delete(id); }
});

test('Like likes the ones that are not, Unlike unlikes all; one toast with Undo restores every like', () => {
 setRoute({ name: 'library', source: 'pc' });
 const [a, b, c] = demoIds.slice(0, 3);
 store.likes.delete(a); store.likes.delete(b); store.likes.add(c);
 const rows = page([a, b, c]);
 selection.afterRender({ name: 'library', source: 'pc' });
 selection.selectEvery();
 batch.likeSelected();
 assert.ok(isLikedSong(a) && isLikedSong(b) && isLikedSong(c), 'mixed selection: like them all');
 const t = env.el('#toast');
 assert.match(t.innerHTML, /Liked 2 songs/); assert.match(t.innerHTML, /data-act="toastUndo"/);
 t._undo();
 assert.ok(!isLikedSong(a) && !isLikedSong(b) && isLikedSong(c), 'Undo puts each like back as it was');
 batch.likeSelected(); batch.likeSelected();
 assert.ok(!isLikedSong(a) && !isLikedSong(b) && !isLikedSong(c), 'all liked: the next press unlikes them all');
 assert.match(t.innerHTML, /Unliked 3 songs/);
 selection.clearSel();
 assert.ok(rows.length === 3);
});

test('Play and Add to queue send the playable selection in screen order', () => {
 const [a, b, c] = demoIds.slice(0, 3);
 const rows = page([a, b, c], [b]);
 selection.afterRender({ name: 'library', source: 'pc' });
 selection.selectEvery();
 Sim.list = []; S.up = []; S.cur = null;
 batch.queueSelected();
 assert.deepEqual(S.up.map(e => e.song), [a, c], 'the unavailable song is left out; the rest queue in order');
 batch.playSelected();
 assert.equal(S.cur.song, a);
 assert.deepEqual(S.up.map(e => e.song), [c], 'Play starts the first and queues the rest');
 selection.clearSel();
 assert.ok(rows.length);
});

test('Add to playlist skips songs already there and ones a local playlist cannot hold; Undo restores; New playlist holds the selection', () => {
 const [a, b, c] = demoIds.slice(0, 3);
 Lib.songs.set('sc.two', { id: 'sc.two', title: 'SC', artistName: 'U', durationMs: 1000, sc: { sound: 'y' } });
 try {
  const p = { id: 'local.pl.test', title: 'Road trip', source: 'banana', cover: ['orb', '#111', '#222', '#333'], songIds: [a] };
  store.playlists.push(p); loadLibrary(Lib.data);
  setRoute({ name: 'library', source: 'pc' });
  page([a, b, c, 'sc.two']);
  selection.afterRender({ name: 'library', source: 'pc' });
  selection.selectEvery();
  batch.addSelectedToPlaylist(p.id);
  assert.deepEqual(store.playlists.find(x => x.id === p.id).songIds, [a, b, c]);
  const t = env.el('#toast');
  assert.match(t.innerHTML, /Added 2 songs to Road trip, 1 was already there/);
  t._undo();
  assert.deepEqual(store.playlists.find(x => x.id === p.id).songIds, [a], 'Undo restores the list as it was');
  batch.addSelectedToPlaylist(p.id); batch.addSelectedToPlaylist(p.id);
  assert.match(t.innerHTML, /Those songs are already in Road trip|already in Road trip/);
  assert.equal(actions.addedText({ p, added: 0, skipped: 0 }), 'Nothing to add to Road trip');
  assert.equal(actions.addedText({ p, added: 1, skipped: 0 }), 'Added 1 song to Road trip');
  // New playlist from the selection: filled, not opened, with Undo that deletes it.
  const before = store.playlists.length;
  const np = actions.newPlaylist([a, b, 'sc.two', a]);
  assert.equal(store.playlists.length, before + 1);
  assert.deepEqual(np.songIds, [a, b], 'duplicates and songs a playlist cannot hold are left out');
  assert.match(t.innerHTML, /Created My playlist \d+ with 2 songs/);
  t._undo();
  assert.equal(store.playlists.length, before);
  store.playlists.splice(store.playlists.findIndex(x => x.id === p.id), 1);
  loadLibrary(Lib.data);
  selection.clearSel();
 } finally { Lib.songs.delete('sc.two'); }
});

test('Remove: from a local playlist (selected occurrences), from Liked songs, from the library; each has Undo and clears the selection', () => {
 const [a, b, c, d] = demoIds.slice(0, 4);
 const p = { id: 'local.pl.rm', title: 'Mix', source: 'banana', cover: ['orb', '#111', '#222', '#333'], songIds: [a, b, c, b, d] };
 store.playlists.push(p); loadLibrary(Lib.data);
 setRoute({ name: 'playlist', id: p.id });
 const rows = page(p.songIds);
 rows.forEach((row, i) => { row.dataset.playlistIndex = String(i); });
 selection.afterRender({ name: 'playlist', id: p.id });
 selection.selectRow(rows[1], {});
 selection.selectRow(rows[2], { ctrl: true });
 assert.equal(batch.removeSelected(), true);
 assert.deepEqual(store.playlists.find(x => x.id === p.id).songIds, [a, b, d], 'the second b stays');
 const t = env.el('#toast');
 assert.match(t.innerHTML, /Removed 2 songs from Mix/);
 t._undo();
 assert.deepEqual(store.playlists.find(x => x.id === p.id).songIds, [a, b, c, b, d]);
 assert.equal(selection.count(), 0);
 // Liked songs: Remove is Unlike, with Undo.
 setRoute({ name: 'liked', filter: 'all' });
 store.likes.add(a); store.likes.add(b);
 const r2 = page([a, b, c]);
 selection.afterRender({ name: 'liked', filter: 'all' });
 selection.selectRow(r2[0], {}); selection.selectRow(r2[1], { ctrl: true });
 assert.equal(batch.removeSelected(), true);
 assert.ok(!isLikedSong(a) && !isLikedSong(b));
 t._undo();
 assert.ok(isLikedSong(a) && isLikedSong(b));
 // The PC library.
 setRoute({ name: 'library', source: 'pc' });
 store.library.add(c);
 const r3 = page([a, b, c]);
 selection.afterRender({ name: 'library', source: 'pc' });
 selection.selectRow(r3[2], {});
 assert.equal(batch.removeSelected(), true);
 assert.ok(!store.library.has(c));
 t._undo();
 assert.ok(store.library.has(c));
 // Nowhere to remove from: nothing happens.
 setRoute({ name: 'album', id: 'x' });
 assert.equal(batch.removeSelected(), false);
 store.playlists.splice(store.playlists.findIndex(x => x.id === p.id), 1); store.likes.delete(a); store.likes.delete(b);
 loadLibrary(Lib.data);
});

test('keys: Ctrl or Cmd+A selects every row (not in a text field), Escape clears, Space toggles the focused row, Shift+Arrow extends, Delete removes', () => {
 setRoute({ name: 'library', source: 'pc' });
 const rows = page(demoIds);
 selection.afterRender({ name: 'library', source: 'pc' });
 const key = (k, target, extra = {}) => { let prevented = false; const e = { key: k, target, ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, preventDefault() { prevented = true; }, ...extra }; const handled = batch.batchKeys(e); return { handled, prevented }; };
 const rowTarget = r => ({ closest: sel => /tbody tr\[data-song\]/.test(sel) ? r : null, tagName: 'TR', isContentEditable: false });
 const field = { tagName: 'INPUT', closest: () => null };
 assert.deepEqual(key('a', field, { ctrlKey: true }), { handled: false, prevented: false }, 'Ctrl+A in the search box selects its text');
 assert.deepEqual(key('a', rowTarget(rows[0]), { ctrlKey: true }), { handled: true, prevented: true });
 assert.equal(selection.count(), demoIds.length);
 key('a', rowTarget(rows[0]), { metaKey: true });
 assert.equal(selection.count(), demoIds.length, 'Cmd+A is the same');
 assert.deepEqual(key('Escape', rowTarget(rows[0])), { handled: true, prevented: true });
 assert.equal(selection.count(), 0);
 assert.equal(key('Escape', rowTarget(rows[0])).handled, false, 'Escape with nothing selected is left to the page');
 assert.equal(key(' ', rowTarget(rows[2])).handled, true);
 assert.deepEqual(selection.selectedIds(), [demoIds[2]]);
 key(' ', rowTarget(rows[2]));
 assert.equal(selection.count(), 0, 'Space again deselects');
 key('ArrowDown', rowTarget(rows[2]), { shiftKey: true });
 key('ArrowDown', rowTarget(rows[3]), { shiftKey: true });
 assert.deepEqual(selection.selectedIds(), [demoIds[2], demoIds[3], demoIds[4]]);
 key('ArrowUp', rowTarget(rows[4]), { shiftKey: true });
 assert.deepEqual(selection.selectedIds(), [demoIds[2], demoIds[3]]);
 assert.equal(key('ArrowDown', rowTarget(rows[2]), { altKey: true, shiftKey: true }).handled, false, 'Alt+arrows belong to reorder');
 assert.equal(key('Delete', rowTarget(rows[2])).handled, true, 'Delete removes where the page allows it');
 selection.afterRender({ name: 'library', source: 'pc' });
 selection.clearSel();
 setRoute({ name: 'search', q: 'x' });
 selection.selectRow(rows[1], {});
 assert.equal(key('Delete', rowTarget(rows[1])).handled, false, 'no Remove on this page, so Delete does nothing');
 selection.clearSel();
});

test('on a Mac the delete key, which sends Backspace, removes the selected songs; on Windows Backspace still does nothing', () => {
 const [a, b] = demoIds, library = store.library;
 const press = (target, mods = {}) => { let prevented = false; const handled = batch.batchKeys({ key: 'Backspace', target, preventDefault() { prevented = true; }, ...mods }); assert.equal(prevented, handled); return handled; };
 const on = row => ({ tagName: 'TR', closest: s => s === selection.ROW ? row : null });
 try {
  store.library = new Set([a, b]);
  setRoute({ name: 'library', source: 'pc' });
  const rows = page([a, b]);
  selection.selectRow(rows[0]);
  assert.equal(press(on(rows[0])), false);
  onMac(() => {
   // In a text field it deletes text. With Command or Option it is another key.
   for (const [target, mods] of [[{ tagName: 'INPUT' }], [on(rows[0]), { metaKey: true }], [on(rows[0]), { altKey: true }]]) assert.equal(press(target, mods), false);
   assert.deepEqual([...store.library], [a, b]);
   assert.equal(press(on(rows[0])), true);
   assert.deepEqual([...store.library], [b]);
   assert.equal(press(on(rows[1])), false, 'nothing is selected now');
   // A song selected in Up next stays when the key is pressed on the page, as with Delete.
   S.up = [{ song: a, key: 31 }];
   selection.sel.ids = new Set([31]); selection.sel.queue = true;
   assert.equal(press(on(rows[1])), false);
   assert.equal(press({ closest: s => s === selection.QUEUE_ROW ? {} : null }), true);
   assert.deepEqual(S.up, []);
  });
 } finally { store.library = library; selection.clearSel(); S.up = []; }
});

test('on a Mac Shift+Space selects or deselects the song in focus and never does what Space does; on Windows Ctrl+Space stays the key', () => {
 const [a, b] = demoIds;
 const press = (target, mods = { shiftKey: true }) => { let prevented = false; const handled = batch.batchKeys({ key: ' ', target, preventDefault() { prevented = true; }, ...mods }); assert.equal(prevented, handled); return handled; };
 // The Play button of a search row, where plain Space plays the song; a button elsewhere; the page itself.
 const playButton = row => ({ closest: s => s === selection.ROW ? row : s === 'button, a' || s === 'button' ? {} : null });
 const button = { closest: s => s.startsWith('button') ? {} : null }, nothing = { closest: () => null };
 setRoute({ name: 'search', q: 'x' });
 const rows = page([a, b]);
 for (const row of rows) row.querySelector = s => s === '.findNum' ? { setAttribute: (k, v) => { row[k] = v; } } : null;
 const says = () => rows.map(row => row['aria-description']);
 try {
  selection.selectRow(rows[1]);
  assert.deepEqual(says(), ['Ctrl+Space toggles selection.', 'Selected. Ctrl+Space toggles selection.']);
  for (const target of [playButton(rows[0]), button, nothing]) assert.equal(press(target), false);
  assert.deepEqual(selection.selectedIds(), [b]);
  onMac(() => {
   // The other selected song stays: the key adds or takes out one song.
   assert.equal(press(playButton(rows[0])), true);
   assert.deepEqual(selection.selectedIds(), [a, b]);
   assert.deepEqual(says(), ['Selected. Shift+Space toggles selection.', 'Selected. Shift+Space toggles selection.']);
   assert.equal(press(playButton(rows[0])), true);
   assert.deepEqual(selection.selectedIds(), [b]);
   assert.equal(press(nothing), true, 'with no song in focus the page must not pause or scroll');
   assert.equal(press(button), false, 'another button keeps its own Space');
   assert.equal(press({ tagName: 'INPUT' }), false, 'a text field gets its space');
   assert.deepEqual(selection.selectedIds(), [b]);
   assert.equal(press(playButton(rows[0]), {}), false, 'plain Space still plays');
   assert.equal(press(playButton(rows[0]), { ctrlKey: true }), true, 'who turned the key of macOS off can use it here');
  });
 } finally { selection.clearSel(); }
});

test('the batch bar and selection are wired into the page, with the handoff drag numbers, a bottom bar clear of the toast, and reduced motion', () => {
 const html = read('ui/index.html');
 assert.match(html, /<link rel="stylesheet" href="\/styles\/selection\.css">/);
 assert.match(html, /<div class=selbar id=selbar role=region aria-label="Selected songs" hidden><\/div>/);
 for (const m of ['/js/batch.js', '/js/selection.js', '/js/logic/selection.js', '/js/reorder.js', '/js/dragdrop.js']) assert.ok(html.includes('<link rel="modulepreload" href="' + m + '">'), m);
 const main = read('ui/js/main.js');
 assert.match(main, /initReorder\(transferRow\);\ninitBatch\(\);\ninitDragDrop\(\);/, 'reorder binds before the selection so its click guard runs first');
 assert.match(main, /if \(batchKeys\(e\)\) return;/);
 const index = read('ui/js/views/index.js');
 assert.match(index, /selectionAfterRender\(route\);/);
 assert.match(index, /cancelWithin\(v\);/);
 const css = read('ui/styles/selection.css');
 assert.match(css, /\.selpill\{[^}]*transition:transform calc\(200\*1ms\*var\(--k\)\) cubic-bezier\(\.2,\.8,\.2,1\)/);
 // The bar grows when its buttons wrap, so the message and the update card stand on its real top edge.
 assert.match(css, /\.selbar:not\(\[hidden\]\)\{anchor-name:--selbar\}/);
 assert.match(css, /\.app:has\(>\.selbar:not\(\[hidden\]\)\) ~ \.toast,\.app:has\(>\.selbar:not\(\[hidden\]\)\) ~ \.updnote\{bottom:calc\(anchor\(--selbar top,calc\(var\(--bar\) \+ 70px\)\) \+ 8px\)\}/);
 assert.match(css, /@media \(max-width:1280px\)\{[^}]*~ \.toast\{bottom:min\(anchor\(--note top,calc\(anchor\(--selbar top,/, 'with no update card the message stands on the bar there too');
 assert.match(css, /\.app\.no-np \.selbar\{right:0\}/);
 assert.match(css, /\.app:has\(>\.main\.drag-on\)>\.selbar,html\.dd-on \.selbar\{opacity:\.2;pointer-events:none\}/, 'the bar steps back during a drag');
 // The rest of the motion goes off through motion.css's rule for every element under .reduce-motion.
 assert.match(read('ui/styles/motion.css'), /\.reduce-motion \*,\.reduce-motion \*::before,\.reduce-motion \*::after\{animation:none!important;transition:none!important\}/);
 assert.match(read('ui/js/batch.js'), /pill\.classList\.add\("in"\)/);
});

test('Up next keeps entry keys separate from songs and the page, even across redraws', () => {
 const [a, b] = demoIds;
 const viewRows = page([a, b]);
 selection.selectRow(viewRows[0]);
 const up = [a, b, a].map((song, i) => ({song, key: 21 + i, unavailable: i === 0}));
 S.up = up;
 const list = up.map(({song, key}, i) => {
  const row = mkRow(song, i);
  const button = {
   dataset: {key: String(key)}, setAttribute(k, v) { this[k] = v; },
   focus() { this.focused = true; },
   closest(s) { return s === selection.QUEUE_ROW ? row : s === 'button, a' ? this : null; }
  };
  row.querySelector = () => button;
  row.parentElement = {querySelector: s => list.find(r => s.includes('"' + r.querySelector().dataset.key + '"'))?.querySelector()};
  return row;
 });
 const original = document.querySelectorAll;
 document.querySelectorAll = s => s === selection.QUEUE_ROW ? list : original(s);
 const key = (i, key, mods = {}) => batch.batchKeys({key, target: list[i].querySelector(), preventDefault() {}, ...mods});
 try {
  assert.equal(key(0, ' '), false, 'plain Space still activates the Play button');
  assert.equal(key(0, ' ', {ctrlKey: true}), true);
  assert.deepEqual(picks(viewRows), []);
  assert.deepEqual(picks(list), [a]);
  assert.equal(list[0].querySelector()['aria-description'], 'Selected. Ctrl+Space toggles selection.');
  onMac(() => {
   selection.paintQueue();
   assert.equal(list[0].querySelector()['aria-description'], 'Selected. Shift+Space toggles selection.');
  });
  assert.equal(key(0, 'ArrowDown', {shiftKey: true}), true);
  assert.equal(list[1].querySelector().focused, true);
  assert.deepEqual(selection.selectedEntries().map(e => e.key), [21, 22]);
  assert.deepEqual(batch.selectionInfo().play, [b]);
  assert.equal(key(1, 'a', {metaKey: true}), true);
  assert.deepEqual(selection.selectedIds(), [a, b, a]);
  assert.deepEqual(batch.selectionInfo().play, [b, a]);
  assert.deepEqual(batch.selectionInfo().like, [a, b]);
  batch.drawBar();
  assert.match(bar.innerHTML, /Remove from Up next/);
  assert.equal(key(2, ' ', {ctrlKey: true}), true);
  S.up = [up[2], up[0]];
  selection.afterQueueRender();
  assert.deepEqual(selection.selectedEntries().map(e => e.key), [21]);
  assert.equal(key(0, 'Delete'), true);
  assert.deepEqual(S.up.map(e => e.key), [23], 'the second copy survives');
  assert.equal(selection.count(), 0);
 } finally { document.querySelectorAll = original; selection.clearSel(); S.up = []; }
});

test('Apple Favorites stay read-only even alongside editable likes on the same page', () => {
 const [local, favorite] = demoIds;
 const before = new Set(store.likes);
 try {
  store.likes.add(local);
  store.likes.add(favorite);
  setRoute({name: 'liked', filter: 'all'});
  const rows = page([local, favorite]);
  rows[1].dataset.ai = '0';
  selection.afterRender({name: 'liked', filter: 'all'});
  selection.selectRow(rows[1]);
  assert.deepEqual(batch.selectionInfo().play, [favorite]);
  assert.deepEqual(batch.selectionInfo().like, []);
  assert.equal(batch.removeKind(), null);
  selection.selectEvery();
  assert.deepEqual(batch.selectionInfo().like, [local]);
  assert.equal(batch.removeSelected(), true);
  assert.ok(store.likes.has(favorite));
  assert.ok(!store.likes.has(local));
 } finally { selection.clearSel(); store.likes = before; }
});

test('Select all includes queue entries beyond the rendered rows and skips invalid keys', () => {
 const [a] = demoIds;
 S.up = Array.from({length: 80}, (_, key) => ({song: a, key})).concat({song: a, key: -1});
 try {
  selection.selectEvery(true);
  assert.equal(selection.count(), 80);
  assert.deepEqual(batch.selectionInfo().play, Array(80).fill(a));
  assert.deepEqual(batch.selectionInfo().like, [a]);
  selection.selectEvery();
  assert.equal(selection.sel.queue, false);
 } finally { selection.clearSel(); S.up = []; }
});

test('playlist selection follows the stored slots through filtering and reordering', () => {
 const [a, b] = demoIds;
 const rows = page([a, a]);
 rows[0].dataset.playlistIndex = '0';
 rows[1].dataset.playlistIndex = '2';
 selection.afterRender({name: 'playlist', id: 'slots'});
 selection.selectRow(rows[1]);
 assert.deepEqual(picks(rows), [a]);
 assert.equal(rows[0].attrs['aria-selected'], undefined);
 selection.moveSelection([a, b, a], [0, 2], [2, 0]);
 selection.afterRender({name: 'playlist', id: 'slots'});
 assert.equal(rows[0].attrs['aria-selected'], 'true');
 assert.equal(rows[1].attrs['aria-selected'], undefined);
 selection.selectEvery();
 assert.deepEqual(selection.selectedIds(), [a, a]);
 selection.clearSel();
});

test('on a Mac Space plays and pauses after a click on a button of a song, and selects it for who came with the keys', () => {
 // WebKit there gives a clicked button no focus. The row gets it, and More when its menu closes.
 const [a, b] = demoIds, toggle = A.toggle, listen = document.addEventListener, on = {mousedown: [], focus: []};
 const draw = () => page([a, b, a]).map(row => Object.assign(row, {isConnected: true, closest: s => s === selection.ROW ? row : null}));
 const buttonOf = row => ({closest(s) { return s === selection.ROW ? row : s.startsWith('button') ? this : null; }});
 const inMenu = {closest: s => s.startsWith('#menu') ? {} : null}, inDialog = {closest: s => s.endsWith('dialog') ? {} : null}, elsewhere = {closest: () => null};
 const click = (target, mods = {}) => on.mousedown.forEach(fn => fn({target, button: 0, ...mods}));
 const focus = target => on.focus.forEach(fn => fn({target}));
 const space = (target, mods = {}) => {
  let plays = 0, prevented = false;
  A.toggle = () => { plays++; };
  selection.clearSel();
  const handled = batch.batchKeys({key: ' ', target, preventDefault() { prevented = true; }, ...mods});
  assert.equal(prevented, handled);
  return plays ? 'plays' : selection.count() ? 'selects' : handled ? 'nothing' : 'left to the button';
 };
 document.addEventListener = (type, fn, capture) => { if (capture) on[type]?.push(fn); }; // A focus event reaches no parent.
 try {
  batch.initBatch();
  assert.deepEqual(on, {mousedown: [], focus: []}, 'Windows hears nothing of it');
  onMac(() => {
   batch.initBatch();
   setRoute({name: 'library', source: 'pc'});
   let [row, next, again] = draw();
   const play = buttonOf(row), more = buttonOf(row);
   focus(row);
   assert.equal(space(row), 'selects');
   click(play); // The row has the focus already.
   assert.equal(space(row), 'plays');
   assert.equal(space(row, {repeat: true}), 'nothing', 'a key that is held down plays or pauses once');
   for (const mods of [{shiftKey: true}, {ctrlKey: true}]) assert.equal(space(row, mods), 'selects', 'the keys for that');
   focus(row);
   assert.equal(space(row), 'plays', 'back from another app');
   for (const other of [next, again]) {
    click(play); focus(other);
    assert.equal(space(other), 'selects', 'the arrows went on');
    focus(row);
    assert.equal(space(row), 'selects', 'and came back');
   }
   for (const choice of [() => {}, () => click(inMenu)]) {
    click(more); focus(row); focus(inMenu); choice(); focus(more);
    assert.equal(space(more), 'plays');
   }
   // A dialog too, such as the question whether to keep the queue.
   for (const answer of [() => {}, () => click(inDialog)]) {
    click(play); focus(row); focus(inDialog); answer(); focus(row);
    assert.equal(space(row), 'plays');
   }
   for (const button of [play, more]) {
    click(play); focus(row);
    batch.batchKeys({key: 'Tab', target: row});
    focus(button);
    assert.equal(space(button), 'left to the button', 'who came with Tab, also back to the button that was clicked');
   }
   for (const [target, mods] of [[row], [elsewhere], [play, {button: 2}], [play, {ctrlKey: true}], [play, {metaKey: true}], [play, {shiftKey: true}]]) {
    click(play); click(target, mods); focus(row);
    assert.equal(space(row), 'selects', 'no click on a button');
   }
   // The page is drawn again, and each song has a new row.
   for (const same of [true, false]) {
    click(buttonOf(row)); focus(row);
    row.isConnected = false;
    [row, next] = draw();
    focus(same ? row : next);
    assert.equal(space(same ? row : next), same ? 'plays' : 'selects');
   }
  });
 } finally { A.toggle = toggle; document.addEventListener = listen; selection.clearSel(); }
});
