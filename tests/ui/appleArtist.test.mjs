// Apple Music artist pages in the page: the artist links that appear once the host names an artist, the route, every state of
// the page (loading, done, empty, failed, not connected), Play and Shuffle through the Apple queue path, pictures that follow
// the page, and the rules that keep a late or foreign message away from the wrong page. The host data here is synthetic.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { installEnv, localLibrary } from './env.mjs';

const env = installEnv();
const { onBridge, A } = await import('../../ui/js/host.js');
const { S, Lib, song, metaOf } = await import('../../ui/js/state.js');
const apple = await import('../../ui/js/apple.js');
const artistData = await import('../../ui/js/appleArtist.js');
const wire = await import('../../ui/js/logic/appleWire.js');
const words = await import('../../ui/js/logic/appleText.js');
const { viewSearch } = await import('../../ui/js/views/search.js');
const { renderNP } = await import('../../ui/js/player/nowplaying.js');
const { nowHtml } = await import('../../ui/js/player/bar.js');
const router = await import('../../ui/js/router.js');
const { setRoute, go, routeValid } = router;
const { renderView } = await import('../../ui/js/views/index.js');
const { ctxs } = await import('../../ui/js/views/shared.js');
const { artistLinkHtml } = await import('../../ui/js/ui/links.js');

const BAD = '"><img src=x onerror=alert(1)>';
const ESCAPED = '&quot;&gt;&lt;img src=x onerror=alert(1)&gt;';
const ART_A = '/art/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.jpg';
const ART_B = '/art/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb.png';
const ART_C = '/art/cccccccccccccccccccccccccccccccc.jpg';
const read = rel => readFileSync(new URL('../../' + rel, import.meta.url), 'utf8');

const status = (state, extra = {}) => onBridge({ op: 'appleStatus', payload: { state, ...extra } });
const LOCAL = () => onBridge({ op: 'settings', payload: { mode: 'local', keepInTray: true, mediaKeys: true, volume: 50, muted: false, folders: [], scan: { state: 'idle', songs: 0, skipped: {} } } });
const track = (id, title = 'Song ' + id, extra = {}) => ({ identity: { catalog: id }, libraryId: null, title, artist: 'The Band', album: 'Album', durationMs: 180000, ...extra });
const songOf = catalog => [...Lib.songs.values()].find(s => s.apple && s.identity && s.identity.catalog === catalog);
function withTimers(fn) {
  const timers = [];
  const real = globalThis.setTimeout;
  globalThis.setTimeout = (f, ms) => { timers.push([f, ms]); return timers.length; };
  try { return fn(timers); } finally { globalThis.setTimeout = real; }
}
const fire = timers => { for (const [f] of timers.splice(0)) f(); };
const imgs = html => [...html.matchAll(/<img alt="" src="([^"]*)"/g)].map(m => m[1]);
const view = () => env.el('#view').innerHTML;

let nextQuery = 100, nextArtist = 500;
window.banana.appleSearch = payload => { env.calls.push(['appleSearch', payload]); return ++nextQuery; };
window.banana.appleArtist = payload => { env.calls.push(['appleArtist', payload]); return ++nextArtist; };
const artistCalls = () => env.calls.filter(c => c[0] === 'appleArtist');

const results = (queryId, tracks) => onBridge({ op: 'appleSearchResults', payload: { query_id: queryId, tracks } });
const trackArtists = tracks => onBridge({ op: 'appleTrackArtists', payload: { tracks } });
const page = (request, extra = {}) => onBridge({ op: 'appleArtistPage', payload: { request, artist: '5765', name: 'The Band', songs: [track('a1', 'Top one'), track('a2', 'Top two'), track('a3', 'Top three')], albums: [{ id: '900', name: 'First', year: 2019, trackCount: 12 }, { id: '901', name: 'Second' }], ...extra } });
const art = (request, kind, id, url) => onBridge({ op: 'appleArtistArt', payload: { request, kind, id, art_url: url } });
const failed = (request, code) => onBridge({ op: 'appleArtistFailed', payload: { request, code } });
const snapshot = (current, picks = []) => onBridge({ op: 'snapshot', payload: { state: 'open', rev: 1, current, picks, lane: [], playing: true, positionMs: 0, shuffle: false, repeat: 'off', canNext: picks.length > 0, hasHistory: false } });
const entry = (id, catalog) => ({ entry: { id, track: { identity: { catalog }, title: 'Apple Song', artist: 'The Band', album: 'Apple Album', durationMs: 200000 } }, availability: { state: 'confirmed' } });

