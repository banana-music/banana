// Spotify More from shelves on Home: up to three artists of the Spotify songs played in this run, read from their artist
// pages one at a time, and none more once Spotify refuses the sign-in or asks Banana to wait.
import test, {mock} from 'node:test';
import assert from 'node:assert/strict';
import {installEnv} from './env.mjs';

const env = installEnv();
const {onBridge} = await import('../../ui/js/host.js');
const {resetAddons} = await import('../../ui/js/addons.js');
const {Lib, songFromMeta, store} = await import('../../ui/js/state.js');
const {viewHome} = await import('../../ui/js/views/home.js');
const {SPH, playedArtists, spotifyHomeDraw} = await import('../../ui/js/views/spotifyHome.js');
const {setRoute} = await import('../../ui/js/router.js');
const {measureCols} = await import('../../ui/js/views/shared.js');
env.el('#view').clientWidth = 1340;
measureCols();

const CAPS = ['search', 'resolve', 'browse', 'browseTracks', 'account', 'play', 'library'];
const spotify = (extra = {}) => ({id: 'spotify-librespot', name: 'Spotify (unofficial)', version: '0.1.3', kind: 'provider', source: 'spotify', official: true, capabilities: CAPS, disclaimer: 'Unofficial.', state: 'on', account: {state: 'signedIn', display: 'nate'}, ...extra});
const settings = spotifyLibrary => onBridge({op: 'settings', payload: {mode: 'local', keepInTray: true, mediaKeys: true, volume: 50, muted: false, folders: [], scan: {state: 'idle', songs: 0, skipped: {}}, spotifyLibrary}});
let nextRequest = 2000;
const bridge = globalThis.window.banana;
for (const op of ['providerArtist', 'providerCollection', 'providerLibrary', 'providerArtistTracks']) bridge[op] = p => { env.calls.push([op, p]); return ++nextRequest; };
const asked = () => env.take().filter(([op]) => op === 'providerArtist').map(([, p]) => p.ref);

const ART = n => 'MadeUpArtist' + String(n).padStart(10, '0');
/* A Spotify song played in this run, credited to made-up artist n. */
function played(n, title = 'Song ' + n) {
 const track = {identity: {addon: {source: 'spotify', id: 'spotify:track:' + String(n).padStart(22, 'H')}}, title, artist: 'Artist ' + n, album: 'Album', durationMs: 200000};
 const id = songFromMeta(track);
 Lib.songs.get(id).addonArtists = [{id: ART(n), name: 'Artist ' + n}];
 store.recent.unshift(id);
 return id;
}
const album = (n, k, day) => ({id: 'spotify:album:' + ('Alb' + n + 'x' + k).padEnd(22, '0'), title: 'Record ' + n + '.' + k, kind: 'album', artist: 'Artist ' + n, permalink: 'https://open.spotify.com/album/' + ('Alb' + n + 'x' + k).padEnd(22, '0'), releaseDate: day, trackCount: 10});
const artistPage = (n, collections, extra = {}) => onBridge({op: 'providerArtist', payload: {source: 'spotify', query_id: nextRequest, artist: {id: 'spotify:artist:' + ART(n), name: 'Artist ' + n, permalink: 'https://open.spotify.com/artist/' + ART(n)}, tracks: [], collections, failed: false, ...extra}});
const refused = problem => onBridge({op: 'providerArtist', payload: {source: 'spotify', query_id: nextRequest, failed: true, problem}});

function start(addon = spotify(), library = true) {
 setRoute({name: 'home'});
 resetAddons();
 store.recent = [];
 Object.assign(SPH, {key: null, stopped: false, asked: new Set()});
 onBridge({op: 'library', payload: {local: true, artists: [], albums: [], songs: [], playlists: []}});
 settings(library);
 onBridge({op: 'addons', payload: {addons: [addon]}});
 env.take();
}

test('nothing is asked and no section shows before a Spotify song was played', () => {
 start();
 assert.equal(spotifyHomeDraw(), null);
 assert.deepEqual(asked(), []);
 assert.doesNotMatch(viewHome(), /src-spotify/);
});

