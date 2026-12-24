// SoundCloud on Home: off until the listener shows it, one request at a time, and kept in memory only.
import test from 'node:test';
import assert from 'node:assert/strict';
import {installEnv} from './env.mjs';

const env = installEnv();
const {onBridge} = await import('../../ui/js/host.js');
const {pickAddonMore, resetAddons} = await import('../../ui/js/addons.js');
const {SCH} = await import('../../ui/js/views/scHome.js');
const {homeServiceSections} = await import('../../ui/js/views/homeServices.js');
const {setRoute} = await import('../../ui/js/router.js');
const {measureCols} = await import('../../ui/js/views/shared.js');
env.el('#view').clientWidth = 1340;
measureCols();

let nextRequest = 0;
const bridge = globalThis.window.banana;
const addon = (extra = {}) => ({
 id: 'soundcloud-web', name: 'SoundCloud (unofficial)', version: '0.5.0', kind: 'provider', source: 'soundcloud', official: true,
 capabilities: ['search', 'resolve', 'browse', 'account', 'home'], disclaimer: 'Unofficial.', state: 'on',
 account: {state: 'signedOut'}, ...extra
});
const settings = (soundcloudHome, soundcloudHomeHidden = false) => onBridge({op: 'settings', payload: {mode: 'local', keepInTray: true, mediaKeys: true, volume: 50, muted: false, folders: [], scan: {state: 'idle', songs: 0, skipped: {}}, soundcloudHome, soundcloudHomeHidden}});
const asked = () => env.take().filter(([op]) => op === 'providerHome').map(([, p]) => p.shelf);
const section = () => homeServiceSections().find(s => s.id === 'soundcloud')?.html || '';
const tick = () => new Promise(resolve => setTimeout(resolve, 0));
const track = n => ({identity: {soundCloud: 'https://soundcloud.com/someone/song-' + n}, title: 'Song ' + n, artist: 'Someone', album: '', durationMs: 180000});
const answer = (shelf, extra = {}) => onBridge({op: 'providerHome', payload: {source: 'soundcloud', query_id: nextRequest, shelf, failed: false, ...extra}});

function start(chosen, hidden = false, list = [addon()]) {
 setRoute({name: 'home'});
 resetAddons();
 onBridge({op: 'library', payload: {local: true, artists: [], albums: [], songs: [], playlists: []}});
 bridge.providerHome = p => { env.calls.push(['providerHome', p]); return ++nextRequest; };
 settings(chosen, hidden);
 onBridge({op: 'addons', payload: {addons: list}});
 env.take();
}

test('while it is off Home offers one button and asks SoundCloud nothing', async () => {
 start(false);
 const html = section();
 assert.match(html, /data-act="scHomeShow"/);
 assert.match(html, /data-act="scHomeHide"/);
 await tick();
 assert.deepEqual(asked(), []);
 start(false, true);
 assert.equal(section(), '', 'a button that was put away stays away');
});

test('an add-on without Home shelves shows nothing', () => {
 start(true, false, [addon({capabilities: ['search', 'browse', 'account']})]);
 assert.equal(section(), '');
});

test('signed out, the public shelves are asked for one after another and an empty one is left out', async () => {
 start(true);
 assert.match(section(), /Loading from SoundCloud/);
 await tick();
 assert.deepEqual(asked(), ['trending']);
 answer('trending', {tracks: [track(1), track(2)]});
 assert.match(section(), />Trending</);
 await tick();
 assert.deepEqual(asked(), ['picks']);
 answer('picks', {rows: [{title: 'Artists to watch', collections: []}]});
 const html = section();
 await tick();
 assert.deepEqual(asked(), [], 'no account shelf without an account');
 assert.doesNotMatch(html, /Artists to watch|Recently played/);
});

test('a refusal for asking too often stops the rest', async () => {
 start(true);
 section();
 await tick();
 assert.deepEqual(asked(), ['trending']);
 answer('trending', {failed: true, problem: 'rateLimited'});
 assert.match(section(), /Could not load SoundCloud\./);
 await tick();
 assert.deepEqual(asked(), []);
});

test('turning it off from the row menu drops the answers at once', async () => {
 start(true);
 section();
 await tick();
 answer('trending', {tracks: [track(1)]});
 env.take();
 assert.ok(pickAddonMore('soundcloud-web', 'soundcloudHome'));
 assert.deepEqual(env.take().filter(([op]) => op === 'setSetting').map(([, p]) => p), [{key: 'soundcloudHome', value: false}]);
 settings(false);
 assert.equal(SCH.shelves.size, 0);
 assert.doesNotMatch(section(), /Song 1/);
});