/* Opens the artist page of `id` the way a click on a link does, and returns the id of the request it sent. */
function open(id = '5765') {
  env.take();
  let request = null;
  withTimers(() => { go({ name: 'appleArtist', id }); });
  const sent = env.take().filter(c => c[0] === 'appleArtist');
  if (sent.length) request = nextArtist;
  return { request, sent };
}
/* What a click on Try again does: ask again and draw the page. */
const again = () => withTimers(() => { artistData.retryAppleArtist('5765'); renderView({ keepFocus: true }); });
const reset = () => { setRoute({ name: 'home' }); status('unavailable'); status('connected'); env.take(); };

// ---------- the wire ----------

test('the page keeps only well formed artist messages and cuts them to the host\'s caps', () => {
  assert.deepEqual(wire.cleanTrackArtists({ tracks: [{ id: '1', artist: '2' }, { id: BAD, artist: '2' }, { id: '3', artist: BAD }, { id: '4' }, null, 'x', { id: '5', artist: '6', extra: 1 }] }), [{ id: '1', artist: '2' }, { id: '5', artist: '6' }]);
  assert.deepEqual(wire.cleanTrackArtists({ tracks: Array.from({ length: 40 }, (_, n) => ({ id: String(n + 1), artist: '9' })) }).length, wire.MAX_RESULTS);
  for (const bad of [undefined, null, 'x', [], {}, { tracks: 'x' }, { tracks: {} }]) assert.deepEqual(wire.cleanTrackArtists(bad), [], JSON.stringify(bad));

  const good = { request: 7, artist: '5765', name: ' The Band ', songs: [track('1', 'One'), { title: 'No identity' }, track('1', 'Twice'), track('2', 'Two')], albums: [{ id: '9', name: 'First', year: 2019, trackCount: 12 }, { id: '9', name: 'Twice' }, { id: BAD, name: 'Bad id' }, { id: '8', name: '' }, { id: '7', name: 'Odd', year: 'x', trackCount: -1 }] };
  const clean = wire.cleanArtistPage(good);
  assert.equal(clean.request, 7);
  assert.equal(clean.name, 'The Band');
  assert.deepEqual(clean.songs.map(t => t.title), ['One', 'Two'], 'a bad or repeated song is dropped');
  assert.deepEqual(clean.albums, [{ id: '9', name: 'First', year: 2019, trackCount: 12, art: undefined }, { id: '7', name: 'Odd', year: null, trackCount: null, art: undefined }]);
  const many = wire.cleanArtistPage({ request: 1, artist: '1', name: 'X', songs: Array.from({ length: 60 }, (_, n) => track(String(n + 1))), albums: Array.from({ length: 60 }, (_, n) => ({ id: String(n + 1), name: 'A' + n })) });
  assert.deepEqual([many.songs.length, many.albums.length], [wire.MAX_ARTIST_SONGS, wire.MAX_ARTIST_ALBUMS]);
  for (const bad of [undefined, null, [], 'x', {}, { ...good, request: -1 }, { ...good, request: 1.5 }, { ...good, request: '7' }, { ...good, artist: BAD }, { ...good, artist: 5 }, { ...good, name: '   ' }, { ...good, name: 5 }]) {
    assert.equal(wire.cleanArtistPage(bad), null, JSON.stringify(bad));
  }

  assert.deepEqual(wire.cleanArtistArt({ request: 1, kind: 'album', id: '9', art_url: ART_A }), { request: 1, kind: 'album', id: '9', art: ART_A });
  for (const bad of [{ request: 1, kind: 'album', id: '9', art_url: 'https://is1-ssl.mzstatic.com/a.jpg' }, { request: 1, kind: 'album', id: '9', art_url: '//x/art/' + 'a'.repeat(32) + '.jpg' }, { request: 1, kind: 'album', id: '9', art_url: ART_A + '?x=1' },
    { request: 1, kind: 'album', id: '9', art_url: '/art/' + 'A'.repeat(32) + '.jpg' }, { request: 1, kind: 'album', id: '9' }, { request: 1, kind: 'playlist', id: '9', art_url: ART_A }, { request: 1, kind: 'toString', id: '9', art_url: ART_A },
    { request: 1, kind: 'album', id: BAD, art_url: ART_A }, { request: -1, kind: 'album', id: '9', art_url: ART_A }, { request: 1, kind: 'album', id: '9', artUrl: ART_A }, null, [], 'x']) {
    assert.equal(wire.cleanArtistArt(bad), null, JSON.stringify(bad));
  }
  assert.deepEqual(wire.cleanArtistFailed({ request: 3, code: 'notFound' }), { request: 3, code: 'notFound' });
  assert.deepEqual(wire.cleanArtistFailed({ request: 3, code: 'appleBusy' }), { request: 3, code: 'appleBusy' });
  assert.deepEqual(wire.cleanArtistFailed({ request: 3, code: 'somethingNew' }), { request: 3, code: 'appleUnavailable' }, 'an unknown code still ends the request');
  for (const bad of [undefined, null, [], 'x', {}, { code: 'notFound' }, { request: 'x', code: 'notFound' }]) assert.equal(wire.cleanArtistFailed(bad), null, JSON.stringify(bad));
  assert.deepEqual(wire.ARTIST_FAILURES, ['appleUnavailable', 'appleBusy', 'notFound', 'notListed']);
  assert.deepEqual(wire.cleanArtistFailed({ request: 3, code: 'notListed' }), { request: 3, code: 'notListed' });
  assert.deepEqual(wire.ARTIST_ART_KINDS, ['artist', 'album', 'song']);
});

