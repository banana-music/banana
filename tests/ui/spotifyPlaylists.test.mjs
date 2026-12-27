// The Spotify account's playlists: in the sidebar while the listener lets Banana show the library, a page that comes with its
// first 50 songs and more only on request, and nothing of them saved.
import test from 'node:test';
import assert from 'node:assert/strict';
import {installEnv} from './env.mjs';

const env = installEnv();
const {A, onBridge} = await import('../../ui/js/host.js');
const {providerCollectionState, requestProviderArtistTracks, resetAddons} = await import('../../ui/js/addons.js');
const {readFileSync} = await import('node:fs');
const {SPP, retrySpotifyPlaylists} = await import('../../ui/js/spotifyPlaylists.js');
const {SIDEBAR} = await import('../../ui/js/providers.js');
const {listenerDocument, persistentOrder, store} = await import('../../ui/js/state.js');
const {accountId, madeUpId} = await import('../../ui/js/logic/listenerData.js');
const {viewSpotifyPlaylist} = await import('../../ui/js/views/spotify.js');
const {viewLibrary} = await import('../../ui/js/views/library.js');
const {libRoute} = await import('../../ui/js/logic/appleLibrary.js');
const {renderPlaylists} = await import('../../ui/js/views/sidebar.js');
const {setRoute} = await import('../../ui/js/router.js');
const {artArrived, markArtBroken} = await import('../../ui/js/ui/art.js');
const {ctxs, measureCols} = await import('../../ui/js/views/shared.js');
env.el('#view').clientWidth = 1340;
measureCols();

const CAPS = ['search', 'resolve', 'browse', 'browseTracks', 'account', 'play', 'library'];
const spotify = (extra = {}) => ({
 id: 'spotify-librespot', name: 'Spotify (unofficial)', version: '0.1.3', kind: 'provider', source: 'spotify', official: true,
 capabilities: CAPS, disclaimer: 'Unofficial.', state: 'on', account: {state: 'signedIn', display: 'nate'}, ...extra
});
const addons = list => onBridge({op: 'addons', payload: {addons: list}});
const settings = spotifyLibrary => onBridge({op: 'settings', payload: {mode: 'local', keepInTray: true, mediaKeys: true, volume: 50, muted: false, folders: [], scan: {state: 'idle', songs: 0, skipped: {}}, spotifyLibrary}});
const ops = op => env.take().filter(([name]) => name === op).map(([, p]) => p);
const id22 = n => 'MadeUpPlaylist' + String(n).padStart(8, '0');
const playlist = (n, extra = {}) => ({id: 'spotify:playlist:' + id22(n), title: 'Playlist ' + n, kind: 'playlist', artist: n % 2 ? 'nate' : 'spotify', permalink: 'https://open.spotify.com/playlist/' + id22(n), trackCount: 10 + n, ...extra});
const track = n => ({identity: {addon: {source: 'spotify', id: 'spotify:track:' + String(n).padStart(22, 'P')}}, title: 'Song ' + n, artist: 'Band ' + n, album: 'Album ' + n, durationMs: 200000});
const list = (request, collections, extra = {}) => onBridge({op: 'providerLibrary', payload: {source: 'spotify', query_id: request, list: 'playlists', collections, failed: false, ...extra}});

let nextRequest = 0;
const bridge = globalThis.window.banana;
for (const op of ['providerLibrary', 'providerCollection', 'providerArtist', 'providerArtistTracks']) bridge[op] = p => { env.calls.push([op, p]); return ++nextRequest; };

function start(chosen = true, list = [spotify()]) {
 setRoute({name: 'search'});
 resetAddons();
 onBridge({op: 'library', payload: {local: true, artists: [], albums: [], songs: [], playlists: []}});
 settings(chosen);
 addons(list);
}
const rows = () => SIDEBAR.spotify.rows;

test('nothing is asked while the listener has not chosen to show the library, nor of an older add-on', () => {
 start(false);
 assert.deepEqual(ops('providerLibrary'), []);
 assert.equal(SIDEBAR.spotify.on, false);
 start(true, [spotify({capabilities: CAPS.filter(c => c !== 'browseTracks')})]);
 assert.deepEqual(ops('providerLibrary'), [], 'an add-on that cannot list a playlist\'s songs is not asked for playlists');
 assert.equal(SIDEBAR.spotify.on, false);
});

