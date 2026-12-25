// Spotify on Home: the newest liked songs, and More from shelves of up to three artists, played in this run or liked, read
// from their artist pages one at a time, and none more once Spotify refuses the sign-in or asks Banana to wait. The answers
// are as bare as real ones: a song has artist ids only when the add-on sent them.
import test, {mock} from 'node:test';
import assert from 'node:assert/strict';
import {installEnv} from './env.mjs';

const env = installEnv();
const {onBridge} = await import('../../ui/js/host.js');
const {SPOTIFY_BROWSE, followSession, providerArtistState, requestProviderArtist, resetAddons} = await import('../../ui/js/addons.js');
const {Lib, songFromMeta, store} = await import('../../ui/js/state.js');
const {viewHome} = await import('../../ui/js/views/home.js');
const {SPL, moreSpotifyLikes, retrySpotifyLikes} = await import('../../ui/js/spotifyLikes.js');
const {SPP} = await import('../../ui/js/spotifyPlaylists.js');
const {ctxs} = await import('../../ui/js/views/shared.js');
const {SPH, WAIT_MS, homeArtists, retrySpotifyHome, spotifyHomeDraw} = await import('../../ui/js/views/spotifyHome.js');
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

/* The liked songs. `n` credits made-up artist n, as an add-on that names its artists does. */
const LIKE = k => ({identity: {addon: {source: 'spotify', id: 'spotify:track:' + String(k).padStart(22, 'L')}}, title: 'Liked ' + k, artist: 'Artist ' + k, album: 'Album', durationMs: 180000});
const likesAsked = () => env.calls.filter(([op, p]) => op === 'providerLibrary' && p.list === 'likes').length;
const likes = (tracks, extra = {}) => onBridge({op: 'providerLibrary', payload: {source: 'spotify', query_id: SPL.busy.request, list: 'likes', tracks, failed: false, ...extra}});
const likesRefused = problem => onBridge({op: 'providerLibrary', payload: {source: 'spotify', query_id: SPL.busy.request, list: 'likes', failed: true, ...(problem ? {problem} : {})}});
/* What the host's credits give each liked song (spotifyLikes.js). */
const credit = () => SPL.ids.forEach((id, i) => { Lib.songs.get(id).addonArtists = [{id: ART(i + 1), name: 'Artist ' + (i + 1)}]; });
const NOTHING = /Nothing from Spotify here yet\..*data-act="focusSearch"/;

/* Home with the Spotify add-on. Unless `open` is set, the liked songs have been read already and there are none. */
function start(addon = spotify(), library = true, open = false) {
 setRoute({name: 'home'});
 resetAddons();
 store.recent = [];
 Object.assign(SPH, {key: null, stopped: false, asked: new Set(), again: false});
 onBridge({op: 'library', payload: {local: true, artists: [], albums: [], songs: [], playlists: []}});
 settings(library);
 onBridge({op: 'addons', payload: {addons: [addon]}});
 if (!open && SPL.key) { spotifyHomeDraw(); likes([]); }
 env.take();
}

test('with nothing liked and nothing played there is a line with a way to Search, and no artist is asked for', () => {
 start();
 assert.match(spotifyHomeDraw().body, NOTHING);
 assert.equal(spotifyHomeDraw().busy, false);
 assert.deepEqual(asked(), []);
 assert.match(viewHome(), /src-spotify/);
 // An add-on from before the library leaves it to Home's own line, which points to Search too.
 start(spotify({capabilities: ['search', 'resolve', 'browse', 'account', 'play']}));
 assert.equal(spotifyHomeDraw(), null);
 assert.match(viewHome(), /data-act="focusSearch"/);
 assert.equal(likesAsked(), 0);
});

test('the artists of the songs played come newest first, each once, at most three', () => {
 start();
 for (const n of [1, 2, 1, 3, 4]) played(n);
 assert.deepEqual(homeArtists().map(a => a.name), ['Artist 4', 'Artist 3', 'Artist 1']);
});

