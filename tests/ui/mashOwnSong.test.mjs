// Add to queue of a guest in a Mash: to the host while the guest follows, and to its own Up next while it plays a song of
// its own. The status is what the core sends in each case.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { installEnv, localLibrary, localId } from './env.mjs';

const env = installEnv();
const { A } = await import('../../ui/js/host.js');
const { loadLibrary } = await import('../../ui/js/state.js');
const { cleanLibrary } = await import('../../ui/js/logic/clean.js');
loadLibrary(cleanLibrary(localLibrary([{ id: 'al.a', size: 2 }])));

const guest = { state: 'together', role: 'guest', title: 'Hosts', artist: 'Band' };
function add(status) {
  const toHost = [];
  globalThis.window.__bananaMash = { status: () => status, add: song => toHost.push(song) };
  env.take();
  A.addToQueue([localId(2)]);
  delete globalThis.window.__bananaMash;
  return { toHost: toHost.length, own: env.take().map(([op]) => op) };
}

test('while the guest follows, Add to queue goes to the host only', () => {
  assert.deepEqual(add({ ...guest, can: { add: true } }), { toHost: 1, own: [] });
});

test('while the guest plays its own song, Add to queue goes to its own Up next, whatever the host allows', () => {
  for (const allowed of [true, false]) {
    const { toHost, own } = add({ ...guest, own: true, hostSong: { title: 'Hosts', artist: 'Band' }, can: { add: allowed } });
    assert.equal(toHost, 0, 'nothing about it reaches the host');
    assert.equal(own.length, 1, JSON.stringify(own));
  }
});