test('the playlists come a page at a time, one after another, up to 300, as sidebar rows that open their page', () => {
 start();
 assert.deepEqual(ops('providerLibrary'), [{source: 'spotify', list: 'playlists'}]);
 assert.equal(SIDEBAR.spotify.state, 'loading');
 for (let page = 0; page < 11; page++) {
  const items = Array.from({length: 30}, (_, i) => playlist(page * 30 + i + 1));
  list(nextRequest, items, {next: 'h' + page});
  const asked = ops('providerLibrary');
  if (page < 9) assert.deepEqual(asked, [{source: 'spotify', list: 'playlists', cursor: 'h' + page}], 'page ' + (page + 2));
  else assert.deepEqual(asked, [], 'not past ten pages');
  if (page === 9) break;
 }
 assert.equal(rows().length, 300);
 const [first, second] = rows();
 assert.deepEqual([first.id, first.source, first.ref, first.trackCount], ['spl:' + id22(1), 'spotify', id22(1), 11]);
 assert.equal(second.title, 'Playlist 2');
 setRoute({name: 'search'});
 renderPlaylists();
 const html = env.el('#pllist').innerHTML;
 assert.match(html, new RegExp('data-act="go" data-route="spotifyPlaylist" data-id="' + id22(1) + '"'));
 assert.match(html, /Showing the first 300 of your Spotify playlists\./, 'the cut is said');
 assert.doesNotMatch(html, /didn&#39;t sync|spSidebarRetry/, 'and it is no failure');
 // The rows are the account's: they stay out of the saved order and out of listener.json.
 assert.deepEqual(persistentOrder([first.id, 'pl1']), ['pl1']);
 assert.ok(accountId(first.id));
});

test('a list the add-on could not read all of says some playlists are missing, and a whole one says nothing', () => {
 start();
 list(nextRequest, [playlist(1), playlist(2)], {partial: true});
 setRoute({name: 'search'});
 renderPlaylists();
 assert.match(env.el('#pllist').innerHTML, /Some of your Spotify playlists are missing\./);
 // Not while the sidebar shows another connected service only.
 const sc = SIDEBAR.soundcloud;
 SIDEBAR.soundcloud = {...sc, on: true, state: 'done', problem: null, rows: []};
 store.plService = 'soundcloud';
 renderPlaylists();
 assert.doesNotMatch(env.el('#pllist').innerHTML, /Spotify playlists are missing/);
 store.plService = 'all';
 SIDEBAR.soundcloud = sc;
 start();
 list(nextRequest, [playlist(1), playlist(2)]);
 renderPlaylists();
 assert.doesNotMatch(env.el('#pllist').innerHTML, /playlists are missing|Showing the first/);
});

test('turning the choice off, another account or a sign-out drops the rows and the playlist pages at once', () => {
 start();
 list(nextRequest, [playlist(1)]);
 env.take();
 setRoute({name: 'spotifyPlaylist', id: id22(1)});
 viewSpotifyPlaylist(id22(1));
 const page = providerCollectionState('spotify', 'spotify:playlist:' + id22(1));
 assert.ok(page, 'the page was asked for');
 settings(false);
 assert.equal(SIDEBAR.spotify.on, false);
 assert.deepEqual(rows(), []);
 // The open page is drawn again and asks once more, which the host holds back while the choice is off.
 assert.notEqual(providerCollectionState('spotify', 'spotify:playlist:' + id22(1)), page, 'the page of a private playlist is let go');
 settings(true);
 env.take();
 list(nextRequest, [playlist(2)]);
 assert.deepEqual(rows().map(r => r.ref), [id22(2)]);
 addons([spotify({account: {state: 'signedIn', display: 'someone else'}})]);
 assert.deepEqual(ops('providerLibrary'), [{source: 'spotify', list: 'playlists'}], 'the other account\'s list starts over');
 assert.deepEqual(rows(), []);
 addons([spotify({account: {state: 'signedOut'}})]);
 assert.equal(SIDEBAR.spotify.on, false);
 setRoute({name: 'search'});
});

test('a failure shows a card with Retry, and a lost place starts the list again once', () => {
 start();
 list(nextRequest, [playlist(1)], {next: 'h1'});
 env.take();
 onBridge({op: 'providerLibrary', payload: {source: 'spotify', query_id: nextRequest, list: 'playlists', failed: true, problem: 'notFound'}});
 assert.deepEqual(ops('providerLibrary'), [{source: 'spotify', list: 'playlists'}], 'from the top');
 assert.deepEqual(rows(), []);
 list(nextRequest, [playlist(1)], {next: 'h2'});
 env.take();
 onBridge({op: 'providerLibrary', payload: {source: 'spotify', query_id: nextRequest, list: 'playlists', failed: true, problem: 'offline'}});
 assert.equal(SIDEBAR.spotify.state, 'failed');
 renderPlaylists();
 const html = env.el('#pllist').innerHTML;
 assert.match(html, /Spotify didn&#39;t sync/);
 assert.match(html, /Some of your Spotify playlists are missing\. Couldn&#39;t reach Spotify\./);
 assert.match(html, /data-act="spSidebarRetry"/);
 assert.ok(retrySpotifyPlaylists());
 assert.deepEqual(ops('providerLibrary'), [{source: 'spotify', list: 'playlists', cursor: 'h2'}]);
});

test('a place lost again after the one restart ends the list as failed with Retry, and reads nothing more on its own', () => {
 start();
 const notFound = () => onBridge({op: 'providerLibrary', payload: {source: 'spotify', query_id: nextRequest, list: 'playlists', failed: true, problem: 'notFound'}});
 list(nextRequest, [playlist(1)], {next: 'h1'});
 list(nextRequest, [playlist(2)], {next: 'h2'});
 env.take();
 notFound();
 assert.deepEqual(ops('providerLibrary'), [{source: 'spotify', list: 'playlists'}], 'the one restart');
 list(nextRequest, [playlist(1)], {next: 'h1'});
 list(nextRequest, [playlist(2)], {next: 'h2'});
 env.take();
 notFound();
 assert.deepEqual(ops('providerLibrary'), [], 'not a second time, whatever pages came between');
 assert.equal(SIDEBAR.spotify.state, 'failed');
 renderPlaylists();
 assert.match(env.el('#pllist').innerHTML, /data-act="spSidebarRetry"/);
 // The four covers of a playlist that was opened stay through Retry.
 SPP.quads.set(id22(1), ['/art/' + '1'.repeat(32) + '.jpg', '/art/' + '2'.repeat(32) + '.jpg', '/art/' + '3'.repeat(32) + '.jpg', '/art/' + '4'.repeat(32) + '.jpg']);
 assert.ok(retrySpotifyPlaylists());
 assert.equal(SPP.quads.get(id22(1)).length, 4);
 assert.deepEqual(ops('providerLibrary'), [{source: 'spotify', list: 'playlists'}], 'Retry starts the list again');
});

test('Library reuses the sidebar list, including private and followed playlists, without reading songs', () => {
 start();
 const page = libRoute('spotify', 'playlists');
 setRoute(page);
 assert.match(viewLibrary(page), /Loading from Spotify/);
 assert.deepEqual(ops('providerLibrary'), [{source: 'spotify', list: 'playlists'}]);
 list(nextRequest, [playlist(1, {title: 'Private <mix>'}), playlist(2)]);
 const html = env.el('#view').innerHTML;
 assert.match(html, /data-section="playlists"[^>]*aria-pressed="true"/);
 assert.match(html, /Private &lt;mix&gt;/);
 assert.match(html, /data-route="spotifyPlaylist" data-id="MadeUpPlaylist00000002"/);
 assert.doesNotMatch(html, /spotifyLikesMore|data-ctx="liked:spotify"/);
 viewLibrary(page);
 assert.deepEqual(env.take().filter(([op]) => op.startsWith('provider')), []);
 setRoute({name: 'spotifyPlaylist', id: id22(2)});
 viewSpotifyPlaylist(id22(2));
 assert.deepEqual(ops('providerCollection'), [{source: 'spotify', ref: playlist(2).id}]);
 onBridge({op: 'providerCollection', payload: {source: 'spotify', query_id: nextRequest, failed: true, problem: 'notFound'}});
 assert.match(viewSpotifyPlaylist(id22(2)), /Spotify has no page for this playlist/);
});

test('Library drops old playlists during a read and distinguishes empty, failed and unsupported lists', () => {
 start();
 const page = libRoute('spotify', 'playlists');
 setRoute(page);
 list(nextRequest, [playlist(1)], {next: 'more'});
 const previous = nextRequest;
 addons([spotify({account: {state: 'signedIn', display: 'second'}})]);
 list(previous, [playlist(2)]);
 const shown = () => env.el('#view').innerHTML;
 assert.doesNotMatch(shown(), /Playlist [12]/);
 list(nextRequest, [], {failed: true, problem: 'offline'});
 assert.match(shown(), /data-act="spSidebarRetry"/);
 retrySpotifyPlaylists();
 list(nextRequest, []);
 assert.match(shown(), /No playlists on Spotify yet/);
 settings(false);
 settings(true);
 const hidden = nextRequest;
 settings(false);
 list(hidden, [playlist(3)]);
 assert.doesNotMatch(shown(), /data-source="spotify"|Playlist 3/);
 assert.deepEqual(ops('providerLibrary').map(p => p.cursor || p.list), ['playlists', 'more', 'playlists', 'playlists', 'playlists']);
 start(true, [spotify({capabilities: CAPS.filter(c => c !== 'browseTracks')})]);
 assert.doesNotMatch(viewLibrary(page), /data-section="playlists"/);
 assert.deepEqual(ops('providerLibrary'), [{source: 'spotify', list: 'likes'}]);
});

test('a playlist page comes with its first songs; more are read only after Show more songs', () => {
 start();
 list(nextRequest, [playlist(1, {trackCount: 120})]);
 env.take();
 const ref = 'spotify:playlist:' + id22(1);
 setRoute({name: 'spotifyPlaylist', id: id22(1)});
 assert.match(viewSpotifyPlaylist(id22(1)), /Loading from Spotify/);
 assert.deepEqual(ops('providerCollection'), [{source: 'spotify', ref}]);
 onBridge({op: 'providerCollection', payload: {source: 'spotify', query_id: nextRequest, collection: {...playlist(1), trackCount: 120}, tracks: Array.from({length: 50}, (_, i) => track(i + 1)), failed: false}});
 let html = viewSpotifyPlaylist(id22(1));
 assert.match(html, /<h1>Playlist 1<\/h1>/);
 assert.doesNotMatch(html, /class="byline"/, 'the account\'s own playlist names no owner');
 assert.match(html, /120 songs/);
 assert.match(html, /Showing 50 of 120 songs\./);
 assert.match(html, /data-act="spotifyPlaylistSongs"/);
 assert.deepEqual(ops('providerArtistTracks'), [], 'nothing more is read on its own');
 // Show more songs: the list a page at a time starts at the first song, so the page after it follows at once.
 assert.match(readFileSync('ui/js/main.js', 'utf8'), /case 'spotifyPlaylistSongs': if \(isSpotifyId\(id\) && requestProviderArtistTracks\('spotify', 'spotify:playlist:' \+ id\)\)/);
 requestProviderArtistTracks('spotify', ref);
 assert.deepEqual(ops('providerArtistTracks'), [{source: 'spotify', ref}]);
 onBridge({op: 'providerArtistTracks', payload: {source: 'spotify', query_id: nextRequest, tracks: Array.from({length: 50}, (_, i) => track(i + 1)), next: 'p2', failed: false}});
 viewSpotifyPlaylist(id22(1));
 assert.deepEqual(ops('providerArtistTracks'), [{source: 'spotify', ref, cursor: 'p2'}]);
 onBridge({op: 'providerArtistTracks', payload: {source: 'spotify', query_id: nextRequest, tracks: Array.from({length: 50}, (_, i) => track(i + 51)), next: 'p3', failed: false}});
 html = viewSpotifyPlaylist(id22(1));
 assert.match(html, /Showing 100 of 120 songs\./);
 assert.equal(ctxs.get('spotifyPlaylist:' + id22(1)).ids.length, 100);
 assert.deepEqual(ops('providerArtistTracks'), [], 'and no further page without a click');
 setRoute({name: 'search'});
});

test('a playlist whose place the add-on lost reads from the top again, once, and a failed page says why', () => {
 start();
 list(nextRequest, [playlist(2, {trackCount: 200})]);
 env.take();
 const ref = 'spotify:playlist:' + id22(2);
 const page = (from, extra = {}) => onBridge({op: 'providerArtistTracks', payload: {source: 'spotify', query_id: nextRequest, tracks: Array.from({length: 50}, (_, i) => track(from + i)), failed: false, ...extra}});
 const failed = problem => onBridge({op: 'providerArtistTracks', payload: {source: 'spotify', query_id: nextRequest, tracks: [], failed: true, problem}});
 setRoute({name: 'spotifyPlaylist', id: id22(2)});
 viewSpotifyPlaylist(id22(2));
 onBridge({op: 'providerCollection', payload: {source: 'spotify', query_id: nextRequest, collection: {...playlist(2), trackCount: 200}, tracks: Array.from({length: 50}, (_, i) => track(i + 1)), failed: false}});
 env.take();
 requestProviderArtistTracks('spotify', ref);
 page(1, {next: 'p2'});
 viewSpotifyPlaylist(id22(2));
 page(51, {next: 'p3'});
 assert.match(viewSpotifyPlaylist(id22(2)), /Showing 100 of 200 songs\./);
 env.take();
 // The add-on forgot the place of page 3: the list is read from its first page, the two that are here are passed over, and
 // page 3 comes without a click.
 requestProviderArtistTracks('spotify', ref);
 assert.deepEqual(ops('providerArtistTracks'), [{source: 'spotify', ref, cursor: 'p3'}]);
 failed('notFound');
 assert.deepEqual(ops('providerArtistTracks'), [{source: 'spotify', ref}]);
 page(1, {next: 'q2'});
 assert.deepEqual(ops('providerArtistTracks'), [{source: 'spotify', ref, cursor: 'q2'}]);
 page(51, {next: 'q3'});
 assert.deepEqual(ops('providerArtistTracks'), [{source: 'spotify', ref, cursor: 'q3'}]);
 page(101, {next: 'q4'});
 let html = viewSpotifyPlaylist(id22(2));
 assert.match(html, /Showing 150 of 200 songs\./);
 assert.equal(ctxs.get('spotifyPlaylist:' + id22(2)).ids.length, 150, 'each song once');
 // Each failure says why: a slow-down and a sign-out have their own line.
 requestProviderArtistTracks('spotify', ref);
 failed('rateLimited');
 html = viewSpotifyPlaylist(id22(2));
 assert.match(html, /Spotify is busy\. Wait a minute, then try again\./);
 assert.match(html, /data-act="spotifyPlaylistSongs"/, 'with Retry');
 requestProviderArtistTracks('spotify', ref);
 failed('signedOut');
 html = viewSpotifyPlaylist(id22(2));
 assert.match(html, /Connect a Spotify Premium account in Settings/);
 assert.doesNotMatch(html, /data-act="spotifyPlaylistSongs"/);
 // A place lost again during that read from the top is not read again on its own.
 requestProviderArtistTracks('spotify', ref);
 env.take();
 failed('notFound');
 assert.deepEqual(ops('providerArtistTracks'), [{source: 'spotify', ref}], 'from the top');
 page(1, {next: 'r2'});
 assert.deepEqual(ops('providerArtistTracks'), [{source: 'spotify', ref, cursor: 'r2'}]);
 failed('notFound');
 assert.deepEqual(ops('providerArtistTracks'), [], 'not again');
 html = viewSpotifyPlaylist(id22(2));
 assert.match(html, /Couldn&#39;t load more songs\./);
 assert.equal(ctxs.get('spotifyPlaylist:' + id22(2)).ids.length, 150, 'the songs that came stay');
 setRoute({name: 'home'});
});

test('Retry after a failed read from the top asks again, and a place lost twice starts the list again on the next click', () => {
 start();
 list(nextRequest, [playlist(4, {trackCount: 200})]);
 env.take();
 const ref = 'spotify:playlist:' + id22(4);
 const page = (from, extra = {}) => onBridge({op: 'providerArtistTracks', payload: {source: 'spotify', query_id: nextRequest, tracks: Array.from({length: 50}, (_, i) => track(from + i)), failed: false, ...extra}});
 const failed = problem => onBridge({op: 'providerArtistTracks', payload: {source: 'spotify', query_id: nextRequest, tracks: [], failed: true, problem}});
 setRoute({name: 'spotifyPlaylist', id: id22(4)});
 viewSpotifyPlaylist(id22(4));
 onBridge({op: 'providerCollection', payload: {source: 'spotify', query_id: nextRequest, collection: {...playlist(4), trackCount: 200}, tracks: Array.from({length: 50}, (_, i) => track(i + 1)), failed: false}});
 requestProviderArtistTracks('spotify', ref);
 page(1, {next: 'p2'});
 viewSpotifyPlaylist(id22(4));
 page(51, {next: 'p3'});
 env.take();
 // Lost, and the first page of the read from the top fails: Retry asks for that first page again.
 requestProviderArtistTracks('spotify', ref);
 assert.deepEqual(ops('providerArtistTracks'), [{source: 'spotify', ref, cursor: 'p3'}]);
 failed('notFound');
 assert.deepEqual(ops('providerArtistTracks'), [{source: 'spotify', ref}]);
 failed('rateLimited');
 assert.match(viewSpotifyPlaylist(id22(4)), /Spotify is busy/);
 requestProviderArtistTracks('spotify', ref);
 assert.deepEqual(ops('providerArtistTracks'), [{source: 'spotify', ref}], 'Retry asks again');
 // After that click a lost place starts the list once more on its own; lost again in the same read, the list says so,
 // and the next click starts it again from the top.
 page(1, {next: 'q2'});
 assert.deepEqual(ops('providerArtistTracks'), [{source: 'spotify', ref, cursor: 'q2'}]);
 failed('notFound');
 assert.deepEqual(ops('providerArtistTracks'), [{source: 'spotify', ref}]);
 page(1, {next: 'q2'});
 assert.deepEqual(ops('providerArtistTracks'), [{source: 'spotify', ref, cursor: 'q2'}]);
 failed('notFound');
 assert.deepEqual(ops('providerArtistTracks'), [], 'nothing on its own');
 assert.match(viewSpotifyPlaylist(id22(4)), /Couldn&#39;t load more songs/);
 requestProviderArtistTracks('spotify', ref);
 assert.deepEqual(ops('providerArtistTracks'), [{source: 'spotify', ref, cursor: 'q2'}]);
 failed('notFound');
 assert.deepEqual(ops('providerArtistTracks'), [{source: 'spotify', ref}], 'from the top again');
 page(1, {next: 's2'});
 page(51, {next: 's3'});
 page(101);
 const html = viewSpotifyPlaylist(id22(4));
 assert.equal(ctxs.get('spotifyPlaylist:' + id22(4)).ids.length, 150);
 assert.doesNotMatch(html, /Couldn&#39;t load more songs/);
 setRoute({name: 'home'});
});

test('once the last page is in, a playlist counts the songs that came, not the episodes and songs that can\'t play here', () => {
 start();
 list(nextRequest, [playlist(3, {trackCount: 120})]);
 env.take();
 const ref = 'spotify:playlist:' + id22(3);
 setRoute({name: 'spotifyPlaylist', id: id22(3)});
 viewSpotifyPlaylist(id22(3));
 onBridge({op: 'providerCollection', payload: {source: 'spotify', query_id: nextRequest, collection: {...playlist(3), trackCount: 120}, tracks: Array.from({length: 50}, (_, i) => track(i + 1)), failed: false}});
 let html = viewSpotifyPlaylist(id22(3));
 assert.match(html, /120 songs/, 'Spotify\'s count until the list is in');
 requestProviderArtistTracks('spotify', ref);
 onBridge({op: 'providerArtistTracks', payload: {source: 'spotify', query_id: nextRequest, tracks: Array.from({length: 50}, (_, i) => track(i + 1)), next: 'p2', failed: false}});
 viewSpotifyPlaylist(id22(3));
 // The last page: 40 songs, where Spotify counted 70 more items.
 onBridge({op: 'providerArtistTracks', payload: {source: 'spotify', query_id: nextRequest, tracks: Array.from({length: 40}, (_, i) => track(i + 51)), failed: false}});
 html = viewSpotifyPlaylist(id22(3));
 assert.match(html, /<span class="chip">90 songs<\/span>/);
 assert.doesNotMatch(html, /Showing \d+ of/);
 assert.doesNotMatch(html, /data-act="spotifyPlaylistSongs"/, 'no Show more that brings nothing');
 setRoute({name: 'home'});
});

test('a followed playlist names its owner, and one without a picture shows four of its songs\' covers', () => {
 start();
 list(nextRequest, [playlist(2)]);
 env.take();
 setRoute({name: 'spotifyPlaylist', id: id22(2)});
 viewSpotifyPlaylist(id22(2));
 onBridge({op: 'providerCollection', payload: {source: 'spotify', query_id: nextRequest, collection: playlist(2), tracks: [1, 2, 3, 4, 5].map(track), failed: false}});
 let html = viewSpotifyPlaylist(id22(2));
 assert.match(html, /<div class="byline">Spotify<\/div>/);
 assert.doesNotMatch(html, /class="art quad/, 'a plain tile while no covers have come');
 assert.equal(rows()[0].quad, undefined);
 onBridge({op: 'providerBrowseArt', payload: {source: 'spotify', query_id: nextRequest, covers: [1, 2, 3, 4].map(index => ({index, art_url: '/art/' + String(index).repeat(32) + '.jpg'}))}});
 html = viewSpotifyPlaylist(id22(2));
 assert.match(html, /class="art quad cover"/);
 assert.equal(rows()[0].quad.length, 4, 'the sidebar row shows them too');
 setRoute({name: 'search'});
});

test('a playlist\'s own picture that comes after its songs\' covers fills the whole place, and so does the first of fewer than four', () => {
 start();
 list(nextRequest, [playlist(2)]);
 env.take();
 setRoute({name: 'spotifyPlaylist', id: id22(2)});
 viewSpotifyPlaylist(id22(2));
 onBridge({op: 'providerCollection', payload: {source: 'spotify', query_id: nextRequest, collection: playlist(2), tracks: [1, 2, 3, 4].map(track), failed: false}});
 const path = n => '/art/' + String(n).repeat(32) + '.jpg';
 const art = (...covers) => onBridge({op: 'providerBrowseArt', payload: {source: 'spotify', query_id: nextRequest, covers: covers.map(index => ({index, art_url: path(index)}))}});
 const cover = html => /data-scart="0">(<span class="art.*?<\/span>)/.exec(html)[1];
 art(1, 2, 3, 4);
 assert.equal(cover(viewSpotifyPlaylist(id22(2))).match(/<img /g).length, 4);
 // A cover of the four that can't be drawn: the first one that can is not left alone in a corner.
 markArtBroken(path(1));
 assert.equal(cover(viewSpotifyPlaylist(id22(2))), '<span class="art cover"><img alt="" src="' + path(2) + '" data-tint-src></span>');
 artArrived(path(1));
 // The page keeps what it drew and only the picture changes in it.
 const classes = new Set(['art', 'quad', 'cover']);
 const drawn = {classList: {remove: name => classes.delete(name)}, innerHTML: 'four covers', querySelector: () => null};
 const all = document.querySelectorAll;
 document.querySelectorAll = s => s === '#view [data-scart="0"] > .art' ? [drawn] : [];
 art(0);
 document.querySelectorAll = all;
 assert.equal(drawn.innerHTML, '<img alt="" src="' + path(0) + '" data-tint-src>');
 assert.deepEqual([...classes], ['art', 'cover'], 'not in one of four places');
 assert.equal(cover(viewSpotifyPlaylist(id22(2))), '<span class="art cover">' + drawn.innerHTML + '</span>', 'as it is drawn anew');
 setRoute({name: 'search'});
});

test('playing a playlist saves nothing of it', () => {
 start();
 list(nextRequest, [playlist(1)]);
 env.take();
 setRoute({name: 'spotifyPlaylist', id: id22(1)});
 viewSpotifyPlaylist(id22(1));
 onBridge({op: 'providerCollection', payload: {source: 'spotify', query_id: nextRequest, collection: playlist(1), tracks: [1, 2].map(track), failed: false}});
 viewSpotifyPlaylist(id22(1));
 const before = JSON.stringify(store.plPlayed);
 const ctx = ctxs.get('spotifyPlaylist:' + id22(1));
 assert.deepEqual(ctx.src, {kind: 'spotifyPlaylist', id: id22(1), title: 'Playlist 1'});
 A.playList(ctx.ids, 0, ctx.src);
 assert.equal(JSON.stringify(store.plPlayed), before, 'the sidebar\'s Recently played order is not changed');
 const doc = JSON.stringify(listenerDocument(id => !madeUpId(id) && !accountId(id)));
 assert.doesNotMatch(doc, new RegExp(id22(1)));
 assert.doesNotMatch(doc, /Playlist 1/);
 assert.equal(SPP.pages.length, 1);
 setRoute({name: 'search'});
});
