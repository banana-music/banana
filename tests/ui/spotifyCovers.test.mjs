// Covers of Spotify playlists that come without a picture: Banana asks for the cover of such a playlist's page in the
// background, one at a time and after everything else, and Home and the sidebar show it: its first song's cover.
import test, {mock} from 'node:test';
import assert from 'node:assert/strict';
import {installEnv} from './env.mjs';

const env = installEnv();
const {onBridge} = await import('../../ui/js/host.js');
const {followSession, providerCollectionState, requestProviderArtist, resetAddons} = await import('../../ui/js/addons.js');
const {SPL} = await import('../../ui/js/spotifyLikes.js');
const {SPP, retrySpotifyPlaylists} = await import('../../ui/js/spotifyPlaylists.js');
const {SIDEBAR} = await import('../../ui/js/providers.js');
const {store} = await import('../../ui/js/state.js');
const {setRoute} = await import('../../ui/js/router.js');
const {renderPlaylists} = await import('../../ui/js/views/sidebar.js');
const {viewSpotifyPlaylist} = await import('../../ui/js/views/spotify.js');
const {viewLibrary} = await import('../../ui/js/views/library.js');
const {wantSpotifyCovers} = await import('../../ui/js/spotifyCovers.js');
const {spotifyHomeDraw} = await import('../../ui/js/views/spotifyHome.js');
const {measureCols} = await import('../../ui/js/views/shared.js');
env.el('#view').clientWidth = 1340;
measureCols();

const spotify = (extra = {}) => ({
 id: 'spotify-librespot', name: 'Spotify (unofficial)', version: '0.1.3', kind: 'provider', source: 'spotify', official: true,
 capabilities: ['search', 'resolve', 'browse', 'browseTracks', 'account', 'play', 'library'], disclaimer: 'Unofficial.', state: 'on',
 account: {state: 'signedIn', display: 'nate'}, ...extra
});
const addons = extra => onBridge({op: 'addons', payload: {addons: [spotify(extra)]}});
const settings = spotifyLibrary => onBridge({op: 'settings', payload: {mode: 'local', keepInTray: true, mediaKeys: true, volume: 50, muted: false, folders: [], scan: {state: 'idle', songs: 0, skipped: {}}, spotifyLibrary}});
const id22 = n => 'MadeUpPlaylist' + String(n).padStart(8, '0');
const ref = n => 'spotify:playlist:' + id22(n);
const playlist = (n, extra = {}) => ({id: ref(n), title: 'Playlist ' + n, kind: 'playlist', artist: 'nate', permalink: 'https://open.spotify.com/playlist/' + id22(n), trackCount: 10, ...extra});
const track = n => ({identity: {addon: {source: 'spotify', id: 'spotify:track:' + String(n).padStart(22, 'C')}}, title: 'Song ' + n, artist: 'Band', album: 'Album ' + n, durationMs: 200000});
const path = n => '/art/' + String(n).padStart(32, '0') + '.jpg';

let nextRequest = 5000;
const bridge = globalThis.window.banana;
for (const op of ['providerLibrary', 'providerCollection', 'providerArtist', 'providerArtistTracks']) bridge[op] = p => { env.calls.push([op, p]); return ++nextRequest; };
const collections = () => env.take().filter(([op]) => op === 'providerCollection').map(([, p]) => p);
/* The covers asked for since the last look, by playlist. A page the listener opens is no cover request. */
const reads = () => collections().filter(p => p.cover === true).map(p => Number(p.ref.slice(-8)));
const list = (items, extra = {}) => onBridge({op: 'providerLibrary', payload: {source: 'spotify', query_id: SPP.busy.request, list: 'playlists', collections: items, failed: false, ...extra}});
const likes = extra => onBridge({op: 'providerLibrary', payload: {source: 'spotify', query_id: SPL.busy.request, list: 'likes', tracks: [], failed: false, ...extra}});
const art = (query_id, covers) => onBridge({op: 'providerBrowseArt', payload: {source: 'spotify', query_id, covers: covers.map(([index, n]) => ({index, art_url: path(n)}))}});
/* What the host sends for a cover request: the page without its songs, then its one picture. */
function answer(n, cover = n) {
 const {id, request} = SPP.coverRead;
 assert.equal(id, id22(n));
 onBridge({op: 'providerCollection', payload: {source: 'spotify', query_id: request, collection: playlist(n), tracks: [], failed: false}});
 if (cover) art(request, [[0, cover]]);
}
const refused = problem => onBridge({op: 'providerCollection', payload: {source: 'spotify', query_id: SPP.coverRead.request, tracks: [], failed: true, ...(problem ? {problem} : {})}});
const wait = ms => { for (let t = 0; t < ms; t += 500) mock.timers.tick(500); };

