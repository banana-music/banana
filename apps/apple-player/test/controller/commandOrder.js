'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const { createController } = require('../../web/controller');
const { setup, configure, deferred, flush, slowSeek } = require('./fixture');

test('play starts only after the seek before it has finished', async () => {
  const { t, log, gate } = slowSeek();
  await configure(t.ctl);
  const seek = t.ctl.handleCommand({ id: 2, op: 'seek', payload: { s: 30.5 } });
  const play = t.ctl.handleCommand({ id: 3, op: 'play', payload: {} });
  await flush();
  assert.deepEqual(log, ['seek:start'], 'play waits while the seek is pending');
  gate.resolve();
  await Promise.all([seek, play]);
  assert.deepEqual(log, ['seek:start', 'seek:end', 'play:start']);
});

test('a pause sent during a slow seek lands after it and is not lost', async () => {
  const { t, log, gate } = slowSeek();
  await configure(t.ctl);
  const all = [
    t.ctl.handleCommand({ id: 2, op: 'seek', payload: { s: 10 } }),
    t.ctl.handleCommand({ id: 3, op: 'play', payload: {} }),
    t.ctl.handleCommand({ id: 4, op: 'pause', payload: {} }),
    t.ctl.handleCommand({ id: 5, op: 'next', payload: {} }),
  ];
  await flush();
  gate.resolve();
  await Promise.all(all);
  assert.deepEqual(log, ['seek:start', 'seek:end', 'play:start', 'pause:start', 'next:start']);
});

test('a failing player command is reported and does not wedge the ones behind it', async () => {
  const { t, log } = slowSeek({
    async seekToTime() {
      log.push('seek:start');
      throw new Error('seek failed');
    },
  });
  await configure(t.ctl);
  const seek = t.ctl.handleCommand({ id: 2, op: 'seek', payload: { s: 10 } });
  const play = t.ctl.handleCommand({ id: 3, op: 'play', payload: {} });
  await Promise.all([seek, play]);
  assert.deepEqual(log, ['seek:start', 'play:start']);
  const failure = t.sent.find((e) => e.op === 'error' && e.replyTo === 2);
  assert.equal(failure.payload.code, 'playback-failed');
});

test('a player command that never settles is given up on after the timeout', async () => {
  const log = [];
  const t = setup({
    async seekToTime() { log.push('seek:start'); await new Promise(() => {}); },
    async play() { log.push('play:start'); },
  });
  const ctl = createController({
    getMusicKit: () => t.MK,
    send: (op, payload, replyTo) => t.sent.push({ op, payload, replyTo }),
    commandTimeoutMs: 20,
  });
  await configure(ctl);
  ctl.handleCommand({ id: 2, op: 'seek', payload: { s: 10 } });
  await ctl.handleCommand({ id: 3, op: 'play', payload: {} });
  assert.deepEqual(log, ['seek:start', 'play:start']);
});

test('sign-in and API requests are not queued behind a pending seek', async () => {
  const { t, log, gate } = slowSeek();
  await configure(t.ctl);
  const seek = t.ctl.handleCommand({ id: 2, op: 'seek', payload: { s: 10 } });
  await t.ctl.handleCommand({ id: 3, op: 'authorize', payload: {} });
  await t.ctl.handleCommand({ id: 4, op: 'apiRequest', payload: { path: '/v1/me/library/songs' } });
  assert.ok(t.calls.some((c) => c[0] === 'authorize') && t.calls.some((c) => c[0] === 'api'));
  assert.deepEqual(log, ['seek:start']);
  gate.resolve();
  await seek;
});

test('the timeout of a command starts when its slot begins, not when it was queued', async () => {
  const log = [];
  const playGate = deferred();
  const t = setup({
    async seekToTime() { log.push('seek:start'); await new Promise(() => {}); },
    async play() { log.push('play:start'); await playGate.promise; log.push('play:end'); },
    async pause() { log.push('pause:start'); },
  });
  const ctl = createController({
    getMusicKit: () => t.MK,
    send: (op, payload, replyTo) => t.sent.push({ op, payload, replyTo }),
    commandTimeoutMs: 100,
  });
  await configure(ctl);
  // All three arrive together. The seek hangs and is given up on after 100 ms; play then starts and is still pending.
  ctl.handleCommand({ id: 2, op: 'seek', payload: { s: 10 } });
  ctl.handleCommand({ id: 3, op: 'play', payload: {} });
  const pause = ctl.handleCommand({ id: 4, op: 'pause', payload: {} });
  await new Promise((r) => setTimeout(r, 150));
  // 150 ms after queueing, play has been running for about 50 ms of its own 100 ms: pause must still wait.
  assert.deepEqual(log, ['seek:start', 'play:start']);
  playGate.resolve();
  await pause;
  assert.deepEqual(log, ['seek:start', 'play:start', 'play:end', 'pause:start']);
});
