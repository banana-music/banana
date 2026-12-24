// Spotify on Home, the account's own listening: Recently played (its songs, and the albums and playlists they were played
// from) and Most played, read once per sign-in only while the listener lets Banana show the Spotify library.
import test from 'node:test';
import assert from 'node:assert/strict';
import {installEnv} from './env.mjs';

const env = installEnv();
const {A, onBridge} = await import('../../ui/js/host.js');
const {resetAddons} = await import('../../ui/js/addons.js');
const {listenerDocument, store} = await import('../../ui/js/state.js');
const {accountId, madeUpId} = await import('../../ui/js/logic/listenerData.js');
const {SPX, onSpotifyHomeArt, spotifyHomeDraw} = await import('../../ui/js/views/spotifyHome.js');
const {setRoute} = await import('../../ui/js/router.js');
const {ctxs, measureCols} = await import('../../ui/js/views/shared.js');
env.el('#view').clientWidth = 1340;
measureCols();

const CAPS = ['search', 'resolve', 'browse', 'browseTracks', 'account', 'play', 'library', 'home'];
const spotify = (extra = {}) => ({id: 'spotify-librespot', name: 'Spotify (unofficial)', version: '0.1.4', kind: 'provider', source: 'spotify', official: true, capabilities: CAPS, disclaimer: 'Unofficial.', state: 'on', account: {state: 'signedIn', display: 'nate'}, ...extra});
const settings = spotifyLibrary => onBridge({op: 'settings', payload: {mode: 'local', keepInTray: true, mediaKeys: true, volume: 50, muted: false, folders: [], scan: {state: 'idle', songs: 0, skipped: {}}, spotifyLibrary}});
let nextRequest = 3000;
const bridge = globalThis.window.banana;
for (const op of ['providerHome', 'providerArtist', 'providerLibrary', 'providerCollection']) bridge[op] = p => { env.calls.push([op, p]); return ++nextRequest; };
const asked = () => env.take().filter(([op]) => op === 'providerHome').map(([, p]) => p.shelf);
const track = (n, title = 'Played ' + n) => ({identity: {addon: {source: 'spotify', id: 'spotify:track:' + String(n).padStart(22, 'P')}}, title, artist: 'Band ' + n, album: 'Album', durationMs: 200000});
const PL = 'MadeUpPlaylist00000077', AL = 'MadeUpAlbum00000000077';
const rows = [{title: 'Albums and playlists you played', collections: [
 {id: 'spotify:album:' + AL, title: 'An Album', kind: 'album', artist: 'Band 1', permalink: 'https://open.spotify.com/album/' + AL},
 {id: 'spotify:playlist:' + PL, title: 'A Playlist', kind: 'playlist', artist: 'nate', permalink: 'https://open.spotify.com/playlist/' + PL}
]}];
const answer = (shelf, extra) => onBridge({op: 'providerHome', payload: {source: 'spotify', query_id: nextRequest, shelf, tracks: [], rows: [], failed: false, ...extra}});
const failed = (shelf, problem) => onBridge({op: 'providerHome', payload: {source: 'spotify', query_id: nextRequest, shelf, tracks: [], rows: [], failed: true, problem}});

function start({addon = spotify(), library = true} = {}) {
 setRoute({name: 'home'});
 resetAddons();
 store.recent = [];
 onBridge({op: 'library', payload: {local: true, artists: [], albums: [], songs: [], playlists: []}});
 settings(library);
 env.take();
 // Home is open, so it draws itself here and may already ask for its first shelf.
 onBridge({op: 'addons', payload: {addons: [addon]}});
}

test('nothing of the account is asked for without Show my Spotify library, or from an add-on without home', () => {
 start({library: false});
 spotifyHomeDraw();
 assert.deepEqual(asked(), []);
 start({addon: spotify({capabilities: CAPS.filter(c => c !== 'home')})});
 spotifyHomeDraw();
 assert.deepEqual(asked(), []);
 start({addon: spotify({account: {state: 'signedOut'}})});
 spotifyHomeDraw();
 assert.deepEqual(asked(), [], 'nor while signed out');
});