// ---------- artist links ----------

test('an Apple song links its artist only after the host names one, in search rows, Now playing and the player bar', () => {
  status('connected');
  LOCAL();
  apple.appleSearch('band');
  const q = nextQuery;
  results(q, [track('s1', 'Linked song'), track('s2', 'Unnamed song')]);
  const rows = () => (/<section class="sec" aria-label="Apple Music">[^]*?<\/section>/.exec(viewSearch('band')) || [''])[0];
  assert.doesNotMatch(rows(), /data-route="appleArtist"/, 'no link until the host names the artist');
  assert.match(rows(), /The Band/);
  trackArtists([{ id: 's1', artist: '5765' }, { id: 'nobody', artist: '1' }, { id: 's2', artist: BAD }]);
  assert.equal(songOf('s1').appleArtistId, '5765');
  assert.equal(songOf('s2').appleArtistId, undefined, 'a bad artist id is not kept');
  assert.equal(songOf('nobody'), undefined, 'a song the page does not have is not made up');
  const linked = rows();
  assert.equal((linked.match(/data-route="appleArtist" data-id="5765"/g) || []).length, 1, 'one row links, the other stays text');
  assert.match(linked, /<button class="textlink" data-act="go" data-route="appleArtist" data-id="5765">The Band<\/button>/);
  assert.doesNotMatch(linked, /data-route="artist"/, 'never the library artist route');
  // Now playing and the bar follow once the song is current.
  snapshot(entry(1, 's1'));
  renderNP();
  assert.match(env.el('#np').innerHTML, /data-route="appleArtist" data-id="5765">The Band<\/button>/);
  assert.match(nowHtml(song(S.cur.song)), /data-route="appleArtist" data-id="5765">The Band<\/button>/);
  snapshot(entry(2, 's2'));
  renderNP();
  assert.doesNotMatch(env.el('#np').innerHTML, /data-route="appleArtist"/);
  assert.doesNotMatch(nowHtml(song(S.cur.song)), /data-route="appleArtist"/);
  // A later answer for the current song redraws the panel and the bar, so its name becomes a link at once.
  trackArtists([{ id: 's2', artist: '5765' }]);
  assert.match(env.el('#np').innerHTML, /data-route="appleArtist" data-id="5765"/);
  assert.match(nowHtml(song(S.cur.song)), /data-route="appleArtist" data-id="5765"/);
  // The same answer again changes nothing.
  assert.equal(songOf('s2').appleArtistId, '5765');
});

