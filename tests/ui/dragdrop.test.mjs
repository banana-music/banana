// Reorder and drag and drop (backlog item 38) on the sidebar drag primitives. All data here is synthetic.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { installEnv } from './env.mjs';

const env = installEnv();
delete globalThis.window.banana;
globalThis.innerWidth = 1366; globalThis.innerHeight = 900;
const { A, Sim, live } = await import('../../ui/js/host.js');
const state = await import('../../ui/js/state.js');
const { Lib, S, store, loadLibrary } = state;
const { DEMO } = await import('../../ui/js/demo.js');
loadLibrary(DEMO);
const motion = await import('../../ui/js/views/sidebarMotion.js');
const reorder = await import('../../ui/js/reorder.js');
const dd = await import('../../ui/js/dragdrop.js');
const selection = await import('../../ui/js/selection.js');
const { setRoute } = await import('../../ui/js/router.js');

const read = rel => readFileSync(new URL('../../' + rel, import.meta.url), 'utf8');
const css = read('ui/styles/selection.css');
const songIds = DEMO.songs.slice(0, 8).map(s => s.id);

/* ---------- The sidebar drag, bound to other rows ---------- */
const winHandlers = new Map();
globalThis.window.addEventListener = (t, f) => { if (!winHandlers.has(t)) winHandlers.set(t, new Set()); winHandlers.get(t).add(f); };
globalThis.window.removeEventListener = (t, f) => { if (winHandlers.has(t)) winHandlers.get(t).delete(f); };
const win = (type, ev) => { for (const f of [...(winHandlers.get(type) || [])]) f({ preventDefault() {}, stopPropagation() {}, ...ev }); };
function fakeUp(count, { pitch = 60, top = 100 } = {}) {
 const handlers = new Map(), scrollClasses = new Set();
 const scroller = { scrollTop: 0, classList: { add: c => scrollClasses.add(c), remove: c => scrollClasses.delete(c), contains: c => scrollClasses.has(c) }, getBoundingClientRect: () => ({ top, bottom: top + 400, left: 0, right: 300 }) };
 const box = { children: [] };
 const root = {
  addEventListener(t, f) { if (!handlers.has(t)) handlers.set(t, []); handlers.get(t).push(f); },
  contains: el => box.children.includes(el), querySelector: () => scroller
 };
 for (let i = 0; i < count; i++) {
  const cls = new Set(['uprow']);
  const btn = { dataset: i === 4 ? {} : { key: String(100 + i) }, closest: sel => sel === '.upbtn' ? btn : null, matches: sel => sel === '.upbtn' };
  const row = { dataset: {}, style: { transform: '' }, cls, parentElement: box, btn, matches: sel => sel === '.uprow',
   classList: { add: (...c) => c.forEach(x => cls.add(x)), remove: (...c) => c.forEach(x => cls.delete(x)), contains: c => cls.has(c) },
   querySelector: sel => sel.startsWith('.upbtn') ? (btn.dataset.key ? btn : null) : null,
   getBoundingClientRect: () => ({ top: top + i * pitch, height: 52 }) };
  box.children.push(row);
 }
 const fire = (type, ev) => { let prevented = false, stopped = false, immediate = false; const e = { preventDefault() { prevented = true; }, stopPropagation() { stopped = true; }, stopImmediatePropagation() { immediate = true; }, ...ev }; for (const f of handlers.get(type) || []) f(e); return { prevented, stopped, immediate }; };
 return { root, box, scroller, scrollClasses, fire };
}
const press = (U, i, y, extra = {}) => U.fire('pointerdown', { button: 0, pointerType: 'mouse', clientY: y, target: { closest: sel => sel === '.uprow' ? U.box.children[i] : sel === '.upbtn' ? U.box.children[i].btn : null }, ...extra });
const upHooks = (extra = {}) => ({ row: '.uprow', handle: '.upbtn', pitch: 60, canDrag: () => true, skip: r => !r.querySelector('.upbtn[data-key]'), idOf: r => r.querySelector('.upbtn').dataset.key, scroller: l => l.querySelector('.uplist'), ...extra });

