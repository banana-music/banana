// Up next reorder and queue insert against a live host: one move command per place, the page follows at once, and a host with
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

test('a live host: moving an entry sends one move command per place, in the right direction, and the page shows the new order at once', () => {
 assert.equal(live, true);
 const k = fill(6);
 env.take();
 assert.equal(A.canMove(), true);
 assert.equal(A.reorder(k[4], k[1]), true);
 assert.deepEqual(env.take(), [['move', { entry: k[4], direction: 'up' }], ['move', { entry: k[4], direction: 'up' }], ['move', { entry: k[4], direction: 'up' }]], 'from place 4 to place 1: three steps up');
 assert.deepEqual(S.up.map(e => e.key), [k[0], k[4], k[1], k[2], k[3], k[5]]);
 assert.equal(A.reorder(k[0], k[3]), true);
 assert.deepEqual(env.take(), [['move', { entry: k[0], direction: 'down' }], ['move', { entry: k[0], direction: 'down' }], ['move', { entry: k[0], direction: 'down' }]]);
 assert.deepEqual(S.up.map(e => e.key), [k[4], k[1], k[2], k[0], k[3], k[5]], 'down: just before the entry it was put before');
 assert.equal(A.reorder(k[5], null), false, 'already last: no command');
 assert.deepEqual(env.take(), []);
 assert.equal(A.reorder(777, k[0]), false); assert.deepEqual(env.take(), []);
});

test('a drop on the last row on screen with more entries beyond keeps it before them; a live drag drop of new songs joins the end of the queue (no insert command)', () => {
 const k = fill(6);
 env.take();
 // Four rows on screen; entry 0 dropped on the last of them.
 assert.equal(reorder.moveQueueEntry([k[1], k[2], k[3], k[0]].map(String), { from: 0, to: 3, id: String(k[0]) }), true);
 assert.deepEqual(env.take().map(c => c[1].direction), ['down', 'down', 'down']);
 assert.deepEqual(S.up.map(e => e.key), [k[1], k[2], k[3], k[0], k[4], k[5]]);
 A.queueAt([ids[6], ids[7]], 2);
 const sent = env.take();
 assert.deepEqual(sent.map(c => c[0]), ['addToEnd', 'addToEnd'], 'every dropped song joins the end of the queue with Add to queue, in drop order, never at the front');
 assert.deepEqual(sent.map(c => c[1].track.title), [ids[6], ids[7]].map(id => DEMO.songs.find(s => s.id === id).title), 'in order');
});

test('the live drop tip and its line say the songs join the end of the queue, never play next or at the front', () => {
 const t = {kind: 'queue', at: 6, row: null, rows: []};
 assert.equal(dd.tipFor(t, [ids[6]]), 'Add 1 song to the end of the queue');
 assert.equal(dd.tipFor(t, [ids[6], ids[7]]), 'Add 2 songs to the end of the queue');
 assert.doesNotMatch(dd.tipFor(t, [ids[6]]), /next|front|top/i);
 assert.equal(dd.tipFor(t, ['no.such.song']), 'Nothing here can play');
});
