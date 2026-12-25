// Covers of Spotify playlists that come without a picture: Banana reads such a playlist's page in the background, one at a time
// and after everything else, and Home and the sidebar show the picture of that page, its first song's cover.
import test, {mock} from 'node:test';
import assert from 'node:assert/strict';
import {installEnv} from './env.mjs';

const env = installEnv();
const {onBridge} = await import('../../ui/js/host.js');
const {providerCollectionState, requestProviderArtist, resetAddons} = await import('../../ui/js/addons.js');
const {SPL} = await import('../../ui/js/spotifyLikes.js');
const {SPP, retrySpotifyPlaylists} = await import('../../ui/js/spotifyPlaylists.js');
const {SIDEBAR} = await import('../../ui/js/providers.js');
const {store} = await import('../../ui/js/state.js');
const {setRoute} = await import('../../ui/js/router.js');
const {renderPlaylists} = await import('../../ui/js/views/sidebar.js');
const {viewSpotifyPlaylist} = await import('../../ui/js/views/spotify.js');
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
const reads = () => env.take().filter(([op]) => op === 'providerCollection').map(([, p]) => p.ref);
const list = (items, extra = {}) => onBridge({op: 'providerLibrary', payload: {source: 'spotify', query_id: SPP.busy.request, list: 'playlists', collections: items, failed: false, ...extra}});
const likes = extra => onBridge({op: 'providerLibrary', payload: {source: 'spotify', query_id: SPL.busy.request, list: 'likes', tracks: [], failed: false, ...extra}});
const art = (query_id, covers) => onBridge({op: 'providerBrowseArt', payload: {source: 'spotify', query_id, covers: covers.map(([index, n]) => ({index, art_url: path(n)}))}});
const requestOf = n => providerCollectionState('spotify', ref(n)).request;
/* The page of playlist n as the host sends it: the picture at place 0 is the first song's cover. */
function page(n, cover = n) {
 const request = requestOf(n);
 onBridge({op: 'providerCollection', payload: {source: 'spotify', query_id: request, collection: playlist(n), tracks: [track(n), track(n + 100)], failed: false}});
 if (cover) art(request, [[0, cover], [1, cover]]);
}
const refused = (n, problem) => onBridge({op: 'providerCollection', payload: {source: 'spotify', query_id: requestOf(n), failed: true, ...(problem ? {problem} : {})}});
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
/* The sidebar's rows stand 60 px apart in a box that shows `seen` of them. */
function sidebar(ns, seen) {
 const box = env.el('#pllist'), was = globalThis.document.querySelectorAll, rect = box.getBoundingClientRect;
 box.getBoundingClientRect = () => ({top: 0, bottom: seen * 60});
 globalThis.document.querySelectorAll = s => s.startsWith('#pllist .plr') ? ns.map((n, i) => ({dataset: {id: 'spl:' + id22(n)}, getBoundingClientRect: () => ({top: i * 60, bottom: i * 60 + 60, height: 60})})) : [];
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
 assert.deepEqual(reads(), [ref(1)]);
 wait(5000);
 assert.deepEqual(reads(), [], 'one at a time');
 page(1, 51);
 assert.equal(SIDEBAR.spotify.rows[0].art, path(51));
 assert.ok(spotifyHomeDraw().body.includes('src="' + path(51) + '"'), 'Home shows it');
 renderPlaylists();
 assert.ok(env.el('#pllist').innerHTML.includes('src="' + path(51) + '"'), 'and so does the sidebar');
 wait(3000);
 assert.deepEqual(reads(), [ref(3)], 'the second has a picture of its own');
 page(3, 53);
 wait(60000);
 assert.deepEqual(reads(), [], 'an empty playlist is not read, and nothing twice');
 assert.deepEqual(SIDEBAR.spotify.rows.map(r => r.art), [path(51), path(72), path(53), undefined]);
 // The page that was read is the one a click opens.
 setRoute({name: 'spotifyPlaylist', id: id22(1)});
 assert.match(viewSpotifyPlaylist(id22(1)), /<h1>Playlist 1<\/h1>/);
 assert.deepEqual(reads(), []);
});

timed('the liked songs and the artist pages come first', () => {
 setRoute({name: 'search'});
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
 assert.deepEqual(reads(), [ref(1)]);
});

timed('slow down or a refused sign-in ends it until the next sign-in, whichever request was told so', () => {
 for (const problem of ['rateLimited', 'signedOut']) {
  start();
  list([playlist(1), playlist(2)]);
  wait(6000);
  assert.deepEqual(reads(), [ref(1)]);
  refused(1, problem);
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
  assert.deepEqual(reads(), [ref(1)], 'a new sign-in');
 }
 start('search');
 list([playlist(1)]);
 setRoute({name: 'home'});
 spotifyHomeDraw();
 likes({failed: true, problem: 'rateLimited'});
 wait(60000);
 assert.deepEqual(reads(), [], 'the liked songs were asked to wait');
});

timed('a page that failed unseen is let go, so a click asks again; one playlist without a page does not hold up the next', () => {
 start();
 list([playlist(1), playlist(2), playlist(3)]);
 wait(6000);
 refused(1, 'notFound');
 wait(1500);
 assert.equal(providerCollectionState('spotify', ref(1)), null);
 assert.deepEqual(reads(), [ref(1), ref(2)]);
 refused(2, 'offline');
 wait(60000);
 assert.deepEqual(reads(), [], 'without a connection it stops for now');
 setRoute({name: 'spotifyPlaylist', id: id22(2)});
 assert.match(viewSpotifyPlaylist(id22(2)), /Loading from Spotify/);
 assert.deepEqual(reads(), [ref(2)]);
 page(2);
 setRoute({name: 'home'});
 spotifyHomeDraw();
 wait(2000);
 assert.deepEqual(reads(), [ref(3)], 'and goes on when Home is drawn again');
});

timed('away from Home only the playlists the sidebar shows are read, eight at most for a sign-in', () => {
 const ns = Array.from({length: 12}, (_, i) => i + 1);
 start('search');
 let undo = sidebar(ns, 2);
 try {
  list(ns.map(n => playlist(n)));
  const read = [];
  const all = () => { for (let i = 0; i < 20; i++) { wait(6000); for (const r of reads()) { const n = Number(r.slice(-8)); read.push(n); page(n); } } };
  all();
  assert.deepEqual(read, [1, 2]);
  undo();
  undo = sidebar(ns, 12);
  renderPlaylists();
  all();
  assert.deepEqual(read, [1, 2, 3, 4, 5, 6, 7, 8]);
  assert.equal(SIDEBAR.spotify.rows.filter(r => r.art).length, 8);
 } finally { undo(); }
});

timed('a list that starts over keeps the covers; another account or Hide my Spotify library drops them', () => {
 start();
 list([playlist(1)], {next: 'h1'});
 list([playlist(2)], {next: 'h2'});
 onBridge({op: 'providerLibrary', payload: {source: 'spotify', query_id: SPP.busy.request, list: 'playlists', failed: true, problem: 'offline'}});
 assert.ok(retrySpotifyPlaylists());
 list([]);
 wait(6000);
 page(1); wait(2000); page(2); wait(2000);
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
