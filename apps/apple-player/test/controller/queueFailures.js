'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const P = require('../../lib/protocol');
const { setup, configure } = require('./fixture');

test('a failed setQueue keeps the previous queue stale so a following play never starts it', async () => {
  const calls = [];
  let fail = true;
  const t = setup({
    async setQueue(o) {
      calls.push(['setQueue', o.songs]);
      if (fail) throw new Error('CONTENT_RESTRICTED');
      this.queue = { items: o.songs.map((id) => ({ id })) };
    },
    async play() { calls.push(['play']); },
  });
  await configure(t.ctl);
  t.sent.length = 0;
  await t.ctl.handleCommand({ id: 2, op: 'setQueue', payload: { ids: ['restricted'] } });
  assert.equal(t.sent.at(-1).payload.code, 'playback-failed');
  // The engine's following play command arrives after the failed load: it must not play the old queue.
  await t.ctl.handleCommand({ id: 3, op: 'play', payload: {} });
  assert.deepEqual(calls, [['setQueue', ['restricted']]], 'play was refused and the old queue never started');
  // The refusal is not a page failure: player-load-failed would make the host reload the page and drop Apple Music.
  assert.equal(t.sent.at(-1).payload.code, 'queue-not-loaded');
  assert.equal(t.sent.at(-1).replyTo, 3);
  assert.equal(t.sent.some((e) => e.payload && e.payload.code === 'player-load-failed'), false);
  // A new successful queue clears the stale state and plays normally.
  fail = false;
  await t.ctl.handleCommand({ id: 4, op: 'setQueue', payload: { ids: ['next'] } });
  await t.ctl.handleCommand({ id: 5, op: 'play', payload: {} });
  assert.deepEqual(calls, [['setQueue', ['restricted']], ['setQueue', ['next']], ['play']]);
});

test('a restricted queue reports MusicKit reason and web restrictions flag, and the refused play stays encodable', async () => {
  // MusicKit's own reason code leads the message, and a CONTENT_RESTRICTED reports its web restrictions flag state.
  for (const [flag, note] of [[true, ' [web restrictions flag on]'], [false, ' [web restrictions flag off]'], [undefined, '']]) {
    const t = setup({
      async setQueue() {
        throw Object.assign(new Error('Content restricted'), { errorCode: 'CONTENT_RESTRICTED', reason: 'CONTENT_RESTRICTED' });
      },
    });
    // Read-only flag: keep the forced-off step from changing the state this formatting check observes.
    Object.defineProperty(t.music, 'restrictedEnabled', { configurable: true, get: () => flag });
    await configure(t.ctl);
    t.sent.length = 0;
    await t.ctl.handleCommand({ id: 2, op: 'setQueue', payload: { ids: ['1'] } });
    const failed = t.sent.find((e) => e.replyTo === 2);
    assert.equal(failed.payload.code, 'playback-failed');
    assert.equal(failed.payload.message, 'CONTENT_RESTRICTED: restricted' + note, String(flag));
    assert.equal(P.encodeEvent('error', failed.payload, 2).ok, true);
    await t.ctl.handleCommand({ id: 3, op: 'play', payload: {} });
    const refused = t.sent.find((e) => e.replyTo === 3);
    assert.deepEqual([refused.op, refused.payload.code], ['error', 'queue-not-loaded']);
    assert.equal(P.encodeEvent('error', refused.payload, 3).ok, true, 'the helper protocol accepts the new refusal code');
  }
  // A MusicKit event without a reason sends only its known label; a valid reason code leads that label.
  const t = setup();
  await configure(t.ctl);
  t.sent.length = 0;
  t.fire('mediaPlaybackError', new Error('something odd'));
  t.fire('mediaPlaybackError', Object.assign(new Error('CONTENT_UNAVAILABLE: gone'), { errorCode: 'CONTENT_UNAVAILABLE' }));
  t.fire('mediaPlaybackError', Object.assign(new Error('x'), { errorCode: 'not a code' }));
  assert.deepEqual(t.sent.map((e) => e.payload.message), ['unknown', 'CONTENT_UNAVAILABLE: unknown', 'unknown']);
});

test('only a sentence about the listener\'s country counts as the wrong region', async () => {
  for (const [message, label] of [
    ['This song is not available in your country or region', 'storefront'],
    ['The item is not available in this storefront.', 'storefront'],
    ['play() is not available in this context', 'unknown'],
    ['Could not read the storefront', 'unknown'],
    ['invalid buffer region', 'unknown'],
  ]) {
    const t = setup({ async setQueue() { throw new Error(message); } });
    await configure(t.ctl);
    t.sent.length = 0;
    await t.ctl.handleCommand({ id: 2, op: 'setQueue', payload: { ids: ['1'] } });
    assert.equal(t.sent.find((e) => e.replyTo === 2).payload.message, label, message);
  }
});
