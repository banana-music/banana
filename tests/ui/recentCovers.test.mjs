// Covers in Jump back in: a song keeps the cover it played with, and one that has none, after a Mash or a restart, gets it
// back from its own service, one song at a time and twice at most.
import test, {after, beforeEach} from 'node:test';
import assert from 'node:assert/strict';
import {installEnv, localLibrary} from './env.mjs';

const env = installEnv();
globalThis.innerHeight = 800;
let id = 100;
for (const op of ['providerLookup', 'appleSearch', 'soundCloudCover']) window.banana[op] = payload => { env.calls.push([op, payload]); return ++id; };
const {onBridge, played} = await import('../../ui/js/host.js');
const {resetAddons, SPOTIFY_BROWSE} = await import('../../ui/js/addons.js');
const {Lib, loadLibrary, song, songFromMeta, store} = await import('../../ui/js/state.js');
const {ART, settleQueueArt} = await import('../../ui/js/ui/artRegistry.js');
const {songCover} = await import('../../ui/js/ui/art.js');
const {lookUpFirst, resetKeptLookups} = await import('../../ui/js/keptSongs.js');
const {RETRY_MS, WAIT_MS, resetRecentCovers, syncRecentCovers} = await import('../../ui/js/recentCovers.js');
const {resetScLikeCovers, syncScLikeCovers} = await import('../../ui/js/scLikeCovers.js');
const {S} = await import('../../ui/js/state.js');
const {AP} = await import('../../ui/js/apple.js');
const {setRoute} = await import('../../ui/js/router.js');
const {measureCols} = await import('../../ui/js/views/shared.js');
env.el('#view').clientWidth = 1340;
measureCols();

const path = n => '/art/' + String(n).padStart(32, 'a') + '.jpg';
const ref = n => 'spotify:track:' + String(n).padStart(22, 'A');
const track = n => ({identity: {addon: {source: 'spotify', id: ref(n)}}, title: 'Spotify ' + n, artist: 'Someone', album: 'Album', durationMs: 200000});
const spotifySong = n => songFromMeta(track(n));
const appleMeta = n => ({identity: {catalog: String(n)}, title: 'Apple ' + n, artist: 'Julia Wolf', album: 'Album', durationMs: 200000});
function appleSong(n) { const sid = songFromMeta(appleMeta(n)); song(sid).apple = true; return sid; }
const spotifyAddon = (state = 'signedIn') => ({op: 'addons', payload: {addons: [{id: 'spotify-librespot', name: 'Spotify (unofficial)', version: '0.2.1', kind: 'provider', source: 'spotify', official: true,
 capabilities: ['search', 'resolve', 'browse', 'account', 'play'], disclaimer: 'Unofficial.', state: 'on', account: {state, display: 'a'}}]}});
const asks = op => env.take().filter(([name]) => name === op).map(([, p]) => p);
const answer = (n, problem) => onBridge({op: 'providerLookup', payload: {source: 'spotify', query_id: id, ...(problem ? {problem} : {track: track(n)})}});
const cover = n => onBridge({op: 'providerBrowseArt', payload: {source: 'spotify', query_id: id, covers: [{index: 1, art_url: path(n)}]}});

// A search still waiting would keep the test run open.
after(() => onBridge({op: 'appleStatus', payload: {state: 'signedOut'}}));
beforeEach(() => {
 setRoute({name: 'home'});
 resetAddons(); resetKeptLookups(); resetRecentCovers(); resetScLikeCovers();
 loadLibrary(localLibrary([{id: 'al.one', size: 1}]));
 store.recent = [];
 SPOTIFY_BROWSE.following = false;
 S.cur = null; S.up = [];
 env.take();
});

test('an Apple Music song that only the queue had a cover for keeps it in Jump back in after it left the queue', () => {
 const sid = appleSong(11);
 S.cur = {key: 5, song: sid};
 ART.entries.set(5, 'a'.repeat(32));
 ART.tokens.set('a'.repeat(32), {token: 'a'.repeat(32), revision: 1, state: 'ready', path: path(1)});
 settleQueueArt();
 played(sid);
 assert.equal(songCover(sid).art, path(1));
 S.cur = null;
 settleQueueArt();
 assert.equal(songCover(sid).art, path(1), 'a song a Mash brought has no other cover');
 // The account going takes it, as it takes every picture of that account from the queue.
 const other = appleSong(12);
 S.cur = {key: 6, song: other};
 ART.entries.set(6, 'a'.repeat(32));
 settleQueueArt();
 settleQueueArt(true);
 assert.ok(songCover(other).art, 'still in the queue');
 ART.entries.clear();
 settleQueueArt(true);
 assert.equal(songCover(other).art, undefined);
});

