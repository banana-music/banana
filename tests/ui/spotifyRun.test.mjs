// Play and Shuffle on a Spotify playlist take the whole playlist: the list starts with the songs the page has, and the rest
// follows a page at a time, only after the press, and stops when the listener chooses something else.
import test, {mock} from 'node:test';
import assert from 'node:assert/strict';
import {installEnv} from './env.mjs';

const env = installEnv();
const {A, onBridge, send} = await import('../../ui/js/host.js');
const {resetAddons} = await import('../../ui/js/addons.js');
globalThis.__addons = await import('../../ui/js/addons.js');
const {MAX_RUN_SONGS, RUN, stopSpotifyRun} = await import('../../ui/js/spotifyRun.js');
const {listenerDocument, store} = await import('../../ui/js/state.js');
const {accountId, madeUpId} = await import('../../ui/js/logic/listenerData.js');
const {viewSpotifyPlaylist} = await import('../../ui/js/views/spotify.js');
const {setRoute} = await import('../../ui/js/router.js');
const {ctxs, measureCols} = await import('../../ui/js/views/shared.js');
env.el('#view').clientWidth = 1340;
measureCols();
mock.timers.enable({apis: ['setTimeout']});

const CAPS = ['search', 'resolve', 'browse', 'browseTracks', 'account', 'play', 'library'];
const spotify = (extra = {}) => ({id: 'spotify-librespot', name: 'Spotify (unofficial)', version: '0.1.3', kind: 'provider', source: 'spotify', official: true, capabilities: CAPS, disclaimer: 'Unofficial.', state: 'on', account: {state: 'signedIn', display: 'nate'}, ...extra});
const settings = spotifyLibrary => onBridge({op: 'settings', payload: {mode: 'local', keepInTray: true, mediaKeys: true, volume: 50, muted: false, folders: [], scan: {state: 'idle', songs: 0, skipped: {}}, spotifyLibrary}});
const PID = 'MadeUpPlaylist00000077', REF = 'spotify:playlist:' + PID;
const track = n => ({identity: {addon: {source: 'spotify', id: 'spotify:track:' + String(n).padStart(22, 'R')}}, title: 'Song ' + n, artist: 'Band', album: 'Album', durationMs: 200000});
const range = (from, to) => Array.from({length: to - from + 1}, (_, i) => track(from + i));
let nextRequest = 1000;
const bridge = globalThis.window.banana;
for (const op of ['providerLibrary', 'providerCollection', 'providerArtist', 'providerArtistTracks']) bridge[op] = p => { env.calls.push([op, p]); return ++nextRequest; };
const sent = op => env.take().filter(([name]) => name === op).map(([, p]) => p);
const titles = parts => parts.flatMap(p => (p.tracks || []).map(t => t.title));
const page = (tracks, next) => onBridge({op: 'providerArtistTracks', payload: {source: 'spotify', query_id: nextRequest, tracks, ...(next ? {next} : {}), failed: false}});

/* A 132-song playlist whose page holds its first 50, and the listener not on that page (so it asks for nothing itself). */
function open(total = 132) {
 stopSpotifyRun();
 setRoute({name: 'search'});
 resetAddons();
 onBridge({op: 'library', payload: {local: true, artists: [], albums: [], songs: [], playlists: []}});
 settings(true);
 onBridge({op: 'addons', payload: {addons: [spotify()]}});
 onBridge({op: 'providerLibrary', payload: {source: 'spotify', query_id: nextRequest, list: 'playlists', collections: [{id: REF, title: 'Long one', kind: 'playlist', artist: 'nate', permalink: 'https://open.spotify.com/playlist/' + PID, trackCount: total}], failed: false}});
 setRoute({name: 'spotifyPlaylist', id: PID});
 viewSpotifyPlaylist(PID);
 onBridge({op: 'providerCollection', payload: {source: 'spotify', query_id: nextRequest, collection: {id: REF, title: 'Long one', kind: 'playlist', artist: 'nate', permalink: 'https://open.spotify.com/playlist/' + PID, trackCount: total}, tracks: range(1, 50), failed: false}});
 viewSpotifyPlaylist(PID);
 setRoute({name: 'search'});
 env.take();
 return ctxs.get('spotifyPlaylist:' + PID);
}
const tick = () => mock.timers.tick(1000);

