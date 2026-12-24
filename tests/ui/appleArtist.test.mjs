// Apple Music artist pages in the page: the artist links that appear once the host names an artist, the route, every state of
// the page (loading, done, empty, failed, not connected), Play and Shuffle through the Apple queue path, pictures that follow
// the page, and the rules that keep a late or foreign message away from the wrong page. The host data here is synthetic.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { installEnv, localLibrary, eachSong, earlierSongs } from './env.mjs';

globalThis.innerHeight = 1080;
const env = installEnv();
const { onBridge, A } = await import('../../ui/js/host.js');
const stateModule = await import('../../ui/js/state.js');
const { S, Lib, song, metaOf } = stateModule;
const apple = await import('../../ui/js/apple.js');
const { browseAct } = await import("../../ui/js/appleBrowse.js");
const artistData = await import('../../ui/js/appleArtist.js');
const wire = await import('../../ui/js/logic/appleWire.js');
const words = await import('../../ui/js/logic/appleText.js');
const { viewSearch } = await import('../../ui/js/views/search.js');
const { renderNP, onPlayerChange } = await import('../../ui/js/player/nowplaying.js');
const { nowHtml } = await import('../../ui/js/player/bar.js');
const router = await import('../../ui/js/router.js');
const { setRoute, go, routeValid } = router;
const { renderView } = await import('../../ui/js/views/index.js');
const { ctxs } = await import('../../ui/js/views/shared.js');
const { artistLinkHtml } = await import('../../ui/js/ui/links.js');
const { markArtBroken, artArrived } = await import('../../ui/js/ui/art.js');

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
/* The first artist a song still links to, or undefined. */
const firstArtist = catalog => { const s = songOf(catalog); const c = s && Array.isArray(s.appleArtists) ? s.appleArtists.find(a => a.id) : null; return c ? c.id : undefined; };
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
/* One token per item, the same each time it is named. */
const tokens = new Map();
const tokenOf = item => { if (!tokens.has(item)) tokens.set(item, (tokens.size + 1).toString(16).padStart(32, '0')); return tokens.get(item); };
const picture = (request, role, id, url) => ({ generation: 7, page: { kind: 'artist', request }, items: [{ slot: { kind: 'picture', role, id }, art: { token: tokenOf([request, role, id].join(' ')), revision: 1, state: 'ready', artUrl: url } }] });
const art = (request, role, id, url) => onBridge({ op: 'appleArtPage', payload: picture(request, role, id, url) });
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
  assert.deepEqual(wire.cleanTrackArtists({ tracks: [{ id: '1', artist: '2' }, { id: BAD, artist: '2' }, { id: '3', artist: BAD }, { id: '4' }, null, 'x', { id: '5', artist: '6', extra: 1 }] }), [{ id: '1', artist: '2', artists: [{ id: '2', name: null }] }, { id: '5', artist: '6', artists: [{ id: '6', name: null }] }]);
  assert.deepEqual(wire.cleanTrackArtists({ tracks: Array.from({ length: 40 }, (_, n) => ({ id: String(n + 1), artist: '9' })) }).length, wire.MAX_RESULTS);
  for (const bad of [undefined, null, 'x', [], {}, { tracks: 'x' }, { tracks: {} }]) assert.deepEqual(wire.cleanTrackArtists(bad), [], JSON.stringify(bad));

  const good = { request: 7, artist: '5765', name: ' The Band ', songs: [track('1', 'One'), { title: 'No identity' }, track('1', 'Twice'), track('2', 'Two')], albums: [{ id: '9', name: 'First', year: 2019, trackCount: 12 }, { id: '9', name: 'Twice' }, { id: BAD, name: 'Bad id' }, { id: '8', name: '' }, { id: '7', name: 'Odd', year: 'x', trackCount: -1 }] };
  const clean = wire.cleanArtistPage(good);
  assert.equal(clean.request, 7);
  assert.equal(clean.name, 'The Band');
  assert.deepEqual(clean.songs.map(t => t.title), ['One', 'Two'], 'a bad or repeated song is dropped');
  assert.deepEqual(clean.albums, [{ id: '9', name: 'First', year: 2019, released: null, trackCount: 12, ref: null, art: undefined }, { id: '7', name: 'Odd', year: null, released: null, trackCount: null, ref: null, art: undefined }]);
  const many = wire.cleanArtistPage({ request: 1, artist: '1', name: 'X', songs: Array.from({ length: 60 }, (_, n) => track(String(n + 1))), albums: Array.from({ length: 60 }, (_, n) => ({ id: String(n + 1), name: 'A' + n })) });
  assert.deepEqual([many.songs.length, many.albums.length], [wire.MAX_ARTIST_SONGS, wire.MAX_ARTIST_ALBUMS]);
  for (const bad of [undefined, null, [], 'x', {}, { ...good, request: -1 }, { ...good, request: 1.5 }, { ...good, request: '7' }, { ...good, artist: BAD }, { ...good, artist: 5 }, { ...good, name: '   ' }, { ...good, name: 5 }]) {
    assert.equal(wire.cleanArtistPage(bad), null, JSON.stringify(bad));
  }

  const told = wire.cleanArtPage(picture(1, 'album', '9', ART_A));
  assert.deepEqual([told.page, told.items[0].slot, told.items[0].art.path], [{ kind: 'artist', request: 1 }, { role: 'album', id: '9' }, ART_A]);
  for (const [role, id, url] of [['album', '9', 'https://is1-ssl.mzstatic.com/a.jpg'], ['album', '9', '//x/art/' + 'a'.repeat(32) + '.jpg'], ['album', '9', ART_A + '?x=1'], ['album', '9', '/art/' + 'A'.repeat(32) + '.jpg'],
    ['album', '9', undefined], ['playlist', '9', ART_A], ['toString', '9', ART_A], ['album', BAD, ART_A]]) assert.deepEqual(wire.cleanArtPage(picture(1, role, id, url)).items, [], [role, id, url].join(' '));
  assert.equal(wire.cleanArtPage(picture(-1, 'album', '9', ART_A)), null);
  assert.deepEqual(wire.cleanArtistFailed({ request: 3, code: 'notFound' }), { request: 3, code: 'notFound' });
  assert.deepEqual(wire.cleanArtistFailed({ request: 3, code: 'appleBusy' }), { request: 3, code: 'appleBusy' });
  assert.deepEqual(wire.cleanArtistFailed({ request: 3, code: 'somethingNew' }), { request: 3, code: 'appleUnavailable' }, 'an unknown code still ends the request');
  for (const bad of [undefined, null, [], 'x', {}, { code: 'notFound' }, { request: 'x', code: 'notFound' }]) assert.equal(wire.cleanArtistFailed(bad), null, JSON.stringify(bad));
  assert.deepEqual(wire.ARTIST_FAILURES, ['appleUnavailable', 'appleBusy', 'notFound', 'notListed']);
  assert.deepEqual(wire.cleanArtistFailed({ request: 3, code: 'notListed' }), { request: 3, code: 'notListed' });
  assert.deepEqual(wire.ARTIST_ART_KINDS, ['artist', 'album', 'song', 'similar', 'banner', 'logo']);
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
  assert.equal(firstArtist('s1'), '5765');
  assert.equal(firstArtist('s2'), undefined, 'a bad artist id is not kept');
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
  assert.equal(firstArtist('s2'), '5765');
});

test('each credited artist links only its own name in the artist line, and nothing is guessed', async () => {
  const { creditSegments } = await import('../../ui/js/logic/artistCredits.js');
  const seg = (line, credits) => creditSegments(line, credits).map(p => (p.id ? '[' + p.text + '=' + p.id + ']' : p.text)).join('');
  const c = (id, name = null) => ({ id, name });
  // Nate's case: two names, each to its own artist, the first stays first.
  assert.equal(seg('Loathe & NOWHERE2RUN', [c('1', 'Loathe'), c('2', 'NOWHERE2RUN')]), '[Loathe=1] & [NOWHERE2RUN=2]');
  // Credits in another order than the line still land on their own names.
  assert.equal(seg('Loathe & NOWHERE2RUN', [c('2', 'NOWHERE2RUN'), c('1', 'Loathe')]), '[Loathe=1] & [NOWHERE2RUN=2]');
  // Commas, feat. and ft., x and "with".
  assert.equal(seg('A, B & C', [c('1', 'A'), c('2', 'B'), c('3', 'C')]), '[A=1], [B=2] & [C=3]');
  assert.equal(seg('Drake feat. Rihanna', [c('1', 'Drake'), c('2', 'Rihanna')]), '[Drake=1] feat. [Rihanna=2]');
  assert.equal(seg('Drake ft. Rihanna', [c('1', 'Drake'), c('2', 'Rihanna')]), '[Drake=1] ft. [Rihanna=2]');
  assert.equal(seg('Skrillex x Fred again..', [c('1', 'Skrillex'), c('2', 'Fred again..')]), '[Skrillex=1] x [Fred again..=2]');
  // Names with punctuation stay whole: the comma in "Tyler, The Creator" never splits it, "&" inside a band name stays.
  assert.equal(seg('Tyler, The Creator & Kali Uchis', [c('1', 'Tyler, The Creator'), c('2', 'Kali Uchis')]), '[Tyler, The Creator=1] & [Kali Uchis=2]');
  assert.equal(seg('Simon & Garfunkel', [c('1', 'Simon & Garfunkel')]), '[Simon & Garfunkel=1]');
  assert.equal(seg('Earth, Wind & Fire & Friend', [c('1', 'Earth, Wind & Fire'), c('2', 'Friend')]), '[Earth, Wind & Fire=1] & [Friend=2]');
  // A short name inside a longer word is not a match; a different case still is.
  assert.equal(seg('Annie & Ann', [c('1', 'Ann'), c('2', 'Annie')]), '[Annie=2] & [Ann=1]');
  assert.equal(seg('LOATHE & nowhere2run', [c('1', 'Loathe'), c('2', 'NOWHERE2RUN')]), '[LOATHE=1] & [nowhere2run=2]');
  assert.equal(seg('Beyoncé & JAY-Z', [c('1', 'Beyoncé'), c('2', 'JAY-Z')]), '[Beyoncé=1] & [JAY-Z=2]');
  // Mixed known and unknown: a guest Apple did not credit, or credited without a name, stays plain.
  assert.equal(seg('Loathe & NOWHERE2RUN', [c('1', 'Loathe')]), '[Loathe=1] & NOWHERE2RUN');
  assert.equal(seg('Loathe & NOWHERE2RUN', [c('1', 'Loathe'), c('2')]), '[Loathe=1] & NOWHERE2RUN');
  assert.equal(seg('A & B', [c('1', 'Someone else'), c('2', 'Other')]), 'A & B', 'names that are not in the line link nothing');
  // One credited artist with no placeable name: the whole line is that artist, unless the line reads like several.
  assert.equal(seg('The Weeknd', [c('1')]), '[The Weeknd=1]');
  assert.equal(seg('The Weeknd', [c('1', 'Weeknd, The')]), '[The Weeknd=1]');
  assert.equal(seg('Loathe & NOWHERE2RUN', [c('1')]), 'Loathe & NOWHERE2RUN', 'one id cannot say which name it is');
  assert.equal(seg('A feat. B', [c('1', 'Nobody')]), 'A feat. B');
  // Several unnamed credits: no way to tell them apart, so no link at all.
  assert.equal(seg('A & B', [c('1'), c('2')]), 'A & B');
  // A forgotten artist (id null) is plain; the rest keep their links.
  assert.equal(seg('Loathe & NOWHERE2RUN', [c(null, 'Loathe'), c('2', 'NOWHERE2RUN')]), 'Loathe & [NOWHERE2RUN=2]');
  assert.deepEqual(creditSegments('', [c('1', 'A')]), []);
});

