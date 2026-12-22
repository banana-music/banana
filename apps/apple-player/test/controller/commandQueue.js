'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const P = require('../../lib/protocol');
const { setup, configure, flush, slowSeek } = require('./fixture');

test('a deferred setQueue finishes before one play call is made', async () => {
  const log = [];
  let releaseQueue;
  let releasePlay;
  const t = setup({
    async setQueue(o) {
      log.push(['setQueue:start', o.songs]);
      await new Promise((resolve) => { releaseQueue = resolve; });
      log.push(['setQueue:end', o.songs]);
    },
    async play() {
      log.push(['play:start']);
      await new Promise((resolve) => { releasePlay = resolve; });
      log.push(['play:end']);
    },
  });
  await configure(t.ctl);
  const queue = t.ctl.handleCommand({ id: 2, op: 'setQueue', payload: { ids: ['a1'] } });
  const play = t.ctl.handleCommand({ id: 3, op: 'play', payload: {} });
  await new Promise((resolve) => setImmediate(resolve));
  assert.deepEqual(log, [['setQueue:start', ['a1']]], 'play waits for the deferred queue');
  releaseQueue();
  await queue;
  await new Promise((resolve) => setImmediate(resolve));
  assert.deepEqual(log, [['setQueue:start', ['a1']], ['setQueue:end', ['a1']], ['play:start']]);
  releasePlay();
  await play;
  assert.deepEqual(log.map((entry) => entry[0]), ['setQueue:start', 'setQueue:end', 'play:start', 'play:end']);
  assert.equal(log.filter((entry) => entry[0] === 'setQueue:start').length, 1, 'one queue for the first selection');
  assert.equal(log.filter((entry) => entry[0] === 'play:start').length, 1, 'one play call for the first selection');
});

test('at most 32 player commands wait; the next one is answered busy and not run', async () => {
  const { t, log, gate } = slowSeek();
  await configure(t.ctl);
  const queued = [t.ctl.handleCommand({ id: 100, op: 'seek', payload: { s: 1 } })];
  for (let i = 1; i < 32; i += 1) queued.push(t.ctl.handleCommand({ id: 100 + i, op: 'play', payload: {} }));
  await flush();
  const before = t.sent.length;
  await t.ctl.handleCommand({ id: 999, op: 'pause', payload: {} });
  const busy = t.sent.slice(before);
  assert.deepEqual(busy.map((e) => [e.op, e.payload.code, e.replyTo]), [['error', 'busy', 999]]);
  assert.equal(P.encodeEvent(busy[0].op, busy[0].payload, busy[0].replyTo).ok, true, 'busy is a valid host event');
  // Commands that are not queued are not affected.
  await t.ctl.handleCommand({ id: 1000, op: 'getState', payload: {} });
  gate.resolve();
  await Promise.all(queued);
  assert.equal(log.filter((l) => l === 'play:start').length, 31);
  assert.equal(log.includes('pause:start'), false, 'the refused command never ran');
  // The queue has drained: new commands are accepted again.
  await t.ctl.handleCommand({ id: 1001, op: 'pause', payload: {} });
  assert.equal(log.at(-1), 'pause:start');
});

test('getState is answered while a play and an API read wait for the network', async () => {
  // The host tells a hung page from a slow network by this answer, so nothing that waits may hold it back.
  const never = new Promise(() => {});
  const t = setup({
    playbackState: 9,
    play: () => never,
    api: { music: () => never },
  });
  await configure(t.ctl);
  t.ctl.handleCommand({ id: 2, op: 'play', payload: {} });
  t.ctl.handleCommand({ id: 3, op: 'apiRequest', payload: { path: '/v1/me/storefront', params: {} } });
  await flush();
  t.sent.length = 0;
  await t.ctl.handleCommand({ id: 4, op: 'getState', payload: {} });
  assert.deepEqual(t.sent.map((e) => e.op), ['authStatus', 'state', 'nowPlaying', 'queue', 'time']);
  assert.equal(t.sent[1].payload.playback, 'stalled');
  // Named, so the host can tell this answer from news about the account.
  assert.equal(t.sent[0].replyTo, 4);
});
