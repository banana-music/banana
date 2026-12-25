'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const { createController } = require('../../web/controller');
const { setup, configure, deferred } = require('./fixture');

test('a setQueue still pending when its slot times out keeps play refused until it confirms', async () => {
  const log = [];
  const gate = deferred();
  const t = setup({
    async setQueue(o) {
      log.push(['setQueue:start', o.songs]);
      await gate.promise;
      this.queue = { items: o.songs.map((id) => ({ id })) };
      log.push(['setQueue:end', o.songs]);
    },
    async play() { log.push(['play']); },
  });
  const ctl = createController({
    getMusicKit: () => t.MK,
    send: (op, payload, replyTo) => t.sent.push({ op, payload, replyTo }),
    commandTimeoutMs: 20,
  });
  await configure(ctl);
  t.sent.length = 0;
  // The slot ends after 20 ms while MusicKit's load is still pending. Play must not start the previous queue.
  const slow = ctl.handleCommand({ id: 2, op: 'setQueue', payload: { ids: ['slow'] } });
  await new Promise((r) => setTimeout(r, 35));
  await ctl.handleCommand({ id: 3, op: 'play', payload: {} });
  assert.deepEqual(log, [['setQueue:start', ['slow']]], 'no audio started before the load confirmed');
  assert.equal(t.sent.find((e) => e.replyTo === 3).payload.code, 'queue-not-loaded');
  // The slow load finally succeeds: only now is the guard cleared and play allowed.
  gate.resolve();
  await slow;
  await ctl.handleCommand({ id: 4, op: 'play', payload: {} });
  assert.deepEqual(log, [['setQueue:start', ['slow']], ['setQueue:end', ['slow']], ['play']]);
});

test('a late failure of an older setQueue never closes play for a newer good queue', async () => {
  const log = [];
  const oldGate = deferred();
  const t = setup({
    async setQueue(o) {
      log.push(['setQueue:start', o.songs]);
      if (o.songs[0] === 'OLD') {
        await oldGate.promise;
        throw new Error('late old failure');
      }
      this.queue = { items: o.songs.map((id) => ({ id })) };
      log.push(['setQueue:end', o.songs]);
    },
    async play() { log.push(['play']); },
  });
  const ctl = createController({
    getMusicKit: () => t.MK,
    send: (op, payload, replyTo) => t.sent.push({ op, payload, replyTo }),
    commandTimeoutMs: 20,
  });
  await configure(ctl);
  t.sent.length = 0;
  // The old load holds the first slot past its timeout, then the newer load takes its turn and succeeds.
  const oldLoad = ctl.handleCommand({ id: 2, op: 'setQueue', payload: { ids: ['OLD'] } });
  await new Promise((r) => setTimeout(r, 35));
  await ctl.handleCommand({ id: 3, op: 'setQueue', payload: { ids: ['NEW'] } });
  assert.deepEqual(log, [['setQueue:start', ['OLD']], ['setQueue:start', ['NEW']], ['setQueue:end', ['NEW']]]);
  // The older load rejects late: it reports its own error but must not make the good NEW queue stale.
  oldGate.reject(new Error('late old failure'));
  await oldLoad;
  assert.equal(t.sent.find((e) => e.replyTo === 2).payload.code, 'playback-failed');
  await ctl.handleCommand({ id: 4, op: 'play', payload: {} });
  assert.equal(log.at(-1)[0], 'play');
  assert.deepEqual(log.slice(-2), [['setQueue:end', ['NEW']], ['play']]);
});

test('a hung seek holds the commands behind it only for the seek time limit', async () => {
  const log = [];
  const t = setup({
    async seekToTime(s) { log.push(['seek', s]); await new Promise(() => {}); },
    async play() { log.push(['play']); },
  });
  const ctl = createController({
    getMusicKit: () => t.MK,
    send: (op, payload, replyTo) => t.sent.push({ op, payload, replyTo }),
    commandTimeoutMs: 1000,
    seekTimeoutMs: 20,
  });
  await configure(ctl);
  await ctl.handleCommand({ id: 2, op: 'setQueue', payload: { ids: ['1'] } });
  ctl.handleCommand({ id: 3, op: 'seek', payload: { s: 4.5 } });
  const played = ctl.handleCommand({ id: 4, op: 'play', payload: {} });
  await new Promise((r) => setTimeout(r, 60));
  assert.deepEqual(log, [['seek', 4.5], ['play']], 'play went out after 20 ms, not 1000');
  await played;
});