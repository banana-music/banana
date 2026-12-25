// The Spotify playlists held back (ui/js/switches.js): liked songs stay, the account's playlists are never asked for, and
// the lines about the library name only liked songs.
import test from 'node:test';
import assert from 'node:assert/strict';
import {installEnv} from './env.mjs';

const env = installEnv();
const {SWITCHES} = await import('../../ui/js/switches.js');
const {onBridge} = await import('../../ui/js/host.js');
const {resetAddons} = await import('../../ui/js/addons.js');
const {spotifyLibraryAddon} = await import('../../ui/js/spotifyLikes.js');
const {SPP, spotifyPlaylistsAddon, syncSpotifyPlaylists} = await import('../../ui/js/spotifyPlaylists.js');
const {viewLiked} = await import('../../ui/js/views/library.js');
const {setRoute} = await import('../../ui/js/router.js');
const {measureCols} = await import('../../ui/js/views/shared.js');
env.el('#view').clientWidth = 1340;
measureCols();

const spotify = {
 id: 'spotify-librespot', name: 'Spotify (unofficial)', version: '0.2.0', kind: 'provider', source: 'spotify', official: true,
 capabilities: ['search', 'resolve', 'browse', 'browseTracks', 'account', 'play', 'library'], disclaimer: 'Unofficial.', state: 'on',
 account: {state: 'signedIn', display: 'nate'}
};
const bridge = globalThis.window.banana;
const asked = () => env.take().filter(([op]) => op === 'providerLibrary').map(([, p]) => p);

function start() {
 setRoute({name: 'home'});
 resetAddons();
 onBridge({op: 'library', payload: {local: true, artists: [], albums: [], songs: [], playlists: []}});
 bridge.providerLibrary = p => { env.calls.push(['providerLibrary', p]); return 1; };
 onBridge({op: 'settings', payload: {mode: 'local', keepInTray: true, mediaKeys: true, volume: 50, muted: false, folders: [], scan: {state: 'idle', songs: 0, skipped: {}}, spotifyLibrary: true}});
 onBridge({op: 'addons', payload: {addons: [spotify]}});
}

test('held back, the account\'s playlists are never asked for, and liked songs still load', () => {
 SWITCHES.spotifyPlaylists = false;
 try {
  env.take();
  start();
  syncSpotifyPlaylists();
  assert.equal(spotifyPlaylistsAddon(), null);
  assert.equal(SPP.key, null);
  assert.notEqual(spotifyLibraryAddon(), null, 'liked songs stay');
  setRoute({name: 'liked', filter: 'all'});
  viewLiked({name: 'liked', filter: 'all'});
  const lists = asked().map(p => p.list);
  assert.ok(!lists.includes('playlists'), 'no playlists asked: ' + lists);
  assert.ok(lists.includes('likes'), 'liked songs asked: ' + lists);
 } finally {
  SWITCHES.spotifyPlaylists = true;
 }
});

test('switched on, the same add-on lists the playlists', () => {
 start();
 assert.notEqual(spotifyPlaylistsAddon(), null);
});