test('Spotify songs without a cover are looked up one at a time and take the picture that follows', () => {
 onBridge(spotifyAddon());
 for (const n of [1, 2]) played(spotifySong(n));
 env.take();
 syncRecentCovers(1000);
 assert.deepEqual(asks('providerLookup'), [{source: 'spotify', ref: ref(2)}]);
 syncRecentCovers(1001);
 assert.deepEqual(asks('providerLookup'), [], 'one at a time');
 answer(2); cover(2);
 assert.equal(song(spotifySong(2)).art, path(2));
 syncRecentCovers(1002);
 assert.deepEqual(asks('providerLookup'), [{source: 'spotify', ref: ref(1)}]);
 answer(1); cover(1);
 syncRecentCovers(1003);
 assert.deepEqual(asks('providerLookup'), [], 'every card has its cover');
});

test('a song without an answer is asked for twice, and a slow-down, a sign-out or a followed Mash asks for nothing', () => {
 onBridge(spotifyAddon());
 played(spotifySong(3));
 env.take();
 let now = 1000;
 for (let n = 0; n < 4; n++) { syncRecentCovers(now); if (n < 2) answer(3, 'offline'); now += RETRY_MS; }
 assert.equal(asks('providerLookup').length, 2);

 played(spotifySong(4));
 SPOTIFY_BROWSE.following = true;
 syncRecentCovers(now);
 assert.deepEqual(asks('providerLookup'), []);
 SPOTIFY_BROWSE.following = false;
 syncRecentCovers(now);
 answer(4, 'rateLimited');
 played(spotifySong(5));
 syncRecentCovers(now + RETRY_MS);
 assert.deepEqual(asks('providerLookup'), [{source: 'spotify', ref: ref(4)}], 'nothing after a slow-down');

 resetRecentCovers();
 onBridge(spotifyAddon('signedOut'));
 syncRecentCovers(now);
 assert.deepEqual(asks('providerLookup'), []);
});

test('a press on a song whose cover is on its way plays with that answer, and one that waits for a cover asks again when pressed', () => {
 onBridge(spotifyAddon());
 const sid = spotifySong(6);
 song(sid).kept = true;
 played(sid);
 env.take();
 syncRecentCovers(1000);
 const plays = [];
 assert.equal(lookUpFirst(sid, found => plays.push(found)), true);
 assert.equal(asks('providerLookup').length, 1, 'the press shares the lookup');
 answer(6);
 assert.deepEqual(plays, [sid]);
 cover(6);
 assert.equal(song(sid).art, path(6));

 const next = spotifySong(7);
 song(next).kept = true;
 played(next);
 syncRecentCovers(2000);
 answer(7); cover(7);
 assert.equal(song(next).art, path(7));
 assert.equal(song(next).kept, true, 'the host is asked again before it plays');
});

test('an Apple Music song is searched for once and its search leaves the kept answers', () => {
 onBridge({op: 'appleStatus', payload: {state: 'connected'}});
 AP.cache.clear();
 const sid = appleSong(21);
 song(sid).kept = true;
 played(sid);
 env.take();
 syncRecentCovers(1000);
 assert.equal(asks('appleSearch').length, 1);
 onBridge({op: 'appleSearchResults', payload: {query_id: id, tracks: [appleMeta(21)]}});
 assert.equal(song(sid).kept, true);
 assert.equal(AP.cache.size, 1, 'its cover is named by this answer');
 song(sid).thumb = song(sid).art = path(8);
 syncRecentCovers(1001);
 assert.equal(AP.cache.size, 0);
 // Without a cover the next song gets its turn after a while.
 const other = appleSong(22), third = appleSong(23);
 played(other); played(third);
 syncRecentCovers(2000);
 syncRecentCovers(2000 + WAIT_MS);
 assert.deepEqual(asks('appleSearch').map(p => p.query), ['Apple 23 Julia Wolf', 'Apple 22 Julia Wolf']);
});

test('a SoundCloud song that played in this run asks for its cover by its link', () => {
 const link = 'https://soundcloud.com/uploader/song';
 Lib.songs.set('sc.9', {id: 'sc.9', title: 'Song', artistName: 'Uploader', durationMs: 1000, identity: {soundCloud: link}, transient: true, sc: {link, sound: null}});
 const view = env.el('#view'), box = {top: 0, bottom: 40, left: 0, right: 900};
 view.getBoundingClientRect = () => ({top: 0, bottom: 600, left: 0, right: 900});
 view.querySelectorAll = selector => selector.includes('.card[data-song^="sc."]') ? [{getAttribute: () => 'sc.9', getBoundingClientRect: () => box}] : [];
 syncScLikeCovers(100000);
 assert.deepEqual(asks('soundCloudCover'), [{link}]);
 onBridge({op: 'soundCloudCover', payload: {link, art_url: path(9)}});
 assert.equal(song('sc.9').art, path(9));
 view.querySelectorAll = () => [];
});