test('the sidebar drag binds to other rows through hooks: own row and handle, the scroller carries the class, the drop reports from, to and the id', () => {
 const U = fakeUp(5);
 const drops = [], begun = [];
 let finished = 0;
 motion.bindListDrag(U.root, upHooks({ onDrop: (ids, box, info) => drops.push({ ids, info, same: box === U.box }), begin: (row, rows) => begun.push([row, rows.length]), finish: () => { finished++; } }));
 const realSet = globalThis.setTimeout, timers = [];
 globalThis.setTimeout = (f, ms) => { timers.push([f, ms]); return timers.length; };
 try {
  press(U, 2, 300);   // the row with key 102; the last row has no key and is skipped
  win('pointermove', { clientY: 304 });
  assert.equal(motion.isDragging(), true);
  assert.ok(U.scrollClasses.has('drag-on'), 'the class goes on the scroller, not on the list element');
  assert.ok(U.box.children[2].cls.has('lifted'));
  assert.equal(begun.length, 1);
  assert.equal(begun[0][1], 4, 'the row without a queue key (the 5th) is not one of the draggable rows');
  win('pointermove', { clientY: 190 });
  // Rows are [100, 101, 102, 103]. Dragging 102 up by 110px: the row follows the pointer, the target is the top.
  assert.equal(U.box.children[2].style.transform, 'translateY(-110px)');
  assert.equal(U.box.children[0].style.transform, 'translateY(60px)'); assert.equal(U.box.children[1].style.transform, 'translateY(60px)', 'the rows passed make way');
  win('pointerup', {});
  timers.find(([, ms]) => ms === 200)[0]();
  assert.equal(finished, 1, 'finish runs after a drop');
  assert.equal(drops.length, 1);
  assert.deepEqual(drops[0].ids, ['102', '100', '101', '103']);
  assert.deepEqual({ from: drops[0].info.from, to: drops[0].info.to, id: drops[0].info.id }, { from: 2, to: 0, id: '102' });
  assert.equal(drops[0].same, true);
  assert.equal(U.scrollClasses.has('drag-on'), false);
 } finally { globalThis.setTimeout = realSet; for (const [f, ms] of timers) if (ms === 0) f(); }
});

test('a list with only some rows in the page drags over all of them: new rows make way as they come, and the drop counts every row', () => {
 // 1000 rows of 60px, five of them drawn from `at` on, and the dragged one wherever the list is.
 const U = fakeUp(1000), all = U.box.children, drawn = new Set([0, 1, 2, 3, 4]), drops = [];
 const part = { ids: all.map((_, i) => String(i)), tops: all.map((_, i) => i * 60), heights: all.map(() => 60), els: () => { const els = new Array(1000); for (const i of drawn) els[i] = all[i]; return els; } };
 motion.bindListDrag(U.root, upHooks({ skip: () => false, part: () => part, onDrop: (ids, box, info) => drops.push({ ids, info }) }));
 const realSet = globalThis.setTimeout; globalThis.setTimeout = f => { f(); return 0; };
 try {
  press(U, 2, 300);
  win('pointermove', { clientY: 310 });
  assert.equal(motion.isDragging(), true);
  // The page scrolls by 600 rows under the held pointer.
  U.scroller.scrollTop = 36000;
  win('pointermove', { clientY: 310 });
  assert.equal(all[2].style.transform, 'translateY(36010px)');
  assert.equal(all[3].style.transform, 'translateY(-60px)');
  for (const i of [600, 601, 602, 603, 604]) drawn.add(i);
  assert.equal(all[602].style.transform, '');
  motion.spreadDrag();
  assert.deepEqual([601, 602, 603].map(i => all[i].style.transform), ['translateY(-60px)', 'translateY(-60px)', ''], 'the rows it has passed make way, the next one stays');
  win('pointerup', {});
 } finally { globalThis.setTimeout = realSet; }
 assert.deepEqual({ from: drops[0].info.from, to: drops[0].info.to, id: drops[0].info.id }, { from: 2, to: 602, id: '2' });
 assert.equal(drops[0].ids.length, 1000); assert.equal(drops[0].ids[602], '2'); assert.equal(drops[0].ids[2], '3');
 assert.ok([2, 3, 602].every(i => !all[i].style.transform && !all[i].cls.has('lifted')), 'nothing is left of the drag');
});

