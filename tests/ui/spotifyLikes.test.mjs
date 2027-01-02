// Liked songs with the Spotify account's own likes: asked for only when shown, a page at a time, and kept in memory only.
import test from 'node:test';
import assert from 'node:assert/strict';
import {installEnv} from './env.mjs';

const env = installEnv();
const {onBridge} = await import('../../ui/js/host.js');
const {pickAddonMore, resetAddons} = await import('../../ui/js/addons.js');
const {SPL, moreSpotifyLikes, retrySpotifyLikes} = await import('../../ui/js/spotifyLikes.js');
const {Lib, listenerDocument} = await import('../../ui/js/state.js');
const {accountId, madeUpId} = await import('../../ui/js/logic/listenerData.js');
const {viewLibrary, viewLiked} = await import('../../ui/js/views/library.js');
const {libRoute} = await import('../../ui/js/logic/appleLibrary.js');
const {setRoute} = await import('../../ui/js/router.js');
const {measureCols} = await import('../../ui/js/views/shared.js');
env.el('#view').clientWidth = 1340;
measureCols();

const spotify = (extra = {}) => ({
 id: 'spotify-librespot', name: 'Spotify (unofficial)', version: '0.1.2', kind: 'provider', source: 'spotify', official: true,
 capabilities: ['search', 'resolve', 'browse', 'account', 'play', 'library'], disclaimer: 'Unofficial.', state: 'on',
 account: {state: 'signedIn', display: 'nate'}, ...extra
});
const addons = list => onBridge({op: 'addons', payload: {addons: list}});
const asked = () => env.take().filter(([op]) => op === 'providerLibrary').map(([, p]) => p);
const track = n => ({identity: {addon: {source: 'spotify', id: 'spotify:track:' + String(n).padStart(22, 'C')}}, title: 'Liked ' + n, artist: 'Band ' + n, album: 'Album', durationMs: 180000});
const answer = (request, tracks, extra = {}) => onBridge({op: 'providerLibrary', payload: {source: 'spotify', query_id: request, list: 'likes', tracks, failed: false, ...extra}});
// The fake host answers every request with null; a live host gives it a number. This one gives 1, 2, 3, ...
let nextRequest = 0;
const bridge = globalThis.window.banana;
const liked = (filter = 'all') => { setRoute({name: 'liked', filter}); return viewLiked({name: 'liked', filter}); };

const settings = spotifyLibrary => onBridge({op: 'settings', payload: {mode: 'local', keepInTray: true, mediaKeys: true, volume: 50, muted: false, folders: [], scan: {state: 'idle', songs: 0, skipped: {}}, ...(spotifyLibrary === undefined ? {} : {spotifyLibrary})}});

function start(list = [spotify()], chosen = true) {
 // Not on Liked songs or Home, or the page would ask while the add-ons arrive.
 setRoute({name: 'search'});
 resetAddons();
 onBridge({op: 'library', payload: {local: true, artists: [], albums: [], songs: [], playlists: []}});
 bridge.providerLibrary = p => { env.calls.push(['providerLibrary', p]); return ++nextRequest; };
 settings(chosen);
 addons(list);
 env.take();
}

test('a liked song keeps the artists Spotify credits, so Home can follow them', async () => {
 const {spotifyCredits} = await import('../../ui/js/ui/links.js');
 start();
 liked();
 const artist = n => 'spotify:artist:' + String(n).padStart(22, 'A');
 answer(nextRequest, [71, 72, 73].map(track), {credits: [
  [{id: artist(1), name: 'Band 71'}, {id: artist(2), name: 'Guest'}],
  [],
  [{id: 'spotify:artist:short', name: 'Band 73'}]
 ]});
 const [one, two, three] = SPL.ids.slice(-3).map(id => Lib.songs.get(id));
 assert.equal(one.title, 'Liked 71');
 assert.deepEqual(spotifyCredits(one), [{id: String(1).padStart(22, 'A'), name: 'Band 71'}, {id: String(2).padStart(22, 'A'), name: 'Guest'}]);
 assert.deepEqual(spotifyCredits(two), [], 'a song sent without credits has none');
 assert.deepEqual(spotifyCredits(three), [], 'nor one whose id is not an artist id');
});

