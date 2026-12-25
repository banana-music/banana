import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  env, wire, browse, browseAct, homeShelves, isHeavyRotation, setRoute, back, renderView, APPLE_FRUIT,
  SERVICE_PATHS, W, BAD, read, view, browses, ALL, status, ref, track, row, card, plCard, shelf, page,
  failed, h3s, el, act, connect, REC, ESCAPED
} from './fixture.mjs';
import { store } from '../../../ui/js/state.js';

// ---------- the wire ----------

test('the browse payload is exact and refuses shapes the host would refuse', () => {
  assert.deepEqual(wire.browsePayload('recommendations'), { view: 'recommendations', refresh: false });
  assert.deepEqual(wire.browsePayload('albumTracks', ref('album', 'd4'), null, true), { view: 'albumTracks', detail: ref('album', 'd4'), refresh: true });
  assert.deepEqual(wire.browsePayload('recent', null, 'k3'), { view: 'recent', cursor: 'k3', refresh: false });
  assert.deepEqual(wire.browsePayload('genres'), { view: 'genres', refresh: false });
  assert.deepEqual(wire.browsePayload('charts'), { view: 'charts', refresh: false });
  assert.deepEqual(wire.browsePayload('charts', ref('genre', 'g1'), null, true), { view: 'charts', detail: ref('genre', 'g1'), refresh: true });
  assert.equal(wire.browsePayload('charts', ref('album', 'a1')), null, 'a chart detail must be a catalog genre reference');
  assert.equal(wire.browsePayload('genres', ref('genre', 'g1')), null, 'genres are a plain page');
  assert.equal(wire.cleanRef(ref('genre', 'g1')).kind, 'genre');
  assert.deepEqual(Object.keys(wire.browsePayload('playlistTracks', { ...ref('playlist', 'd7', 'library'), url: 'x' }, 'k1')), ['view', 'detail', 'cursor', 'refresh']);
  assert.deepEqual(wire.browsePayload('playlistTracks', { ...ref('playlist', 'd7', 'library'), url: 'x' }).detail, ref('playlist', 'd7', 'library'), 'extra fields never travel back');
  for (const bad of [
    ['nowPlaying'], ['playlistTracks'], ['recent', ref('album', 'd1')], ['recent', null, 'k1', true], ['recent', null, 'https://x/y'],
    ['albumTracks', ref('album', 'd 1')], ['albumTracks', ref('song', 'd1')], ['albumTracks', { ...ref('album', 'd1'), namespace: 'local' }],
    ['recent', null, 'x'.repeat(65)], ['albumTracks', { ...ref('album', 'd1'), provider: 'fixture' }]
  ]) assert.equal(wire.browsePayload(...bad), null, JSON.stringify(bad));
});