test('the Up next row drags from its body, while links and action buttons keep their clicks', () => {
 const U = fakeUp(4);
 const drops = [];
 const ignore = 'button:not(.upbtn), a';
 motion.bindListDrag(U.root, upHooks({ handle: '.uprow', ignore, onDrop: (ids, box, info) => drops.push(info), finish() {} }));
 const pressOn = which => U.fire('pointerdown', { button: 0, pointerType: 'mouse', clientY: 200, target: { closest: sel => sel === '.uprow' ? U.box.children[1] : sel === ignore && which !== 'body' ? {} : null } });
 for (const label of ['Remove', 'Skip', 'Retry', 'More', 'SoundCloud link']) {
  pressOn(label); win('pointermove', { clientY: 260 });
  assert.equal(motion.isDragging(), false, label + ' does not start a drag');
  win('pointerup', {});
 }
 const realSet = globalThis.setTimeout; globalThis.setTimeout = f => { f(); return 0; };
 try {
  pressOn('body'); win('pointermove', { clientY: 260 });
  assert.equal(motion.isDragging(), true, 'a press outside the button and grip starts a drag');
  win('pointerup', {});
 } finally { globalThis.setTimeout = realSet; }
 assert.equal(motion.isDragging(), false);
 const source = read('ui/js/reorder.js');
 assert.match(source, /const queueControls = 'button:not\(\.upbtn\), a'/);
 assert.equal((source.match(/row: '\.uprow', handle: '\.uprow', ignore: queueControls, pitch: 60/g) || []).length, 2);
});

test('closing a list drops pending presses and refuses presses during the fade', () => {
 const U = fakeUp(4);
 let shown = true, drops = 0;
 motion.bindListDrag(U.root, upHooks({canDrag: () => shown, onDrop: () => { drops++; }}));
 press(U, 1, 200);
 shown = false;
 win('pointermove', {clientY: 260});
 assert.equal(motion.isDragging(), false, 'a press from before closing cannot lift a row');
 assert.equal(winHandlers.get('pointermove').size, 0, 'the pending press is released');
 win('pointerup', {});
 press(U, 1, 200);
 win('pointermove', {clientY: 260});
 assert.equal(motion.isDragging(), false, 'a press during closing cannot lift a row');
 win('pointerup', {});
 assert.equal(drops, 0);
});

test('press can refuse a drag (a held modifier), ignore keeps buttons inside a row clickable, a skipped row never drags, Escape cancels and asks for the held-back redraw', () => {
 const U = fakeUp(4);
 let cancelled = 0, finished = 0;
 motion.bindListDrag(U.root, upHooks({ press: e => !e.ctrlKey, ignore: '.heart', onDrop() {}, onCancel: () => { cancelled++; }, finish: () => { finished++; } }));
 press(U, 2, 300, { ctrlKey: true }); win('pointermove', { clientY: 340 });
 assert.equal(motion.isDragging(), false, 'Ctrl+press is a selection gesture, not a drag');
 win('pointerup', {});
 U.fire('pointerdown', { button: 0, pointerType: 'mouse', clientY: 300, target: { closest: sel => sel === '.heart' ? {} : sel === '.uprow' ? U.box.children[2] : null } });
 win('pointermove', { clientY: 340 });
 assert.equal(motion.isDragging(), false, 'a press on an ignored control does not drag');
 win('pointerup', {});
 press(U, 4, 200); win('pointermove', { clientY: 260 });
 assert.equal(motion.isDragging(), false, 'a row with no key is not draggable');
 win('pointerup', {});
 press(U, 2, 300); win('pointermove', { clientY: 340 });
 assert.equal(motion.isDragging(), true);
 win('keydown', { key: 'Escape' });
 assert.equal(motion.isDragging(), false);
 assert.equal(cancelled, 1);
 assert.equal(finished, 1, 'a cancelled drag also tidies up (the badge and the dimmed rows)');
 win('pointerup', {});
 assert.equal(U.fire('click', { target: {} }).immediate, true, 'the click that ends a drag stops every other click handler on the element');
});