test('an add-on without library keeps the line from before and is never asked', () => {
 start([spotify({capabilities: ['search', 'resolve', 'browse', 'account', 'play']})]);
 const html = liked();
 assert.match(html, /Spotify likes don&#39;t show here yet\./);
 assert.doesNotMatch(html, /data-filter="spotify"/);
 assert.deepEqual(asked(), []);
});

test('Spotify likes load when shown, newest first as the add-on sends them, and more come on request', () => {
 start();
 let html = liked();
 assert.match(html, /data-filter="spotify"/, 'Spotify is a source');
 assert.doesNotMatch(html, /like-pc/, 'no empty On this PC heading without music on this PC');
 assert.match(html, /Loading from Spotify/);
 const [first] = asked();
 assert.deepEqual(first, {source: 'spotify', list: 'likes'});
 assert.equal(liked().length > 0, true);
 assert.deepEqual(asked(), [], 'one request at a time');
 answer(nextRequest, [1, 2, 3].map(track), {next: '0.30./context-resolve/v1/x'});
 html = liked('spotify');
 const order = [...html.matchAll(/data-song="([^"]+)"/g)].map(m => Lib.songs.get(m[1])?.title).filter(Boolean);
 assert.deepEqual([...new Set(order)], ['Liked 1', 'Liked 2', 'Liked 3']);
 assert.match(html, /3\+ songs/);
 assert.match(html, /data-act="spotifyLikesMore"/);
 assert.match(html, /data-ctx="liked:spotify"/, 'Play all and Shuffle');
 assert.ok(moreSpotifyLikes());
 assert.deepEqual(asked(), [{source: 'spotify', list: 'likes', cursor: '0.30./context-resolve/v1/x'}]);
 answer(nextRequest, [3, 4].map(track));
 html = liked('spotify');
 assert.match(html, /4 songs/, 'a song sent twice is listed once');
 assert.doesNotMatch(html, /spotifyLikesMore/, 'the last page has no next');
 // Nothing of them is saved.
 const saved = JSON.stringify(listenerDocument(id => !madeUpId(id) && !accountId(id)));
 assert.doesNotMatch(saved, /Liked \d/);
});

test('an answer to another request, or of another list, is not taken', () => {
 start();
 liked('spotify');
 const request = nextRequest;
 answer(request + 5, [track(9)]);
 onBridge({op: 'providerLibrary', payload: {source: 'spotify', query_id: request, list: 'following', artists: [], failed: false}});
 assert.equal(SPL.ids.length, 0);
 assert.equal(SPL.state, 'loading');
});

test('a failure says why, Try again asks again, and a refused sign-in points to Settings', () => {
 start();
 liked('spotify');
 onBridge({op: 'providerLibrary', payload: {source: 'spotify', query_id: nextRequest, list: 'likes', failed: true, problem: 'offline'}});
 let html = liked('spotify');
 assert.match(html, /Couldn&#39;t reach Spotify\. Check your connection\./);
 assert.match(html, /data-act="spotifyLikesRetry"/);
 env.take();
 assert.ok(retrySpotifyLikes());
 assert.deepEqual(asked(), [{source: 'spotify', list: 'likes'}]);
 onBridge({op: 'providerLibrary', payload: {source: 'spotify', query_id: nextRequest, list: 'likes', failed: true}});
 assert.match(liked('spotify'), /Couldn&#39;t load your Spotify likes\./, 'unsupported comes without a problem');
 retrySpotifyLikes();
 onBridge({op: 'providerLibrary', payload: {source: 'spotify', query_id: nextRequest, list: 'likes', failed: true, problem: 'signedOut'}});
 html = liked('spotify');
 assert.match(html, /no longer accepts this sign-in/);
 assert.match(html, /data-act="appleSettings"/);
});

test('a place the add-on no longer knows starts the list again, once', () => {
 start();
 liked('spotify');
 answer(nextRequest, [1, 2].map(track), {next: 'a'.repeat(32)});
 assert.ok(moreSpotifyLikes());
 env.take();
 onBridge({op: 'providerLibrary', payload: {source: 'spotify', query_id: nextRequest, list: 'likes', failed: true, problem: 'notFound'}});
 assert.deepEqual(asked(), [{source: 'spotify', list: 'likes'}], 'the first page again');
 assert.equal(SPL.ids.length, 0);
 answer(nextRequest, [1, 2].map(track), {next: 'b'.repeat(32)});
 assert.ok(moreSpotifyLikes());
 env.take();
 onBridge({op: 'providerLibrary', payload: {source: 'spotify', query_id: nextRequest, list: 'likes', failed: true, problem: 'notFound'}});
 assert.deepEqual(asked(), [], 'not a second time');
 assert.equal(SPL.state, 'failed');
 assert.match(liked('spotify'), /data-act="spotifyLikesRetry"/);
 assert.ok(retrySpotifyLikes());
 assert.deepEqual(asked(), [{source: 'spotify', list: 'likes'}], 'Try again starts from the top, not with the lost place');
});

test('after a later page came back, a place lost again starts the list once more', () => {
 start();
 liked('spotify');
 answer(nextRequest, [1, 2].map(track), {next: 'a'.repeat(32)});
 moreSpotifyLikes();
 onBridge({op: 'providerLibrary', payload: {source: 'spotify', query_id: nextRequest, list: 'likes', failed: true, problem: 'notFound'}});
 answer(nextRequest, [1, 2].map(track), {next: 'b'.repeat(32)});
 moreSpotifyLikes();
 answer(nextRequest, [3, 4].map(track), {next: 'c'.repeat(32)});
 assert.equal(SPL.ids.length, 4);
 assert.ok(moreSpotifyLikes());
 env.take();
 onBridge({op: 'providerLibrary', payload: {source: 'spotify', query_id: nextRequest, list: 'likes', failed: true, problem: 'notFound'}});
 assert.deepEqual(asked(), [{source: 'spotify', list: 'likes'}], 'the first page again');
 assert.notEqual(SPL.state, 'failed');
});

test('nothing of the account is read until the listener chooses Show my Spotify library, and Hide drops it at once', () => {
 start([spotify()], false);
 let html = liked();
 assert.match(html, /data-filter="spotify"/, 'Spotify is a source, to offer the choice');
 assert.match(html, /data-act="showSpotifyLibrary"[^>]*>Show my Spotify library</);
 assert.deepEqual(asked(), [], 'no request while it is off');
 assert.ok(pickAddonMore('spotify-librespot', 'spotifyLibrary'));
 assert.deepEqual(env.take().filter(([op]) => op === 'setSetting').map(([, p]) => p), [{key: 'spotifyLibrary', value: true}]);
 settings(true);
 assert.deepEqual(asked(), [{source: 'spotify', list: 'likes'}], 'the list loads once the host says yes');
 answer(nextRequest, [1, 2].map(track));
 assert.equal(SPL.ids.length, 2);
 pickAddonMore('spotify-librespot', 'spotifyLibrary');
 assert.deepEqual(env.take().filter(([op]) => op === 'setSetting').map(([, p]) => p), [{key: 'spotifyLibrary', value: false}]);
 settings(false);
 assert.equal(SPL.ids.length, 0, 'gone at once');
 assert.match(liked('spotify'), /Show my Spotify library/);
 // A host that does not know the choice never shows the list.
 settings(undefined);
 assert.match(liked('spotify'), /Show my Spotify library/);
});

test('Library only offers a connected, enabled Spotify library and shares pages with Liked songs', () => {
 const page = libRoute('spotify');
 for (const addon of [spotify({state: 'off'}), spotify({account: {state: 'signedOut'}}), spotify({capabilities: ['account', 'play']})]) {
  start([addon]);
  assert.doesNotMatch(viewLibrary(page), /data-source="spotify"/);
  assert.deepEqual(asked(), []);
 }
 start([spotify()], false);
 assert.doesNotMatch(viewLibrary(page), /data-source="spotify"/);
 settings(true);
 assert.match(viewLibrary(libRoute('pc')), /data-source="spotify"/);
 assert.deepEqual(asked(), []);
 setRoute(page);
 assert.match(viewLibrary(page), /Loading from Spotify/);
 assert.deepEqual(asked(), [{source: 'spotify', list: 'likes'}]);
 answer(nextRequest, [track(1)], {next: 'more'});
 const html = env.el('#view').innerHTML;
 assert.match(html, /data-source="spotify"[^>]*aria-pressed="true"/);
 assert.match(html, /data-ctx="liked:spotify"/);
 assert.match(html, /spotifyLikesMore/);
 assert.match(liked('spotify'), /Liked 1/);
 assert.deepEqual(asked(), []);
 assert.ok(moreSpotifyLikes());
 assert.deepEqual(asked(), [{source: 'spotify', list: 'likes', cursor: 'more'}]);
 answer(nextRequest, [track(2)]);
 assert.match(viewLibrary(page), /2 songs/);
 assert.deepEqual(asked(), []);
});

test('Library drops the old rows and ignores late answers on account change, Hide and sign-out', () => {
 start();
 const page = libRoute('spotify');
 setRoute(page);
 viewLibrary(page);
 answer(nextRequest, [track(3)], {next: 'more'});
 assert.ok(moreSpotifyLikes());
 const old = nextRequest;
 addons([spotify({account: {state: 'signedIn', display: 'second'}})]);
 assert.doesNotMatch(env.el('#view').innerHTML, /Liked 3/);
 answer(old, [track(4)]);
 assert.deepEqual(SPL.ids, []);
 const hidden = nextRequest;
 settings(false);
 answer(hidden, [track(5)]);
 assert.doesNotMatch(env.el('#view').innerHTML, /data-source="spotify"|Liked 5/);
 settings(true);
 const signedOut = nextRequest;
 addons([spotify({account: {state: 'signedOut'}})]);
 answer(signedOut, [track(6)]);
 assert.doesNotMatch(env.el('#view').innerHTML, /data-source="spotify"|Liked 6/);
 assert.deepEqual(SPL.ids, []);
});

test('an empty list says so, and another account starts over', () => {
 start();
 liked('spotify');
 answer(nextRequest, []);
 assert.match(liked('spotify'), /No liked songs on Spotify yet\./);
 addons([spotify({account: {state: 'signedIn', display: 'someone else'}})]);
 assert.equal(SPL.state, 'loading', 'the visible list asks for the new account');
 assert.equal(SPL.ids.length, 0);
 addons([spotify({account: {state: 'signedOut'}})]);
 assert.doesNotMatch(liked(), /data-filter="spotify"/, 'signed out, the source goes');
 resetAddons();
 Lib.data = null;
});