test('Play starts with the 50 songs there, then reads the rest a page at a time and adds it in order', () => {
 const ctx = open();
 assert.equal(ctx.ids.length, 50);
 A.playList(ctx.ids, 0, ctx.src);
 const [start] = sent('startList');
 assert.equal(start.tracks.length, 50, 'it starts at once with what the page has');
 assert.deepEqual(sent('providerArtistTracks'), [], 'and asks for nothing more until a moment later');
 tick();
 assert.deepEqual(sent('providerArtistTracks'), [{source: 'spotify', ref: REF}]);
 page(range(1, 50), 'p2');
 assert.deepEqual(sent('extendList'), [], 'the first page of the list holds the songs already there');
 tick();
 assert.deepEqual(sent('providerArtistTracks'), [{source: 'spotify', ref: REF, cursor: 'p2'}], 'one request at a time');
 page(range(51, 100), 'p3');
 const second = sent('extendList');
 assert.equal(second[0].list, start.list, 'the same list grows');
 assert.deepEqual(titles(second), range(51, 100).map(t => t.title));
 tick();
 assert.deepEqual(sent('providerArtistTracks'), [{source: 'spotify', ref: REF, cursor: 'p3'}]);
 page(range(101, 132));
 assert.deepEqual(titles(sent('extendList')), range(101, 132).map(t => t.title));
 tick();
 assert.deepEqual(sent('providerArtistTracks'), [], 'the whole playlist is there');
 assert.equal(RUN.run, null);
});

test('Shuffle mixes the whole playlist: the host places later songs at random among those still waiting', () => {
 const ctx = open();
 A.playList(ctx.ids, 0, ctx.src, true);
 assert.deepEqual(sent('setShuffle'), [{on: true}]);
 tick();
 page(range(1, 50), 'p2');
 tick();
 page(range(51, 100), 'p3');
 tick();
 page(range(101, 132));
 assert.equal(titles(sent('extendList')).length, 82, 'the songs not shown yet join the mix');
});

test('playing one song starts from it and brings in the rest, the songs before it waiting for the next round', () => {
 const ctx = open();
 A.playSong(ctx.ids[10], ctx, 10);
 const parts = env.take();
 const [start] = parts.filter(([op]) => op === 'startList').map(([, p]) => p);
 assert.equal(start.tracks[0].title, 'Song 11');
 assert.equal(start.picked, true);
 assert.deepEqual(titles(parts.filter(([op, p]) => op === 'extendList' && p.earlier).map(([, p]) => p)), range(1, 10).map(t => t.title));
 tick();
 page(range(1, 50), 'p2');
 tick();
 page(range(51, 60));
 assert.deepEqual(titles(sent('extendList')), range(51, 60).map(t => t.title));
});

test('reading stops when the listener starts something else, turns the library off, or the account is signed out', () => {
 let ctx = open();
 A.playList(ctx.ids, 0, ctx.src);
 tick();
 page(range(1, 50), 'p2');
 tick();
 page(range(51, 100), 'p3');
 env.take();
 send('playNow', {track: {title: 'Something else'}});
 tick();
 assert.deepEqual(sent('providerArtistTracks'), [], 'halfway, after another choice, nothing more is read');
 assert.equal(RUN.run, null);
 ctx = open();
 A.playList(ctx.ids, 0, ctx.src);
 settings(false);
 tick();
 assert.deepEqual(sent('providerArtistTracks'), [], 'nor once the library is not shown');
 ctx = open();
 A.playList(ctx.ids, 0, ctx.src);
 tick();
 onBridge({op: 'providerArtistTracks', payload: {source: 'spotify', query_id: nextRequest, tracks: [], failed: true, problem: 'signedOut'}});
 mock.timers.tick(60000);
 assert.deepEqual(sent('providerArtistTracks').slice(1), [], 'nor after Spotify no longer takes the sign-in');
 assert.equal(RUN.run, null, 'the songs already added keep playing');
});