test('cancelWithin drops a drag whose rows are in a redraw; edgeScroll scrolls 8px within 40px of an edge, with the inset pulled in', async () => {
 const U = fakeUp(4);
 motion.bindListDrag(U.root, upHooks({ onDrop() {} }));
 press(U, 2, 300); win('pointermove', { clientY: 340 });
 assert.equal(motion.isDragging(), true);
 motion.cancelWithin({ contains: el => el === {} });
 assert.equal(motion.isDragging(), true, 'a redraw somewhere else leaves it');
 motion.cancelWithin({ contains: el => el === U.box });
 assert.equal(motion.isDragging(), false);
 win('pointerup', {});
 const el = { scrollTop: 100, getBoundingClientRect: () => ({ top: 0, bottom: 600 }) };
 assert.equal(motion.edgeScroll(el, 300), 0); assert.equal(el.scrollTop, 100);
 assert.equal(motion.edgeScroll(el, 590), 1); assert.equal(el.scrollTop, 108);
 assert.equal(motion.edgeScroll(el, 20), -1); assert.equal(el.scrollTop, 100);
 assert.equal(motion.edgeScroll(el, 100, { top: 76 }), -1, 'a sticky bar over the top pulls the edge down by its height');
 assert.equal(motion.edgeScroll(el, 120, { top: 76 }), 0);
 assert.equal(motion.dragJustEnded(), true, 'a click right after a drag is not a click-away');
 await new Promise(r => setTimeout(r, 5));
 assert.equal(motion.dragJustEnded(), false, 'the flag clears after the click');
});

/* ---------- Up next ---------- */
function queue(ids) { Sim.key = 0; S.up = ids.map(id => Sim.entry(id)); Sim.sync(); return S.up.map(e => e.key); }

test('A.reorder moves a queue entry before another (or to the end) in the demo player, and refuses what is not there', () => {
 const keys = queue(songIds.slice(0, 5));
 assert.equal(A.canMove(), true);
 assert.equal(A.reorder(keys[3], keys[0]), true);
 assert.deepEqual(S.up.map(e => e.key), [keys[3], keys[0], keys[1], keys[2], keys[4]], 'up');
 assert.equal(A.reorder(keys[3], keys[2]), true, 'down: lands just before the entry it was put before');
 assert.deepEqual(S.up.map(e => e.key), [keys[0], keys[1], keys[3], keys[2], keys[4]]);
 assert.equal(A.reorder(keys[0], null), true);
 assert.deepEqual(S.up.map(e => e.key), [keys[1], keys[3], keys[2], keys[4], keys[0]], 'null is the end');
 assert.equal(A.reorder(keys[0], null), false, 'already there');
 assert.equal(A.reorder(999, keys[0]), false);
 assert.equal(A.reorder(keys[1], 999), false);
});

test('dropping an Up next row maps the new screen order to one move, also at the end of the rows on screen', () => {
 const keys = queue(songIds.slice(0, 6));
 // Rows on screen are the first 4 keys; the 5th and 6th are beyond the cap.
 const on = keys.slice(0, 4);
 let ids = [on[2], on[0], on[1], on[3]].map(String);
 assert.equal(reorder.moveQueueEntry(ids, { from: 2, to: 0, id: String(on[2]) }), true);
 assert.deepEqual(S.up.map(e => e.key), [keys[2], keys[0], keys[1], keys[3], keys[4], keys[5]]);
 // Dragged to the last row on screen: it goes before what the queue holds after the rows, not to the end of the queue.
 queue(songIds.slice(0, 6));
 const k2 = S.up.map(e => e.key);
 ids = [k2[1], k2[2], k2[3], k2[0]].map(String);
 assert.equal(reorder.moveQueueEntry(ids, { from: 0, to: 3, id: String(k2[0]) }), true);
 assert.deepEqual(S.up.map(e => e.key), [k2[1], k2[2], k2[3], k2[0], k2[4], k2[5]], 'it lands after the 4th row and before the 5th entry');
});

