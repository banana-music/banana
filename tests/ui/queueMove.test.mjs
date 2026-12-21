// Up next reorder and queue insert against a live host: one moveTo command per drag (one Undo step), the page follows at once, and a host with
// no insert command adds dropped songs to the end of the queue. All data here is synthetic.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { installEnv } from './env.mjs';

const env = installEnv();
globalThis.innerWidth = 1366; globalThis.innerHeight = 900;
const { A, live } = await import('../../ui/js/host.js');
const { S, loadLibrary } = await import('../../ui/js/state.js');
const { DEMO } = await import('../../ui/js/demo.js');
loadLibrary(DEMO);
const reorder = await import('../../ui/js/reorder.js');
const dd = await import('../../ui/js/dragdrop.js');
const ids = DEMO.songs.slice(0, 8).map(s => s.id);
const fill = n => { S.up = ids.slice(0, n).map((song, i) => ({ key: 10 + i, song })); return S.up.map(e => e.key); };

test('a live host: moving an entry sends ONE moveTo command however far it goes (one Undo step), and the page shows the new order at once', () => {
 assert.equal(live, true);
 const k = fill(6);
 env.take();
 assert.equal(A.canMove(), true);
 assert.equal(A.reorder(k[4], k[1]), true);
 assert.deepEqual(env.take(), [['moveTo', { entry: k[4], before: k[1] }]], 'from place 4 to place 1: one command, not three');
 assert.deepEqual(S.up.map(e => e.key), [k[0], k[4], k[1], k[2], k[3], k[5]]);
 assert.equal(A.reorder(k[0], k[3]), true);
 assert.deepEqual(env.take(), [['moveTo', { entry: k[0], before: k[3] }]]);
 assert.deepEqual(S.up.map(e => e.key), [k[4], k[1], k[2], k[0], k[3], k[5]], 'down: just before the entry it was put before');
 assert.equal(A.reorder(k[5], null), false, 'already last: no command');
 assert.deepEqual(env.take(), []);
 assert.equal(A.reorder(k[4], null), true, 'null is the end of its zone');
 assert.deepEqual(env.take(), [['moveTo', { entry: k[4], before: null }]]);
 assert.equal(A.reorder(777, k[0]), false); assert.deepEqual(env.take(), []);
 // Fifty moves of any length are fifty commands: they cannot flood the bridge or push earlier Undo steps off its five-step stack.
 for (let i = 0; i < 50; i++) A.reorder(S.up[S.up.length - 1].key, S.up[0].key);
 assert.equal(env.take().length, 50);
});

test('a live drag never leaves its zone: a move into another zone is refused whole and sends nothing', () => {
 const k = fill(6);
 S.up.forEach((e, i) => { e.zone = i < 2 ? 'p' : i < 5 ? 'l:playlist:x' : 't'; });
 env.take();
 const before = S.up.map(e => e.key);
 assert.equal(A.reorder(k[0], k[3]), false, 'a pick cannot go into the collection lane');
 assert.equal(A.reorder(k[3], k[0]), false, 'and a lane row cannot go among the picks');
 assert.equal(A.reorder(k[5], k[1]), false);
 assert.deepEqual(env.take(), [], 'nothing was sent');
 assert.deepEqual(S.up.map(e => e.key), before, 'and the page order is unchanged');
 // Inside its own zone it moves; dropped on the first row of the next zone it lands at the end of its own.
 assert.equal(A.reorder(k[2], k[4]), true);
 assert.deepEqual(env.take(), [['moveTo', { entry: k[2], before: k[4] }]]);
 assert.deepEqual(S.up.map(e => e.key), [k[0], k[1], k[3], k[2], k[4], k[5]]);
 S.up.forEach((e, i) => { e.zone = i < 2 ? 'p' : i < 5 ? 'l:playlist:x' : 't'; });
 assert.equal(A.reorder(k[3], k[5]), true, 'dropped just past the end of its zone: the end of its zone');
 assert.deepEqual(env.take(), [['moveTo', { entry: k[3], before: null }]]);
 assert.deepEqual(S.up.map(e => e.key), [k[0], k[1], k[2], k[4], k[3], k[5]]);
});