test('a song with two artists opens each artist from its own name in rows, Now playing and the player bar', () => {
  status('connected');
  LOCAL();
  apple.appleSearch('revenant');
  results(nextQuery, [track('rv1', 'Revenant', { artist: 'Loathe & NOWHERE2RUN' })]);
  // The host names both credited artists, each with its own id.
  trackArtists([{ id: 'rv1', artist: '5765', artists: [{ id: '5765', name: 'Loathe' }, { id: '6001', name: 'NOWHERE2RUN' }] }]);
  const both = /<button class="textlink" data-act="go" data-route="appleArtist" data-id="5765">Loathe<\/button> &amp; <button class="textlink" data-act="go" data-route="appleArtist" data-id="6001">NOWHERE2RUN<\/button>/;
  const rows = (/<section class="sec" aria-label="Apple Music">[^]*?<\/section>/.exec(viewSearch('revenant')) || [''])[0];
  assert.match(rows, both);
  snapshot(entry(4, 'rv1'));
  renderNP();
  assert.match(env.el('#np').innerHTML, both);
  assert.match(nowHtml(song(S.cur.song)), both);
  assert.doesNotMatch(env.el('#np').innerHTML, /data-id="5765">Loathe &amp; NOWHERE2RUN</, 'never one link for both names');
  // The second artist is open to request on its own.
  const { request, sent } = open('6001');
  assert.deepEqual(sent, [['appleArtist', { artist: '6001' }]]);
  setRoute({ name: 'home' });
  // A list that does not start with the first artist is not believed: no link goes anywhere unexpected.
  trackArtists([{ id: 'rv1', artist: '5765', artists: [{ id: '6001', name: 'NOWHERE2RUN' }, { id: '5765', name: 'Loathe' }] }]);
  assert.match(env.el('#np').innerHTML, both, 'the earlier, consistent credits stay');
  // When the host forgets the second artist, only its name turns to text.
  withTimers(t => { failed(request, 'notListed'); assert.ok(!t.some(([, ms]) => ms >= artistData.ARTIST_TIMEOUT_MS)); });
  assert.match(nowHtml(song(S.cur.song)), /data-id="5765">Loathe<\/button> &amp; NOWHERE2RUN/);
  assert.doesNotMatch(nowHtml(song(S.cur.song)), /data-id="6001"/);
  status('unavailable');
});