test('A.queueAt inserts at the line in the demo player and Undo leaves earlier copies alone', () => {
 queue(songIds.slice(0, 3));
 const before = S.up.map(e => e.song);
 A.queueAt([songIds[6], songIds[7]], 1);
 assert.deepEqual(S.up.map(e => e.song), [before[0], songIds[6], songIds[7], before[1], before[2]]);
 assert.match(env.el('#toast').innerHTML, /2 songs added to the queue/);
 env.el('#toast')._undo();
 assert.deepEqual(S.up.map(e => e.song), before);
 A.queueAt([songIds[5]], 99);
 assert.equal(S.up.at(-1).song, songIds[5], 'past the end is the end');
 assert.equal(live, false);
});

/* ---------- A local playlist's tracks ---------- */
function trackBox(list, selected = []) {
 const children = list.map((id, i) => ({ dataset: { song: id, i: String(i) } }));
 for (const id of selected) selection.sel.ids.add(id);
 return { children };
}
test('dropping a track in a local playlist saves the new order; selected tracks gather at the drop; a drop where it was changes nothing', () => {
 const a = songIds;
 const p = { id: 'local.pl.rd', title: 'Mix', source: 'banana', cover: ['orb', '#111', '#222', '#333'], songIds: a.slice(0, 6) };
 store.playlists.push(p); loadLibrary(Lib.data);
 setRoute({ name: 'playlist', id: p.id });
 try {
  selection.sel.ids = new Set();
  reorder.dropTrack(trackBox(p.songIds), { from: 0, to: 3, id: '0' });
  assert.deepEqual(store.playlists.find(x => x.id === p.id).songIds, [a[1], a[2], a[3], a[0], a[4], a[5]]);
  assert.match(env.el('#announce').textContent, /moved to position 4 of 6/);
  const stable = store.playlists.find(x => x.id === p.id).songIds.slice();
  reorder.dropTrack(trackBox(stable), { from: 2, to: 2, id: '2' });
  assert.deepEqual(store.playlists.find(x => x.id === p.id).songIds, stable, 'dropped where it was: untouched');
  // Rows 1 and 3 selected, row 1 dragged to the end: both land there, in their own order.
  const cur = store.playlists.find(x => x.id === p.id).songIds.slice();
  selection.sel.ids = new Set([cur[1], cur[3]]);
  reorder.dropTrack(trackBox(cur), { from: 1, to: 5, id: '1' });
  assert.deepEqual(store.playlists.find(x => x.id === p.id).songIds, [cur[0], cur[2], cur[4], cur[5], cur[1], cur[3]]);
  assert.match(env.el('#announce').textContent, /2 songs moved to position 5 of 6/);
  // Stored where the page keeps it.
  flushNow();
  const saved = JSON.parse(localStorage.getItem(state.KEY));
  assert.deepEqual(saved.playlists.find(x => x.id === p.id).songIds, store.playlists.find(x => x.id === p.id).songIds);
 } finally { selection.sel.ids = new Set(); store.playlists.splice(store.playlists.findIndex(x => x.id === p.id), 1); loadLibrary(Lib.data); setRoute({ name: 'home' }); }
});
function flushNow() { state.flushSave(); }

test('only a local playlist page reorders: a provider playlist, the library and the search results are never written', () => {
 const row = id => ({ closest: sel => sel === '.tt[data-ctx="playlist:' + id + '"]' ? {} : null });
 const p = { id: 'local.pl.only', title: 'Mine', source: 'banana', cover: ['orb', '#1', '#2', '#3'], songIds: songIds.slice(0, 2) };
 store.playlists.push(p); loadLibrary(Lib.data);
 try {
  setRoute({ name: 'playlist', id: p.id });
  assert.equal(reorder.isReorderRow(row(p.id)), true);
  assert.equal(reorder.isReorderRow(row('other')), false, 'a table of another context');
  setRoute({ name: 'library', source: 'pc' });
  assert.equal(reorder.isReorderRow(row(p.id)), false);
  const provider = [...Lib.playlists.values()].find(x => !x.local);
  setRoute({ name: 'playlist', id: provider.id });
  assert.equal(reorder.isReorderRow(row(provider.id)), false, 'a provider playlist is not ours to reorder');
 } finally { store.playlists.splice(store.playlists.findIndex(x => x.id === p.id), 1); loadLibrary(Lib.data); setRoute({ name: 'home' }); }
});