/* Home open, nothing liked, and the list still on its way. */
function start(name = 'home') {
 setRoute({name: 'search'});
 resetAddons();
 store.recent = [];
 onBridge({op: 'library', payload: {local: true, artists: [], albums: [], songs: [], playlists: []}});
 settings(true);
 addons();
 setRoute({name});
 if (name === 'home') { spotifyHomeDraw(); likes(); }
 env.take();
}
function timed(name, run) {
 test(name, () => {
  mock.timers.enable({apis: ['setTimeout', 'Date'], now: 1e12});
  // The last look comes due before the clock goes, or it would never come.
  try { run(); } finally { setRoute({name: 'search'}); resetAddons(); mock.timers.tick(5000); mock.timers.reset(); }
 });
}
/* The sidebar's rows stand 60 px apart in a box that shows `seen` of them, from row `from` on. */
function sidebar(ns, seen, from = 0) {
 const box = env.el('#pllist'), was = globalThis.document.querySelectorAll, rect = box.getBoundingClientRect;
 box.getBoundingClientRect = () => ({top: 0, bottom: seen * 60});
 globalThis.document.querySelectorAll = s => s.startsWith('#pllist .plr') ? ns.map((n, i) => ({dataset: {id: 'spl:' + id22(n)}, getBoundingClientRect: () => ({top: (i - from) * 60, bottom: (i - from) * 60 + 60, height: 60})})) : [];
 return () => { globalThis.document.querySelectorAll = was; box.getBoundingClientRect = rect; };
}

timed('playlists without a picture are read one at a time, and Home and the sidebar show the first song\'s cover', () => {
 start();
 const request = SPP.busy.request;
 list([playlist(1), playlist(2), playlist(3), playlist(4, {trackCount: 0})]);
 wait(2000);
 art(request, [[2, 72]]);
 assert.deepEqual(reads(), [], 'the list\'s own pictures get time to come');
 wait(3500);
 assert.deepEqual(reads(), [], 'counted from the last one');
 wait(3000);
 assert.deepEqual(collections(), [{source: 'spotify', ref: ref(1), cover: true}]);
 wait(5000);
 assert.deepEqual(reads(), [], 'one at a time');
 answer(1, 51);
 assert.equal(SIDEBAR.spotify.rows[0].art, path(51));
 assert.ok(spotifyHomeDraw().body.includes('src="' + path(51) + '"'), 'Home shows it');
 renderPlaylists();
 assert.ok(env.el('#pllist').innerHTML.includes('src="' + path(51) + '"'), 'and so does the sidebar');
 wait(2500);
 assert.deepEqual(reads(), [], 'a pause between two');
 wait(2500);
 assert.deepEqual(reads(), [3], 'the second has a picture of its own');
 answer(3, 53);
 wait(60000);
 assert.deepEqual(reads(), [], 'an empty playlist is not read, and nothing twice');
 assert.deepEqual(SIDEBAR.spotify.rows.map(r => r.art), [path(51), path(72), path(53), undefined]);
});

