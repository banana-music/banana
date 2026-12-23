import test, {afterEach, beforeEach} from 'node:test';
import assert from 'node:assert/strict';
import {installEnv, eachSong} from './env.mjs';

const env = installEnv();
const {browseStatus, onAddons, providerArtistState, resetAddons} = await import('../../ui/js/addons.js');
const {runSongPick, songMenuItems} = await import('../../ui/js/actions.js');
const {A, onBridge} = await import('../../ui/js/host.js');
const {cleanCredits, spotifyId} = await import('../../ui/js/logic/spotify.js');
const router = await import('../../ui/js/router.js');
const {routeValid, setRoute} = router;
const {artistMenuItems, artistMenuTarget, openSpotifyAlbumMenu} = await import('../../ui/js/rowMenus.js');
const {Lib, songFromMeta, store} = await import('../../ui/js/state.js');
const {artistLinkHtml} = await import('../../ui/js/ui/links.js');
const {ctxs} = await import('../../ui/js/views/shared.js');
const {viewSearch} = await import('../../ui/js/views/search.js');
const {retrySpotifyPage, viewSpotifyAlbum, viewSpotifyArtist} = await import('../../ui/js/views/spotify.js');

const BAND = '0OdUWJ0sBjDrqHygGUXeCF', GUEST = '1vCWHaC5f2uS3yhpwWbIA6', ALBUM = '4aawyAB9vmqN3uQ7FjRGTy', EP = '4aawyAB9vmqN3uQ7FjRGTz';
const art = n => '/art/' + String(n).padStart(32, '0') + '.jpg';
const credit = (id, name) => ({id: 'spotify:artist:' + id, name});
const track = (last, title, artist = 'Band') => ({identity: {addon: {source: 'spotify', id: 'spotify:track:2TpxZ7JUBn3uw46aR7qd6' + last}}, title, artist, album: 'First', durationMs: 200000});
const release = (id, title, kind, releaseDate, extra = {}) => ({id: 'spotify:album:' + id, title, kind, artist: 'Band', permalink: 'https://open.spotify.com/album/' + id, releaseDate, releaseYear: releaseDate.slice(0, 4), trackCount: 2, ...extra});

const addon = (extra = {}) => ({id: 'spotify-librespot', name: 'Spotify (unofficial)', version: '0.1.0', kind: 'provider', source: 'spotify', official: true,
 capabilities: ['search', 'resolve', 'browse', 'account', 'play'], state: 'on', account: {state: 'signedIn', display: 'someone'}, ...extra});
const turn = (...list) => onAddons({addons: list});

let sent, next;
beforeEach(() => {
 sent = []; next = 700;
 Lib.songs.clear(); Lib.byIdent.clear();
 for (const op of ['providerArtist', 'providerCollection', 'providerSearch']) window.banana[op] = payload => { sent.push([op, payload]); return ++next; };
 resetAddons();
 setRoute({name: 'home'});
 env.take();
});
afterEach(() => {
 for (const op of ['providerArtist', 'providerCollection', 'providerSearch']) delete window.banana[op];
 setRoute({name: 'home'});
 resetAddons();
});

const artistAnswer = (extra = {}) => ({op: 'providerArtist', payload: {source: 'spotify', query_id: next, failed: false,
 artist: {id: 'spotify:artist:' + BAND, name: 'Band', permalink: 'https://open.spotify.com/artist/' + BAND},
 tracks: [track('V', 'One', 'Band, Guest'), track('W', 'Two')],
 credits: [[credit(BAND, 'Band'), credit(GUEST, 'Guest')], [credit(BAND, 'Band')]],
 collections: [release(ALBUM, 'First', 'album', '2024-05-17'), release(EP, 'Newer', 'ep', '2025')], ...extra}});
const albumAnswer = (extra = {}, collection = {}) => ({op: 'providerCollection', payload: {source: 'spotify', query_id: next, failed: false,
 collection: release(ALBUM, 'First', 'album', '2024-05-17', {artists: [credit(BAND, 'Band')], ...collection}),
 tracks: [track('V', 'One'), track('W', 'Two')], credits: [[credit(BAND, 'Band')], [credit(BAND, 'Band')]], ...extra}});

function openArtist(answer = artistAnswer) {
 turn(addon());
 setRoute({name: 'spotifyArtist', id: BAND});
 viewSpotifyArtist(BAND);
 onBridge(answer());
 return viewSpotifyArtist(BAND);
}