test('a hostile artist name is text, and the link of a library or SoundCloud song is unchanged', () => {
  status('connected');
  const hostile = { apple: true, appleArtistId: '5765', artistName: BAD, title: 't' };
  const html = artistLinkHtml(hostile);
  assert.ok(html.includes(ESCAPED) && !html.includes(BAD));
  assert.equal(artistLinkHtml({ apple: true, appleArtistId: '5765', artistName: '' }), '', 'no name, no link');
  assert.equal(artistLinkHtml({ apple: true, artistName: 'Plain' }), 'Plain');
  assert.equal(artistLinkHtml({ sc: {}, appleArtistId: '5765', artistName: 'Uploader' }), 'Uploader', 'only an Apple song links an Apple artist');
  assert.equal(artistLinkHtml(null), '');
  LOCAL();
  onBridge({ op: 'library', payload: localLibrary([{ id: 'al.one', size: 2 }]) });
  const local = [...Lib.songs.values()].find(s => s.artistId);
  assert.equal(artistLinkHtml(local), '<button class="textlink" data-act="go" data-route="artist" data-id="ar.one">Artist One</button>');
});

// ---------- the page ----------

test('opening an Apple artist asks the host once and shows Loading until the page comes', () => {
  reset();
  const { request, sent } = open('5765');
  assert.deepEqual(sent, [['appleArtist', { artist: '5765' }]]);
  assert.deepEqual(router.route, { name: 'appleArtist', id: '5765' });
  assert.match(view(), /<h1>Artist<\/h1>/);
  assert.match(view(), /Loading from Apple Music/);
  assert.equal(artistData.appleArtistOf('5765').state, 'loading');
  assert.equal(artistData.AA.pending.get(request).key, '5765');
  // A redraw for another reason (a cover, the window size) never asks again.
  env.take();
  withTimers(() => renderView({ keepFocus: true }));
  assert.deepEqual(env.take(), []);
  withTimers(() => page(request));
  assert.equal(artistData.AA.pending.size, 0, 'a settled request has no id any more');
});