test('the artists of the songs played come newest first, each once, at most three', () => {
 start();
 for (const n of [1, 2, 1, 3, 4]) played(n);
 assert.deepEqual(playedArtists().map(a => a.name), ['Artist 4', 'Artist 3', 'Artist 1']);
});

test('one artist page at a time; each shelf shows that artist\'s own releases, newest first', () => {
 start();
 played(1); played(2);
 let draw = spotifyHomeDraw();
 assert.deepEqual(asked(), ['spotify:artist:' + ART(2)], 'the newest played artist first, alone');
 assert.equal(draw.busy, true);
 assert.match(draw.body, /More from Artist 2/, 'a placeholder holds the place of the first shelf');
 spotifyHomeDraw();
 assert.deepEqual(asked(), [], 'not a second request while one is on its way');
 artistPage(2, [album(2, 1, '2019-05-01'), album(2, 2, '2024-02-02'), {...album(2, 3, '2025-01-01'), artist: 'Someone Else', appearsOn: true}]);
 draw = spotifyHomeDraw();
 assert.deepEqual(asked(), ['spotify:artist:' + ART(1)], 'then the next one');
 const titles = [...draw.body.matchAll(/Record 2\.(\d)/g)].map(m => m[1]);
 assert.deepEqual([...new Set(titles)], ['2', '1'], 'newest first, without the releases it only appears on');
 assert.match(draw.body, /data-route="spotifyArtist" data-id="MadeUpArtist0000000002"/, 'the heading opens the artist');
 artistPage(1, [album(1, 1, '2020-01-01')]);
 draw = spotifyHomeDraw();
 assert.equal(draw.busy, false);
 const head = n => draw.body.indexOf('data-route="spotifyArtist" data-id="' + ART(n) + '"');
 assert.ok(head(2) >= 0 && head(2) < head(1), 'the newest played artist first');
 assert.match(draw.body, /<span class="by">More from<\/span> <span class="who"><span class="ellipsis">Artist 2</);
 const home = viewHome();
 assert.match(home, /aria-labelledby="src-spotify"/, 'the Spotify section with its logo');
});

test('an artist without releases, or whose page failed, has no shelf; asking for the rest goes on', () => {
 start();
 played(1); played(2); played(3);
 spotifyHomeDraw();
 assert.deepEqual(asked(), ['spotify:artist:' + ART(3)]);
 artistPage(3, []);
 spotifyHomeDraw();
 assert.deepEqual(asked(), ['spotify:artist:' + ART(2)]);
 refused('notFound');
 let draw = spotifyHomeDraw();
 assert.deepEqual(asked(), ['spotify:artist:' + ART(1)]);
 artistPage(1, [album(1, 1, '2020-01-01')]);
 draw = spotifyHomeDraw();
 assert.doesNotMatch(draw.body, /data-id="MadeUpArtist000000000[23]"/);
 assert.match(draw.body, /data-id="MadeUpArtist0000000001"/);
});

test('once Spotify asks Banana to wait, or refuses the sign-in, no more pages are asked for this sign-in', () => {
 for (const problem of ['rateLimited', 'signedOut']) {
  start();
  played(1); played(2);
  spotifyHomeDraw();
  assert.deepEqual(asked(), ['spotify:artist:' + ART(2)]);
  refused(problem);
  const draw = spotifyHomeDraw();
  assert.deepEqual(asked(), [], problem);
  assert.equal(draw, null, 'no shelf and no placeholder');
  assert.equal(SPH.stopped, true);
 }
 // Another account asks again, also for the page the account before was refused.
 onBridge({op: 'addons', payload: {addons: [spotify({account: {state: 'signedIn', display: 'other'}})]}});
 env.take();
 spotifyHomeDraw();
 assert.equal(SPH.stopped, false);
 assert.deepEqual(asked(), ['spotify:artist:' + ART(2)]);
 artistPage(2, [album(2, 1, '2019-05-01')]);
 assert.match(spotifyHomeDraw().body, /data-id="MadeUpArtist0000000002"/);
});

test('without Show my Spotify library chosen the section offers it; with the add-on off or signed out there is none', () => {
 start(spotify(), false);
 played(1);
 const draw = spotifyHomeDraw();
 assert.match(draw.body, /data-act="showSpotifyLibrary"/);
 start(spotify({account: {state: 'signedOut'}}));
 played(1);
 assert.equal(spotifyHomeDraw(), null);
 assert.deepEqual(asked(), [], 'no artist page while signed out');
 start(spotify({state: 'off'}));
 played(1);
 assert.equal(spotifyHomeDraw(), null);
});

