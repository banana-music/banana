// Home and Liked songs when Spotify is the only music: never a blank page, and what Spotify played shows until Banana quits.
import test from 'node:test';
import assert from 'node:assert/strict';
import {installEnv, localLibrary} from './env.mjs';

const env = installEnv();
const {onBridge, played} = await import('../../ui/js/host.js');
const {resetAddons} = await import('../../ui/js/addons.js');
const {Lib, listenerDocument, songFromMeta, store} = await import('../../ui/js/state.js');
const {accountId, madeUpId} = await import('../../ui/js/logic/listenerData.js');
const {viewHome} = await import('../../ui/js/views/home.js');
const {viewLiked} = await import('../../ui/js/views/library.js');
const {setRoute} = await import('../../ui/js/router.js');
const {measureCols} = await import('../../ui/js/views/shared.js');
env.el('#view').clientWidth = 1340;
measureCols();

const spotify = (account = {state: 'signedIn', display: 'a'}) => ({
 id: 'spotify-librespot', name: 'Spotify (unofficial)', version: '0.1.1', kind: 'provider', source: 'spotify', official: true,
 capabilities: ['search', 'resolve', 'browse', 'account', 'play'], disclaimer: 'Unofficial.', state: 'on', account
});
const addons = list => onBridge({op: 'addons', payload: {addons: list}});
const emptyLibrary = () => onBridge({op: 'library', payload: {local: true, artists: [], albums: [], songs: [], playlists: []}});
const track = n => songFromMeta({identity: {addon: {source: 'spotify', id: 'spotify:track:' + String(n).padStart(22, 'A')}}, title: 'Spotify ' + n, artist: 'Someone', durationMs: 200000});
const saved = () => listenerDocument(id => !madeUpId(id) && !accountId(id));

test('a new listener with only Spotify gets Search on Home, not the empty library text', () => {
 setRoute({name: 'home'});
 store.recent = [];
 emptyLibrary();
 addons([]);
 assert.match(viewHome(), /Your library is empty/, 'without an add-on Home stays as it was');
 addons([spotify()]);
 const home = viewHome();
 assert.match(home, /<h2>Nothing played yet<\/h2>/);
 assert.match(home, /data-act="focusSearch"/);
 assert.match(home, /data-act="librarySettings"/);
 assert.doesNotMatch(home, /Your library is empty/);
 addons([spotify({state: 'signedOut'})]);
 assert.match(viewHome(), /Your library is empty/, 'signed out, Search would find nothing to play');
 resetAddons();
});

test('songs Spotify played show under Jump back in for this run and are never saved', () => {
 setRoute({name: 'home'});
 store.recent = [];
 emptyLibrary();
 addons([spotify()]);
 const ids = [1, 2, 3].map(track);
 for (const id of ids) played(id);
 const home = viewHome();
 assert.match(home, /Jump back in/);
 for (const id of ids) assert.ok(home.includes('data-song="' + id + '"'), 'a card for ' + id);
 assert.doesNotMatch(home, /Show library/, 'no library to show');
 assert.doesNotMatch(home, /Nothing played yet/);
 assert.deepEqual(saved().recent, [], 'listener.json gets none of them');
 assert.deepEqual(store.songPlays, {}, 'and no play counts');
 resetAddons();
});

test('a long Spotify session does not push local songs out of the saved recents', () => {
 const lib = localLibrary([{id: 'al.l', size: 50}]);
 onBridge({op: 'library', payload: lib});
 store.recent = [];
 for (const s of lib.songs) played(s.id);
 for (let n = 10; n < 80; n++) played(track(n));
 assert.equal(saved().recent.length, 50, 'all 50 local songs are still saved');
 assert.equal(store.recent.filter(madeUpId).length, 50, 'Spotify songs keep 50 of their own');
 assert.match(viewHome(), /Show library/, 'with local songs the link stays');
});

test('Liked songs with only Spotify says its likes are not here yet and offers Search', () => {
 store.likes.clear();
 emptyLibrary();
 addons([]);
 assert.match(viewLiked({name: 'liked'}), /Tap the heart on a song/);
 addons([spotify()]);
 const html = viewLiked({name: 'liked'});
 assert.match(html, /Spotify likes don&#39;t show here yet\./);
 assert.match(html, /data-act="focusSearch"/);
 assert.doesNotMatch(html, /Tap the heart/);
 onBridge({op: 'library', payload: localLibrary([{id: 'al.k', size: 1}])});
 assert.match(viewLiked({name: 'liked'}), /Tap the heart on a song/, 'with local songs the heart tip stays');
 resetAddons();
 Lib.data = null;
});

test('after a Spotify sign-out, Turn off or Uninstall its songs leave Jump back in', () => {
 setRoute({name: 'home'});
 store.recent = [];
 emptyLibrary();
 for (const gone of [spotify({state: 'signedOut'}), {...spotify(), state: 'off', account: undefined}, null]) {
  addons([spotify()]);
  const ids = [101, 102].map(track);
  for (const id of ids) played(id);
  assert.match(viewHome(), /Jump back in/);
  addons(gone ? [gone] : []);
  assert.deepEqual(store.recent.filter(id => ids.includes(id)), [], 'gone after ' + (gone ? gone.state || gone.account?.state : 'uninstall'));
  assert.doesNotMatch(viewHome(), /Jump back in/);
 }
 // An update, a restart or an account check only pauses Spotify: its songs stay.
 for (const pause of [{...spotify(), state: 'starting', account: undefined}, spotify({state: 'checking'}), {...spotify(), state: 'installing', account: undefined}]) {
  addons([spotify()]);
  const id = track(103);
  played(id);
  addons([pause]);
  assert.ok(store.recent.includes(id), 'kept while ' + pause.state + ' ' + (pause.account?.state || ''));
  addons([spotify()]);
  assert.ok(store.recent.includes(id));
 }
 resetAddons();
});