test('a sorted playlist says why a song cannot be moved only when somebody drags it over another row or presses Alt+Arrow', () => {
 const p = { id: 'local.pl.sorted', title: 'Mine', source: 'banana', cover: ['orb', '#1', '#2', '#3'], songIds: songIds.slice(0, 2) };
 const key = 'playlist:' + p.id, table = '.tt[data-ctx="' + key + '"]';
 store.playlists.push(p); loadLibrary(Lib.data);
 const body = {}, rows = p.songIds.map((id, i) => {
  const r = { dataset: { song: id, i: String(i) }, parentElement: body, tt: body, classList: { add() {}, remove() {} }, getBoundingClientRect: () => ({ left: 0, top: i * 64 }) };
  r.closest = sel => sel === '.tt' ? r.tt : sel === table || /tbody tr/.test(sel) ? r : null;
  return r;
 });
 const toast = env.el('#toast'), under = document.elementFromPoint, append = document.body.appendChild;
 document.body.appendChild = el => { el.remove = () => {}; };
 const drag = onto => {
  document.elementFromPoint = () => onto;
  dd.transferRow(rows[0], { clientX: 5, clientY: 5 });
  win('pointerup', { clientX: 5, clientY: 70 });
 };
 try {
  setRoute({ name: 'playlist', id: p.id });
  assert.equal(reorder.reorderBlock(rows[0]), '', 'the playlist is in its own order');
  store.listSort = { [key]: { key: 'title', dir: 'asc' } };
  assert.equal(reorder.reorderBlock(rows[0]), 'Choose Original order to move songs.');
  toast.innerHTML = '';
  drag(rows[0]);
  assert.equal(toast.innerHTML, '', 'let go where it was picked up');
  drag(null);
  assert.equal(toast.innerHTML, '', 'let go outside the table');
  drag(rows[1]);
  assert.match(toast.innerHTML, /Choose Original order to move songs\./);
  // The row that is dragged leaves a long table once it is far away, and can come back as a new element.
  const leaves = onto => { document.elementFromPoint = () => onto; dd.transferRow(rows[0], { clientX: 5, clientY: 5 }); rows[0].tt = null; win('pointerup', { clientX: 5, clientY: 70 }); rows[0].tt = body; };
  toast.innerHTML = '';
  const again = { ...rows[0], closest: sel => sel === '.tt' ? body : /tbody tr/.test(sel) ? again : null };
  leaves(again);
  assert.equal(toast.innerHTML, '', 'let go on itself');
  leaves(rows[1]);
  assert.match(toast.innerHTML, /Choose Original order to move songs\./);
  toast.innerHTML = '';
  // A short Apple Music table has no data-i.
  for (const [i, r] of rows.entries()) { delete r.dataset.i; r.dataset.fk = 'i' + i; }
  drag(rows[0]);
  assert.equal(toast.innerHTML, '');
  drag(rows[1]);
  assert.match(toast.innerHTML, /Choose Original order to move songs\./);
  for (const [i, r] of rows.entries()) { delete r.dataset.fk; r.dataset.i = String(i); }
  toast.innerHTML = '';
  const bound = [], view = env.el('#view'), add = view.addEventListener;
  view.addEventListener = (type, f) => { if (type === 'keydown') bound.push(f); };
  try { reorder.initReorder(); } finally { view.addEventListener = add; }
  let prevented = false;
  for (const f of bound) f({ key: 'ArrowDown', altKey: true, target: rows[0], preventDefault() { prevented = true; }, stopPropagation() {} });
  assert.equal(prevented, true);
  assert.match(toast.innerHTML, /Choose Original order to move songs\./);
  setRoute({ name: 'library', source: 'pc' });
  assert.equal(reorder.reorderBlock(rows[0]), '', 'other lists have no order of their own to go back to');
 } finally {
  document.elementFromPoint = under; document.body.appendChild = append; store.listSort = {};
  store.playlists.splice(store.playlists.findIndex(x => x.id === p.id), 1); loadLibrary(Lib.data); setRoute({ name: 'home' });
 }
});