test('only 22 letters and digits are a Spotify id', () => {
 for (const name of ['spotifyArtist', 'spotifyAlbum']) {
  assert.equal(routeValid({name, id: BAND}), true);
  for (const id of ['', BAND + 'x', BAND.slice(1), 'spotify:artist:' + BAND, BAND.slice(1) + '"', null]) assert.equal(routeValid({name, id}), false, String(id));
 }
 assert.equal(spotifyId('spotify:album:' + BAND, 'artist'), null);
 assert.deepEqual(cleanCredits([credit(BAND, ' Band '), credit(BAND, 'Again'), credit('short', 'No'), credit(GUEST, ''), null]), [{id: BAND, name: 'Band'}]);
 assert.deepEqual(cleanCredits('x'), []);
});

test('each state of the add-on says what to do and asks for nothing', () => {
 const page = () => viewSpotifyArtist(BAND);
 assert.equal(browseStatus('spotify'), 'missing');
 assert.match(page(), /Install the Spotify add-on in Settings.*data-act="appleSettings"/s);
 for (const [state, words] of [
  [addon({state: 'available'}), /Install the Spotify add-on/],
  [addon({state: 'off'}), /Turn on the Spotify add-on/],
  [addon({state: 'failed'}), /Turn on the Spotify add-on/],
  [addon({state: 'starting'}), /Checking your Spotify account/],
  [addon({capabilities: ['search', 'play', 'account']}), /Update the Spotify add-on/],
  [addon({account: {state: 'checking'}}), /Checking your Spotify account/],
  [addon({account: {state: 'signedOut', needs: 'premium'}}), /Connect a Spotify Premium account in Settings/],
  [addon({account: {state: 'signingIn'}}), /Connect a Spotify Premium account in Settings/]
 ]) {
  turn(state);
  assert.match(page(), words);
  assert.match(viewSpotifyAlbum(ALBUM), words);
  assert.match(page(), /<h1>Spotify artist<\/h1>/);
 }
 assert.match(viewSpotifyArtist('nope'), /link isn't valid|link isn&#39;t valid/);
 assert.deepEqual(sent, []);
});

test('the artist page has the songs, the newest release first and the rest in shelves', () => {
 const html = openArtist();
 assert.deepEqual(sent, [['providerArtist', {source: 'spotify', ref: 'spotify:artist:' + BAND}]]);
 assert.match(html, /<h1>Band<\/h1>/);
 const latest = html.slice(html.indexOf('class="latest"'), html.indexOf('class="topsongs"'));
 assert.match(latest, new RegExp('data-route="spotifyAlbum" data-id="' + EP + '"'));
 assert.match(latest, /<div class="d">2025<\/div>/);
 assert.match(html, /aria-label="Albums".*First.*Band · 2024.*aria-label="Singles and EPs".*Newer.*EP · 2025/s);
 // The whole row plays, and there is no heart: Banana keeps no likes for songs only an add-on plays.
 assert.equal(html.match(/data-act="playTop"/g).length, 2);
 assert.doesNotMatch(html, /data-act="like"/);
 const ctx = ctxs.get('spotifyArtist:' + BAND);
 assert.equal(ctx.ids.length, 2);
 A.playList(ctx.ids, 0, ctx.src);
 const calls = eachSong(env.take().filter(([op]) => op === 'startList'));
 assert.deepEqual(calls.map(([op, p]) => [op, p.track.identity.addon.id.slice(-1)]), [['startList', 'V'], ['startList', 'W']]);
 // Opening it again asks nobody.
 viewSpotifyArtist(BAND);
 assert.equal(sent.length, 1);
});

test('releases of others go on a shelf of their own that names whose they are', () => {
 const guest = (n, title, kind) => release(ALBUM.slice(0, -1) + n, title, kind, '2026-01-0' + n, {artist: 'Someone else', appearsOn: true});
 const html = openArtist(() => artistAnswer({collections: [release(ALBUM, 'First', 'album', '2024-05-17'), guest(1, 'Their album', 'album'), guest(2, 'Their single', 'single')]}));
 // Newer than the artist's own, and still not their latest release or one of their albums.
 assert.match(html.slice(html.indexOf('class="latest"'), html.indexOf('class="topsongs"')), /First/);
 const shelf = html.slice(html.indexOf('aria-label="Appears on"'));
 assert.match(shelf, /Their single.*Someone else · 2026.*Their album.*Someone else · 2026/s);
 assert.doesNotMatch(html.slice(0, html.indexOf('aria-label="Appears on"')), /Their /);
 assert.doesNotMatch(html, /aria-label="Singles and EPs"/);
 resetAddons();
 assert.doesNotMatch(openArtist(), /Appears on/, 'no shelf without any');
});

test('Follow is kept on this PC under the artist\'s own key', () => {
 assert.match(openArtist(), new RegExp('data-act="follow" data-id="spotify.artist.' + BAND + '" aria-pressed="false">Follow<'));
 store.follows.add('spotify.artist.' + BAND);
 try { assert.match(viewSpotifyArtist(BAND), /aria-pressed="true">Following</); } finally { store.follows.delete('spotify.artist.' + BAND); }
});

test('pictures land on the page, its songs and its releases', () => {
 openArtist();
 onBridge({op: 'providerBrowseArt', payload: {source: 'spotify', query_id: next, covers: [
  {index: 0, art_url: art(1)}, {index: 2, art_url: art(2)}, {index: 4, art_url: art(3)}, {index: 1, art_url: 'https://i.scdn.co/image/x'}]}});
 const html = viewSpotifyArtist(BAND);
 assert.match(html, new RegExp('data-scart="0"><span class="art avatar"><img alt="" src="' + art(1)));
 // Place 4 is the second release: two songs come before the releases.
 assert.match(html, new RegExp('data-scart="4"[^>]*data-id="' + EP + '"[^>]*><span class="art "><img alt="" src="' + art(3)));
 const [one, two] = ctxs.get('spotifyArtist:' + BAND).ids.map(id => Lib.songs.get(id));
 assert.equal(two.art, art(2));
 assert.notEqual(one.art, 'https://i.scdn.co/image/x');
 assert.doesNotMatch(html, /scdn/);
});

test('a failed page says why, and Try again asks once more', () => {
 for (const [problem, words, retry] of [
  ['offline', /reach Spotify/, true], ['rateLimited', /Spotify is busy/, true], ['timedOut', /answer/, true],
  ['notFound', /Spotify has no page for this artist/, false], ['signedOut', /Connect a Spotify Premium account/, false],
  [undefined, /load this artist from Spotify/, true], ['<b>', /load this artist from Spotify/, true]
 ]) {
  resetAddons();
  const html = openArtist(() => artistAnswer({failed: true, artist: undefined, tracks: [], problem}));
  assert.match(html, words);
  assert.equal(html.includes('data-act="spotifyRetry"'), retry, String(problem));
  assert.doesNotMatch(html, /<b>/);
 }
 const asked = sent.length;
 viewSpotifyArtist(BAND);
 assert.equal(sent.length, asked, 'a failure is not asked again on its own');
 retrySpotifyPage('artist', BAND);
 assert.equal(sent.length, asked + 1);
 assert.match(viewSpotifyArtist(BAND), /Loading from Spotify/);
});

test('signing out or turning the add-on off empties the pages', () => {
 openArtist();
 turn(addon({account: {state: 'signedOut'}}));
 assert.equal(providerArtistState('spotify', 'spotify:artist:' + BAND), null);
 assert.match(viewSpotifyArtist(BAND), /Connect a Spotify Premium account/);
 turn(addon());
 viewSpotifyArtist(BAND);
 assert.equal(sent.length, 2, 'signed in again, the page is asked for again');
});

test('only the last twelve pages are kept', () => {
 turn(addon());
 const id = n => String(n).padStart(22, '0');
 for (let n = 0; n < 13; n++) (n % 2 ? viewSpotifyAlbum : viewSpotifyArtist)(id(n));
 assert.equal(providerArtistState('spotify', 'spotify:artist:' + id(0)), null);
 assert.ok(providerArtistState('spotify', 'spotify:artist:' + id(2)));
 assert.ok(providerArtistState('spotify', 'spotify:artist:' + id(12)));
});

test('an album page links its artist, lists its songs and says when some are missing', () => {
 turn(addon());
 setRoute({name: 'spotifyAlbum', id: ALBUM});
 viewSpotifyAlbum(ALBUM);
 assert.deepEqual(sent, [['providerCollection', {source: 'spotify', ref: 'spotify:album:' + ALBUM}]]);
 onBridge(albumAnswer());
 let html = viewSpotifyAlbum(ALBUM);
 assert.match(html, new RegExp('class="byline" data-act="go" data-route="spotifyArtist" data-id="' + BAND + '"'));
 assert.match(html, /<div class="kind">Album<\/div><h1>First<\/h1>/);
 assert.match(html, /17 May 2024 · 2 songs, 7 min/);
 assert.equal(html.match(/data-act="playRow"/g).length, 2);
 // The rows name no artist while every song is by the album's own.
 assert.doesNotMatch(html, /class="tt covers"/);

 retrySpotifyPage('album', ALBUM);
 onBridge(albumAnswer({tracks: [track('V', 'One', 'Band, Guest')], credits: [[credit(BAND, 'Band'), credit(GUEST, 'Guest')]]}, {trackCount: 70}));
 html = viewSpotifyAlbum(ALBUM);
 assert.match(html, /class="tt covers"/);
 assert.match(html, new RegExp('data-route="spotifyArtist" data-id="' + GUEST + '"[^>]*>Guest<'));
 assert.match(html, /Showing 1 of 70 songs\./);
 assert.doesNotMatch(html, /70 songs, /);

 retrySpotifyPage('album', ALBUM);
 onBridge(albumAnswer({}, {artists: [credit(BAND, 'Band'), credit(GUEST, 'Guest')], artist: 'Band, Guest'}));
 assert.match(viewSpotifyAlbum(ALBUM), new RegExp('class="madeby"><button[^>]*' + BAND + '.*, <button[^>]*' + GUEST, 's'));
});

test('what an add-on sends is escaped', () => {
 const bad = '"><img src=x onerror=alert(1)>';
 const html = openArtist(() => artistAnswer({artist: {id: 'spotify:artist:' + BAND, name: bad}, tracks: [track('V', bad, bad)], credits: [[credit(GUEST, bad)]],
  collections: [release(ALBUM, bad, 'album', bad), {...release('x', 'Bad id', 'album', '2024'), id: 'spotify:album:' + bad}]}));
 assert.doesNotMatch(html, /<img src=x/);
 assert.doesNotMatch(html, /Bad id/);
});

test('a song links its artists only while the add-on has pages', () => {
 openArtist();
 const id = ctxs.get('spotifyArtist:' + BAND).ids[0], s = Lib.songs.get(id);
 assert.match(artistLinkHtml(s), new RegExp('data-route="spotifyArtist" data-id="' + BAND + '"[^>]*>Band</button>, <button[^>]*data-id="' + GUEST + '"'));
 assert.ok(songMenuItems(id).some(item => item.id === 'artist'));
 // The queue names the song by its identity alone, and it stays the same song.
 assert.equal(songFromMeta({identity: s.identity, title: 'One', artist: 'Band, Guest'}), id);
 setRoute({name: 'home'});
 runSongPick(id, 'artist');
 assert.deepEqual(router.route, {name: 'spotifyArtist', id: BAND});
 turn(addon({state: 'off'}));
 assert.equal(artistLinkHtml(s), 'Band, Guest');
 assert.ok(!songMenuItems(id).some(item => item.id === 'artist'));
});

test('a search result carries its credits and its cover', async t => {
 t.mock.timers.enable({apis: ['setTimeout']});
 turn(addon());
 setRoute({name: 'search', q: 'one'});
 viewSearch('one');
 t.mock.timers.tick(300);
 const asked = sent.find(([op]) => op === 'providerSearch');
 assert.deepEqual(asked[1], {source: 'spotify', query: 'one'});
 onBridge({op: 'providerSearchResults', payload: {source: 'spotify', query_id: next, failed: false, tracks: [track('Z', 'One', 'Band')], credits: [[credit(BAND, 'Band')]]}});
 onBridge({op: 'providerSearchArt', payload: {source: 'spotify', query_id: next, covers: [{index: 0, art_url: art(8)}]}});
 const html = viewSearch('one');
 assert.match(html, new RegExp('data-route="spotifyArtist" data-id="' + BAND + '"'));
 assert.match(html, new RegExp(art(8)));
 // The name is what a right-click on the link uses for its menu.
 assert.match(html, /data-route="spotifyArtist"[^>]*data-artist-name="Band"/);
});

test('the menus of a Spotify artist and album', () => {
 turn(addon());
 const link = {dataset: {act: 'go', route: 'spotifyArtist', id: BAND, artistName: 'Band'}, closest: s => s === '[data-artist-name]' ? link : null};
 const target = artistMenuTarget(link);
 assert.deepEqual([target.source, target.id, target.name], ['spotify', BAND, 'Band']);
 assert.deepEqual(artistMenuItems(target).map(item => item.label || item), ['Go to artist', 'Copy artist name', 'Search for artist', 'Share', '-', 'Open on Spotify']);
 setRoute({name: 'spotifyArtist', id: BAND});
 assert.ok(!artistMenuItems(target).some(item => item.id === 'open'));
 assert.equal(openSpotifyAlbumMenu(null, ALBUM), false, 'no menu before the album is there');
});