test('an older host without moveTo takes one-place steps only, one move each, and refuses a longer drag', () => {
 const k = fill(5);
 env.take();
 const real = globalThis.window.banana;
 globalThis.window.banana = new Proxy(real, { get: (t, op) => op === 'moveTo' ? undefined : t[op] });
 try {
  assert.equal(A.canMove(), true);
  assert.equal(A.reorder(k[3], k[0]), false, 'three places: refused');
  assert.deepEqual(env.take(), []);
  assert.equal(A.reorder(k[3], k[2]), true, 'one place up');
  assert.deepEqual(env.take(), [['move', { entry: k[3], direction: 'up' }]]);
  assert.equal(A.reorder(k[0], k[3]), true, 'one place down');
  assert.deepEqual(env.take(), [['move', { entry: k[0], direction: 'down' }]]);
 } finally { globalThis.window.banana = real; }
});

test('a drop on the last row on screen with more entries beyond keeps it before them; a live drop inserts the whole selection before the indicated entry', () => {
 const k = fill(6);
 env.take();
 // Four rows on screen; entry 0 dropped on the last of them.
 assert.equal(reorder.moveQueueEntry([k[1], k[2], k[3], k[0]].map(String), { from: 0, to: 3, id: String(k[0]) }), true);
 assert.deepEqual(env.take(), [['moveTo', { entry: k[0], before: k[4] }]], 'one command, just before the entry the queue holds after the rows');
 assert.deepEqual(S.up.map(e => e.key), [k[1], k[2], k[3], k[0], k[4], k[5]]);
 A.queueAt([ids[6], ids[7]], 2);
 const sent = env.take();
 assert.equal(sent.length, 1);
 assert.equal(sent[0][0], 'insertBefore');
 assert.equal(sent[0][1].before, k[3]);
 assert.deepEqual(sent[0][1].tracks.map(t => t.title), [ids[6], ids[7]].map(id => DEMO.songs.find(s => s.id === id).title));
});

test('dropping uses a stable target, rejects a stale one and appends only when requested', () => {
 const k = fill(4);
 const t = {kind: 'queue', at: 2, before: k[2]};
 assert.equal(dd.tipFor(t, ids.slice(0,2)), 'Add 2 songs to the queue here');
 env.take();
 S.up.shift();
 dd.applyDrop(t, [ids[0],ids[0]]);
 const [[op, payload]] = env.take();
 assert.equal(op, 'insertBefore');
 assert.equal(payload.before, k[2]);
 assert.equal(payload.tracks.length, 2);
 S.up.splice(1,1);
 assert.equal(dd.applyDrop(t, [ids[0]]), false);
 assert.deepEqual(env.take(), []);
 A.queueAt([ids[1]], S.up.length);
 assert.equal(env.take()[0][1].before, null);
 assert.equal(A.queueAt(Array(1000).fill(ids[0]), 1), false);
 assert.deepEqual(env.take(), []);
 const real = window.banana;
 try {
  window.banana = {addToEnd: real.addToEnd};
  A.queueAt([ids[1]], 0);
  assert.equal(env.take()[0][0], 'addToEnd');
 } finally { window.banana = real; }
});

test('the live drop tip and its line say the songs join the end of the queue, never play next or at the front', () => {
 const t = {kind: 'queue', at: 6, row: null, rows: []};
 assert.equal(dd.tipFor(t, [ids[6]]), 'Add 1 song to the end of the queue');
 assert.equal(dd.tipFor(t, [ids[6], ids[7]]), 'Add 2 songs to the end of the queue');
 assert.doesNotMatch(dd.tipFor(t, [ids[6]]), /next|front|top/i);
 assert.equal(dd.tipFor(t, ['no.such.song']), 'Nothing here can play');
});