/* ---------- Dragging songs onto targets ---------- */
test('the drop tips say what the drop does, per target, and refuse what cannot happen', () => {
 const [a, b] = songIds;
 Lib.songs.set('sc.d', { id: 'sc.d', title: 'SC', artistName: 'U', durationMs: 1, sc: { sound: 'z' } });
 Lib.songs.set('ap.d', { id: 'ap.d', title: 'AM', artistName: 'U', durationMs: 1, apple: true, identity: { catalog: '9' } });
 try {
  const pl = { kind: 'playlist', id: 'local.pl.x', title: 'Road trip' };
  assert.equal(dd.tipFor(pl, [a]), 'Add 1 song to Road trip');
  assert.equal(dd.tipFor(pl, [a, b, 'sc.d', 'ap.d']), 'Add 2 songs to Road trip', 'SoundCloud and Apple songs are not counted');
  assert.equal(dd.tipFor(pl, ['sc.d']), 'These songs cannot go in a playlist');
  assert.equal(dd.valid(pl, ['ap.d']), false);
  assert.equal(dd.tipFor({ kind: 'new' }, [a, b]), 'New playlist with 2 songs');
  assert.equal(dd.tipFor({ kind: 'refuse' }, [a]), 'Only your own playlists take songs');
  assert.equal(dd.valid({ kind: 'refuse' }, [a]), false);
  assert.equal(dd.tipFor({ kind: 'queue', at: 1 }, [a, b]), 'Add 2 songs to the queue here', 'the demo player inserts at the line');
  assert.deepEqual(dd.eligible({ kind: 'queue' }, [a, 'sc.d', 'ap.d', 'nope']), [a, 'sc.d', 'ap.d'], 'any real song can queue');
  assert.equal(dd.tipFor(null, [a]), '');
  assert.equal(dd.valid({ kind: 'queue' }, []), false);
 } finally { Lib.songs.delete('sc.d'); Lib.songs.delete('ap.d'); }
});

test('a pick-up carries the song, the selected rows together, or a local playlist or album card; the reorderable rows of a local playlist are left to the reorder drag', () => {
 const [a, b, c] = songIds;
 const mkRow = id => { const r = { dataset: { song: id }, matches: () => true }; r.closest = sel => /tbody tr\[data-song\]/.test(sel) ? r : null; return r; };
 const view = env.el('#view');
 const rows = [a, b, c].map(mkRow);
 view.querySelectorAll = sel => /data-song/.test(sel) ? rows : [];
 setRoute({ name: 'library', source: 'pc' });
 selection.sel.ids = new Set(); selection.sel.anchor = -1;
 let p = dd.payloadOf(rows[0]);
 assert.deepEqual(p.ids, [a]); assert.equal(p.title, song(a).title); assert.equal(p.sub, state.artistName(song(a)));
 // Rows 0 and 2 selected, row 2 picked up: both go, in screen order.
 selection.sel.ids = new Set([a, c]);
 p = dd.payloadOf(rows[2]);
 assert.deepEqual(p.ids, [a, c]); assert.equal(p.title, '2 songs'); assert.equal(p.els.length, 2);
 // A row that is not in the selection goes alone.
 p = dd.payloadOf(rows[1]);
 assert.deepEqual(p.ids, [b]);
 selection.sel.ids = new Set();
 // A local playlist card.
 const pl = [...Lib.playlists.values()][0];
 const card = { closest: sel => sel.includes('plcard') ? { dataset: { id: pl.id } } : null };
 p = dd.payloadOf(card);
 assert.deepEqual(p.ids, pl.songIds); assert.equal(p.title, pl.title);
 // An album card.
 const al = DEMO.albums[0];
 const albumEl = { closest: sel => sel.includes('.card:not') ? { querySelector: () => ({ dataset: { id: al.id } }) } : null };
 p = dd.payloadOf(albumEl);
 assert.deepEqual(p.ids, al.songIds);
 // The rows of a local playlist page are the reorder drag's.
 const mine = { id: 'local.pl.pick', title: 'Mine', source: 'banana', cover: ['orb', '#1', '#2', '#3'], songIds: [a, b] };
 store.playlists.push(mine); loadLibrary(Lib.data);
 try {
  setRoute({ name: 'playlist', id: mine.id });
  const inPl = mkRow(a); inPl.closest = sel => /tbody tr\[data-song\]/.test(sel) ? inPl : sel.startsWith('.tt[data-ctx') ? {} : null;
  assert.equal(dd.payloadOf(inPl), null);
  assert.deepEqual(dd.payloadOf(inPl, true).ids, [a], 'leaving the list sideways copies the row');
 } finally { store.playlists.splice(store.playlists.findIndex(x => x.id === mine.id), 1); loadLibrary(Lib.data); setRoute({ name: 'home' }); }
});
const song = id => state.song(id);