test('Recently played, then Most played, one at a time; the songs, and the albums and playlists they came from', () => {
 start();
 let draw = spotifyHomeDraw();
 assert.deepEqual(asked(), ['recent'], 'one shelf at a time');
 assert.equal(draw.busy, true);
 spotifyHomeDraw();
 assert.deepEqual(asked(), [], 'not a second request while one is out');
 answer('recent', {tracks: [track(1), track(2), track(1), track(3)], rows});
 draw = spotifyHomeDraw();
 assert.deepEqual(asked(), ['top']);
 answer('top', {tracks: [track(7), track(8)]});
 draw = spotifyHomeDraw();
 assert.equal(draw.busy, false);
 const html = draw.body;
 assert.ok(html.indexOf('Recently played') < html.indexOf('Albums and playlists you played'));
 assert.ok(html.indexOf('Albums and playlists you played') < html.indexOf('Your most played'));
 const recent = ctxs.get('spx:recent').ids;
 assert.equal(recent.length, 3, 'a song played twice shows once');
 assert.match(html, new RegExp('data-route="spotifyAlbum" data-id="' + AL + '"'));
 assert.match(html, new RegExp('data-route="spotifyPlaylist" data-id="' + PL + '"'), 'a playlist opens its playlist page');
 assert.match(html, /data-ctx="spx:top"[^]*Played 7/);
 assert.doesNotMatch(html, /<div data-ctx=/, 'no wrapper around a shelf, which would take its top margin away');
 assert.match(html, /<button class="open" data-act="playTop" data-ctx="spx:recent"/);
 spotifyHomeDraw();
 assert.deepEqual(asked(), [], 'each shelf once for the sign-in');
});

test('a song on a row plays from there and the rest of the row follows it', () => {
 start();
 spotifyHomeDraw();
 answer('recent', {tracks: [track(1), track(2), track(3), track(4)]});
 spotifyHomeDraw();
 const ctx = ctxs.get('spx:recent');
 env.take();
 A.playSong(ctx.ids[2], ctx);
 const sent = env.take();
 const [list] = sent.filter(([op]) => op === 'startList').map(([, p]) => p);
 assert.deepEqual(list.tracks.map(t => t.title), ['Played 3', 'Played 4']);
 assert.equal(list.picked, true);
 const earlier = sent.filter(([op, p]) => op === 'extendList' && p.earlier).flatMap(([, p]) => p.tracks.map(t => t.title));
 assert.deepEqual(earlier, ['Played 1', 'Played 2'], 'the songs before it wait for the next round');
});

test('a shelf Spotify refuses or makes wait stays away, and is not asked for again in that sign-in', () => {
 for (const problem of ['unsupported', 'rateLimited', 'signedOut', undefined]) {
  start();
  spotifyHomeDraw();
  assert.deepEqual(asked(), ['recent']);
  failed('recent', problem);
  let draw = spotifyHomeDraw();
  assert.deepEqual(asked(), ['top'], 'the other shelf is still asked for');
  failed('top', problem);
  draw = spotifyHomeDraw();
  assert.equal(draw, null, 'nothing shows, and no message about it');
  spotifyHomeDraw();
  assert.deepEqual(asked(), [], String(problem));
 }
});