test('the page of an artist: name, top songs, albums, Play and Shuffle, all drawn as text from the host\'s data', () => {
  reset();
  const { request } = open('5765');
  withTimers(() => page(request, { name: BAD, songs: [track('a1', BAD), track('a2', 'Top two'), track('a3', 'Top three')], albums: [{ id: '900', name: BAD, year: 2019, trackCount: 12 }, { id: '901', name: 'Second' }] }));
  const html = view();
  assert.match(html, /<h1>.*&quot;&gt;&lt;img/);
  assert.ok(!html.includes(BAD), 'nothing from the host reaches the page as markup');
  assert.match(html, /aria-label="Play &quot;&gt;/);
  assert.match(html, /<h2>Top songs<\/h2>/);
  assert.match(html, /<h2>Albums<\/h2>/);
  assert.equal((html.match(/<tr tabindex="0" data-song=/g) || []).length, 3);
  assert.match(html, /2019 · 12 songs/);
  assert.equal((html.match(/<div class="card">/g) || []).length, 2);
  assert.doesNotMatch(html, /data-act="go" data-route="album"|data-act="playAlbum"/, 'albums only show: no album page exists for Apple Music');
  assert.match(html, /Album pages aren&#39;t available|Album pages aren't available/);
  assert.match(html, /data-act="playCtx" data-ctx="appleArtist:5765"/);
  assert.match(html, /data-act="shuffleCtx" data-ctx="appleArtist:5765"/);
  assert.doesNotMatch(html, /data-act="like"/, 'an Apple song cannot be liked');
  assert.doesNotMatch(html, /https?:|mzstatic/);
  // Songs are Apple songs the page may queue.
  assert.ok(songOf('a1').apple && songOf('a2').apple);
  assert.deepEqual(metaOf(songOf('a2').id).identity, { catalog: 'a2' });
});

test('Play and Shuffle and a song row start an Apple queue through the existing play paths', () => {
  reset();
  const { request } = open('5765');
  withTimers(() => page(request));
  const ctx = ctxs.get('appleArtist:5765');
  assert.deepEqual(ctx.ids.map(id => song(id).identity.catalog), ['a1', 'a2', 'a3']);
  assert.deepEqual(ctx.src, { kind: 'appleArtist', id: '5765', title: 'The Band' });
  env.take();
  A.playList(ctx.ids, 0, ctx.src, false);
  let calls = env.take();
  assert.deepEqual(calls.map(c => c[0]), ['playNow', 'playNext', 'playNext'], 'the first song now, the rest after it');
  assert.deepEqual(calls[0][1].track.identity, { catalog: 'a1' });
  assert.equal(calls[0][1].origin, 'pick');
  assert.deepEqual(calls.slice(1).map(c => c[1].track.identity.catalog), ['a3', 'a2'], 'sent last first, so the queue runs in order');
  // A row picks its own song and keeps the order after it.
  A.playSong(ctx.ids[1], ctx);
  calls = env.take();
  assert.deepEqual(calls.map(c => c[0]), ['playNow', 'playNext']);
  assert.deepEqual(calls[0][1].track.identity, { catalog: 'a2' });
  assert.deepEqual(calls[1][1].track.identity, { catalog: 'a3' });
  // Shuffle turns the host's shuffle on and starts a song of the page.
  S.shuffle = false;
  A.playList(ctx.ids, 0, ctx.src, true);
  calls = env.take();
  assert.deepEqual(calls[0], ['setShuffle', { on: true }]);
  assert.equal(calls[1][0], 'playNow');
  assert.ok(['a1', 'a2', 'a3'].includes(calls[1][1].track.identity.catalog));
  assert.equal(calls.filter(c => c[0] === 'playNext').length, 2);
  // No Apple-only call ever carries a library artist route.
  assert.ok(!calls.some(c => c[0] === 'startCollection'));
});

test('an artist with no songs has no Play, one with nothing at all says so, and the page keeps its heading', () => {
  reset();
  let { request } = open('5765');
  withTimers(() => page(request, { songs: [] }));
  assert.match(view(), /<h1>The Band<\/h1>/);
  assert.doesNotMatch(view(), /data-act="playCtx"|data-act="shuffleCtx"/);
  assert.match(view(), /No top songs/);
  assert.match(view(), /<h2>Albums<\/h2>/);
  withTimers(() => { setRoute({ name: 'home' }); go({ name: 'appleArtist', id: '6000' }); });
  request = nextArtist;
  withTimers(() => page(request, { artist: '6000', name: 'Empty', songs: [], albums: [] }));
  assert.match(view(), /<h1>Empty<\/h1>/);
  assert.match(view(), /Apple Music has no songs or albums for this artist/);
  assert.doesNotMatch(view(), /<table/);
});

test('pictures follow the page: the artist, an album and a song, each from the local art route', () => {
  reset();
  const { request } = open('5765');
  withTimers(() => page(request));
  assert.deepEqual(imgs(view()), [], 'placeholders until pictures arrive');
  let timers = 0;
  withTimers(t => { art(request, 'artist', '5765', ART_A); art(request, 'album', '900', ART_B); art(request, 'song', 'a2', ART_C); timers = t.length; fire(t); });
  assert.equal(timers, 1, 'a burst of pictures draws the page once');
  const html = view();
  assert.deepEqual(imgs(html).sort(), [ART_A, ART_B, ART_C].sort());
  assert.equal(songOf('a2').art, ART_C);
  assert.equal(artistData.appleArtistOf('5765').art, ART_A);
  // The same picture again draws nothing.
  withTimers(t => { art(request, 'artist', '5765', ART_A); assert.equal(t.length, 0); });
  // Nothing remote, and nothing about another page or item.
  withTimers(t => {
    art(request, 'album', '900', 'https://is1-ssl.mzstatic.com/image/a.jpg');
    art(request, 'album', '555', ART_A);
    art(request, 'song', 'a9', ART_A);
    art(request + 1000, 'album', '901', ART_A);
    art(request, 'playlist', '901', ART_A);
    assert.equal(t.length, 0);
  });
  assert.equal(artistData.appleArtistOf('5765').albums.find(a => a.id === '901').art, undefined);
  assert.doesNotMatch(view(), /https?:|mzstatic/);
});

test('a late picture for a replaced, pushed out or unfinished page never lands on another page', () => {
  reset();
  const first = open('5765').request;
  // The page has not answered: no picture can belong to it yet.
  withTimers(t => { art(first, 'artist', '5765', ART_A); assert.equal(t.length, 0); });
  assert.equal(artistData.appleArtistOf('5765').art, undefined);
  withTimers(() => page(first));
  // The same artist asked again (Try again) is a new request, and the old id is dead.
  withTimers(() => artistData.retryAppleArtist('5765'));
  const second = nextArtist;
  assert.notEqual(first, second);
  withTimers(t => { art(first, 'artist', '5765', ART_A); assert.equal(t.length, 0); });
  withTimers(() => page(first, { name: 'Replayed' }));
  assert.equal(artistData.appleArtistOf('5765').state, 'loading', 'the old request cannot settle the new one');
  withTimers(() => page(second));
  withTimers(t => { art(second, 'artist', '5765', ART_B); fire(t); });
  assert.equal(artistData.appleArtistOf('5765').art, ART_B);
  // Pages pushed out of the cache are dead too.
  for (let n = 0; n < artistData.ARTIST_CACHE_LIMIT; n++) { withTimers(() => artistData.requestAppleArtist('f' + n)); }
  assert.equal(artistData.appleArtistOf('5765'), null);
  assert.ok(artistData.AA.cache.size <= artistData.ARTIST_CACHE_LIMIT);
  assert.ok(artistData.AA.pending.size <= artistData.ARTIST_CACHE_LIMIT, 'a pushed out page leaves no waiting request');
  withTimers(t => { art(second, 'artist', '5765', ART_C); assert.equal(t.length, 0); });
  // Leaving the connected state drops everything.
  status('unavailable');
  assert.equal(artistData.AA.cache.size + artistData.AA.pending.size, 0);
  assert.equal(artistData.AA.artTimer, 0);
});

test('a page, a failure or a picture from a host that is not connected changes nothing', () => {
  reset();
  const { request } = open('5765');
  status('signedOut', { click: 3 });
  withTimers(() => { page(request); failed(request, 'notFound'); art(request, 'artist', '5765', ART_A); trackArtists([{ id: 'a1', artist: '1' }]); });
  assert.equal(artistData.AA.cache.size, 0);
  assert.match(view(), /Apple Music isn&#39;t connected|Apple Music isn't connected/);
  assert.match(view(), /data-act="appleSettings"/);
  assert.match(view(), /<h1>Artist<\/h1>/);
  // Connecting again asks for the open page, so it does not stay empty.
  env.take();
  withTimers(() => status('connected'));
  assert.deepEqual(env.take().filter(c => c[0] === 'appleArtist'), [['appleArtist', { artist: '5765' }]]);
  assert.match(view(), /Loading from Apple Music/);
});

test('a failed page says why in calm words and Try again asks once more, except when Apple has no such artist', () => {
  reset();
  let { request } = open('5765');
  withTimers(() => failed(request, 'appleBusy'));
  assert.match(view(), /Apple Music is busy\. Try again in a moment\./);
  assert.match(view(), /data-act="appleArtistRetry" data-id="5765"/);
  assert.match(view(), /<h1>Artist<\/h1>/);
  env.take();
  again();
  assert.deepEqual(env.take(), [['appleArtist', { artist: '5765' }]]);
  request = nextArtist;
  assert.match(view(), /Loading/);
  withTimers(() => failed(request, 'appleUnavailable'));
  assert.match(view(), /Apple Music isn&#39;t available right now|Apple Music isn't available right now/);
  again(); request = nextArtist;
  withTimers(() => failed(request, 'notFound'));
  assert.match(view(), /Apple Music has no page for this artist/);
  assert.doesNotMatch(view(), /appleArtistRetry/);
  again(); request = nextArtist;
  withTimers(() => failed(request, 'a code nobody sent'));
  assert.match(view(), /isn(&#39;|')t available right now/);
  // A failure for a request nobody waits for changes nothing.
  withTimers(() => failed(request, 'notFound'));
  assert.match(view(), /isn(&#39;|')t available right now/);
  assert.equal(artistData.appleArtistOf('5765').state, 'failed');
});

test('an artist the host never answers ends with a calm message, and going Back to a failed page asks again', () => {
  reset();
  let timers;
  withTimers(t => { go({ name: 'appleArtist', id: '5765' }); timers = t; });
  const waiting = timers.find(([, ms]) => ms === artistData.ARTIST_TIMEOUT_MS);
  assert.ok(waiting, 'a request has a timeout');
  withTimers(() => waiting[0]());
  assert.equal(artistData.appleArtistOf('5765').state, 'failed');
  assert.match(view(), /Apple Music didn(&#39;|')t answer\. Try again in a moment\./);
  assert.equal(artistData.AA.pending.size, 0, 'a timed out request is dead');
  // Back to the page by navigating asks again; a redraw does not.
  env.take();
  withTimers(() => { setRoute({ name: 'home' }); go({ name: 'appleArtist', id: '5765' }); });
  assert.deepEqual(env.take().filter(c => c[0] === 'appleArtist'), [['appleArtist', { artist: '5765' }]]);
  status('unavailable');
});

test('the route accepts only Apple catalog ids, and an Apple page survives a library swap', () => {
  reset();
  for (const bad of [BAD, '../x', '', 'a b', 'x'.repeat(65), 5, null, undefined]) withTimers(() => artistData.requestAppleArtist(bad));
  assert.deepEqual(env.take(), [], 'an id that is not an Apple catalog id is never sent');
  assert.equal(routeValid({ name: 'appleArtist', id: '5765' }), true);
  for (const id of [undefined, '', BAD, '../x', 'a b', 5, null, 'x'.repeat(65)]) assert.equal(routeValid({ name: 'appleArtist', id }), id === undefined, String(id));
  // The local library artist route is unchanged.
  assert.equal(routeValid({ name: 'artist', id: 'nobody' }), false);
  reset();
  open('5765');
  onBridge({ op: 'library', payload: localLibrary([{ id: 'al.two', size: 1 }]) });
  assert.deepEqual(router.route, { name: 'appleArtist', id: '5765' });
  // A library artist still draws its own page.
  setRoute({ name: 'artist', id: 'ar.one' });
  withTimers(() => renderView({ keepFocus: true }));
  assert.match(view(), /Artist One/);
  assert.doesNotMatch(view(), /Loading from Apple Music/);
  assert.deepEqual(artistCalls().filter(c => c[1].artist === 'ar.one'), []);
});

test('signing out forgets the artists the host named, so no link goes to a refused page', () => {
  reset();
  apple.appleSearch('gone');
  results(nextQuery, [track('g1', 'Gone song')]);
  trackArtists([{ id: 'g1', artist: '77' }]);
  assert.equal(songOf('g1').appleArtistId, '77');
  LOCAL();
  snapshot(entry(3, 'g1'));
  renderNP();
  assert.match(env.el('#np').innerHTML, /data-route="appleArtist" data-id="77"/);
  status('signedOut', { click: 9 });
  assert.equal(songOf('g1').appleArtistId, undefined);
  assert.doesNotMatch(env.el('#np').innerHTML, /data-route="appleArtist"/, 'Now playing drops the link at once');
  assert.doesNotMatch(nowHtml(song(S.cur.song)), /data-route="appleArtist"/);
  assert.doesNotMatch(artistLinkHtml(songOf('g1')), /appleArtist/);
  status('connected');
  // A short loss of the connection keeps the links: the host still knows the artists.
  apple.appleSearch('back');
  results(nextQuery, [track('g2', 'Back song')]);
  trackArtists([{ id: 'g2', artist: '78' }]);
  status('recovering');
  status('connected');
  assert.equal(songOf('g2').appleArtistId, '78');
});

test('a page for another artist than the route\'s never renders under it, and neither do its pictures', () => {
  reset();
  const { request } = open('5765');
  // The host answers the request with the page of a different artist: it is not an answer.
  withTimers(() => page(request, { artist: '9999', name: 'Someone Else', songs: [track('m1', 'Foreign song')] }));
  assert.doesNotMatch(view(), /Someone Else/);
  assert.equal(artistData.appleArtistOf('5765').state, 'failed');
  assert.equal(artistData.appleArtistOf('5765').name, '', 'nothing of it was kept');
  assert.equal(songOf('m1'), undefined, 'its songs were not taken in either');
  assert.match(view(), /<h1>Artist<\/h1>/);
  assert.match(view(), /data-act="appleArtistRetry"/);
  assert.equal(artistData.AA.pending.size, 0);
  // A good page after Try again works, and the artist's picture must name that artist.
  again();
  const second = nextArtist;
  withTimers(() => page(second));
  assert.match(view(), /<h1>The Band<\/h1>/);
  withTimers(t => { art(second, 'artist', '9999', ART_A); assert.equal(t.length, 0); });
  assert.equal(artistData.appleArtistOf('5765').art, undefined, 'a picture of a third artist is refused');
  withTimers(t => { art(second, 'artist', '5765', ART_B); assert.equal(t.length, 1); fire(t); });
  assert.equal(artistData.appleArtistOf('5765').art, ART_B);
  assert.ok(imgs(view()).includes(ART_B) && !imgs(view()).includes(ART_A));
});

test('an artist the host no longer holds ends at once with a clear state, drops its stale links and can be found again', () => {
  reset();
  apple.appleSearch('stale link');
  results(nextQuery, [track('n1', 'Stale song'), track('n2', 'Other song')]);
  trackArtists([{ id: 'n1', artist: '4242' }, { id: 'n2', artist: '4343' }]);
  assert.equal(songOf('n1').appleArtistId, '4242');
  const { request } = open('4242');
  assert.equal(artistData.AA.pending.size, 1);
  // The host answers the request with its own code, not with an error that names nothing.
  withTimers(t => { failed(request, 'notListed'); assert.equal(t.length, 0); });
  assert.equal(artistData.AA.pending.size, 0, 'no request is left waiting for the timeout');
  assert.equal(artistData.appleArtistOf('4242').state, 'failed');
  assert.match(view(), /This artist link is out of date/);
  assert.match(view(), /<h1>Artist<\/h1>/);
  assert.doesNotMatch(view(), /appleArtistRetry/, 'Try again would send the same refused request');
  assert.equal(songOf('n1').appleArtistId, undefined, 'the stale link is gone');
  assert.equal(songOf('n2').appleArtistId, '4343', 'other links stay');
  assert.doesNotMatch(artistLinkHtml(songOf('n1')), /appleArtist/);
  // Going to the page again by navigating does not send the refused request again.
  env.take();
  withTimers(() => { setRoute({ name: 'home' }); go({ name: 'appleArtist', id: '4242' }); });
  assert.deepEqual(env.take().filter(c => c[0] === 'appleArtist'), []);
  // A search that names the artist again lets it be asked for again, and the open page starts over.
  apple.appleSearch('stale link');
  results(nextQuery, [track('n1', 'Stale song')]);
  withTimers(() => trackArtists([{ id: 'n1', artist: '4242' }]));
  assert.equal(songOf('n1').appleArtistId, '4242');
  assert.deepEqual(env.take().filter(c => c[0] === 'appleArtist'), [['appleArtist', { artist: '4242' }]]);
  assert.match(view(), /Loading from Apple Music/);
  status('unavailable');
});

// ---------- strings and code rules ----------

test('every sentence on the artist page is plain prose, and the new code keeps the page rules', () => {
  const sentences = Object.values(words.ARTIST_LINES);
  assert.ok(sentences.length >= 10);
  for (const s of sentences) {
    assert.doesNotMatch(s, /[\u2012-\u2015\u2212]|--/, 'dash in: ' + s);
    assert.doesNotMatch(s, /\p{Extended_Pictographic}/u, 'emoji in: ' + s);
    assert.equal(s, s.trim(), 'padding in: ' + s);
    assert.doesNotMatch(s, /\s{2,}/, 'double space in: ' + s);
    assert.match(s, /^[A-Z]/, 'starts with a capital: ' + s);
  }
  for (const file of ['ui/js/appleArtist.js', 'ui/js/views/appleArtist.js', 'ui/js/ui/links.js', 'tests/ui/appleArtist.test.mjs']) {
    const src = read(file);
    assert.doesNotMatch(src, /[\u2012-\u2015\u2212]/, file + ' has a long dash');
    assert.doesNotMatch(src, /\p{Extended_Pictographic}/u, file + ' has an emoji');
  }
  for (const file of ['ui/js/appleArtist.js', 'ui/js/views/appleArtist.js', 'ui/js/ui/links.js']) {
    assert.doesNotMatch(read(file), /window\s*\.\s*banana|\bstyle\s*=|\son[a-z]+\s*=|https?:\/\//i, file);
  }
});

test('leaving the page ends the waiting timers, so a test run does not hang on them', () => {
  status('notInstalled');
  assert.equal(artistData.AA.pending.size, 0);
  assert.equal(artistData.AA.cache.size, 0);
  assert.equal(artistData.AA.artTimer, 0);
  assert.equal(apple.AP.cache.size, 0);
});