test('the drag styles reuse the sidebar drag numbers and stay out of the way of reduced motion; the pieces are wired in', () => {
 const sidebar = read('ui/styles/sidebar-motion.css');
 // Same lift, shadow, make-way and settle numbers as the sidebar rows.
 assert.match(sidebar, /\.plr\.lifted \.plr-in>\.plrow\{transform:scale\(1\.03\)/);
 assert.match(css, /\.uplist\.drag-on \.uprow\{transition:transform calc\(160\*1ms\*var\(--k\)\) cubic-bezier\(\.2,\.8,\.2,1\)\}/);
 assert.match(css, /\.uplist\.drag-on \.uprow\.lifted\{[^}]*box-shadow:0 12px 30px var\(--lift-shadow\)/);
 assert.match(css, /\.uplist\.drag-on \.uprow\.lifted \.upbtn\{transform:scale\(1\.03\)/);
 assert.match(css, /\.uplist\.drag-on \.uprow\.dropping\{[^}]*transition:transform calc\(200\*1ms\*var\(--k\)\) cubic-bezier\(\.3,1\.3,\.5,1\)\}/);
 assert.match(css, /\.main\.drag-on \.tt tbody tr\{transition:transform calc\(160\*1ms\*var\(--k\)\) cubic-bezier\(\.2,\.8,\.2,1\)/);
 assert.match(css, /\.main\.drag-on \.tt tbody tr\.dropping\{[^}]*transition:transform calc\(200\*1ms\*var\(--k\)\) cubic-bezier\(\.3,1\.3,\.5,1\)\}/);
 assert.match(css, /\.main\.drag-on \.tt tbody tr\.lifted \.ti\{transform:scale\(1\.03\)/);
 assert.match(css, /\.dd-ghost \.dd-card\{[^}]*box-shadow:0 12px 30px var\(--lift-shadow\)[^}]*transform:scale\(1\.03\)/);
 assert.match(css, /html\{--lift-bg:#1F1C16;--lift-shadow:rgba\(0,0,0,\.55\)/, 'the lifted background and shadow of the handoff, for every surface');
 const motionCode = read('ui/js/views/sidebarMotion.js'), ddCode = read('ui/js/dragdrop.js');
 assert.match(ddCode, /import \{MOTION, edgeScroll\} from '\.\/views\/sidebarMotion\.js'/, 'the ghost drag uses the sidebar drag constants and edge scroll');
 assert.match(ddCode, /easing: to \? MOTION\.ease : MOTION\.dropEase/);
 assert.match(ddCode, /motionReduced\(\) \|\| typeof ghost\.animate !== 'function'/, 'reduced motion removes the ghost at once');
 assert.match(motionCode, /export function edgeScroll/);
 assert.match(read('ui/js/reorder.js'), /bindListDrag\(np, \{/);
 assert.match(read('ui/js/reorder.js'), /bindListDrag\(view, \{/);
});