test('a page that fails for a passing reason is asked for again three times, later each time, and the Play goes on', () => {
 let ctx = open();
 A.playList(ctx.ids, 0, ctx.src);
 tick();
 page(range(1, 50), 'p2');
 tick();
 assert.deepEqual(sent('providerArtistTracks').slice(-1), [{source: 'spotify', ref: REF, cursor: 'p2'}]);
 // Spotify asks to wait: nothing for five seconds, then the same page again.
 onBridge({op: 'providerArtistTracks', payload: {source: 'spotify', query_id: nextRequest, tracks: [], failed: true, problem: 'rateLimited'}});
 mock.timers.tick(4000);
 assert.deepEqual(sent('providerArtistTracks'), []);
 mock.timers.tick(1000);
 assert.deepEqual(sent('providerArtistTracks'), [{source: 'spotify', ref: REF, cursor: 'p2'}]);
 page(range(51, 100), 'p3');
 assert.deepEqual(titles(sent('extendList')), range(51, 100).map(t => t.title), 'the Play goes on');
 // Busy three times in a row: asked for again after 5, 15 and 30 seconds, then the run ends.
 tick();
 env.take();
 for (const wait of [5000, 15000, 30000]) {
  onBridge({op: 'providerArtistTracks', payload: {source: 'spotify', query_id: nextRequest, tracks: [], failed: true}});
  mock.timers.tick(wait);
  assert.deepEqual(sent('providerArtistTracks'), [{source: 'spotify', ref: REF, cursor: 'p3'}], wait + ' ms');
 }
 onBridge({op: 'providerArtistTracks', payload: {source: 'spotify', query_id: nextRequest, tracks: [], failed: true}});
 mock.timers.tick(60000);
 assert.deepEqual(sent('providerArtistTracks'), [], 'not a fourth time');
 assert.equal(RUN.run, null);
 // The page of the playlist that plays stays while other Spotify pages are opened meanwhile.
 ctx = open();
 A.playList(ctx.ids, 0, ctx.src);
 for (let n = 0; n < 14; n++) globalThis.__addons.requestProviderArtist('spotify', 'spotify:artist:' + String(n).padStart(22, 'Z'));
 assert.ok(globalThis.__addons.providerCollectionState('spotify', REF), 'still there');
 tick();
 assert.deepEqual(sent('providerArtistTracks'), [{source: 'spotify', ref: REF}]);
 stopSpotifyRun();
});

test('a filtered list plays what it shows, and nothing more is read without a press', () => {
 const ctx = open();
 A.playList(ctx.ids.slice(0, 5), 0, ctx.src);
 tick();
 assert.deepEqual(sent('providerArtistTracks'), []);
 assert.equal(RUN.run, null);
});

test('a playlist filtered or sorted through its table plays what it shows, and reads no more', async () => {
 const {setListQuery} = await import('../../ui/js/logic/listTools.js');
 for (const change of [
  () => setListQuery('spotifyPlaylist:' + PID, 'Song 1'),
  () => { store.listSort = {...store.listSort, ['spotifyPlaylist:' + PID]: {key: 'title', dir: 'desc'}}; }
 ]) {
  open();
  change();
  setRoute({name: 'spotifyPlaylist', id: PID});
  viewSpotifyPlaylist(PID);
  const ctx = ctxs.get('spotifyPlaylist:' + PID);
  assert.equal(ctx.all.length, 50);
  A.playList(ctx.ids, 0, ctx.src);
  tick();
  assert.deepEqual(sent('providerArtistTracks'), [], 'nothing of the rest is read');
  assert.equal(RUN.run, null);
  setListQuery('spotifyPlaylist:' + PID, '');
  store.listSort = {};
  setRoute({name: 'home'});
 }
});

test('a playlist longer than the limit says so, and nothing of the longer queue is saved', () => {
 open(5000);
 setRoute({name: 'spotifyPlaylist', id: PID});
 assert.match(viewSpotifyPlaylist(PID), new RegExp('Play and Shuffle use the first ' + MAX_RUN_SONGS.toLocaleString('en-US') + ' songs\\.'));
 setRoute({name: 'search'});
 const ctx = ctxs.get('spotifyPlaylist:' + PID);
 const before = JSON.stringify(store.plPlayed);
 A.playList(ctx.ids, 0, ctx.src);
 tick();
 page(range(1, 50), 'p2');
 tick();
 page(range(51, 100), 'p3');
 assert.equal(JSON.stringify(store.plPlayed), before);
 const doc = JSON.stringify(listenerDocument(id => !madeUpId(id) && !accountId(id)));
 assert.doesNotMatch(doc, new RegExp(PID));
 assert.doesNotMatch(doc, /Long one|Song 7\d/);
 stopSpotifyRun();
});

/* ---------- Spotify liked songs: the same, from the pages Show more reads ---------- */
const {SPL} = await import('../../ui/js/spotifyLikes.js');
const {viewLiked} = await import('../../ui/js/views/library.js');
const like = n => ({identity: {addon: {source: 'spotify', id: 'spotify:track:' + String(n).padStart(22, 'L')}}, title: 'Liked ' + n, artist: 'Band', album: 'Album', durationMs: 180000});
const likes = (from, to) => Array.from({length: to - from + 1}, (_, i) => like(from + i));
const likesPage = (tracks, next) => onBridge({op: 'providerLibrary', payload: {source: 'spotify', query_id: nextRequest, list: 'likes', tracks, ...(next ? {next} : {}), failed: false}});
const likesAsked = () => sent('providerLibrary').filter(p => p.list === 'likes');