test('one artist page at a time; each shelf shows that artist\'s own releases, newest first', () => {
 start();
 played(1); played(2);
 let draw = spotifyHomeDraw();
 assert.deepEqual(asked(), ['spotify:artist:' + ART(2)], 'the newest played artist first, alone');
 assert.equal(draw.busy, true);
 assert.match(draw.body, /aria-busy="true".*More from<\/span> <span class="who"><span class="ellipsis">Artist 2</, 'a placeholder holds the place of the first shelf');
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
  assert.doesNotMatch(draw.body, /class="shelf/, 'no shelf and no placeholder');
  assert.match(draw.body, problem === 'signedOut' ? /no longer accepts this sign-in.*data-act="appleSettings".*data-act="spotifyHomeRetry"/ : /asked Banana to slow down.*data-act="spotifyHomeRetry"/);
  assert.equal(SPH.stopped, true);
 }
 // Another account asks again, also for the page the account before was refused.
 onBridge({op: 'addons', payload: {addons: [spotify({account: {state: 'signedIn', display: 'other'}})]}});
 env.take();
 played(1); played(2);
 spotifyHomeDraw();
 assert.deepEqual(asked(), [], 'its liked songs come first');
 likes([]);
 spotifyHomeDraw();
 assert.equal(SPH.stopped, false);
 assert.deepEqual(asked(), ['spotify:artist:' + ART(2)]);
 artistPage(2, [album(2, 1, '2019-05-01')]);
 assert.match(spotifyHomeDraw().body, /data-id="MadeUpArtist0000000002"/);
});

