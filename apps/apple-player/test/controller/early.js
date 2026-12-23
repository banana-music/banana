'use strict';
// The next song handed over early. MusicKit is a stand-in with the parts of its queue that the page uses: playNext(songs, clear), clearAfterCurrent and the start of the next song that it already holds.
const test = require('node:test');
const assert = require('node:assert/strict');
const P = require('../../lib/protocol');
const { setup, configure, deferred, flush } = require('./fixture');

const item = (id) => ({ id, attributes: { name: 'N' + id, artistName: 'Ar', durationInMillis: 200000 } });

function player(extra = {}) {
  const t = setup({
    async setQueue(o) {
      t.calls.push(['setQueue', o.songs]);
      t.load(o.songs);
    },
    async playNext(o, clear) {
      t.calls.push(['playNext', o.songs, clear]);
      if (clear) this.queue.clearAfterCurrent();
      this.queue.items.splice(this.nowPlayingItemIndex + 1, 0, ...o.songs.map(item));
    },
    ...extra,
  });
  t.held = 0; // how often MusicKit was told to drop the start of the next song
  t.music._mediaItemPlayback = { clearNextManifest() { t.held += 1; } };
  t.load = (ids) => {
    t.music.queue = {
      items: ids.map(item),
      clearAfterCurrent() { this.items.length = t.music.nowPlayingItemIndex + 1; },
    };
    t.music.nowPlayingItemIndex = 0;
    t.music.nowPlayingItem = t.music.queue.items[0];
  };
  t.ids = () => t.music.queue.items.map((i) => i.id);
  t.runInto = () => {
    t.music.nowPlayingItemIndex += 1;
    t.music.nowPlayingItem = t.music.queue.items[t.music.nowPlayingItemIndex];
    t.fire('nowPlayingItemDidChange');
  };
  return t;
}
const queue = (t, id, n = 10) => t.ctl.handleCommand({ id: n, op: 'setQueue', payload: { ids: [id] } });
const next = (t, id, n = 11) => t.ctl.handleCommand({ id: n, op: 'prepareNext', payload: { id } });

test('the next song goes behind the playing one, a newer one takes its place, and null takes it out', async () => {
  const t = player();
  await configure(t.ctl);
  await queue(t, 'a');
  t.sent.length = 0;
  await next(t, 'b');
  assert.deepEqual(t.ids(), ['a', 'b']);
  const told = t.sent.filter((e) => e.op === 'queue').at(-1);
  assert.deepEqual([told.payload.index, told.payload.items.map((i) => i.id)], [0, ['a', 'b']], 'the host sees that it is there');
  assert.equal(P.encodeEvent(told.op, told.payload).ok, true);
  await next(t, 'c');
  assert.deepEqual(t.ids(), ['a', 'c'], 'never two');
  assert.equal(t.held, 1, 'the start of b is dropped');
  await next(t, null);
  assert.deepEqual(t.ids(), ['a']);
  assert.equal(t.held, 2);
  await next(t, null);
  assert.equal(t.held, 2, 'nothing to take back');
  // Behind a song that MusicKit ran into by itself.
  await next(t, 'b');
  t.runInto();
  await next(t, 'c');
  assert.deepEqual(t.ids(), ['a', 'b', 'c']);
  assert.equal(t.calls.some((c) => c[0] === 'play' || c[0] === 'next'), false, 'it starts nothing');
});

test('a pause does not wait for the next song, and one that comes too late is taken out', async () => {
  const gates = [];
  const t = player({
    async playNext(o) {
      const gate = deferred();
      gates.push(gate);
      await gate.promise;
      this.queue.clearAfterCurrent();
      this.queue.items.push(...o.songs.map(item));
    },
  });
  await configure(t.ctl);
  await queue(t, 'a');
  const slow = next(t, 'b');
  await flush();
  await t.ctl.handleCommand({ id: 12, op: 'pause', payload: {} });
  assert.deepEqual(t.calls.at(-1), ['pause']);
  // Taken back while MusicKit still asks about it.
  await next(t, null);
  gates[0].resolve();
  await slow;
  assert.deepEqual(t.ids(), ['a']);
  // Changed while MusicKit still asks: only the newest one stays.
  const first = next(t, 'b');
  await flush();
  await next(t, 'c');
  gates[1].resolve();
  await flush();
  gates[2].resolve();
  await first;
  assert.deepEqual(t.ids(), ['a', 'c']);
  // Another song is loaded meanwhile: it does not land behind that one.
  const late = next(t, 'd');
  await flush();
  await queue(t, 'x');
  gates[3].resolve();
  await late;
  assert.deepEqual(t.ids(), ['x']);
});

test('a next song that MusicKit refuses is no failure of the playing one', async () => {
  const t = player({ async playNext() { throw new Error('network'); } });
  await configure(t.ctl);
  await queue(t, 'a');
  t.sent.length = 0;
  await next(t, 'b');
  assert.deepEqual(t.sent.filter((e) => e.op === 'error'), []);
  assert.deepEqual(t.ids(), ['a']);
});