/* Liked songs opened on its Spotify filter, its first page of 30 read, and the listener gone (so it asks nothing itself). */
function openLikes() {
 stopSpotifyRun();
 setRoute({name: 'search'});
 resetAddons();
 onBridge({op: 'library', payload: {local: true, artists: [], albums: [], songs: [], playlists: []}});
 settings(true);
 onBridge({op: 'addons', payload: {addons: [spotify()]}});
 env.take();
 setRoute({name: 'liked', filter: 'spotify'});
 viewLiked({name: 'liked', filter: 'spotify'});
 likesPage(likes(1, 30), 'l2');
 viewLiked({name: 'liked', filter: 'spotify'});
 setRoute({name: 'search'});
 env.take();
 return ctxs.get('liked:spotify');
}

test('Play all on Spotify liked songs starts with the 30 there and brings in the rest, a page a second', () => {
 const ctx = openLikes();
 assert.equal(ctx.ids.length, 30);
 A.playList(ctx.ids, 0, ctx.src);
 const [start] = sent('startList');
 assert.equal(start.tracks.length, 30);
 assert.deepEqual(start.source, {kind: 'liked', id: 'liked', title: 'Liked songs'}, 'the host sees the same source as before');
 tick();
 assert.deepEqual(likesAsked(), [{source: 'spotify', list: 'likes', cursor: 'l2'}]);
 likesPage(likes(31, 60), 'l3');
 const more = sent('extendList');
 assert.equal(more[0].list, start.list);
 assert.deepEqual(titles(more), likes(31, 60).map(t => t.title));
 tick();
 assert.deepEqual(likesAsked(), [{source: 'spotify', list: 'likes', cursor: 'l3'}], 'one request at a time');
 likesPage(likes(61, 75));
 assert.deepEqual(titles(sent('extendList')), likes(61, 75).map(t => t.title));
 tick();
 assert.deepEqual(likesAsked(), [], 'all of them are there');
 assert.equal(RUN.run, null);
 assert.equal(SPL.ids.length, 75, 'Liked songs shows them too');
});

test('Shuffle and a click on one liked song bring in the rest as well; another choice stops it halfway', () => {
 let ctx = openLikes();
 A.playList(ctx.ids, 0, ctx.src, true);
 tick();
 likesPage(likes(31, 60), 'l3');
 assert.equal(titles(sent('extendList')).length, 30, 'the next page joins the mix');
 ctx = openLikes();
 A.playSong(ctx.ids[4], ctx, 4);
 const [start] = sent('startList');
 assert.equal(start.tracks[0].title, 'Liked 5');
 tick();
 likesPage(likes(31, 60), 'l3');
 assert.deepEqual(titles(sent('extendList')), likes(31, 60).map(t => t.title));
 send('playNow', {track: {title: 'Something else'}});
 tick();
 assert.deepEqual(likesAsked(), [], 'nothing more is read after another choice');
 assert.equal(RUN.run, null);
});

test('liked songs stop reading when the account is signed out, the list starts over, or the library is turned off', () => {
 let ctx = openLikes();
 A.playList(ctx.ids, 0, ctx.src);
 tick();
 onBridge({op: 'providerLibrary', payload: {source: 'spotify', query_id: nextRequest, list: 'likes', failed: true, problem: 'signedOut'}});
 mock.timers.tick(60000);
 assert.deepEqual(likesAsked().slice(1), []);
 assert.equal(RUN.run, null, 'the 30 already there keep playing');
 // A slow-down is waited out, and the same page is asked for again.
 ctx = openLikes();
 A.playList(ctx.ids, 0, ctx.src);
 tick();
 env.take();
 onBridge({op: 'providerLibrary', payload: {source: 'spotify', query_id: nextRequest, list: 'likes', failed: true, problem: 'rateLimited'}});
 mock.timers.tick(5000);
 assert.equal(likesAsked().length, 1, 'asked again after five seconds');
 stopSpotifyRun();
 ctx = openLikes();
 A.playList(ctx.ids, 0, ctx.src);
 tick();
 env.take();
 onBridge({op: 'providerLibrary', payload: {source: 'spotify', query_id: nextRequest, list: 'likes', failed: true, problem: 'notFound'}});
 assert.deepEqual(likesAsked(), [{source: 'spotify', list: 'likes'}], 'Liked songs reads its first page again');
 likesPage(likes(1, 30), 'l2');
 tick();
 assert.deepEqual(likesAsked(), [], 'but the run does not go on from the top');
 assert.equal(RUN.run, null);
 ctx = openLikes();
 A.playList(ctx.ids, 0, ctx.src);
 settings(false);
 tick();
 assert.deepEqual(likesAsked(), []);
 assert.equal(RUN.run, null);
});