test('hiding the library or signing out drops the rows at once; another sign-in asks again; nothing is saved', () => {
 start();
 spotifyHomeDraw();
 answer('recent', {tracks: [track(1)], rows});
 spotifyHomeDraw();
 answer('top', {tracks: [track(2)]});
 assert.equal(SPX.shelves.size, 2);
 const doc = JSON.stringify(listenerDocument(id => !madeUpId(id) && !accountId(id)));
 assert.doesNotMatch(doc, /Played \d|An Album|A Playlist/);
 env.take();
 setRoute({name: 'library'});
 settings(false);
 assert.equal(SPX.shelves.size, 0, 'dropped while Home is not even open');
 settings(true);
 setRoute({name: 'home'});
 spotifyHomeDraw();
 assert.deepEqual(asked(), ['recent'], 'shown again, asked again');
 answer('recent', {tracks: [track(1)]});
 onBridge({op: 'addons', payload: {addons: [spotify({account: {state: 'signedOut'}})]}});
 assert.equal(SPX.shelves.size, 0);
 env.take();
 onBridge({op: 'addons', payload: {addons: [spotify()]}});
 spotifyHomeDraw();
 assert.deepEqual(asked(), ['recent'], 'a new sign-in asks again');
});

test('pressing Show my Spotify library redraws an open Home: the button goes and Recently played is asked for', () => {
 start({library: false});
 assert.match(env.el('#view').innerHTML, /data-act="showSpotifyLibrary"/);
 assert.deepEqual(asked(), []);
 settings(true);
 assert.deepEqual(asked(), ['recent'], 'without any other repaint of Home');
 assert.doesNotMatch(env.el('#view').innerHTML, /data-act="showSpotifyLibrary"/);
 settings(false);
 assert.match(env.el('#view').innerHTML, /data-act="showSpotifyLibrary"/, 'Hide brings the button back');
 assert.doesNotMatch(env.el('#view').innerHTML, /data-ctx="spx:/);
});

test('the question beside Show my Spotify library names the lists played lately and most only for an add-on that reads them', () => {
 start({library: false});
 assert.match(env.el('#view').innerHTML, /Your Spotify playlists, liked songs, and what you(&#39;|')ve played lately and most can show in Banana too\./);
 start({library: false, addon: spotify({capabilities: CAPS.filter(c => c !== 'home')})});
 assert.match(env.el('#view').innerHTML, /Your Spotify playlists and liked songs can show in Banana too\./);
});

test('a song keeps its own cover on Home and in the queue, the bar and the panel, with or without a picture', async () => {
 const {artHtml, songCover} = await import('../../ui/js/ui/art.js');
 const {coverArt, bigCoverArt} = await import('../../ui/js/player/cover.js');
 const {song, songFromMeta} = await import('../../ui/js/state.js');
 start();
 spotifyHomeDraw();
 asked();
 const from = (n, album) => ({...track(n), album});
 const recentRequest = nextRequest;
 answer('recent', {tracks: [from(41, 'First Album'), from(42, 'Second Album'), from(43, 'Third Album')]});
 const picture = '/art/' + 'a'.repeat(32) + '.jpg';
 assert.equal(onSpotifyHomeArt({source: 'spotify', query_id: recentRequest, covers: [{index: 2, art_url: picture}]}), true);
 const html = spotifyHomeDraw().body;
 const ids = ctxs.get('spx:recent').ids;
 for (const id of ids) assert.ok(html.includes(artHtml(songCover(id))), 'the Home card draws the same cover as the player for ' + song(id).title);
 assert.match(artHtml(songCover(ids[1])), new RegExp(picture), 'the song with a picture shows it');
 assert.equal(new Set(ids.map(id => artHtml(songCover(id)))).size, 3, 'songs from different albums look different');
 env.take();
 A.playSong(ids[0], ctxs.get('spx:recent'));
 const [list] = env.take().filter(([op]) => op === 'startList').map(([, p]) => p);
 // The queue, the bar and the panel get these songs back from the host as the same page songs, so with the same covers.
 const back = list.tracks.map(t => songFromMeta(t));
 assert.deepEqual(back, ids);
 assert.match(coverArt(song(back[1])), new RegExp(picture), 'the queue and the bar show the picture of the song that has one');
 assert.equal(coverArt(song(back[2])), artHtml(songCover(ids[2])), 'and the same placeholder for one without');
 assert.equal(bigCoverArt(song(ids[2])), artHtml(songCover(ids[2])), 'the panel draws the same cover');
});