test('nothing of the shelves is saved', async () => {
 start();
 played(1);
 spotifyHomeDraw();
 artistPage(1, [album(1, 1, '2020-01-01')]);
 spotifyHomeDraw();
 const {listenerDocument} = await import('../../ui/js/state.js');
 const {accountId, madeUpId} = await import('../../ui/js/logic/listenerData.js');
 const doc = JSON.stringify(listenerDocument(id => !madeUpId(id) && !accountId(id)));
 assert.doesNotMatch(doc, /Record 1\.1|MadeUpArtist/);
});

test('signing in again with the same account brings the shelves back; an account check does not', () => {
 start();
 played(1);
 spotifyHomeDraw();
 refused('rateLimited');
 assert.equal(spotifyHomeDraw(), null);
 // A check of the account (the add-on restarting or asking again) keeps the stop.
 onBridge({op: 'addons', payload: {addons: [spotify({account: {state: 'checking'}})]}});
 onBridge({op: 'addons', payload: {addons: [spotify()]}});
 env.take();
 spotifyHomeDraw();
 assert.deepEqual(asked(), [], 'still stopped after a check');
 // A sign-out and a sign-in with the same name start a new round. The sign-out also takes the Spotify songs out of
 // what was played, so a song is played again.
 onBridge({op: 'addons', payload: {addons: [spotify({account: {state: 'signedOut'}})]}});
 onBridge({op: 'addons', payload: {addons: [spotify()]}});
 env.take();
 played(1);
 spotifyHomeDraw();
 assert.deepEqual(asked(), ['spotify:artist:' + ART(1)]);
 assert.equal(SPH.stopped, false);
});

test('a refusal of an artist page the listener opened stops the shelves too, also while Home is closed', async () => {
 const {requestProviderArtist} = await import('../../ui/js/addons.js');
 start();
 played(1); played(2);
 // Not on Home: the listener opens an artist page, and Spotify asks Banana to wait.
 setRoute({name: 'spotifyArtist', id: ART(9)});
 requestProviderArtist('spotify', 'spotify:artist:' + ART(9));
 env.take();
 refused('rateLimited');
 setRoute({name: 'home'});
 assert.equal(spotifyHomeDraw(), null, 'no placeholder and no shelf');
 assert.deepEqual(asked(), [], 'Home does not ask for its own pages after that');
 assert.equal(SPH.stopped, true);
});

test('an artist page that times out takes its placeholder away and lets the next artist be asked for', () => {
 mock.timers.enable({apis: ['setTimeout']});
 try {
  start();
  played(1); played(2);
  const rendered = () => env.take().length;
  spotifyHomeDraw();
  assert.deepEqual(asked(), ['spotify:artist:' + ART(2)]);
  env.el('#view').innerHTML = '';
  mock.timers.tick(16000);
  assert.notEqual(env.el('#view').innerHTML, '', 'Home is drawn again when the page gives up');
  const draw = spotifyHomeDraw();
  assert.deepEqual(asked(), ['spotify:artist:' + ART(1)], 'the next artist is asked for');
  assert.equal(draw.busy, true);
  void rendered;
 } finally {
  mock.timers.reset();
 }
});

test('a kept sign-in that turns out dead after a check, and a sign-in again, brings the shelves back too', () => {
 start();
 played(1);
 spotifyHomeDraw();
 refused('signedOut');
 assert.equal(spotifyHomeDraw(), null);
 // The add-on restarts, checks the kept sign-in and finds it dead; then the listener signs in again.
 for (const state of ['checking', 'signedOut']) onBridge({op: 'addons', payload: {addons: [spotify({account: {state}})]}});
 env.take();
 onBridge({op: 'addons', payload: {addons: [spotify()]}});
 played(1);
 spotifyHomeDraw();
 assert.deepEqual(asked(), ['spotify:artist:' + ART(1)], 'Home, drawn again on the sign-in, asks again');
 assert.equal(SPH.stopped, false);
});