test('a hostile artist name is text, and the link of a library or SoundCloud song is unchanged', () => {
  status('connected');
  const one = [{ id: '5765', name: null }];
  const hostile = { apple: true, appleArtists: one, artistName: BAD, title: 't' };
  const html = artistLinkHtml(hostile);
  assert.ok(html.includes(ESCAPED) && !html.includes(BAD));
  assert.equal(artistLinkHtml({ apple: true, appleArtists: one, artistName: '' }), '', 'no name, no link');
  assert.equal(artistLinkHtml({ apple: true, artistName: 'Plain' }), 'Plain');
  assert.equal(artistLinkHtml({ sc: {}, appleArtists: one, artistName: 'Uploader' }), '<span data-artist-name="Uploader" data-artist-source="soundcloud">Uploader</span>', 'only an Apple song links an Apple artist; a SoundCloud uploader is a menu target, not a link');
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
  assert.match(view(), /<h1>Loathe<\/h1>/);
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
  assert.equal((html.match(/<button class="bigrow/g) || []).length, 3, 'each top song is one big row');
  assert.match(html, /<span class="s">&quot;&gt;&lt;img src=x onerror=alert\(1\)&gt; · 2019<\/span>/, 'an album card says the artist and the year');
  assert.equal((html.match(/<div class="card" role="group"/g) || []).length, 2);
  assert.doesNotMatch(html, /data-act="go" data-route="album"|data-act="playAlbum"/, 'albums only show: no album page exists for Apple Music');
  assert.doesNotMatch(html, /Album pages/, 'a card that is not a button says nothing about being one');
  assert.match(html, /data-act="playCtx" data-ctx="appleArtist:5765"/);
  assert.match(html, /data-act="shuffleCtx" data-ctx="appleArtist:5765"/);
  assert.equal((html.match(/<button class="heart topheart" data-act="like" data-id="[^"]+" data-like-key="apple:a[123]" aria-pressed="false" aria-label="Like /g) || []).length, 3, 'each top song row carries the shared Banana like heart');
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
  assert.deepEqual(calls.map(c => c[0]), ['startList', 'appleArtistPlay'], 'the top songs start before the catalog read');
  assert.deepEqual(calls[0][1].source, { kind: 'artist', id: '5765', title: 'The Band' });
  assert.deepEqual(calls[0][1].tracks.map(t => t.identity.catalog), ['a1', 'a2', 'a3']);
  // A row picks its own song and keeps the order after it.
  A.playSong(ctx.ids[1], ctx);
  calls = env.take();
  assert.deepEqual(eachSong(calls).map(([op, p]) => [op, p.track.identity.catalog]), [['startList', 'a2'], ['startList', 'a3']]);
  // Shuffle turns the host's shuffle on and starts a song of the page.
  S.shuffle = false;
  A.playList(ctx.ids, 0, ctx.src, true);
  calls = env.take();
  assert.deepEqual(calls[0], ['setShuffle', { on: true }]);
  assert.deepEqual(calls.slice(1).map(c => c[0]), ['startList']);
  assert.deepEqual(calls[1][1].tracks.map(t => t.identity.catalog).sort(), ['a1', 'a2', 'a3']);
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
  withTimers(t => { art(request, 'artist', '5765', ART_A); art(request, 'album', '900', ART_B); art(request, 'song', 'a2', ART_C); fire(t); });
  const html = view();
  assert.deepEqual(imgs(html).sort(), [ART_A, ART_B, ART_C].sort());
  assert.equal(songOf('a2').art, ART_C);
  assert.equal(artistData.appleArtistOf('5765').art, ART_A);
  // Nothing remote, and nothing about another page or item.
  withTimers(t => {
    art(request, 'album', '900', 'https://is1-ssl.mzstatic.com/image/a.jpg');
    art(request, 'album', '555', ART_A);
    art(request, 'song', 'a9', ART_A);
    art(request + 1000, 'album', '901', ART_A);
    art(request, 'playlist', '901', ART_A);
    fire(t);
  });
  assert.equal(artistData.appleArtistOf('5765').albums.find(a => a.id === '901').art, undefined);
  assert.doesNotMatch(view(), /https?:|mzstatic/);
});

test('the editorial banner and wordmark fill the wide header, keep the heading text and fall back on bad or foreign art', () => {
 reset();
 const { request } = open('5765');
 withTimers(() => page(request));
 let html = view();
 assert.match(html, /<div class="arthead"><span class="art avatar">/);
 assert.match(html, /<h1>The Band<\/h1>/);
 assert.doesNotMatch(html, /heroart|wordmark/);
 withTimers(t => {
  art(request, 'banner', '5765', ART_A);
  art(request, 'logo', '5765', ART_B);
  fire(t);
 });
 html = view();
 assert.match(html, /<div class="arthead wide"><div class="heromedia" aria-hidden="true"><span class="art heroart"(?: data-art="[0-9a-f]{32}")?><img alt="" src="\/art\/a{32}\.jpg"/);
 assert.doesNotMatch(html, /art avatar/, 'the round picture gives way to the banner');
 assert.match(html, /<div class="heroline"><h1>[^]*<\/h1><div class="artacts">/, 'the buttons sit beside the wordmark');
 assert.match(html, /<h1><span class="sr">The Band<\/span><span class="wordmark" aria-hidden="true"><span class="art "(?: data-art="[0-9a-f]{32}")?><img alt="" src="\/art\/b{32}\.png"/);
 // Foreign ids, remote or malformed urls never replace the fallback.
 withTimers(t => {
  art(request, 'banner', '9999', ART_C);
  art(request, 'logo', '5765', 'https://is1-ssl.mzstatic.com/x.jpg');
  fire(t);
 });
 assert.equal(artistData.appleArtistOf('5765').banner, ART_A);
 assert.equal(artistData.appleArtistOf('5765').logo, ART_B);
});

test('a banner and a wordmark that finish downloading after the page was drawn show at once', () => {
 reset();
 const { request } = open('5765');
 withTimers(() => page(request));
 const token = role => tokenOf([request, role, '5765'].join(' '));
 withTimers(t => {
  onBridge({ op: 'appleArtPage', payload: { generation: 7, page: { kind: 'artist', request }, items: ['banner', 'logo'].map(role => ({ slot: { kind: 'picture', role, id: '5765' }, art: { token: token(role), revision: 1, state: 'registered' } })) } });
  fire(t);
 });
 assert.doesNotMatch(view(), /heroart|wordmark/);
 for (const [role, url, drawn] of [['banner', ART_A, /class="art heroart"/], ['logo', ART_B, /class="wordmark"/]]) {
  withTimers(t => {
   onBridge({ op: 'appleArtState', payload: { generation: 7, items: [{ token: token(role), revision: 1, state: 'ready', artUrl: url }] } });
   fire(t);
  });
  assert.match(view(), drawn);
 }
});

test('a broken wordmark or banner falls back to the visible artist name and the plain header', () => {
 reset();
 const { request } = open('5765');
 withTimers(() => page(request));
 withTimers(t => {
  art(request, 'banner', '5765', ART_A);
  art(request, 'logo', '5765', ART_B);
  fire(t);
 });
 // Both local pictures failed to load: neither placeholder SVG nor a hidden name stays in the heading.
 markArtBroken(ART_A);
 markArtBroken(ART_B);
 renderView({keepFocus: true});
 let html = view();
 assert.match(html, /<div class="arthead"><span class="art avatar">/);
 assert.match(html, /<h1>The Band<\/h1>/, 'the visible heading is the artist name, not a placeholder image');
 assert.doesNotMatch(html, /heroart|wordmark|wide/);
 // Only the wordmark is broken: the banner stays and the name is visible text again.
 artArrived(ART_A);
 renderView({keepFocus: true});
 html = view();
 assert.match(html, /<div class="arthead wide"><div class="heromedia" aria-hidden="true"><span class="art heroart"/);
 assert.match(html, /<h1>The Band<\/h1>/);
 assert.doesNotMatch(html, /wordmark|class="sr">The Band/);
 // Only the banner is broken: the wordmark keeps its screen-reader name and the header is the centred one again.
 markArtBroken(ART_A);
 artArrived(ART_B);
 renderView({keepFocus: true});
 html = view();
 assert.match(html, /<div class="arthead"><span class="art avatar">/);
 assert.match(html, /<h1><span class="sr">The Band<\/span><span class="wordmark" aria-hidden="true">/);
 artArrived(ART_A);
});

test('a late picture for a replaced, pushed out or unfinished page never lands on another page', () => {
  reset();
  const first = open('5765').request;
  // The page has not answered: no picture can belong to it yet.
  withTimers(t => { art(first, 'artist', '5765', ART_A); fire(t); });
  assert.equal(artistData.appleArtistOf('5765').art, undefined);
  withTimers(() => page(first));
  // The same artist asked again (Try again) is a new request, and the old id is dead.
  withTimers(() => artistData.retryAppleArtist('5765'));
  const second = nextArtist;
  assert.notEqual(first, second);
  withTimers(t => { art(first, 'artist', '5765', ART_A); fire(t); });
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
  withTimers(t => { art(second, 'artist', '5765', ART_C); fire(t); });
  // Leaving the connected state drops everything.
  status('unavailable');
  assert.equal(artistData.AA.cache.size + artistData.AA.pending.size, 0);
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
  assert.match(view(), /<h1>The Band<\/h1>/);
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
  assert.equal(firstArtist('g1'), '77');
  LOCAL();
  snapshot(entry(3, 'g1'));
  renderNP();
  assert.match(env.el('#np').innerHTML, /data-route="appleArtist" data-id="77"/);
  status('signedOut', { click: 9 });
  assert.equal(firstArtist('g1'), undefined);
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
  assert.equal(firstArtist('g2'), '78');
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
  assert.match(view(), /<h1>The Band<\/h1>/);
  assert.match(view(), /data-act="appleArtistRetry"/);
  assert.equal(artistData.AA.pending.size, 0);
  // A good page after Try again works, and the artist's picture must name that artist.
  again();
  const second = nextArtist;
  withTimers(() => page(second));
  assert.match(view(), /<h1>The Band<\/h1>/);
  withTimers(t => { art(second, 'artist', '9999', ART_A); fire(t); });
  assert.equal(artistData.appleArtistOf('5765').art, undefined, 'a picture of a third artist is refused');
  withTimers(t => { art(second, 'artist', '5765', ART_B); fire(t); });
  assert.equal(artistData.appleArtistOf('5765').art, ART_B);
  assert.ok(imgs(view()).includes(ART_B) && !imgs(view()).includes(ART_A));
});

test('an artist the host no longer holds ends at once with a clear state, drops its stale links and can be found again', () => {
  reset();
  apple.appleSearch('stale link');
  results(nextQuery, [track('n1', 'Stale song'), track('n2', 'Other song')]);
  trackArtists([{ id: 'n1', artist: '4242' }, { id: 'n2', artist: '4343' }]);
  assert.equal(firstArtist('n1'), '4242');
  const { request } = open('4242');
  assert.equal(artistData.AA.pending.size, 1);
  // The host answers the request with its own code, not with an error that names nothing.
  withTimers(t => { failed(request, 'notListed'); assert.ok(!t.some(([, ms]) => ms >= artistData.ARTIST_TIMEOUT_MS)); });
  assert.equal(artistData.AA.pending.size, 0, 'no request is left waiting for the timeout');
  assert.equal(artistData.appleArtistOf('4242').state, 'failed');
  assert.match(view(), /Banana can’t open this artist page right now/);
  assert.match(view(), /data-act="findArtist" data-id="The Band">Search for The Band</);
  assert.doesNotMatch(view(), /one of their songs/);
  assert.match(view(), /<h1>The Band<\/h1>/);
  assert.doesNotMatch(view(), /appleArtistRetry/, 'Try again would send the same refused request');
  assert.equal(firstArtist('n1'), undefined, 'the stale link is gone');
  assert.equal(firstArtist('n2'), '4343', 'other links stay');
  assert.doesNotMatch(artistLinkHtml(songOf('n1')), /appleArtist/);
  // Going to the page again by navigating asks again: the host may hold the artist by now, and it asks Apple nothing if not.
  env.take();
  withTimers(() => { setRoute({ name: 'home' }); go({ name: 'appleArtist', id: '4242' }); });
  assert.deepEqual(env.take().filter(c => c[0] === 'appleArtist'), [['appleArtist', { artist: '4242' }]]);
  withTimers(() => failed(nextArtist, 'notListed'));
  assert.match(view(), /<h1>The Band<\/h1>/, 'the name stays after the credits are gone');
  // A search that names the artist again lets it be asked for again, and the open page starts over.
  apple.appleSearch('stale link');
  results(nextQuery, [track('n1', 'Stale song')]);
  withTimers(() => trackArtists([{ id: 'n1', artist: '4242' }]));
  assert.equal(firstArtist('n1'), '4242');
  assert.deepEqual(env.take().filter(c => c[0] === 'appleArtist'), [['appleArtist', { artist: '4242' }]]);
  assert.match(view(), /Loading from Apple Music/);
  status('unavailable');
});

// ---------- the designed page: latest release, big rows, albums, fans also like, Follow ----------

const WIDE = 1260;
/* A Mitski-like page: six top songs with an album and a year each, a latest release, albums and similar artists. */
const SONG_YEARS = { m1: 2018, m2: 2018, m3: 2018, m4: 2018, m5: 2018, m6: 2018 };
function designed(request, extra = {}) {
  const songs = ['m1', 'm2', 'm3', 'm4', 'm5', 'm6', 'm7'].map((id, n) => track(id, 'Mitski song ' + (n + 1), { artist: 'Mitski', album: 'Be the Cowboy', durationMs: 193000 + n * 1000 }));
  return page(request, {
    artist: '5765', name: 'Mitski', songs,
    albums: [{ id: '900', name: 'Be the Cowboy', year: 2018, released: '2018-08-17', trackCount: 14 }, { id: '901', name: 'Puberty 2', year: 2016, released: '2016-06-17', trackCount: 11 }],
    latest: { id: '900', name: 'Be the Cowboy', year: 2018, released: '2018-08-17', trackCount: 14 },
    similar: [{ id: '8001', name: 'Deftones' }, { id: '8002', name: 'Frank Ocean' }, { id: '8003', name: 'Radiohead' }],
    years: [...Object.entries(SONG_YEARS).map(([id, year]) => ({ id, year })), { id: 'nobody', year: 1999 }],
    ...extra
  });
}
const wide = () => { env.el('#view').clientWidth = WIDE; };
const openDesigned = (extra = {}) => { reset(); wide(); const { request } = open('5765'); withTimers(() => designed(request, extra)); return request; };
const count = (html, re) => (html.match(re) || []).length;

test('the wire keeps the latest release, similar artists and song years, and drops what is not sane', () => {
  assert.equal(wire.cleanReleased('2018-08-17'), '2018-08-17');
  for (const bad of ['2018-8-17', '2018-02-30', '2018-13-01', '0999-01-01', '2018', '2018-08-17T00:00:00Z', '"><b>', 20180817, null, undefined, {}]) assert.equal(wire.cleanReleased(bad), null, String(bad));
  assert.equal(wire.cleanReleased('2020-02-29'), '2020-02-29', 'a leap day is a day');
  const good = { request: 7, artist: '5765', name: 'Mitski', songs: [track('1', 'One'), track('2', 'Two')], albums: [],
    latest: { id: '9', name: 'New', year: 2026, released: '2026-03-04', trackCount: 3 },
    similar: [{ id: '5765', name: 'Itself' }, { id: '11', name: ' One ' }, { id: '11', name: 'Twice' }, { id: BAD, name: 'Bad id' }, { id: '12', name: '  ' }, { id: '13' }, null, 'x', { id: '14', name: 'Fine', extra: 1 }],
    years: [{ id: '1', year: 2018 }, { id: '1', year: 1999 }, { id: '2', year: 'x' }, { id: '2', year: 99999 }, { id: '77', year: 2001 }, { id: BAD, year: 2001 }, null] };
  const clean = wire.cleanArtistPage(good);
  assert.deepEqual(clean.latest, { id: '9', name: 'New', year: 2026, released: '2026-03-04', trackCount: 3, ref: null, art: undefined });
  assert.deepEqual(clean.similar, [{ id: '11', name: 'One', art: undefined }, { id: '14', name: 'Fine', art: undefined }], 'never itself, twice or without a name');
  assert.deepEqual([...clean.years], [['1', 2018]], 'one year, for a song the page has');
  const many = wire.cleanArtistPage({ ...good, similar: Array.from({ length: 40 }, (_, n) => ({ id: String(100 + n), name: 'A' + n })) });
  assert.equal(many.similar.length, wire.MAX_ARTIST_SIMILAR);
  // All three are optional: an older host's page still reads.
  const bare = wire.cleanArtistPage({ request: 1, artist: '1', name: 'X', songs: [], albums: [] });
  assert.deepEqual([bare.latest, bare.similar, bare.years.size], [null, [], 0]);
  for (const junk of [7, 'x', [], { id: BAD, name: 'x' }, { id: '9', name: '' }]) assert.equal(wire.cleanArtistPage({ ...good, latest: junk }).latest, null, JSON.stringify(junk));
  assert.deepEqual(wire.cleanArtistPage({ ...good, similar: 'x', years: {} }).similar, []);
  assert.equal(wire.MAX_ARTIST_SIMILAR, 10);
});

test('the done page follows the design: avatar, name, Shuffle, Play and Follow, then latest release and big top song rows', () => {
  openDesigned();
  const html = view();
  // The head: centred avatar and name, then the three controls in the design's order.
  assert.match(html, /^<div class="arthead"><span class="art avatar">/);
  const acts = /<div class="artacts">([^]*?)<\/div><\/div>/.exec(html)[1];
  assert.deepEqual([...acts.matchAll(/<button class="([^"]*)" data-act="(\w+)"/g)].map(m => [m[2], m[1]]), [['shuffleCtx', 'roundbtn'], ['playCtx', 'roundbtn play'], ['follow', 'btn ghost']]);
  assert.match(acts, /aria-label="Shuffle Mitski"/);
  assert.match(acts, /aria-label="Play Mitski"/);
  assert.equal(count(html, /class="art avatar"/), 1, 'the photo is drawn once, with no blurred copy behind it');
  assert.doesNotMatch(html, /class="banner"|blur|<table|<th |class="num"|concert/i, 'no banner, no table, no row numbers');
  // Latest release: cover, date, title and song count.
  const latest = /<section class="latest" aria-label="Latest release">([^]*?)<\/section>/.exec(html)[1];
  assert.match(latest, /<h2>Latest release<\/h2>/);
  assert.match(latest, /<div class="d">17 August 2018<\/div><div class="t">Be the Cowboy<\/div><div class="s">14 songs<\/div>/);
  assert.doesNotMatch(latest, /<button|data-act/, 'no album page exists, so the card only shows');
  // Top songs: two columns of three big rows, the whole row one button that plays the song.
  const top = /<div class="topsongs" role="list">([^]*?)<\/div><\/section>/.exec(html)[1];
  assert.equal(count(top, /<button class="bigrow/g), 6, 'six rows, though the page holds seven songs');
  assert.equal(count(top, /role="listitem"/g), 6);
  assert.match(top, /aria-label="Play Mitski song 1"/);
  assert.match(top, /<span class="tl ellipsis db">Mitski song 1<\/span><span class="ar ellipsis db">Be the Cowboy · 2018<\/span><\/span><span class="tm">3:13<\/span>/);
  assert.equal(count(top, /class="bplay"/g), 6, 'a play mark shows on hover');
  assert.equal(count(top, /data-act="playTop" data-ctx="appleArtist:5765"/g), 6);
  assert.equal(count(top, /<div class="toprow hearted" role="listitem">/g), 6, 'the heart and More share the right-hand actions');
  assert.equal(count(top, /<\/button><span class="topacts"><button class="heart topheart"[^>]*>[\s\S]*?<\/button><button class="iconbtn topmore" data-act="rowMore" data-song="[^"]+" aria-haspopup="menu" aria-expanded="false" aria-label="More options for /g), 6, 'every top song has its own focusable More button');
  assert.doesNotMatch(top, /Mitski song 7/);
  assert.match(html, /<h2>Top songs<\/h2>/);
  // The latest release comes first in the grid, and the grid has two columns.
  assert.match(html, /<div class="artgrid"><section class="latest"/);
});

test('a big row plays its own song and keeps the order after it', () => {
  openDesigned();
  const ctx = ctxs.get('appleArtist:5765');
  assert.equal(ctx.ids.length, 7, 'Play and a row use every song of the page, not only the six drawn');
  const rows = [...view().matchAll(/data-act="playTop" data-ctx="([^"]+)" data-id="([^"]+)"/g)];
  assert.equal(rows.length, 6);
  // What a click on a row does (main.js): play that song with the page's list as its context.
  assert.match(read('ui/js/main.js'), /case 'playTop': A\.playSong\(id, ctxFromEl\(b\)\)/);
  env.take();
  const third = rows[2][2];
  A.playSong(third, ctxs.get(rows[2][1]));
  const calls = env.take();
  assert.deepEqual(calls.map(c => c[0]), ['startList', 'extendList']);
  assert.deepEqual(calls[0][1].tracks.map(t => t.identity.catalog), ['m3', 'm4', 'm5', 'm6', 'm7'], 'the song and the ones after it');
  assert.deepEqual(earlierSongs(calls).map(t => t.identity.catalog), ['m1', 'm2'], 'the ones before it wait for Repeat all');
  // The song that plays is marked in its row.
  snapshot(entry(1, 'm2'), []);
  withTimers(() => renderView({ keepFocus: true }));
  assert.match(view(), /<button class="bigrow playing"[^>]*data-song="[^"]+"[^>]*aria-label="Play Mitski song 2"/);
});

test('Albums are cards with the artist and the year, and Fans also like are round artists that open their pages', () => {
  openDesigned();
  const html = view();
  const albums = /<section class="sec" aria-label="Albums">([^]*?)<\/section>/.exec(html)[1];
  assert.equal(count(albums, /<div class="card" role="group"/g), 2);
  assert.match(albums, /<span class="t two" title="Be the Cowboy">Be the Cowboy<\/span><span class="s">Mitski · 2018<\/span>/);
  assert.match(albums, /<span class="s">Mitski · 2016<\/span>/);
  assert.doesNotMatch(albums, /<button|data-act|hoverplay/, 'no album page or album queue exists, so no card claims to play one');
  const fans = /<section class="sec" aria-label="Fans also like">([^]*?)<\/section>/.exec(html)[1];
  assert.match(fans, /<h2>Fans also like<\/h2>/);
  assert.deepEqual([...fans.matchAll(/data-act="go" data-route="appleArtist" data-id="(\d+)" aria-label="Open ([^"]+)"/g)].map(m => [m[1], m[2]]), [['8001', 'Deftones'], ['8002', 'Frank Ocean'], ['8003', 'Radiohead']]);
  assert.match(fans, /<span class="t ellipsis" title="Frank Ocean">Frank Ocean<\/span><button class="iconbtn cardmore" data-act="rowMore" aria-haspopup="menu" aria-expanded="false" aria-label="More options for Frank Ocean">/);
  assert.equal(count(fans, /<button class="iconbtn cardmore" data-act="rowMore"/g), 3, 'each round artist also has a More button');
  // A circle opens that artist's page through the route the host already allows.
  for (const id of ['8001', '8002', '8003']) assert.equal(routeValid({ name: 'appleArtist', id }), true);
  assert.ok(html.indexOf('aria-label="Albums"') < html.indexOf('aria-label="Fans also like"'), 'Albums, then Fans also like');
  env.take();
  withTimers(() => go({ name: 'appleArtist', id: '8002' }));
  assert.deepEqual(env.take().filter(c => c[0] === 'appleArtist'), [['appleArtist', { artist: '8002' }]]);
});

test('a long album title is whole in its tooltip and in the label of its card, and a card that only shows says so', () => {
  const long = 'Retired from Sad, New Career in Business and Other Long Titles';
  openDesigned({ albums: [{ id: '903', name: long, year: 2013 }, { id: '904', name: BAD, year: 2020 }] });
  const html = view();
  assert.ok(html.includes('<div class="card" role="group" aria-label="' + long + ', Mitski · 2013"><span class="cv">'), 'the group is named by the whole title, artist and year');
  assert.ok(html.includes('<span class="t two" title="' + long + '">' + long + '</span>'), 'the tooltip and the text are the whole title');
  assert.ok(html.includes('aria-label="' + ESCAPED + ', Mitski · 2020"'), 'a hostile title is text in the label too');
  assert.ok(!html.includes(BAD));
  // Nothing on an album card or the latest release acts, so nothing on them looks like it does.
  const cards = /<section class="sec" aria-label="Albums">[^]*?<\/section>/.exec(html)[0] + /<section class="latest"[^]*?<\/section>/.exec(html)[0];
  assert.doesNotMatch(cards, /<button|<a |data-act|hoverplay|tabindex|role="button"|class="open"/);
});

test('Fans also like draws one row, and only what the host named', () => {
  openDesigned({ similar: Array.from({ length: 10 }, (_, n) => ({ id: String(8100 + n), name: 'Artist ' + n })) });
  assert.equal(count(view(), /<div class="circ">/g), 7, 'one row of the width the main area has');
  openDesigned({ similar: [] });
  assert.doesNotMatch(view(), /Fans also like|class="circ"/, 'nothing is made up when the host named no one');
  openDesigned({ similar: undefined });
  assert.doesNotMatch(view(), /Fans also like/);
});

test('Follow is a switch kept on this PC: it says Follow or Following and is a pressed button', () => {
  openDesigned();
  const key = 'apple.artist.5765';
  const { store, save } = stateModule;
  store.follows.delete(key);
  assert.match(view(), new RegExp('<button class="btn ghost" data-act="follow" data-id="' + key.replace(/\./g, '\\.') + '" data-name="[^"]+" aria-pressed="false">Follow</button>'));
  store.follows.add(key); save();
  withTimers(() => renderView({ keepFocus: true }));
  assert.match(view(), /data-act="follow" data-id="apple\.artist\.5765" data-name="[^"]+" aria-pressed="true">Following<\/button>/);
  // It is kept in the page's own saved state, on this PC.
  stateModule.flushSave();
  assert.ok(JSON.parse(localStorage.getItem(stateModule.KEY)).follows.includes(key));
  // It is another artist's own switch.
  withTimers(() => { setRoute({ name: 'home' }); go({ name: 'appleArtist', id: '6000' }); });
  withTimers(() => designed(nextArtist, { artist: '6000', name: 'Other' }));
  assert.match(view(), /data-id="apple\.artist\.6000" data-name="Other" aria-pressed="false">Follow</);
  // main.js toggles the local set and saves it first. What Apple Music is asked is in appleLibraryWrites.js.
  const action = /case 'follow': \{[^\n]*\n/.exec(read('ui/js/main.js'))[0];
  assert.match(action, /store\.follows/);
  assert.match(action, /setFollow\(.*followOnApple\(/);
  assert.doesNotMatch(action, /send\(|window\.banana/);
  store.follows.delete(key); save();
});

test('partial data: no latest release, no albums, no years, no album names and no similar artists each leave a clean page', () => {
  openDesigned({ latest: undefined, albums: [], similar: [], years: [] });
  let html = view();
  assert.match(html, /<div class="artgrid solo"><section aria-label="Top songs">/, 'Top songs take the whole width without a latest release');
  assert.doesNotMatch(html, /class="latest"|<h2>Albums<\/h2>|Fans also like/);
  assert.equal(count(html, /<button class="bigrow/g), 6);
  assert.match(html, /<span class="ar ellipsis db">Be the Cowboy<\/span>/, 'no year: the album alone');
  // A song with no album and no year falls back to its artist, and a latest release with only a year says only that.
  openDesigned({ songs: [track('p1', 'Bare', { album: null, artist: 'Mitski' })], years: [], latest: { id: '9', name: 'Only a year', year: 2020 }, albums: [] });
  html = view();
  assert.match(html, /<span class="ar ellipsis db">Mitski<\/span>/);
  assert.match(html, /<div class="d">2020<\/div><div class="t">Only a year<\/div>/);
  assert.doesNotMatch(html, /<div class="s">/, 'no song count when Apple sent none');
  // Songs and nothing else, then a latest release and nothing else.
  openDesigned({ latest: undefined, albums: [], similar: [], years: [], songs: [] });
  assert.match(view(), /Apple Music has no songs or albums for this artist/);
  openDesigned({ albums: [], similar: [], years: [], songs: [] });
  html = view();
  assert.match(html, /No top songs/);
  assert.match(html, /<section class="latest"/);
  assert.doesNotMatch(html, /data-act="playCtx"|data-act="shuffleCtx"/);
  assert.match(html, /data-act="follow"/, 'Follow stays');
});

test('pictures follow the designed page: the latest release cover, the similar artists and the artist', () => {
  const request = openDesigned();
  let html = view();
  assert.deepEqual(imgs(html), []);
  withTimers(t => { art(request, 'artist', '5765', ART_A); art(request, 'album', '900', ART_B); art(request, 'similar', '8002', ART_C); fire(t); });
  html = view();
  const latest = /<section class="latest"[^]*?<\/section>/.exec(html)[0];
  assert.deepEqual(imgs(latest), [ART_B], 'the cover of an album is the latest release cover too');
  assert.equal(count(html, new RegExp('src="' + ART_B + '"', 'g')), 2, 'and the album card');
  const fans = /<section class="sec" aria-label="Fans also like">[^]*?<\/section>/.exec(html)[0];
  assert.deepEqual(imgs(fans), [ART_C]);
  assert.equal(artistData.appleArtistOf('5765').similar.find(a => a.id === '8002').art, ART_C);
  // A picture of the wrong kind or for an artist the page did not name changes nothing.
  withTimers(t => { art(request, 'similar', '5765', ART_A); art(request, 'similar', '9999', ART_A); art(request, 'artist', '8001', ART_A); art(request, 'similar', '8001', 'https://x.test/a.jpg'); fire(t); });
  assert.equal(artistData.appleArtistOf('5765').similar.find(a => a.id === '8001').art, undefined);
  assert.doesNotMatch(view(), /https?:|mzstatic/);
});

test('the glow behind the avatar takes the artist picture\'s colour once the picture has been read, without drawing the page again', async () => {
  const request = openDesigned();
  const { tintCache } = await import('../../ui/js/ui/art.js');
  const { tintAppleArtist } = await import('../../ui/js/views/appleArtist.js');
  const tint = () => env.el('#tint').style.background;
  // Before the picture: the glow is the colour of the drawn avatar.
  assert.match(tint(), /^radial-gradient\(/);
  withTimers(t => { art(request, 'artist', '5765', ART_A); fire(t); });
  assert.equal(tint(), 'none', 'a picture that is not read yet gives no glow');
  const before = view();
  tintCache.set(ART_A, 'rgb(140,46,36)');
  tintAppleArtist('5765');
  assert.match(tint(), /rgba\(140,46,36,0\.315\)/, 'the soft artist glow, from the picture');
  assert.equal(view(), before, 'the page itself is not drawn again');
  // Another artist's page is never tinted by this one's picture.
  tintAppleArtist('9999');
  assert.match(tint(), /rgba\(140,46,36/);
  assert.match(read('ui/js/views/index.js'), /route\.name === 'appleArtist'\) tintAppleArtist\(route\.id\)/);
  tintCache.delete(ART_A);
});

test('a hostile name, album or similar artist is text on the designed page', () => {
  openDesigned({ name: BAD, latest: { id: '9', name: BAD, year: 2020, released: '2020-01-02', trackCount: 3 }, similar: [{ id: '8001', name: BAD }], albums: [{ id: '900', name: BAD, year: 2018 }] });
  const html = view();
  assert.ok(!html.includes(BAD));
  assert.ok(html.includes(ESCAPED));
  assert.doesNotMatch(html, /<img src=x/);
});

test('a page from the old host, with none of the new fields, still draws', () => {
  reset(); wide();
  const { request } = open('5765');
  withTimers(() => page(request));
  const html = view();
  assert.match(html, /<div class="artgrid solo">/);
  assert.equal(count(html, /<button class="bigrow/g), 3);
  assert.match(html, /<h2>Albums<\/h2>/);
});

test('a page with only similar artists is a page with links, not an empty one', () => {
  openDesigned({ songs: [], albums: [], latest: undefined, years: [] });
  let html = view();
  assert.match(html, /<h1>Mitski<\/h1>/);
  assert.doesNotMatch(html, /Apple Music has no songs or albums/, 'the empty state is for a page with nothing');
  assert.match(html, /<h2>Fans also like<\/h2>/);
  assert.deepEqual([...html.matchAll(/data-act="go" data-route="appleArtist" data-id="(\d+)"/g)].map(m => m[1]), ['8001', '8002', '8003']);
  assert.doesNotMatch(html, /class="artgrid|<h2>Top songs|<h2>Albums|data-act="playCtx"/, 'no block for what Apple did not send');
  assert.match(html, /data-act="follow"/, 'Follow stays');
  // With nothing at all, the empty state still says so.
  openDesigned({ songs: [], albums: [], latest: undefined, years: [], similar: [] });
  assert.match(view(), /Apple Music has no songs or albums for this artist/);
});

test('keyboard focus stays on the control that had it when the page is drawn again', async () => {
  const { focusKey, restoreFocus, textSelection } = await import('../../ui/js/ui/focus.js');
  const node = attrs => ({ tagName: 'BUTTON', getAttribute: k => (k in attrs ? attrs[k] : null), focus(o) { this.focused = o; } });
  // The key names the control by its action, id and label.
  const row = node({ 'data-act': 'playTop', 'data-ctx': 'appleArtist:5765', 'data-id': 'x10', 'data-song': 'x10', 'aria-label': 'Play Nobody' });
  const root = { contains: el => el === row, querySelector: sel => (sel === key ? next : null) };
  const key = focusKey(root, row);
  assert.equal(key, 'button[data-act="playTop"][data-id="x10"][data-ctx="appleArtist:5765"][data-song="x10"][aria-label="Play Nobody"]');
  const next = node({});
  assert.equal(restoreFocus(root, key), true);
  assert.deepEqual(next.focused, { preventScroll: true }, 'focus returns without scrolling the page');
  // Nothing to keep: focus outside the page, no focus, a control that says nothing, a control that is gone.
  assert.equal(focusKey(root, node({ 'data-act': 'x' })), null, 'outside the root');
  assert.equal(focusKey(root, null), null);
  assert.equal(focusKey({ contains: () => true }, node({})), null);
  assert.equal(restoreFocus({ querySelector: () => null }, key), false);
  assert.equal(restoreFocus(root, null), false);

  const input = Object.assign(node({'aria-label': 'Filter songs'}), {
    tagName: 'INPUT', value: 'typed text', selectionStart: 1, selectionEnd: 5, selectionDirection: 'backward',
  });
  const replacement = {...input, value: '', setSelectionRange(...args) { this.selection = args; }};
  const fallback = {contains: el => el === input, querySelector: key => key === 'input[aria-label="Filter songs"]' ? replacement : null};
  assert.equal(restoreFocus(fallback, focusKey(fallback, input), textSelection(input)), true);
  assert.equal(replacement.value, 'typed text');
  assert.deepEqual(replacement.selection, [1, 5, 'backward']);

  // The page: a picture arrives while Follow has focus, the page is drawn again, and Follow has focus again.
  const request = openDesigned();
  const view$ = env.el('#view');
  const follow = node({ 'data-act': 'follow', 'data-id': 'apple.artist.5765', 'aria-label': null });
  follow.getAttribute = k => ({ 'data-act': 'follow', 'data-id': 'apple.artist.5765' })[k] ?? null;
  const fresh = node({});
  const asked = [];
  const realContains = view$.contains, realQuery = view$.querySelector, realActive = document.activeElement;
  view$.contains = el => el === follow;
  view$.querySelector = sel => { asked.push(sel); return sel.includes('data-act="follow"') ? fresh : null; };
  document.activeElement = follow;
  try {
    withTimers(t => { art(request, 'artist', '5765', ART_A); fire(t); });
  } finally { view$.contains = realContains; view$.querySelector = realQuery; document.activeElement = realActive; }
  assert.deepEqual(asked, ['button[data-act="follow"][data-id="apple.artist.5765"]']);
  assert.deepEqual(fresh.focused, { preventScroll: true });
  // Going to a page is not a redraw: focus is not carried over.
  asked.length = 0;
  view$.contains = el => el === follow; view$.querySelector = sel => { asked.push(sel); return fresh; }; document.activeElement = follow;
  try { withTimers(() => { setRoute({ name: 'home' }); go({ name: 'appleArtist', id: '5765' }); }); } finally { view$.contains = realContains; view$.querySelector = realQuery; document.activeElement = realActive; }
  assert.deepEqual(asked, []);
  assert.match(read('ui/js/views/index.js'), /opts\.keepFocus \? focusKey\(v, document\.activeElement\)/);
});

test('the worker finishes an artist page before the page gives up on it', () => {
  // The page ends a request after ARTIST_TIMEOUT_MS. The worker holds the core page for the optional views no longer than its
  // own budget, so a valid core is shown, not a timeout, even when the optional reads are slow or lost.
  const budget = /page_budget: Duration::from_secs\((\d+)\)/.exec(read('crates/banana-desktop/src/apple/worker.rs'));
  const extras = /extras_wait: Duration::from_secs\((\d+)\)/.exec(read('crates/banana-desktop/src/apple/worker.rs'));
  assert.ok(budget && extras, 'the default artist budget is in the worker');
  assert.ok(+budget[1] * 1000 + 1000 <= artistData.ARTIST_TIMEOUT_MS, 'a second is left to deliver the page');
  assert.ok(+extras[1] < +budget[1]);
  // A core page that arrives late but inside the budget is drawn, never the timeout.
  reset(); wide();
  const { request } = open('5765');
  withTimers(() => { designed(request, { latest: undefined, similar: [], years: [] }); assert.equal(artistData.appleArtistOf('5765').state, 'done'); });
  assert.match(view(), /<h1>Mitski<\/h1>/);
  assert.doesNotMatch(view(), /didn&#39;t answer|didn't answer/);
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
  assert.equal(apple.AP.cache.size, 0);
});

// ---------- album cards and the latest release open the album ----------

const albumRef = id => ({ provider: 'appleMusic', namespace: 'catalog', kind: 'album', id });
const WITH_REFS = {
  albums: [{ id: '900', name: 'Be the Cowboy', year: 2018, trackCount: 14, reference: albumRef('d1') }, { id: '901', name: 'Puberty 2', year: 2016, reference: albumRef('d2') }, { id: '902', name: 'No page', year: 2014 }],
  latest: { id: '900', name: 'Be the Cowboy', year: 2018, released: '2018-08-17', trackCount: 14, reference: albumRef('d1') }
};
const aiOf = (html, label) => { const m = new RegExp('data-act="appleOpen" data-ai="(a\\d+)"[^>]*aria-label="' + label + '"').exec(html); assert.ok(m, label + ' opens an album'); return m[1]; };
const elOf = ai => ({ dataset: { ai }, getAttribute: () => 'false', getBoundingClientRect: () => ({ left: 0, right: 0, top: 0, bottom: 0 }), setAttribute() {}, focus() {} });

test('the wire keeps only a catalog album reference on an album, and never an extra field of it', () => {
  const base = { request: 7, artist: '5765', name: 'Band', songs: [] };
  const clean = wire.cleanArtistPage({ ...base, albums: [
    { id: '1', name: 'Good', reference: { ...albumRef('d1'), url: 'https://x' } },
    { id: '2', name: 'Playlist', reference: { ...albumRef('d2'), kind: 'playlist' } },
    { id: '3', name: 'Library', reference: { ...albumRef('d3'), namespace: 'library' } },
    { id: '4', name: 'Other provider', reference: { ...albumRef('d4'), provider: 'soundCloud' } },
    { id: '5', name: 'Bad handle', reference: albumRef('"><b>') },
    { id: '6', name: 'Text', reference: 'd6' },
    { id: '7', name: 'None' }
  ] });
  assert.deepEqual(clean.albums.map(a => a.ref), [albumRef('d1'), null, null, null, null, null, null]);
});

test('an album card and the latest release open the album when the host issued a reference, with focus and a name', () => {
  openDesigned(WITH_REFS);
  const html = view();
  const albums = /<section class="sec" aria-label="Albums">([^]*?)<\/section>/.exec(html)[1];
  assert.equal(count(albums, /<div class="card acard"><button class="open" data-act="appleOpen"/g), 2, 'two albums have a page to open');
  assert.match(albums, /aria-label="Open Be the Cowboy"/);
  assert.match(albums, /<span class="s">Mitski · 2018<\/span>/, 'the artist and the year stay under the title');
  assert.match(albums, /data-act="applePlay"/, 'the card plays the album, as Home cards do');
  assert.match(albums, /data-act="appleMore"/, 'and has the same More menu');
  assert.equal(count(albums, /data-fk="appleArtist:5765:album:900:o"/g), 1, 'each control has its own focus key');
  // The album without a reference only shows, as before.
  assert.match(albums, /<div class="card" role="group" aria-label="No page, Mitski · 2014">/);
  const latest = /<section class="latest" aria-label="Latest release">([^]*?)<\/section>/.exec(html)[1];
  assert.equal(count(latest, /data-act="appleOpen"/g), 2, 'the cover and the title both open it');
  assert.match(latest, /<button class="t" data-act="appleOpen" data-ai="a\d+" data-fk="appleArtist:5765:latest:t">Be the Cowboy<\/button>/);
  assert.match(latest, /<div class="d">17 August 2018<\/div>/);
  assert.match(latest, /<div class="s">14 songs<\/div>/);
});

test('opening an album from an artist page reads that album with the host reference, and every control lands on the same page', () => {
  const sent = [];
  window.banana.appleBrowse = payload => { sent.push(payload); return 7000 + sent.length; };
  reset();
  onBridge({ op: 'appleBrowseState', payload: { provider: 'appleMusic', generation: 1, enabled: { recommendations: true, recent: true, librarySongs: true, libraryAlbums: false, libraryArtists: false, favorites: false, libraryPlaylists: true, playlistTracks: true, albumTracks: true, artistAlbums: false } } });
  wide(); const { request } = open('5765'); withTimers(() => designed(request, WITH_REFS));
  const html = view();
  browseAct('appleOpen', elOf(aiOf(html, 'Open Puberty 2')));
  assert.equal(router.route.name, 'appleList');
  assert.equal(router.route.view, 'albumTracks');
  assert.deepEqual(router.route.ref, albumRef('d2'));
  assert.deepEqual(sent.at(-1), { view: 'albumTracks', detail: albumRef('d2'), refresh: false });
  // The latest release is the same album as the first card: its cover opens the same reference.
  setRoute({ name: 'appleArtist', id: '5765' });
  withTimers(() => renderView({ keepFocus: true }));
  browseAct('appleOpen', elOf(aiOf(view(), 'Open Be the Cowboy')));
  assert.deepEqual(router.route.ref, albumRef('d1'));
  delete window.banana.appleBrowse;
});

test('opening an album card or latest release from an artist page keeps its real art in the album header and clears it on account change', async () => {
  const { cardArt, dropBrowse, reg } = await import('../../ui/js/appleBrowse.js');
  const sent = [];
  window.banana.appleBrowse = payload => { sent.push(payload); return 7200 + sent.length; };
  reset();
  onBridge({ op: 'appleBrowseState', payload: { provider: 'appleMusic', generation: 1, enabled: { recommendations: true, recent: true, librarySongs: true, libraryAlbums: false, libraryArtists: false, favorites: false, libraryPlaylists: true, playlistTracks: true, albumTracks: true, artistAlbums: false } } });
  const ref = albumRef('d9');
  const art = ART_A;
  reg({ item: { kind: 'card', ref, title: 'Real Art Album', subtitle: 'Mitski · 2020', art }, entry: null });
  assert.equal(cardArt(ref), art, 'cardArt falls back to registered card art for artist page cards');
  browseAct('appleOpen', elOf(reg({ item: { kind: 'card', ref, title: 'Real Art Album', subtitle: 'Mitski · 2020', art }, entry: null })));
  assert.equal(router.route.name, 'appleList');
  assert.equal(router.route.view, 'albumTracks');
  assert.ok(view().includes(art), 'album header renders the real cover instead of a placeholder');
  dropBrowse(true);
  assert.equal(cardArt(ref), undefined, 'remembered card art is dropped on browse reset / account change');
  delete window.banana.appleBrowse;
});

test('a new browse generation drops the album and latest references a cached artist page holds, so no card opens a dead handle', () => {
  const sent = [];
  window.banana.appleBrowse = payload => { sent.push(payload); return 7100 + sent.length; };
  reset();
  const state = generation => onBridge({ op: 'appleBrowseState', payload: { provider: 'appleMusic', generation, enabled: { recommendations: true, recent: true, librarySongs: true, libraryAlbums: false, libraryArtists: false, favorites: false, libraryPlaylists: true, playlistTracks: true, albumTracks: true, artistAlbums: false } } });
  state(1);
  wide(); const { request } = open('5765'); withTimers(() => designed(request, WITH_REFS));
  let html = view();
  assert.match(html, /data-act="appleOpen"[^>]*aria-label="Open Puberty 2"/, 'before: the card opens');
  assert.match(html, /aria-label="Open Be the Cowboy"/, 'before: the latest release opens');
  // The same state again (same generation) keeps them.
  state(1);
  withTimers(() => renderView({ keepFocus: true }));
  assert.match(view(), /aria-label="Open Puberty 2"/);
  // Another generation of the same account: the host forgot every handle it issued.
  state(2);
  withTimers(() => renderView({ keepFocus: true }));
  html = view();
  assert.doesNotMatch(html, /data-act="appleOpen"[^>]*aria-label="Open (Puberty 2|Be the Cowboy)"/, 'after: no card is openable');
  assert.match(html, /Puberty 2/, 'the album is still listed');
  assert.deepEqual(sent.filter(p => p.view === 'albumTracks'), [], 'no album read went out with a dead handle');
  delete window.banana.appleBrowse;
});

test('a hostile album title is text on a card that opens', () => {
  openDesigned({ albums: [{ id: '900', name: BAD, year: 2018, reference: albumRef('d1') }] });
  const html = view();
  assert.ok(!html.includes(BAD));
  assert.match(html, new RegExp('aria-label="Open ' + ESCAPED.replace(/[()]/g, '\\$&') + '"'));
});

test('artist Play starts before catalog reads and only the current request appends', () => {
  reset();
  const {request} = open('5765');
  withTimers(() => page(request, {play_excluded: ["a3"]}));
  const ctx = ctxs.get('appleArtist:5765');
  assert.deepEqual(ctx.ids.map(id => song(id).identity.catalog), ['a1', 'a2', 'a3']);
  assert.deepEqual(ctx.playIds.map(id => song(id).identity.catalog), ['a1', 'a2']);
  let play = 700;
  window.banana.appleArtistPlay = payload => {
    env.calls.push(['appleArtistPlay', payload]);
    return ++play;
  };
  const reply = (request, tracks, done = false) =>
    onBridge({op: 'appleArtistPlay', payload: {request, tracks, done}});
  try {
    env.take();
    A.playList(ctx.playIds, 0, ctx.src);
    assert.deepEqual(env.take().map(c => c[0]), ['startList', 'appleArtistPlay']);
    assert.match(view(), /Adding more songs/);
    reply(play, [track('a1'), track('x1'), track('x2')]);
    assert.deepEqual(eachSong(env.take().filter(c => c[0] === 'extendList')).map(c => c[1].track.identity.catalog), ['x1', 'x2']);
    reply(play, [track('x2'), track('x3')]);
    assert.deepEqual(eachSong(env.take().filter(c => c[0] === 'extendList')).map(c => c[1].track.identity.catalog), ['x3']);
    A.addToQueue([ctx.ids[2]]);
    assert.deepEqual(env.take().filter(c => c[0] === 'addToEnd').map(c => c[1].track.identity.catalog), ['a3']);
    withTimers(() => onBridge({op: 'notice', payload: {kind: {kind: 'addedAtEnd', title: 'Top three'}, undo: 42}}));
    assert.match(env.el('#toast').innerHTML, /Added Top three.*Undo/);
    env.el('#toast')._undo();
    assert.deepEqual(env.take(), [['undo', {scope: {kind: 'notice', token: 42}}]]);
    A.clear();
    assert.ok(env.take().some(c => c[0] === 'clearQueue'));
    reply(play, [track('x4')]);
    assert.ok(!env.take().some(c => c[0] === 'extendList'));
    A.playList(ctx.playIds, 0, ctx.src);
    A.playSong(ctx.ids[1], ctx);
    env.take();
    reply(play, [track('x5')]);
    assert.ok(!env.take().some(c => c[0] === 'extendList'));
    A.playList(ctx.playIds, 0, ctx.src);
    env.take();
    reply(play, [], true);
    assert.doesNotMatch(view(), /Adding more songs/);
    assert.ok(!env.take().some(c => ['clearQueue', 'extendList'].includes(c[0])));
  } finally {
    delete window.banana.appleArtistPlay;
  }
});

// ---------- the motion header ----------
let nextMotion = 900;
window.banana.appleArtistMotion = payload => { env.calls.push(['appleArtistMotion', payload]); return ++nextMotion; };
const STILL = '/art/dddddddddddddddddddddddddddddddd.jpg';
const CLIP = '/media/eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee.mp4';
const motion = (request, extra = {}) => onBridge({ op: 'appleArtistMotion', payload: { request, ...extra } });
const motionCalls = () => env.take().filter(c => c[0] === 'appleArtistMotion').map(c => c[1]);

/* Draws the view with a header and a slot the page's script can find, and a video element that records what it is told. */
function withStage(width, fn) {
  const view$ = env.el('#view');
  const realQuery = view$.querySelector, realCreate = document.createElement;
  const videos = [];
  const slot = { children: [], appendChild(el) { this.children.push(el); } };
  view$.querySelector = sel => (sel === '.arthead.motion' && view$.innerHTML.includes('class="arthead wide motion"')
    ? { clientWidth: width, querySelector: inner => (inner === '.motionslot' ? slot : null) } : null);
  document.createElement = tag => {
    const el = { tag, log: [], src: '', play() { this.log.push('play'); }, pause() { this.log.push('pause'); }, load() { this.log.push('load'); }, remove() { this.log.push('remove'); }, removeAttribute(name) { this.log.push('unset ' + name); } };
    if (tag === 'video') videos.push(el);
    return el;
  };
  try { return fn({ videos, slot }); } finally { view$.querySelector = realQuery; document.createElement = realCreate; }
}
function openPage(extra) {
  reset();
  const { request } = open();
  env.take();
  withTimers(() => page(request, extra));
}

test('a page without a motion header asks for none and keeps its layout', () => withStage(1100, () => {
  openPage({});
  assert.deepEqual(motionCalls(), []);
  assert.match(view(), /class="arthead"/);
  assert.match(view(), /class="art avatar/);
  assert.doesNotMatch(view(), /motionslot/);
}));

test('the motion header shows the still, then one looping video that survives redraws, and is let go on leaving', () => withStage(1100, ({ videos, slot }) => {
  openPage({ motion: true });
  assert.deepEqual(motionCalls(), [{ artist: '5765', wide: false, still: false }]);
  assert.match(view(), /class="arthead wide motion"><div class="heromedia" aria-hidden="true"><div class="motionslot"><\/div>/);
  assert.doesNotMatch(view(), /class="art avatar/, 'the round picture gives way to the video');
  assert.match(view(), /data-act="playCtx"[^]*data-act="follow"/);
  assert.equal(videos.length, 0);

  motion(nextMotion, { still: STILL });
  assert.ok(view().includes('<img alt="" src="' + STILL + '">'));
  assert.equal(videos.length, 0, 'no video before the clip is there');
  motion(nextMotion, { still: STILL, video: CLIP });
  assert.equal(videos.length, 1);
  const [video] = videos;
  assert.deepEqual([video.src, video.muted, video.loop, video.playsInline], [CLIP, true, true, true]);
  assert.equal(video.log.at(-1), 'play');
  withTimers(() => renderView({ keepFocus: true }));
  assert.equal(videos.length, 1, 'a redraw moves the same element back');
  assert.equal(slot.children.at(-1), video);
  assert.deepEqual(motionCalls(), [], 'and asks for nothing again');

  withTimers(() => { go({ name: 'home' }); });
  assert.deepEqual(motionCalls(), [{ wide: false, still: false }], 'leaving drops what the host holds');
  assert.deepEqual(video.log.slice(-4), ['pause', 'unset src', 'load', 'remove']);
  motion(nextMotion - 1, { still: STILL, video: CLIP });
  assert.equal(videos.length, 1, 'a late answer changes nothing');
}));

test('a wide header asks for the large rendition', () => withStage(1500, () => {
  openPage({ motion: true });
  assert.deepEqual(motionCalls(), [{ artist: '5765', wide: true, still: false }]);
}));

test('with reduced motion only the still frame is asked for and no video is made', () => withStage(1100, ({ videos }) => {
  env.classes.add('reduce-motion');
  try {
    openPage({ motion: true });
    assert.deepEqual(motionCalls(), [{ artist: '5765', wide: false, still: true }]);
    motion(nextMotion, { still: STILL, video: CLIP });
    assert.ok(view().includes(STILL));
    assert.equal(videos.length, 0);
  } finally { env.classes.delete('reduce-motion'); }
}));

test('a header that cannot be had leaves the ordinary page', () => withStage(1100, ({ videos }) => {
  openPage({ motion: true });
  motionCalls();
  motion(nextMotion);
  assert.match(view(), /class="arthead"/);
  assert.match(view(), /class="art avatar/);
  assert.equal(videos.length, 0);
  withTimers(() => renderView({ keepFocus: true }));
  assert.deepEqual(motionCalls(), [], 'and it is not asked for again while the page stays');
}));

test('only the app\'s own art and media paths are taken from a motion answer', () => {
  assert.deepEqual(wire.cleanArtistMotion({ request: 3, still: STILL, video: CLIP }), { request: 3, still: STILL, video: CLIP });
  for (const video of ['https://mvod.itunes.apple.com/a.mp4', CLIP + '?x', '/media/../x.mp4', STILL, BAD]) {
    assert.equal(wire.cleanArtistMotion({ request: 3, video }).video, undefined, video);
  }
  assert.equal(wire.cleanArtistMotion({ request: -1 }), null);
  assert.equal(wire.cleanArtistPage({ request: 1, artist: '1', name: 'X', motion: 'yes' }).motion, undefined);
});

test('a page told that a banner is coming draws the wide header at once, and gives it up if the banner cannot be had', () => {
 reset();
 const { request } = open('5765');
 withTimers(() => page(request, { banner: true }));
 assert.match(view(), /<div class="arthead wide"><div class="heromedia" aria-hidden="true"><\/div><div class="heroline"><h1>The Band<\/h1>/);
 assert.doesNotMatch(view(), /art avatar/, 'no round picture first');
 const token = tokenOf([request, 'banner', '5765'].join(' '));
 withTimers(t => {
  onBridge({ op: 'appleArtPage', payload: { generation: 7, page: { kind: 'artist', request }, items: [{ slot: { kind: 'picture', role: 'banner', id: '5765' }, art: { token, revision: 1, state: 'registered' } }] } });
  fire(t);
 });
 assert.match(view(), /class="arthead wide"/);
 withTimers(t => {
  onBridge({ op: 'appleArtState', payload: { generation: 7, items: [{ token, revision: 2, state: 'failed' }] } });
  fire(t);
 });
 assert.match(view(), /<div class="arthead"><span class="art avatar/);
});

test('a motion header that cannot be had gives way to the banner', () => withStage(1100, () => {
 openPage({ motion: true, banner: true });
 assert.match(view(), /class="arthead wide motion"/);
 motion(nextMotion);
 assert.match(view(), /<div class="arthead wide"><div class="heromedia"/);
 assert.doesNotMatch(view(), /art avatar|motionslot/);
}));

/* ---------- Singles and EPs ---------- */
const singlesRef = id => ({ provider: 'appleMusic', namespace: 'catalog', kind: 'artist', id });
const singleCard = (n, year, id = String(7000 + n)) => ({ kind: 'card', reference: albumRef('s' + n), title: 'Single ' + n, subtitle: 'Mitski', trackCount: 1, catalogId: id, year, artKey: 'b1-' + n });
/* The host's side of the artistSingles read: `sent` holds what the page asked, `answer` and `refuse` settle the last ask. */
function singlesHost(run) {
  const sent = [];
  let id = 8000;
  window.banana.appleBrowse = payload => { sent.push(payload); return ++id; };
  const scope = () => ({ id, provider: 'appleMusic', generation: 1, view: 'artistSingles', detail: singlesRef('d50') });
  const answer = (items, cursor) => withTimers(() => onBridge({ op: 'appleBrowsePage', payload: { ...scope(), collection: { provider: 'appleMusic', key: 'c9', revision: 1 }, items, next_cursor: cursor } }));
  const refuse = code => withTimers(() => onBridge({ op: 'appleBrowseFailed', payload: { ...scope(), code } }));
  reset();
  onBridge({ op: 'appleBrowseState', payload: { provider: 'appleMusic', generation: 1, enabled: { albumTracks: true, artistSingles: true } } });
  wide();
  const show = (extra = {}) => { const { request } = open('5765'); withTimers(() => designed(request, { singles: singlesRef('d50'), ...extra })); };
  const asked = () => sent.filter(p => p.view === 'artistSingles');
  try { return run({ show, answer, refuse, asked }); } finally { delete window.banana.appleBrowse; }
}
const singlesShelf = () => /<section class="sec" aria-label="Singles and EPs">([^]*?)<\/section>/.exec(view())?.[1];
const openLabels = html => [...html.matchAll(/data-act="appleOpen"[^>]*aria-label="Open ([^"]+)"/g)].map(m => m[1]);

test('the wire keeps a catalog artist reference for singles, and only catalog album cards with Apple\'s id', () => {
  const base = { request: 7, artist: '5765', name: 'Band', songs: [], albums: [] };
  assert.deepEqual(wire.cleanArtistPage({ ...base, singles: { ...singlesRef('d1'), url: 'https://x' } }).singles, singlesRef('d1'));
  for (const bad of [undefined, null, 'd1', albumRef('d1'), { ...singlesRef('d1'), namespace: 'library' }, singlesRef(BAD)]) assert.equal('singles' in wire.cleanArtistPage({ ...base, singles: bad }), false);
  assert.deepEqual(wire.browsePayload('artistSingles', singlesRef('d1')), { view: 'artistSingles', detail: singlesRef('d1'), refresh: false });
  for (const bad of [null, albumRef('d1'), { ...singlesRef('d1'), namespace: 'library' }]) assert.equal(wire.browsePayload('artistSingles', bad), null);
  const page = wire.cleanBrowsePage({ id: 1, provider: 'appleMusic', generation: 1, view: 'artistSingles', detail: singlesRef('d1'), collection: { provider: 'appleMusic', key: 'c1', revision: 1 },
    items: [singleCard(1, 2020), { ...singleCard(2, 99999) }, { ...singleCard(3, 2020), catalogId: BAD }, { ...singleCard(4, 2020), reference: singlesRef('d3') }, null] });
  assert.deepEqual(page.items.map(it => [it.title, it.catalogId, it.year]), [['Single 1', '7001', 2020], ['Single 2', '7002', undefined]]);
});

test('singles are asked for after the page shows and fill their own shelf under Albums, newest first, each release once', () => singlesHost(({ show, answer, asked }) => {
  show();
  assert.match(view(), /<h1>Mitski<\/h1>[^]*<h2>Top songs<\/h2>[^]*<h2>Albums<\/h2>/, 'the page does not wait');
  assert.equal(singlesShelf(), undefined, 'no shelf while they are on their way');
  assert.deepEqual(asked(), [{ view: 'artistSingles', detail: singlesRef('d50'), refresh: false }]);
  withTimers(() => renderView({ keepFocus: true }));
  assert.equal(asked().length, 1, 'a redraw asks nothing again');
  answer([singleCard(1, 2019), singleCard(2, 2024), singleCard(3, 2018, '900'), singleCard(4, 2024), singleCard(5)]);
  const shelf = singlesShelf();
  assert.deepEqual(openLabels(shelf), ['Single 2', 'Single 4', 'Single 1', 'Single 5'], 'newest first, and the one under Albums is left out');
  assert.match(shelf, /<span class="s">Mitski · 2024<\/span>/);
  assert.match(shelf, /<span class="s">Mitski<\/span>/, 'no loose dot without a year');
  const html = view();
  assert.ok(html.indexOf('<h2>Albums</h2>') < html.indexOf('<h2>Singles and EPs</h2>') && html.indexOf('<h2>Singles and EPs</h2>') < html.indexOf('<h2>Fans also like</h2>'));
  withTimers(() => browseAct('appleOpen', elOf(aiOf(html, 'Open Single 2'))));
  assert.equal(router.route.view, 'albumTracks');
  assert.deepEqual(router.route.ref, albumRef('s2'), 'a single opens as its album page');
}));

test('more singles than one answer holds come with Load more', () => singlesHost(({ show, answer, asked }) => {
  show();
  answer(Array.from({ length: 25 }, (_, n) => singleCard(n + 1, 2020)), 'k1');
  assert.equal(openLabels(singlesShelf()).length, 25);
  const ai = /data-act="appleLoadMore" data-ai="(a\d+)"/.exec(singlesShelf())[1];
  withTimers(() => browseAct('appleLoadMore', elOf(ai)));
  assert.deepEqual(asked().at(-1), { view: 'artistSingles', detail: singlesRef('d50'), cursor: 'k1', refresh: false });
  answer([singleCard(26, 2019), singleCard(1, 2020)], null);
  assert.equal(openLabels(singlesShelf()).length, 26, 'the same single is not added twice');
  assert.doesNotMatch(singlesShelf(), /appleLoadMore/);
}));

test('a first page of singles that are all under Albums keeps Load more', () => singlesHost(({ show, answer }) => {
  show();
  answer([singleCard(1, 2019, '900')], 'k1');
  assert.deepEqual(openLabels(singlesShelf()), []);
  const ai = /data-act="appleLoadMore" data-ai="(a\d+)"/.exec(singlesShelf())[1];
  withTimers(() => browseAct('appleLoadMore', elOf(ai)));
  answer([singleCard(2, 2018)], null);
  assert.deepEqual(openLabels(singlesShelf()), ['Single 2']);
}));

test('no singles leave no shelf', () => singlesHost(({ show, answer }) => {
  show();
  answer([]);
  assert.equal(singlesShelf(), undefined);
  assert.match(view(), /<h2>Albums<\/h2>[^]*<h2>Fans also like<\/h2>/);
}));

test('singles that cannot be read say so and can be tried again, and the rest of the page stays', () => singlesHost(({ show, answer, refuse, asked }) => {
  show();
  refuse('unavailable');
  assert.match(singlesShelf() || '', /Couldn&#39;t load Singles and EPs|Couldn't load Singles and EPs/);
  assert.match(view(), /<h2>Albums<\/h2>/);
  const before = asked().length;
  withTimers(() => browseAct('browseRetry', elOf(/data-act="browseRetry" data-ai="(a\d+)"/.exec(singlesShelf())[1])));
  assert.equal(asked().length, before + 1);
  answer([singleCard(1, 2020)]);
  assert.deepEqual(openLabels(singlesShelf()), ['Single 1']);
}));

test('an artist with nothing but singles is not called empty', () => singlesHost(({ show, answer }) => {
  show({ songs: [], albums: [], latest: undefined, similar: [], years: [] });
  assert.doesNotMatch(view(), /has no songs or albums/);
  answer([singleCard(1, 2020)]);
  assert.deepEqual(openLabels(singlesShelf()), ['Single 1']);
}));

test('an older host that names no singles is asked for none', () => singlesHost(({ show, asked }) => {
  show({ singles: undefined });
  assert.deepEqual(asked(), []);
  assert.equal(singlesShelf(), undefined);
}));

test('artists named before the page holds the song, or before it knows Apple is on, still link when it arrives', () => {
  reset();
  trackArtists([{ id: '8801', artist: '5765', artists: [{ id: '5765', name: 'The Band' }] }]);
  snapshot(entry(1, '8801'));
  assert.equal(firstArtist('8801'), '5765');
  assert.match(artistLinkHtml(songOf('8801')), /data-act="go"[^>]*>The Band</);
});

test('a queued song gets its artist link when the names arrive after its row is drawn', () => {
  status('connected');
  snapshot(entry(4, 'late1'), [entry(5, 'late2')]);
  onPlayerChange();
  const link = /<div class="uprow[^]*data-route="appleArtist" data-id="6001">/;
  assert.doesNotMatch(env.el('#np').innerHTML, link);
  trackArtists([{ id: 'late2', artist: '6001', artists: [{ id: '6001', name: 'The Band' }] }]);
  assert.match(env.el('#np').innerHTML, link);
});

test('the full screen queue redraws too when a queued song gets its artist after its row is drawn', async () => {
  const fs = await import('../../ui/js/player/fullscreen.js');
  status('connected');
  snapshot(entry(4, 'late3'), [entry(5, 'late4')]);
  // The page stub has no full screen parts, so hand the view a queue part to draw into.
  const list = { innerHTML: '', hidden: true, scrollTop: 0, querySelector: () => null, querySelectorAll: () => [], contains: () => false, getAnimations: () => [] };
  env.el('#fs').querySelector = sel => sel === '[data-fs="queue"]' ? list : null;
  assert.equal(fs.openFullscreen(), true);
  fs.toggleFsQueue(true);
  const queue = () => list.innerHTML;
  const link = /data-route="appleArtist" data-id="6002"/;
  assert.doesNotMatch(queue(), link);
  trackArtists([{ id: 'late4', artist: '6002', artists: [{ id: '6002', name: 'The Band' }] }]);
  assert.match(queue(), link);
  fs.closeFullscreen();
});

/* ---------- Appears on ---------- */
test('albums by others are read after the singles, name their own artist and leave out releases already listed', () => {
  const sent = [];
  let id = 9000;
  window.banana.appleBrowse = payload => { sent.push(payload); return ++id; };
  const answer = (view, items) => withTimers(() => onBridge({ op: 'appleBrowsePage', payload: { id, provider: 'appleMusic', generation: 1, view, detail: singlesRef('d50'), collection: { provider: 'appleMusic', key: view, revision: 1 }, items, next_cursor: null } }));
  const guest = (n, year, catalog) => ({ ...singleCard(n, year, catalog), title: 'Guest ' + n, subtitle: 'Other Band' });
  const shelf = () => /<section class="sec" aria-label="Appears on">([^]*?)<\/section>/.exec(view())?.[1];
  try {
    reset();
    onBridge({ op: 'appleBrowseState', payload: { provider: 'appleMusic', generation: 1, enabled: { albumTracks: true, artistSingles: true, artistAppearsOn: true } } });
    wide();
    const { request } = open('5765');
    withTimers(() => designed(request, { singles: singlesRef('d50'), appearsOn: singlesRef('d50') }));
    assert.deepEqual(sent.map(p => p.view), ['artistSingles'], 'the singles are asked for first');
    answer('artistSingles', [singleCard(1, 2020)]);
    assert.deepEqual(sent.map(p => p.view), ['artistSingles', 'artistAppearsOn']);
    assert.equal(shelf(), undefined, 'no shelf while it is on its way');
    answer('artistAppearsOn', [guest(1, 2019, '8001'), guest(2, 2024, '8002'), guest(3, 2022, '900'), guest(4, 2021, '7001')]);
    assert.deepEqual(openLabels(shelf()), ['Guest 2', 'Guest 1'], 'newest first, without what Albums or Singles already show');
    assert.match(shelf(), /<span class="s">Other Band · 2024<\/span>/);
  } finally { delete window.banana.appleBrowse; }
});