timed('a cover request is no page: a click asks for the page, and an opened page brings its cover itself', () => {
 start();
 list([playlist(1), playlist(2)]);
 wait(6000);
 answer(1);
 assert.equal(providerCollectionState('spotify', ref(1)), null);
 env.take();
 // The second is opened before its turn comes.
 setRoute({name: 'spotifyPlaylist', id: id22(2)});
 assert.match(viewSpotifyPlaylist(id22(2)), /Loading from Spotify/);
 assert.deepEqual(collections(), [{source: 'spotify', ref: ref(2)}]);
 const {request} = providerCollectionState('spotify', ref(2));
 wait(5000);
 assert.deepEqual(reads(), [], 'nothing beside a page the listener waits for');
 onBridge({op: 'providerCollection', payload: {source: 'spotify', query_id: request, collection: playlist(2), tracks: [1, 2].map(track), failed: false}});
 art(request, [[0, 62], [1, 62]]);
 assert.match(viewSpotifyPlaylist(id22(2)), /Song 2/);
 assert.equal(SIDEBAR.spotify.rows[1].art, path(62));
 setRoute({name: 'home'});
 spotifyHomeDraw();
 wait(20000);
 assert.deepEqual(reads(), []);
});

timed('the liked songs and the artist pages come first', () => {
 start('search');
 list([playlist(1)]);
 setRoute({name: 'home'});
 spotifyHomeDraw();
 assert.ok(SPL.busy);
 wait(8000);
 assert.deepEqual(reads(), []);
 likes();
 requestProviderArtist('spotify', 'spotify:artist:' + 'MadeUpArtist0000000001');
 wait(8000);
 assert.deepEqual(reads(), []);
 onBridge({op: 'providerArtist', payload: {source: 'spotify', query_id: nextRequest, failed: true, problem: 'notFound'}});
 wait(2000);
 assert.deepEqual(reads(), [1]);
});

timed('slow down or a refused sign-in ends it until the next sign-in, whichever request was told so', () => {
 for (const problem of ['rateLimited', 'signedOut']) {
  start();
  list([playlist(1), playlist(2)]);
  wait(6000);
  assert.deepEqual(reads(), [1]);
  refused(problem);
  wait(600000);
  spotifyHomeDraw();
  wait(5000);
  assert.deepEqual(reads(), [], problem);
  addons({account: {state: 'signedOut'}});
  addons();
  spotifyHomeDraw();
  likes();
  list([playlist(1), playlist(2)]);
  wait(6000);
  assert.deepEqual(reads(), [1], 'a new sign-in');
 }
 start('search');
 list([playlist(1)]);
 setRoute({name: 'home'});
 spotifyHomeDraw();
 likes({failed: true, problem: 'rateLimited'});
 wait(60000);
 assert.deepEqual(reads(), [], 'the liked songs were asked to wait');
});

timed('one playlist without a page, or without an answer, does not hold up the next; no connection stops it for now', () => {
 start();
 list([1, 2, 3, 4].map(n => playlist(n)));
 wait(6000);
 refused('notFound');
 wait(5000);
 assert.deepEqual(reads(), [1, 2]);
 wait(22000);
 assert.deepEqual(reads(), [3], 'the second never answered');
 refused('offline');
 wait(60000);
 assert.deepEqual(reads(), []);
 spotifyHomeDraw();
 wait(2000);
 assert.deepEqual(reads(), [4], 'and goes on when Home is drawn again');
});

