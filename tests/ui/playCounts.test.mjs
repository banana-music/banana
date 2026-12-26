// When a play counts: once, as the song starts. A song that Banana puts back paused, or that was on already when the page loaded,
// is not a new play. Each page here is a fresh copy of the modules, as after a restart or a reload. All data is synthetic.
import test from 'node:test';
import assert from 'node:assert/strict';
import {registerHooks} from 'node:module';
import {installEnv, localId, localLibrary} from './env.mjs';

installEnv();
registerHooks({resolve(specifier, context, next) {
 const found = next(specifier, context), page = /[?]page=\d+$/.exec(context.parentURL || '');
 return page && found.url.includes('/ui/js/') ? {...found, url: found.url + page[0]} : found;
}});

let pages = 0;
const entry = n => ({entry: {id: n, track: {identity: {local: localId(n)}, title: 'Song ' + n, artist: 'Artist One', album: null, durationMs: 180000}, origin: 'pick'}, availability: {state: 'confirmed'}});
/* A page with songs 1 to 3 of one artist: song 2 played last, before it song 1, which has 4 plays. */
async function open() {
 const run = '?page=' + ++pages, {onBridge} = await import('../../ui/js/host.js' + run), {loadLibrary, store} = await import('../../ui/js/state.js' + run);
 loadLibrary(localLibrary([{id: 'al.one', size: 3}]));
 Object.assign(store, {recent: [localId(2), localId(1)], songPlays: {[localId(1)]: 4}, plays: {'ar.one': 7}});
 return {
  hears: (n, extra = {}) => onBridge({op: 'snapshot', payload: {state: 'open', rev: 1, current: n ? entry(n) : null, picks: [], lane: [], tail: [], playing: true, playPending: false, positionMs: 0, ...extra}}),
  // The plays of the three songs and of their artist, and the songs of Recently played.
  counts: () => [...[1, 2, 3].map(n => store.songPlays[localId(n)] || 0), store.plays['ar.one']],
  recent: () => store.recent.map(id => [1, 2, 3].find(n => localId(n) === id))
 };
}
const paused = {playing: false, positionMs: 90000};

test('a song that comes back paused counts neither when Banana opens nor when it goes on from there', async () => {
 // The saved queue can be there before the page asks, or come after an empty one.
 for (const early of [true, false]) {
  const page = await open();
  if (!early) page.hears(null, {playing: false});
  page.hears(1, paused);
  page.hears(1, paused);
  assert.deepEqual([page.counts(), page.recent()], [[4, 0, 0, 7], [2, 1]], 'opening changes nothing');
  page.hears(1, {positionMs: 90000});
  assert.deepEqual([page.counts(), page.recent()], [[4, 0, 0, 7], [1, 2]], 'Play makes it the most recent, and no new play');
  page.hears(1, {playing: false, positionMs: 95000});
  page.hears(1, {positionMs: 95000});
  assert.deepEqual(page.counts(), [4, 0, 0, 7]);
  page.hears(3);
  page.hears(3, {positionMs: 5000});
  assert.deepEqual([page.counts(), page.recent()], [[4, 0, 1, 8], [3, 1, 2]], 'the next song counts once');
 }
});

test('a song that comes back at its beginning counts when it plays, and not before', async () => {
 // The song that was on is gone, so the next one of the saved queue waits at 0:00.
 const page = await open();
 page.hears(null, {playing: false});
 page.hears(3, {playing: false});
 assert.deepEqual([page.counts(), page.recent()], [[4, 0, 0, 7], [2, 1]]);
 page.hears(3);
 page.hears(3, {positionMs: 5000});
 // Back to its beginning, as the slider does.
 page.hears(3);
 assert.deepEqual([page.counts(), page.recent()], [[4, 0, 1, 8], [3, 2, 1]]);
});

test('a page that loads in the middle of a song does not count it again', async () => {
 for (const now of [{positionMs: 60000}, {positionMs: 0}, {playing: false, playPending: true, positionMs: 60000}]) {
  const page = await open();
  page.hears(2, now);
  page.hears(2, {positionMs: 61000});
  assert.deepEqual([page.counts(), page.recent()], [[4, 0, 0, 7], [2, 1]], JSON.stringify(now));
  page.hears(1);
  assert.deepEqual([page.counts(), page.recent()], [[5, 0, 0, 8], [1, 2]], 'the next song counts');
 }
});

test('a song the listener starts counts once, also as the first one after Banana opened', async () => {
 const page = await open();
 page.hears(null, {playing: false});
 page.hears(3, {playing: false, playPending: true});
 page.hears(3);
 page.hears(3, {playing: false, positionMs: 8000});
 page.hears(3, {positionMs: 8000});
 assert.deepEqual([page.counts(), page.recent()], [[4, 0, 1, 8], [3, 2, 1]]);
 // Another song chosen while one that came back is still paused.
 const other = await open();
 other.hears(1, paused);
 other.hears(3);
 assert.deepEqual([other.counts(), other.recent()], [[4, 0, 1, 8], [3, 2, 1]]);
});