test('after an update from a Banana without the choice no artist is asked for; Home only offers Show my Spotify library', () => {
 start(spotify(), false);
 played(1); played(2);
 const draw = spotifyHomeDraw();
 assert.match(draw.body, /data-act="showSpotifyLibrary"/);
 assert.doesNotMatch(draw.body, /class="shelf|More from/, 'no shelf and no placeholder');
 assert.equal(draw.busy, false);
 assert.match(viewHome(), /Show my Spotify library/);
 assert.deepEqual(env.take().filter(([op]) => op.startsWith('provider')), [], 'nothing at all goes to the add-on');
 // An artist page opened by hand is asked for as before. Its refusal is that page's own: Home still only makes its offer.
 setRoute({name: 'spotifyArtist', id: ART(1)});
 requestProviderArtist('spotify', 'spotify:artist:' + ART(1));
 assert.deepEqual(asked(), ['spotify:artist:' + ART(1)]);
 refused('rateLimited');
 setRoute({name: 'home'});
 assert.equal(spotifyHomeDraw().body, draw.body);
 assert.deepEqual(asked(), []);
 // An add-on from before the library has no choice to offer, so Home has no Spotify section and asks for nothing.
 start(spotify({capabilities: ['search', 'resolve', 'browse', 'account', 'play']}), false);
 played(1);
 assert.equal(spotifyHomeDraw(), null);
 assert.doesNotMatch(viewHome(), /src-spotify/);
 assert.deepEqual(asked(), []);
});

test('choosing Show my Spotify library brings the shelves; turning it off with Home open takes them away and asks for no more', () => {
 start(spotify(), false);
 played(1); played(2); played(3);
 spotifyHomeDraw();
 assert.deepEqual(asked(), []);
 settings(true);
 likes([]);
 assert.deepEqual(asked(), ['spotify:artist:' + ART(3)], 'Home, drawn again by itself, asks for the first');
 artistPage(3, [album(3, 1, '2020-01-01')]);
 assert.deepEqual(asked(), ['spotify:artist:' + ART(2)]);
 assert.match(env.el('#view').innerHTML, /Record 3\.1/);
 // Turned off while the second page is on its way: Home changes at once, and that answer brings nothing back.
 settings(false);
 assert.doesNotMatch(env.el('#view').innerHTML, /More from|Record 3\.1/);
 assert.match(env.el('#view').innerHTML, /data-act="showSpotifyLibrary"/);
 artistPage(2, [album(2, 1, '2020-01-01')]);
 assert.doesNotMatch(env.el('#view').innerHTML, /More from|Record 2\.1/);
 assert.deepEqual(asked(), [], 'and the third is never asked for');
 // On again: what was read is there, and the third follows.
 settings(true);
 likes([]);
 assert.match(env.el('#view').innerHTML, /Record 3\.1/);
 assert.deepEqual(asked(), ['spotify:artist:' + ART(1)]);
});

test('with the add-on off or signed out there is no Spotify section', () => {
 start(spotify({account: {state: 'signedOut'}}));
 played(1);
 assert.equal(spotifyHomeDraw(), null);
 assert.deepEqual(asked(), [], 'no artist page while signed out');
 start(spotify({state: 'off'}));
 played(1);
 assert.equal(spotifyHomeDraw(), null);
});

/* The listener opens the page of made-up artist n, which answers. */
function visit(n) {
 setRoute({name: 'spotifyArtist', id: ART(n)});
 requestProviderArtist('spotify', 'spotify:artist:' + ART(n));
 artistPage(n, [album(n, 1, '2020-01-01')]);
}
const has = n => providerArtistState('spotify', 'spotify:artist:' + ART(n))?.state === 'done';

test('the pages of Home\'s shelves stay after many other Spotify pages, so Home comes back whole and asks for nothing', () => {
 start();
 for (const n of [1, 2, 3]) played(n);
 for (const n of [3, 2, 1]) { spotifyHomeDraw(); artistPage(n, [album(n, 1, '2020-01-01')]); }
 for (let n = 11; n <= 30; n++) visit(n);
 assert.deepEqual([has(1), has(2), has(3)], [true, true, true]);
 assert.equal(Array.from({length: 20}, (_, i) => i + 11).filter(has).length, 9, 'twelve in all, Home\'s three among them');
 assert.ok(has(30) && has(22) && !has(21), 'of the others the newest');
 env.take();
 setRoute({name: 'home'});
 const draw = spotifyHomeDraw();
 for (const n of [1, 2, 3]) assert.match(draw.body, new RegExp('Record ' + n + '\\.1'));
 assert.equal(draw.busy, false);
 assert.deepEqual(asked(), []);
 // An artist that left Home's shelves is one of the many again.
 played(40);
 spotifyHomeDraw();
 artistPage(40, [album(40, 1, '2020-01-01')]);
 for (let n = 41; n <= 52; n++) visit(n);
 assert.deepEqual([has(1), has(2), has(3), has(40)], [false, true, true, true]);
});

test('Home keeps no page once the library is hidden, and none outlives a sign-out', () => {
 start();
 played(1);
 spotifyHomeDraw();
 artistPage(1, [album(1, 1, '2020-01-01')]);
 assert.deepEqual(SPOTIFY_BROWSE.home, ['spotify:artist:' + ART(1)]);
 settings(false);
 spotifyHomeDraw();
 assert.deepEqual(SPOTIFY_BROWSE.home, []);
 for (let n = 11; n <= 22; n++) visit(n);
 assert.equal(has(1), false, 'as old as any other');
 start();
 played(1);
 spotifyHomeDraw();
 artistPage(1, [album(1, 1, '2020-01-01')]);
 assert.ok(has(1));
 onBridge({op: 'addons', payload: {addons: [spotify({account: {state: 'signedOut'}})]}});
 assert.equal(has(1), false);
});

test('while a Listen together session is followed Home asks for no artist page; what is there stays, and the rest comes after it', () => {
 start();
 for (const n of [1, 2, 3]) played(n);
 spotifyHomeDraw();
 artistPage(3, [album(3, 1, '2020-01-01')]);
 assert.deepEqual(asked(), ['spotify:artist:' + ART(3), 'spotify:artist:' + ART(2)], 'the second is on its way');
 followSession(true);
 let body = env.el('#view').innerHTML;
 assert.match(body, /Record 3\.1/);
 assert.match(body, /aria-busy="true".*<span class="ellipsis">Artist 2</, 'the one on its way keeps its place');
 assert.doesNotMatch(body, /<span class="ellipsis">Artist 1</, 'no placeholder for what isn\'t asked for');
 artistPage(2, [album(2, 1, '2020-01-01')]);
 const draw = spotifyHomeDraw();
 assert.match(draw.body, /Record 2\.1/);
 assert.equal(draw.busy, false);
 assert.doesNotMatch(draw.body, /spotifyHomeRetry/, 'nothing went wrong');
 assert.deepEqual(asked(), []);
 // A page the listener opens is asked for as ever.
 requestProviderArtist('spotify', 'spotify:artist:' + ART(9));
 assert.deepEqual(asked(), ['spotify:artist:' + ART(9)]);
 artistPage(9, []);
 followSession(false);
 assert.deepEqual(asked(), ['spotify:artist:' + ART(1)], 'Home, drawn again by itself, goes on');
 // With nothing else to show there is no section, and not the line that says nothing was played.
 start();
 played(1);
 followSession(true);
 assert.equal(spotifyHomeDraw(), null);
 followSession(false);
 assert.match(spotifyHomeDraw().body, /aria-busy="true"/);
});

test('the Listen together panel calls the page by the names it has', async () => {
 const {readFileSync} = await import('node:fs');
 const panel = readFileSync(new URL('../../crates/banana-desktop/assets/listen/panel.js', import.meta.url), 'utf8');
 assert.match(panel, /import\("\/js\/addons\.js"\)\.then\(\(m\) => m\.followSession\(following\)\)/);
 assert.match(panel, /const following = next\.state === "together" && next\.role !== "host"/);
 assert.equal(typeof followSession, 'function');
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
 assert.match(spotifyHomeDraw().body, /spotifyHomeRetry/);
 // A check of the account (the add-on restarting or asking again) keeps the stop.
 onBridge({op: 'addons', payload: {addons: [spotify({account: {state: 'checking'}})]}});
 assert.match(spotifyHomeDraw().body, /aria-busy="true"/, 'a placeholder while the account is checked');
 onBridge({op: 'addons', payload: {addons: [spotify()]}});
 env.take();
 spotifyHomeDraw();
 likes([]);
 spotifyHomeDraw();
 assert.deepEqual(asked(), [], 'still stopped after a check');
 // A sign-out and a sign-in with the same name start a new round. The sign-out also takes the Spotify songs out of
 // what was played, so a song is played again.
 onBridge({op: 'addons', payload: {addons: [spotify({account: {state: 'signedOut'}})]}});
 onBridge({op: 'addons', payload: {addons: [spotify()]}});
 env.take();
 played(1);
 spotifyHomeDraw();
 likes([]);
 spotifyHomeDraw();
 assert.deepEqual(asked(), ['spotify:artist:' + ART(1)]);
 assert.equal(SPH.stopped, false);
});

test('a refusal of an artist page the listener opened stops the shelves too, also while Home is closed', () => {
 start();
 played(1); played(2);
 // Not on Home: the listener opens an artist page, and Spotify asks Banana to wait.
 setRoute({name: 'spotifyArtist', id: ART(9)});
 requestProviderArtist('spotify', 'spotify:artist:' + ART(9));
 env.take();
 refused('rateLimited');
 setRoute({name: 'home'});
 assert.doesNotMatch(spotifyHomeDraw().body, /class="shelf/, 'no placeholder and no shelf');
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
 assert.match(spotifyHomeDraw().body, /no longer accepts this sign-in/);
 // The add-on restarts, checks the kept sign-in and finds it dead; then the listener signs in again.
 for (const state of ['checking', 'signedOut']) onBridge({op: 'addons', payload: {addons: [spotify({account: {state}})]}});
 env.take();
 onBridge({op: 'addons', payload: {addons: [spotify()]}});
 played(1);
 spotifyHomeDraw();
 likes([]);
 spotifyHomeDraw();
 assert.deepEqual(asked(), ['spotify:artist:' + ART(1)], 'Home, drawn again on the sign-in, asks again');
 assert.equal(SPH.stopped, false);
});

test('right after connecting: the first page of liked songs is read once, shows as a shelf, and Liked songs uses it too', async () => {
 start(spotify(), true, true);
 assert.ok(SPL.busy, 'Home was drawn again on the sign-in and asked');
 let draw = spotifyHomeDraw();
 assert.equal(draw.busy, true);
 assert.match(draw.body, /<h3 id="spshl">Liked songs<\/h3>.*card skel/, 'a placeholder first');
 assert.equal(likesAsked(), 0, 'one request');
 likes([1, 2, 3, 4, 5, 6, 7, 8].map(LIKE), {next: 'a'.repeat(32)});
 draw = spotifyHomeDraw();
 assert.equal(draw.busy, false);
 assert.deepEqual([...draw.body.matchAll(/aria-label="Play (Liked \d)"/g)].map(m => m[1]), [1, 2, 3, 4, 5, 6, 7, 8].map(n => 'Liked ' + n), 'newest first');
 assert.match(draw.body, /data-act="likedFilter" data-filter="spotify"[^>]*>See all</);
 assert.match(draw.body, /data-act="shelfScroll"/);
 assert.deepEqual(asked(), [], 'songs without artist ids ask for no artist');
 // A click plays the song within all of them, so the rest follows as on Liked songs.
 const ctx = ctxs.get(/data-act="playTop" data-ctx="([^"]+)"/.exec(draw.body)[1]);
 assert.deepEqual([ctx.ids.length, ctx.src.spotifyLikes], [8, true]);
 const {viewLiked} = await import('../../ui/js/views/library.js');
 setRoute({name: 'liked', filter: 'spotify'});
 assert.match(viewLiked({name: 'liked', filter: 'spotify'}), /Liked 8/);
 assert.equal(likesAsked(), 0, 'nothing is read again');
 setRoute({name: 'home'});
});

test('liked songs that name their artists fill More from; the artists played come first, three in all', () => {
 start(spotify(), true, true);
 spotifyHomeDraw();
 setRoute({name: 'search'});
 likes([1, 2, 3, 4].map(LIKE));
 credit();
 setRoute({name: 'home'});
 env.take();
 assert.deepEqual(homeArtists().map(a => a.name), ['Artist 1', 'Artist 2', 'Artist 3']);
 let draw = spotifyHomeDraw();
 assert.deepEqual(asked(), ['spotify:artist:' + ART(1)], 'one page at a time');
 assert.equal((draw.body.match(/card skel/g) || []).length > 0, true);
 for (const n of [1, 2, 3]) assert.match(draw.body, new RegExp('aria-busy="true".*<span class="ellipsis">Artist ' + n + '<'), 'each has its place held');
 artistPage(1, [album(1, 1, '2020-01-01')]);
 assert.match(spotifyHomeDraw().body, /Record 1\.1/);
 played(9); played(2);
 assert.deepEqual(homeArtists().map(a => a.name), ['Artist 2', 'Artist 9', 'Artist 1']);
});

test('no, wait and no connection are one line with Try again, and no artist is asked for after them', () => {
 for (const [problem, line] of [['rateLimited', /asked Banana to slow down/], ['offline', /Couldn&#39;t reach Spotify/], ['timedOut', /didn&#39;t answer in time/], [undefined, /Couldn&#39;t load your Spotify likes/]]) {
  start(spotify(), true, true);
  spotifyHomeDraw();
  env.take();
  likesRefused(problem);
  let draw = spotifyHomeDraw();
  assert.match(draw.body, line, String(problem));
  assert.equal((draw.body.match(/data-act="spotifyHomeRetry"/g) || []).length, 1);
  assert.doesNotMatch(draw.body, /Nothing from Spotify/);
  assert.equal(draw.busy, false);
  assert.equal(likesAsked(), 0, 'not again on its own');
  played(1);
  spotifyHomeDraw();
  assert.equal(asked().length, ['rateLimited', 'offline'].includes(problem) ? 0 : 1, String(problem));
 }
 start(spotify(), true, true);
 spotifyHomeDraw();
 likesRefused('rateLimited');
 env.take();
 retrySpotifyHome();
 assert.equal(likesAsked(), 1);
 likes([LIKE(1)]);
 assert.match(spotifyHomeDraw().body, /Liked 1/);
 assert.doesNotMatch(spotifyHomeDraw().body, /spotifyHomeRetry/);
});

test('liked songs read on their own page after a refusal bring Home back without Try again', () => {
 start(spotify(), true, true);
 spotifyHomeDraw();
 likesRefused('rateLimited');
 setRoute({name: 'liked', filter: 'spotify'});
 assert.ok(retrySpotifyLikes());
 likes([LIKE(1)]);
 setRoute({name: 'home'});
 assert.match(spotifyHomeDraw().body, /Liked 1/);
 assert.doesNotMatch(spotifyHomeDraw().body, /spotifyHomeRetry/);
});

test('Try again after an artist page was refused asks for the pages that are missing, one at a time', () => {
 // Each artist request, and whether Home asked for it by itself (so the host may hold it during a slow-down).
 const sent = () => env.take().filter(([op]) => op === 'providerArtist').map(([, p]) => [p.ref, p.shelf === true]);
 start();
 played(1); played(2); played(3);
 spotifyHomeDraw();
 assert.deepEqual(sent(), [['spotify:artist:' + ART(3), true]], 'Home\'s own read is marked as a shelf\'s');
 artistPage(3, [album(3, 1, '2020-01-01')]);
 spotifyHomeDraw();
 env.take();
 refused('rateLimited');
 const draw = spotifyHomeDraw();
 assert.match(draw.body, /Record 3\.1/, 'what is there stays');
 assert.match(draw.body, /asked Banana to slow down.*spotifyHomeRetry/);
 assert.deepEqual(asked(), []);
 retrySpotifyHome();
 assert.deepEqual(sent(), [['spotify:artist:' + ART(2), false]], 'Try again goes to the add-on');
 artistPage(2, [album(2, 1, '2020-01-01')]);
 spotifyHomeDraw();
 assert.deepEqual(sent(), [['spotify:artist:' + ART(1), true]], 'a page asked for the first time stays Home\'s own');
});

test('after a Try again that was refused too, what Home asks for by itself at the end of the wait is its own again', () => {
 mock.timers.enable({apis: ['setTimeout', 'Date'], now: 1e12});
 try {
  const sent = () => env.take().filter(([op]) => op === 'providerArtist').map(([, p]) => p.shelf === true);
  start();
  played(1);
  spotifyHomeDraw();
  refused('rateLimited');
  retrySpotifyHome();
  refused('rateLimited');
  assert.deepEqual(sent(), [true, false]);
  mock.timers.tick(WAIT_MS);
  spotifyHomeDraw();
  assert.deepEqual(sent(), [true]);
 } finally {
  mock.timers.reset();
 }
});

test('Home is not drawn again for the later pages of the liked songs', () => {
 start(spotify(), true, true);
 spotifyHomeDraw();
 likes([1, 2].map(LIKE), {next: 'a'.repeat(32)});
 assert.ok(moreSpotifyLikes());
 env.el('#view').innerHTML = 'kept';
 likes([3, 4].map(LIKE), {next: 'b'.repeat(32)});
 assert.equal(env.el('#view').innerHTML, 'kept');
});

test('the account\'s playlists have a shelf where Banana reads them', () => {
 start();
 const {request} = SPP.busy;
 const list = [1, 2].map(n => ({id: 'spotify:playlist:' + String(n).padStart(22, 'P'), title: 'Mix ' + n, kind: 'playlist', artist: 'nate', permalink: 'https://open.spotify.com/playlist/' + String(n).padStart(22, 'P'), trackCount: 10 + n}));
 onBridge({op: 'providerLibrary', payload: {source: 'spotify', query_id: request, list: 'playlists', collections: list, failed: false}});
 const {body} = spotifyHomeDraw();
 assert.match(body, /<h3 id="spshp">Your playlists<\/h3>/);
 assert.match(body, /data-route="spotifyPlaylist" data-id="P{21}1"[^>]*>.*Mix 1.*11 songs/);
 assert.doesNotMatch(body, /Nothing from Spotify/);
});

test('a wait that Spotify asked for runs out by itself; a refused sign-in does not', () => {
 mock.timers.enable({apis: ['setTimeout', 'Date'], now: 1e12});
 try {
  // The liked songs were asked to wait.
  start(spotify(), true, true);
  spotifyHomeDraw();
  likesRefused('rateLimited');
  env.take();
  mock.timers.tick(WAIT_MS - 1000);
  spotifyHomeDraw();
  assert.equal(likesAsked(), 0, 'not before its time');
  mock.timers.tick(1000);
  assert.equal(likesAsked(), 1, 'Home, drawn again at the end of the wait, asks');
  likes([LIKE(1)]);
  assert.match(spotifyHomeDraw().body, /Liked 1/);
  // An artist page was, and Home is closed when the wait ends.
  played(1);
  spotifyHomeDraw();
  refused('rateLimited');
  env.take();
  setRoute({name: 'search'});
  mock.timers.tick(WAIT_MS);
  assert.deepEqual(asked(), [], 'nothing while Home is closed');
  setRoute({name: 'home'});
  assert.match(spotifyHomeDraw().body, /aria-busy="true"/);
  assert.deepEqual(asked(), ['spotify:artist:' + ART(1)]);
  // A sign-in that Spotify refused stays refused, also when another page is asked to wait after it.
  refused('signedOut');
  env.take();
  mock.timers.tick(3 * WAIT_MS);
  spotifyHomeDraw();
  assert.deepEqual(asked(), []);
  assert.equal(SPH.stopped, true);
  retrySpotifyHome();
  assert.deepEqual(asked(), ['spotify:artist:' + ART(1)], 'until Try again');
 } finally {
  mock.timers.reset();
 }
});