test('browse messages are kept only in their exact shape, bounded, with hostile text left as text', () => {
  assert.equal(wire.cleanBrowseState({ provider: 'appleMusic', generation: -1, enabled: ALL }), null);
  assert.equal(wire.cleanBrowseState({ provider: 'fixture', generation: 1, enabled: ALL }), null);
  assert.deepEqual(wire.cleanBrowseState({ provider: 'appleMusic', generation: 2, enabled: { recent: true, recommendations: 'yes', extra: true } }).enabled, { recommendations: false, recent: true, librarySongs: false, libraryAlbums: false, libraryArtists: false, favorites: false, libraryPlaylists: false, playlistTracks: false, albumTracks: false, artistAlbums: false, artistSingles: false, artistAppearsOn: false, search: false, genres: false, charts: false });
  const base = { id: 3, provider: 'appleMusic', generation: 2, view: 'recent', collection: { provider: 'appleMusic', key: 'c1', revision: 0 } };
  const p = wire.cleanBrowsePage({ ...base, items: [
    row(1), row(2, { availability: 'bogus' }), { ...row(3), track: { ...track(3), identity: { local: 'l.' + '0'.repeat(32) } } },
    { ...row(4), track: track(4, { identity: { libraryUpload: 'i.4' } }) }, { ...row(5), occurrenceKey: 'a b' },
    card('d1', BAD), card('d2', '   '), { ...card('d3'), reference: { ...ref('album', 'd3'), id: 'https://evil.test/' } },
    shelf('s1', BAD, [row(6), shelf('s2', 'nested', []), card('d4')]), { kind: 'video' }, null
  ], next_cursor: 'k 9' });
  assert.deepEqual(p.items.map(i => i.kind), ['song', 'song', 'card', 'shelf']);
  assert.equal(p.items[1].availability, 'uploadOnly', 'an upload is never playable, whatever the row says');
  assert.equal(p.items[2].title, BAD, 'text stays as text; it is escaped when drawn');
  assert.deepEqual(p.items[3].items.map(i => i.kind), ['song', 'card'], 'a shelf never nests a shelf');
  assert.equal(p.cursor, null, 'a malformed cursor is no verified next page');
  const many = wire.cleanBrowsePage({ ...base, items: Array.from({ length: 40 }, (_, n) => row(n)), next_cursor: 'k9' });
  assert.equal(many.items.length, wire.MAX_BROWSE_ROWS);
  assert.equal(many.cursor, 'k9');
  const longShelf = wire.cleanBrowseItems([shelf('s', 'Long', Array.from({ length: 20 }, (_, n) => card('z' + n)))]);
  assert.equal(longShelf[0].items.length, wire.MAX_SHELF_ITEMS);
  assert.equal(wire.cleanBrowsePage({ ...base, provider: 'fixture', items: [] }), null);
  assert.equal(wire.cleanBrowsePage({ ...base, detail: ref('album', 'bad id'), items: [] }), null);
  assert.equal(wire.cleanBrowsePage({ ...base, collection: { provider: 'appleMusic', key: '', revision: 0 }, items: [] }), null);
  assert.equal(wire.cleanBrowseFailed({ ...base, code: 'somethingNew' }).code, 'unavailable');
  assert.equal(wire.cleanBrowseFailed({ ...base, code: 'offline' }).code, 'offline');
  assert.equal(wire.cleanBrowseFailed({ ...base, id: -1, code: 'offline' }), null);
});

// ---------- before a confirmed connection ----------