test('local liked songs and a filtered Spotify list read nothing more', () => {
 const ctx = openLikes();
 A.playList(ctx.ids.slice(0, 3), 0, ctx.src);
 tick();
 assert.deepEqual(likesAsked(), []);
 A.playList(ctx.ids, 0, {kind: 'liked', id: 'liked', title: 'Liked songs'});
 tick();
 assert.deepEqual(likesAsked(), []);
 assert.equal(RUN.run, null);
});

test('Clear stops the reading at once, even before the host reports the list', () => {
 const ctx = open();
 A.playList(ctx.ids, 0, ctx.src);
 tick();
 page(range(1, 50), 'p2');
 env.take();
 A.clear();
 tick();
 assert.deepEqual(sent('providerArtistTracks'), []);
 assert.equal(RUN.run, null);
});

test('a run of an account that signed out does not go on for another account of the same name', () => {
 const ctx = open();
 A.playList(ctx.ids, 0, ctx.src);
 tick();
 env.take();
 // Signed out while a page was on its way, then signed in again under the same name, before that page came.
 onBridge({op: 'addons', payload: {addons: [spotify({account: {state: 'signedOut'}})]}});
 onBridge({op: 'addons', payload: {addons: [spotify()]}});
 onBridge({op: 'providerLibrary', payload: {source: 'spotify', query_id: nextRequest, list: 'playlists', collections: [{id: REF, title: 'Long one', kind: 'playlist', artist: 'nate', permalink: 'https://open.spotify.com/playlist/' + PID, trackCount: 132}], failed: false}});
 setRoute({name: 'spotifyPlaylist', id: PID});
 viewSpotifyPlaylist(PID);
 onBridge({op: 'providerCollection', payload: {source: 'spotify', query_id: nextRequest, collection: {id: REF, title: 'Long one', kind: 'playlist', artist: 'nate', permalink: 'https://open.spotify.com/playlist/' + PID, trackCount: 132}, tracks: range(1, 50), failed: false}});
 // The new account asks for more songs itself (Show more songs).
 const {requestProviderArtistTracks} = globalThis.__addons;
 assert.ok(requestProviderArtistTracks('spotify', REF));
 page(range(1, 50), 'p2');
 tick();
 page(range(51, 100), 'p3');
 tick();
 setRoute({name: 'search'});
 assert.deepEqual(sent('extendList'), [], 'none of its songs join the list of the account before');
 assert.deepEqual(sent('providerArtistTracks').filter(p => p.cursor === 'p3'), [], 'and nothing more is read without a press');
 assert.equal(RUN.run, null);
});

test('hiding and showing the library again ends a run as well', () => {
 const ctx = open();
 A.playList(ctx.ids, 0, ctx.src);
 tick();
 env.take();
 settings(false);
 settings(true);
 onBridge({op: 'providerLibrary', payload: {source: 'spotify', query_id: nextRequest, list: 'playlists', collections: [{id: REF, title: 'Long one', kind: 'playlist', artist: 'nate', permalink: 'https://open.spotify.com/playlist/' + PID, trackCount: 132}], failed: false}});
 setRoute({name: 'spotifyPlaylist', id: PID});
 viewSpotifyPlaylist(PID);
 onBridge({op: 'providerCollection', payload: {source: 'spotify', query_id: nextRequest, collection: {id: REF, title: 'Long one', kind: 'playlist', artist: 'nate', permalink: 'https://open.spotify.com/playlist/' + PID, trackCount: 132}, tracks: range(1, 50), failed: false}});
 const {requestProviderArtistTracks} = globalThis.__addons;
 assert.ok(requestProviderArtistTracks('spotify', REF));
 page(range(1, 50), 'p2');
 tick();
 setRoute({name: 'search'});
 assert.deepEqual(sent('extendList'), []);
 assert.equal(RUN.run, null);
});
