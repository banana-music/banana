import test from 'node:test';
import assert from 'node:assert/strict';
import {installEnv} from './env.mjs';

const env = installEnv();
globalThis.innerHeight = 800;
await import('../../ui/js/host.js');
const {AT_ONCE, RETRY_MS, onScLikeCover, resetScLikeCovers, syncScLikeCovers} = await import('../../ui/js/scLikeCovers.js');
const {Lib, ensureScLikeSongs, store} = await import('../../ui/js/state.js');

const PATH = '/art/' + 'a'.repeat(32) + '.jpg';
const link = n => 'https://soundcloud.com/uploader/song-' + n;

/* Liked songs rows on screen, one for each of the first `n` likes. */
function show(n) {
 resetScLikeCovers();
 Lib.songs.clear();
 store.scLikes = {};
 for (let i = 0; i < n; i++) store.scLikes[link(i)] = {title: 'Song ' + i, artist: 'Uploader', durationMs: 1000, likedAt: i};
 ensureScLikeSongs();
 const view = env.el('#view');
 view.getBoundingClientRect = () => ({top: 0, bottom: 600, left: 0, right: 900});
 view.querySelectorAll = () => Array.from({length: n}, (_, i) => ({
  getAttribute: () => 'scLike:' + link(i),
  getBoundingClientRect: () => ({top: i * 50, bottom: i * 50 + 40})
 }));
 env.take();
}
const asked = () => env.take().filter(([op]) => op === 'soundCloudCover').map(([, p]) => p.link);
/* The recording bridge answers null; a request is out only when the host gives it an id. */
let id = 0;
window.banana.soundCloudCover = payload => { env.calls.push(['soundCloudCover', payload]); return ++id; };

test('liked SoundCloud rows ask for their covers a few at a time and take the answer', () => {
 show(AT_ONCE + 2);
 syncScLikeCovers(100000);
 assert.deepEqual(asked(), Array.from({length: AT_ONCE}, (_, i) => link(i)));
 onScLikeCover({link: link(0), art_url: PATH}, 100001);
 assert.equal(Lib.songs.get('scLike:' + link(0)).art, PATH);
 syncScLikeCovers(100002);
 assert.deepEqual(asked(), [link(AT_ONCE)]);
});

test('a cover already held for the same link is used without asking', () => {
 show(1);
 Lib.songs.set('sc.1', {id: 'sc.1', sc: {link: link(0)}, art: PATH});
 syncScLikeCovers(100000);
 assert.equal(Lib.songs.get('scLike:' + link(0)).art, PATH);
 assert.deepEqual(asked(), []);
});

test('a song without a cover is tried twice and then left alone', () => {
 show(1);
 let now = 100000;
 for (let tries = 0; tries < 2; tries++) {
  syncScLikeCovers(now);
  assert.deepEqual(asked(), [link(0)]);
  onScLikeCover({link: link(0), art_url: null}, now);
  syncScLikeCovers(now + 1);
  assert.deepEqual(asked(), []);
  now += RETRY_MS;
 }
 syncScLikeCovers(now);
 assert.deepEqual(asked(), []);
});