test('without Apple Music, Home is the local page and nothing is asked', () => {
  setRoute({ name: 'home' });
  env.take();
  renderView({ keepFocus: true });
  assert.doesNotMatch(view(), /Apple Music|data-act="apple|class="src"/);
  assert.match(view(), /<h2>Jump back in<\/h2>/, 'local headings unchanged');
  assert.deepEqual(browses(), []);
});

test('signed out again, Home shows local music first, then Apple Music under its own logo', () => {
  setRoute({ name: 'home' });
  store.appleUsed = true;
  status('signedOut');
  renderView({ keepFocus: true });
  const html = view();
  // Local music comes first: the featured playlist, then the connect line on the first screen, then the local shelves.
  assert.ok(html.indexOf('<div class="hero">') >= 0 && html.indexOf('<div class="hero">') < html.indexOf(W.connect), 'local music comes first');
  assert.ok(html.indexOf(W.connect) < html.indexOf('Jump back in'), 'the line is not left below every shelf');
  assert.equal((html.match(/Connect Apple Music to see/g) || []).length, 1);
  assert.match(html, /<\/div><\/section><section class="sec svcsrc applesrc" aria-labelledby="src-apple"><div class="srchead"><h2 id="src-apple" class="svclock applelock" aria-label="Apple Music"><svg class="svcmark applemark" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">[^]*?<\/svg><span class="svcword amword" aria-hidden="true">music<\/span><\/h2><\/div>/, 'right after the featured playlist section');
  assert.match(html, /<p>Connect Apple Music to see your recommendations and library\.<\/p><button class="btn ghost" data-act="appleSettings"[^>]*>Open Settings<\/button>/);
  assert.deepEqual(browses(), [], 'no Apple data is asked for before the account is confirmed');
  // Connected but no browse state yet: no section, no request, no private data.
  status('connected');
  renderView({ keepFocus: true });
  assert.doesNotMatch(view(), /class="src"|Connect Apple Music/);
  assert.deepEqual(browses(), []);
});

// ---------- loading and shelves ----------

test('a confirmed account puts Apple Music first, asks each feed once and shows static placeholders', () => {
  connect();
  const sent = browses();
  // The sidebar lists the account's library playlists, so that read goes out with the confirmed account, once.
  assert.deepEqual(sent, [{ view: 'libraryPlaylists', refresh: false }, { view: 'recommendations', refresh: false }, { view: 'recent', refresh: false }]);
  renderView({ keepFocus: true });
  assert.equal(browses().length, 3, 'a redraw never asks again');
  const html = view();
  assert.match(html, /^<h1 class="sr">Home<\/h1><div class="homebar">[^]*?<\/div><section class="src svcsrc applesrc" aria-labelledby="src-apple" aria-busy="true"><div class="srchead"><h2 id="src-apple" class="svclock applelock" aria-label="Apple Music"><svg class="svcmark applemark" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">[^]*?<\/svg><span class="svcword amword" aria-hidden="true">music<\/span><\/h2><\/div>/);
  assert.ok(html.indexOf('src-apple') < html.indexOf('src-local'), 'Apple Music before On this PC');
  assert.equal((html.match(/class="card pick skel"/g) || []).length, 5, 'five tall placeholders for Top picks');
  assert.equal((html.match(/class="card skel"/g) || []).length, 6, 'six square ones for Recently played');
  assert.match(html, /<div class="shelf" data-cols="5" aria-hidden="true">/);
  assert.match(html, /<div class="shelf" data-cols="6" aria-hidden="true">/);
  assert.equal(env.el('#announce').textContent, W.loading, 'loading is said once');
  env.el('#announce').textContent = 'other';
  renderView({ keepFocus: true });
  assert.equal(env.el('#announce').textContent, 'other', 'and not again on a redraw');
  // Local sections stay, under On this PC, one level down.
  assert.match(html, /<h2 id="src-local">On this PC<\/h2>/);
  for (const h of ['Jump back in', 'Recently added', 'Artists you play most', 'Your playlists']) assert.match(html, new RegExp('<h3>' + h + '</h3>'), h);
  assert.match(html, /<div class="hero"><div class="copy"><div class="eyebrow">Your playlist<\/div><h3>/);
  assert.equal((html.match(/<h1\b/g) || []).length, 1, 'one page heading');
});

test('Home uses one monochrome Apple Music lockup and subordinate shelf headings with space instead of a second divider', () => {
  const css = read('ui/styles/home.css'), tokens = read('ui/styles/tokens.css');
  assert.match(tokens, /--apple-ink:#F6F2EA/);
  assert.match(tokens, /:root\.light\{[\s\S]*?--apple-ink:#171513/);
  assert.match(css, /\.svcsrc \.srchead\{padding-top:20px;margin-bottom:24px\}/);
  assert.match(css, /\.srchead h2\.svclock\{display:flex;align-items:center;gap:6px;font-size:26px;line-height:1;font-weight:600;color:var\(--apple-ink\)/);
  assert.match(css, /\.svclock \.svcmark\{display:block;flex:none;width:24px;height:24px\}/);
  assert.match(css, /\.svclock \.svcword\{font-family:var\(--ui\);font-size:26px;line-height:1;font-weight:600\}/);
  assert.match(css, /\.svcsrc \.sechead h3\{font-size:18px;font-weight:600;color:var\(--text2\)\}/);
  assert.doesNotMatch(css.slice(css.indexOf('.srchead h2.svclock'), css.indexOf('.hero h3')), /gradient|background/);
  assert.match(css, /\.svcsrc \.srchead\+\.amsg\{margin-top:0\}/);
  // Connected Home: one accessible name for the lockup, its mark and word are decorative, and every shelf H3 gets the smaller treatment.
  const { rec, recent } = connect();
  page(rec, 'recommendations', REC());
  page(recent, 'recent', [row(1)]);
  const html = view();
  const head = /<div class="srchead">(.*?)<\/div>/.exec(html);
  assert.ok(head);
  assert.equal((head[1].match(/<h2\b/g) || []).length, 1, 'one section heading');
  assert.match(head[1], /<h2 id="src-apple" class="svclock applelock" aria-label="Apple Music"><svg class="svcmark applemark"[^>]*aria-hidden="true">/);
  assert.ok(head[1].includes(APPLE_FRUIT), 'the lockup uses the bare Apple fruit logo');
  assert.equal(head[1].includes(SERVICE_PATHS.apple), false, 'not the rounded Apple Music note tile');
  assert.match(head[1], /<span class="svcword amword" aria-hidden="true">music<\/span><\/h2>/);
  assert.doesNotMatch(head[1], />Apple Music</, 'the plain provider heading is replaced by the lockup');
  assert.match(html, /<section class="sec" aria-labelledby="ash\d+"><div class="sechead"><h3 id="ash\d+">Top picks for you<\/h3>/);
  assert.match(html, /<div class="srchead"><h2 id="src-local">On this PC<\/h2><\/div>/, 'local sections keep their own heading');
});

test('each feed shows as soon as it arrives; shelves follow the plan order and Apple titles', () => {
  const { rec, recent } = connect();
  page(recent, 'recent', [row(1), card('a9', 'Recent album'), row(2)]);
  let html = view();
  assert.deepEqual(h3s(html), ['Recently played']);
  assert.match(html, /<h3 id="ashkrecommendations">Top picks for you<\/h3>/, 'the other feed still holds its place');
  page(rec, 'recommendations', REC());
  html = view();
  // Top picks is the first group with supported items; the empty first group is skipped. Heavy Rotation comes from Apple;
  // every other named group follows (up to HOME_MORE_SHELVES), and the untitled and the empty ones are skipped.
  assert.deepEqual(h3s(html), ['Top picks for you', 'Recently played', 'Heavy Rotation', 'Chill', 'Rock', 'Third extra']);
  assert.doesNotMatch(html, /Nothing usable|class="card skel"/);
  assert.doesNotMatch(html, /aria-busy/);
  const shelves = homeShelves();
  assert.deepEqual(shelves[2].items.map(i => i.ref.id), ['a1', 'h1'], 'Heavy rotation keeps Apple\'s items');
  assert.deepEqual(shelves[3].items.map(i => i.ref.id), ['x1'], 'an item already shown above is left out');
  assert.deepEqual(shelves[4].items.map(i => i.ref.id), ['r1']);
  assert.deepEqual(shelves[5].items.map(i => i.ref.id), ['t1'], 'a third group is no longer dropped');
  // Top picks keeps Apple's order and its first six items.
  assert.deepEqual(shelves[0].items.slice(0, 6).map(i => i.kind === 'song' ? i.track.title : i.ref.id), ['a1', 'p1', 'Song 1', 'a2', 'a3', 'a4']);
  assert.match(html, /<button class="linkbtn" data-act="appleSeeAll" data-ai="a\d+" data-fk="see:catalog.shelf.g1" aria-label="See all Top picks for you">See all<\/button>/);
  assert.doesNotMatch(html, /aria-label="See all Heavy Rotation"/, 'no See all without more items or a next page');
});

test('localized history is never a second shelf or Top picks, even if recommendations arrive first', () => {
  const { rec, recent } = connect();
  const album = id => card(id, 'My Beautiful Dark Twisted Fantasy', { subtitle: 'Kanye West' });
  page(rec, 'recommendations', [
    shelf('history', 'Reproduções recentes', [album('d1'), album('d2'), plCard('p1', 'Rock'), card('onlyHere')]),
    shelf('top', 'Made for you', [card('a'), card('a')]),
    shelf('history2', ' Recently   Played ', [card('older')]),
    shelf('hr', 'Heavy Rotation', [card('h'), card('h')]),
    shelf('mix', 'Chill', [album('d3'), plCard('p2', 'rock'), card('b'), card('b')]),
    shelf('other', 'Jazz', [card('j')])
  ]);
  assert.doesNotMatch(view(), /Reproduções recentes|onlyHere|older/);
  page(recent, 'recent', [album('d4'), album('d5'), plCard('p3', 'Rock')]);
  assert.deepEqual(h3s(view()), ['Top picks for you', 'Recently played', 'Heavy Rotation', 'Chill', 'Jazz']);
  assert.deepEqual(homeShelves().map(s => s.items.map(i => i.ref.id)), [['a'], ['d4', 'p3'], ['h'], ['b'], ['j']]);
  assert.equal(browse.colOf('recent').items.length, 3, 'the full history keeps both editions');
  act('appleSeeAll', 'See all recently played');
  assert.equal((view().match(/aria-label="Open My Beautiful Dark Twisted Fantasy"/g) || []).length, 2);
  back();
  env.take();
  act('appleOpen', 'Open My Beautiful Dark Twisted Fantasy');
  assert.deepEqual(browses().find(x => x.view === 'albumTracks').detail, ref('album', 'd4'));
  back();
});

test('history fallback uses the English label and keeps the original recommendation owner for See all', () => {
  const { rec, recent } = connect();
  page(recent, 'recent', []);
  page(rec, 'recommendations', [shelf('g9', 'Reproduções recentes', Array.from({length: 7}, (_, i) => card('a' + i)))]);
  assert.deepEqual(h3s(view()), ['Recently played']);
  assert.equal(homeShelves()[0].see.owner.shelfTitle, 'Reproduções recentes');
  env.take();
  act('appleSeeAll', 'See all Recently played');
  assert.deepEqual(browses(), [{view: 'recommendations', detail: ref('shelf', 'g9'), refresh: false}]);
  back();
});

test('playlist catalog IDs survive changed handles without merging same-named mixes', () => {
  const { rec, recent } = connect();
  const mix = (id, catalogId) => ({...plCard(id, 'Twin mix'), reference: ref('playlist', id), catalogId});
  page(recent, 'recent', [mix('d1', 'pl.a'), mix('d2', 'pl.b'), mix('d3', 'pl.a')]);
  page(rec, 'recommendations', [shelf('g1', 'Top', [card('x')]), shelf('g2', 'Mixes', [mix('d4', 'pl.b'), mix('d5', 'pl.c')])]);
  assert.deepEqual(homeShelves().slice(1).map(s => s.items.map(i => i.ref.id)), [['d1', 'd2'], ['d5']]);
});

test('Home matches complete labels, retaining distinct artists, kinds and editorial titles', () => {
  const { rec, recent } = connect();
  page(recent, 'recent', [card('a', 'Rock', {subtitle: 'Made for you'}), card('b', 'Rock', {subtitle: 'Another artist'}), plCard('p', 'Rock')]);
  page(rec, 'recommendations', [shelf('g1', 'Top', [card('x')]), shelf('g2', 'Recently played by friends', [card('y')])]);
  assert.deepEqual(homeShelves()[1].items.map(i => i.ref.id), ['a', 'b', 'p']);
  assert.deepEqual(h3s(view()), ['Top picks for you', 'Recently played', 'Recently played by friends']);
});

test('a Heavy Rotation group that is Top picks shows once; genres only come from Apple group names', () => {
  const { rec, recent } = connect();
  page(recent, 'recent', []);
  page(rec, 'recommendations', [shelf('g1', 'Heavy Rotation', [card('a1')]), shelf('g2', 'Jazz', [card('j1')]), shelf('g3', 'Heavy rotation', [card('h2')])]);
  const titles = h3s(view());
  assert.deepEqual(titles, ['Top picks for you', 'Heavy rotation', 'Jazz']);
  assert.equal(isHeavyRotation({ title: ' heavy ROTATION ' }), true);
  // No Apple shelf title is made up: every Apple shelf heading is one Apple sent, or one of the fixed feed names.
  for (const t of titles) assert.ok([W.topPicks, W.recent, 'Heavy rotation', 'Jazz'].includes(t), t);
  assert.doesNotMatch(view().split('aria-labelledby="src-local"')[0], /Genre|Pop|Rock/, 'Apple shelves do not invent genre rows from playlist names');
});

test('empty shelves are left out, and an account with nothing at all says so once', () => {
  const { rec, recent } = connect();
  page(recent, 'recent', []);
  page(rec, 'recommendations', [shelf('g1', 'Empty', [])]);
  const html = view();
  assert.deepEqual(h3s(html), []);
  assert.equal((html.match(/No Apple Music recommendations yet\./g) || []).length, 1);
  assert.match(html, /<h2 id="src-local">On this PC<\/h2>/, 'local music stays');
});

test('a failed feed keeps the other shelves and offers Retry for that feed only', () => {
  const { rec, recent } = connect();
  page(recent, 'recent', [row(1), row(2)]);
  failed(rec, 'recommendations', 'busy');
  let html = view();
  assert.deepEqual(h3s(html), ['Recently played']);
  assert.match(html, /<section class="sec" aria-labelledby="ashfrecommendations"><div class="sechead"><h3 id="ashfrecommendations">Top picks for you<\/h3><\/div><div class="amsg"><p role="status">Couldn&#39;t load this shelf\. Apple Music is busy\. Try again in a moment\.<\/p><button class="btn ghost" data-act="browseRetry" data-ai="a\d+" data-fk="retry:recommendations">Retry<\/button><\/div><\/section>/, 'a busy helper says so after the scoped line');
  assert.ok(html.indexOf('ashfrecommendations') < html.indexOf('>Recently played<'), 'the failed feed keeps its place');
  env.take();
  const ai = /data-act="browseRetry" data-ai="(a\d+)"/.exec(html)[1];
  browseAct('browseRetry', el(ai));
  assert.deepEqual(browses(), [{ view: 'recommendations', refresh: false }], 'only the failed feed is asked again');
  html = view();
  assert.match(html, /<h3 id="ashkrecommendations">Top picks for you<\/h3>/);
  assert.deepEqual(h3s(html), ['Recently played'], 'the loaded shelf stays while the retry runs');
  // A timeout is a failure too.
  const timers = [];
  const real = globalThis.setTimeout;
  globalThis.setTimeout = (f, ms) => { timers.push([f, ms]); return timers.length; };
  try { connect(); } finally { globalThis.setTimeout = real; }
  // The sidebar's library playlists read first, then the two feeds.
  assert.deepEqual(timers.map(t => t[1]), [browse.BROWSE_TIMEOUT_MS, browse.BROWSE_TIMEOUT_MS, browse.BROWSE_TIMEOUT_MS]);
  timers[1][0]();
  assert.match(view(), /Couldn&#39;t load this shelf\./);
});

test('offline says so once with Retry for both feeds; an expired sign in goes to Settings too', () => {
  let { rec, recent } = connect();
  failed(rec, 'recommendations', 'offline');
  failed(recent, 'recent', 'offline');
  let html = view();
  assert.equal((html.match(/You&#39;re offline\. Apple Music playback needs a connection\./g) || []).length, 1);
  assert.match(html, /data-fk="retry:recommendations\+recent">Retry/);
  env.take();
  browseAct('browseRetry', el(/data-act="browseRetry" data-ai="(a\d+)"/.exec(html)[1]));
  assert.deepEqual(browses().map(b => b.view), ['recommendations', 'recent']);
  ({ rec, recent } = connect());
  failed(rec, 'recommendations', 'expired');
  failed(recent, 'recent', 'expired');
  html = view();
  assert.match(html, /<p role="status">Reconnect Apple Music in Settings\.<\/p><button class="btn ghost" data-act="appleSettings" data-fk="set">Open Settings<\/button>/);
  assert.equal(html.match(/data-act="browseRetry"/g).length, 1, 'one Retry for both feeds');
});

test('a personal mix shows the first sentence of Apple\'s own text, all of it on hover; other cards keep the usual line', () => {
  const mix = (id, line) => ({ kind: 'card', reference: ref('playlist', id), title: 'Mix ' + id, subtitle: 'Apple Music', trackCount: null, mixLine: line });
  const { rec } = connect();
  page(rec, 'recommendations', [shelf('m', 'Playlists Made for You', [mix('a', BAD), mix('b', 'Second artist list'), card('d9')])]);
  const html = view();
  assert.ok(html.includes('<span class="s mixline" title="' + ESCAPED + '">' + ESCAPED + '</span>'), 'Apple\'s text is escaped, also in the hover text');
  assert.ok(html.includes('<span class="s mixline" title="Second artist list">Second artist list</span>'));
  assert.equal(html.split('<span class="s mixline"').length, 3, 'a card without a description has no hover text');
  const whole = 'Your must-hear songs. Updated every week for you.';
  page(connect().rec, 'recommendations', [shelf('m', 'Made for You', [mix('a', whole)])]);
  assert.ok(view().includes('title="' + whole + '">Your must-hear songs.<span class="sr"> Updated every week for you.</span></span>'), 'it ends after a sentence, and the rest is still read out');
  const kept = wire.cleanBrowseItems([{ ...mix('x', 'y'), reference: ref('album', 'x') }, mix('z', '   ')]);
  assert.ok(kept.every(c => c.mixLine === undefined), 'catalog playlists only, never blank');
});

test('a tall Top picks mix carries the same first sentence, with all of it as the card\'s hover text', () => {
  const whole = 'Your must-hear songs. Updated every week for you.';
  page(connect().rec, 'recommendations', [shelf('tp', 'Top Picks for You', [{ kind: 'card', reference: ref('playlist', 'm'), title: 'Essentials', subtitle: 'Apple Music', trackCount: null, mixLine: whole }])]);
  const html = view();
  assert.ok(html.includes('<button class="open" title="' + whole + '" data-act="appleOpen"'), 'the words let the pointer through to the card');
  assert.match(html, /<span class="pickinfo"><span class="t mixname">Essentials<\/span><span class="s mixline" title="[^"]+">Your must-hear songs\.<span class="sr">/);
});