timed('Library checks the visible cards at read time and shares the sidebar limit of 40', () => {
 start('search');
 const page = {name: 'library', source: 'spotify', section: 'playlists'};
 setRoute(page);
 const main = env.el('#main'), bar = env.el('#topbar');
 const original = [main.getBoundingClientRect, bar.getBoundingClientRect, document.querySelectorAll];
 let offset = 0;
 try {
  main.getBoundingClientRect = () => ({left: 0, top: 0, right: 500, bottom: 300});
  bar.getBoundingClientRect = () => ({bottom: 100});
  document.querySelectorAll = selector => selector === '#view .open[data-route="spotifyPlaylist"]' ?
   [1, 2, 3, 4, 5].map(n => ({dataset: {id: id22(n)}, getBoundingClientRect: () => ({
    height: 100, width: 100, top: (n - 1) * 100 - offset, bottom: n * 100 - offset, left: 0, right: 100
   })})) : [];
  list([1, 2, 3, 4, 5].map(n => playlist(n)));
  wait(6000);
  assert.deepEqual(reads(), [2], 'the first cover is behind the search bar');
  wait(5000);
  assert.deepEqual(reads(), [], 'one at a time');
  answer(2);
  assert.ok(viewLibrary(page).includes(path(2)));
  offset = 200;
  wait(5000);
  assert.deepEqual(reads(), [4], 'the third card scrolled out while waiting');
  answer(4);
  setRoute({name: 'search'});
  wait(6000);
  assert.deepEqual(reads(), [], 'no reads after leaving Library');
  setRoute(page);
  for (let i = 0; i < 38; i++) SPP.coverAsked.add(id22(i + 10));
  wantSpotifyCovers();
  wait(6000);
  assert.deepEqual(reads(), [], 'the existing allowance is spent');
 } finally { [main.getBoundingClientRect, bar.getBoundingClientRect, document.querySelectorAll] = original; }
});

timed('away from Home only the playlists the sidebar shows are read, more as it is scrolled, 40 at most for a sign-in', () => {
 const ns = Array.from({length: 50}, (_, i) => i + 1);
 start('search');
 let undo = sidebar(ns, 2);
 try {
  list(ns.map(n => playlist(n)));
  const read = [];
  const all = () => { for (let i = 0; i < 60; i++) { wait(5000); for (const n of reads()) { read.push(n); answer(n); } } };
  all();
  assert.deepEqual(read, [1, 2]);
  undo();
  undo = sidebar(ns, 3, 10);
  renderPlaylists();
  all();
  assert.deepEqual(read, [1, 2, 11, 12, 13], 'the rows in view, not those scrolled past');
  undo();
  undo = sidebar(ns, 50);
  renderPlaylists();
  all();
  assert.equal(read.length, 40);
  assert.equal(new Set(read).size, 40);
  assert.equal(SIDEBAR.spotify.rows.filter(r => r.art).length, 40);
 } finally { undo(); }
});

timed('a list that starts over keeps the covers; another account or Hide my Spotify library drops them', () => {
 start();
 list([playlist(1), playlist(2)]);
 wait(6000);
 answer(1); wait(5000); answer(2); wait(2000);
 env.take();
 SPP.state = 'failed'; SPP.problem = 'notFound';
 assert.ok(retrySpotifyPlaylists());
 list([playlist(1), playlist(2)]);
 assert.deepEqual(SIDEBAR.spotify.rows.map(r => r.art), [path(1), path(2)]);
 wait(60000);
 assert.deepEqual(reads(), []);
 settings(false);
 assert.equal(SPP.covers.size, 0);
 wait(60000);
 assert.deepEqual(reads(), [], 'nothing while the library is hidden');
 settings(true);
 addons({account: {state: 'signedIn', display: 'someone else'}});
 list([playlist(1)]);
 assert.equal(SIDEBAR.spotify.rows[0].art, undefined);
});

timed('no cover is read while a Listen together session is followed; the one on its way still shows, and the rest come after it', () => {
 start();
 list([playlist(1), playlist(2)]);
 wait(6000);
 assert.deepEqual(reads(), [1]);
 followSession(true);
 answer(1);
 assert.equal(SIDEBAR.spotify.rows[0].art, path(1));
 wait(120000);
 assert.deepEqual(reads(), []);
 followSession(false);
 wait(6000);
 assert.deepEqual(reads(), [2]);
});

timed('the answer to a cover request of the account before says nothing', () => {
 start();
 list([playlist(1)]);
 wait(6000);
 const {request} = SPP.coverRead;
 addons({account: {state: 'signedIn', display: 'someone else'}});
 list([playlist(1)]);
 art(request, [[0, 9]]);
 assert.equal(SIDEBAR.spotify.rows[0].art, undefined);
});
