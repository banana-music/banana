import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  env, onBridge, S, Lib, song, wire, browse, AB, browseAct, go, back, renderView, viewHome, view,
  lastId, GEN, advanceGeneration, status, bstate, ref, row, card, plCard, shelf, page, failed, escRe,
  act, connect, ART, onArtError, syncDemand, RELEASE_MS
} from './fixture.mjs';

// ---------- covers ----------

const ART1 = '/art/0123456789abcdef0123456789abcdef.jpg', ART2 = '/art/fedcba9876543210fedcba9876543210.png';
/* One token per item, the same each time it is named. */
const tokens = new Map();
const tokenOf = item => { if (!tokens.has(item)) tokens.set(item, (tokens.size + 1).toString(16).padStart(32, '0')); return tokens.get(item); };
const bart = (pageId, artKey, resourceId, art = ART1, { generation = GEN, collection = { provider: 'appleMusic', key: 'k' + pageId, revision: 0 } } = {}) => onBridge({ op: 'appleArtPage', payload: { generation: 7, page: { kind: 'browse', generation, collection }, items: [{ slot: { kind: 'item', key: artKey, id: resourceId }, art: { token: tokenOf([pageId, artKey, resourceId].join(' ')), revision: 1, state: 'ready', artUrl: art } }] } });
const imgs = html => [...html.matchAll(/<img alt="" src="([^"]*)" data-tint-src>/g)].map(m => m[1]);

test('the page cover message names a page of this provider and its items by typed key only', () => {
  const ok = { generation: 7, page: { kind: 'browse', generation: 3, collection: { provider: 'appleMusic', key: 'c7', revision: 2 } }, items: [{ slot: { kind: 'item', key: 'b1e-4', id: 'w3-1e-4' }, art: { token: 'a'.repeat(32), revision: 1, state: 'registered' } }] };
  assert.equal(wire.WIRE.out.artPage, 'appleArtPage');
  assert.deepEqual(wire.cleanArtPage(ok), { generation: 7, page: { kind: 'browse', generation: 3, collection: { key: 'c7', revision: 2 } }, items: [{ slot: { key: 'b1e-4', id: 'w3-1e-4' }, art: { token: 'a'.repeat(32), revision: 1, state: 'registered', path: undefined, retryMs: 0 } }] });
  for (const bad of [{ generation: -1 }, { collection: { provider: 'appleMusic', key: 'c7' } }, { collection: { provider: 'other', key: 'c7', revision: 2 } }, { collection: null }, { kind: 'search' }]) assert.equal(wire.cleanArtPage({ ...ok, page: { ...ok.page, ...bad } }), null, JSON.stringify(bad));
  for (const bad of [{ key: 'a/b' }, { key: '' }, { key: 'k'.repeat(65) }, { id: '../x' }, { kind: 'picture' }]) assert.deepEqual(wire.cleanArtPage({ ...ok, items: [{ ...ok.items[0], slot: { ...ok.items[0].slot, ...bad } }] }).items, [], JSON.stringify(bad));
  // Items keep artKey only in the handle form; anything else is dropped and the item stays.
  const items = wire.cleanBrowseItems([row(1, { artKey: 'b1-0' }), row(2, { artKey: '/art/x.jpg' }), card('z1', 'Z', { artKey: 'b1-2' }), card('z2', 'Y', { artKey: 'https://x' })]);
  assert.deepEqual(items.map(it => it.artKey), ['b1-0', undefined, 'b1-2', undefined]);
});

test('Home cards and rows draw the local cover the host sends for their key, and only that', () => {
  const { rec, recent } = connect();
  page(rec, 'recommendations', [shelf('g1', 'Made for you', [card('ca1', 'Covered', { artKey: 'b1-0' }), card('ca2', 'Plain'), row(901, { artKey: 'b1-2' })])]);
  page(recent, 'recent', [card('ca3', 'Recent one', { artKey: 'b2-0' })]);
  assert.deepEqual(imgs(viewHome()), [], 'placeholders until a cover arrives');
  bart(rec, 'b1-0', 'ca1');
  let html = viewHome();
  assert.deepEqual(imgs(html), [ART1]);
  assert.match(html, new RegExp('aria-label="Open Covered"><span class="pickart"><span class="art "(?: data-art="[0-9a-f]{32}")?><img alt="" src="' + escRe(ART1) + '"'));
  // Stale or mismatched covers change nothing: another generation, collection, revision, resource or key, or a remote path.
  bart(recent, 'b2-0', 'ca3', ART2, { generation: GEN + 1 });
  bart(rec, 'b2-0', 'ca3', ART2);
  bart(recent, 'b2-0', 'ca3', ART2, { collection: { provider: 'appleMusic', key: 'k' + recent, revision: 1 } });
  bart(recent, 'b2-0', 'ca9', ART2);
  bart(recent, 'b2-1', 'ca3', ART2);
  bart(recent, 'b2-0', 'ca3', 'https://is1-ssl.mzstatic.com/a.jpg');
  assert.deepEqual(imgs(viewHome()), [ART1]);
  // A song card's cover becomes its page song's thumbnail, so the player bar and Now playing can draw it too.
  bart(rec, 'b1-2', 'w1-1-901', ART2);
  const sid = [...Lib.byIdent.entries()].find(([k]) => k.includes('c901'))[1];
  assert.equal(song(sid).thumb, ART2);
  assert.equal(song(sid).art, ART2);
  html = viewHome();
  assert.deepEqual(imgs(html).sort(), [ART1, ART2].sort());
  assert.doesNotMatch(html, /<img[^>]*src="(?!\/art\/[0-9a-f]{32}\.(?:jpg|png)")/, 'no image other than a local art path');
});

test('an album page shows its card cover in the header and its rows get their own covers', () => {
  const { rec } = connect();
  const hiAsks = () => env.calls.filter(c => c[0] === 'appleHiResArt').map(c => c[1]);
  const asked0 = hiAsks().length;
  page(rec, 'recommendations', [shelf('g1', 'Mix', [card('hd1', 'Header album', { artKey: 'b3-0' }), card('hd2', 'No cover album')])]);
  bart(rec, 'b3-0', 'hd1');
  const cardSvg = /aria-label="Open No cover album"><span class="pickart"><span class="art ">(<svg[^]*?<\/svg>)/.exec(viewHome())[1];
  assert.equal(hiAsks().length, asked0, 'Home cards never ask for a large cover');
  act('appleOpen', 'Open Header album');
  const id = lastId('albumTracks');
  page(id, 'albumTracks', [row(911, { position: 0, artKey: 'b4-0' }), row(912, { position: 1 })], { detail: ref('album', 'hd1') });
  let html = view();
  assert.match(html, new RegExp('^<div class="colhead"><span class="art cover" data-big="' + escRe(ART1) + '"(?: data-art="[0-9a-f]{32}")?><img alt="" src="' + escRe(ART1) + '" data-tint-src></span><div class="info"><div class="kind">Album</div><h1>Header album</h1>'));
  assert.equal(imgs(html).length, 1, 'rows wait for their own covers');
  bart(id, 'b4-0', 'w1-1-911', ART2);
  renderView({ keepFocus: true });
  assert.deepEqual(imgs(view()), [ART1, ART2]);
  // The header asks once for its own cover's large form; the row covers never ask.
  assert.deepEqual(hiAsks().slice(asked0), [{ art_url: ART1 }]);
  // A card without a cover keeps the same placeholder in the header as on its card.
  back();
  act('appleOpen', 'Open No cover album');
  assert.ok(view().includes('<span class="art cover">' + cardSvg + '</span>'));
  back();
});

test('Library playlist tiles and album cards draw the cover their item got, and the placeholder without one', async () => {
  const { applePlaylistCard, appleCard } = await import('../../../ui/js/views/appleBrowse.js');
  const [pl, al] = wire.cleanBrowseItems([{ ...plCard('lp1', 'Road trip'), artKey: 'b7-0' }, card('la1', 'Live album', { artKey: 'b7-1' })]);
  assert.deepEqual(imgs(applePlaylistCard(pl, null, 'i0') + appleCard(al, null, 'i1')), []);
  pl.art = ART1; al.art = ART2;
  assert.deepEqual(imgs(applePlaylistCard(pl, null, 'i0') + appleCard(al, null, 'i1')), [ART1, ART2]);
});

test('a Library section redraws on its own when its covers arrive', async () => {
  const { libRoute } = await import('../../../ui/js/logic/appleLibrary.js');
  connect();
  go(libRoute('apple', 'playlists'));
  const id = lastId('libraryPlaylists');
  assert.ok(id, 'the playlists section was asked');
  page(id, 'libraryPlaylists', [{ ...plCard('lr1', 'Road trip'), artKey: 'b8-0' }, plCard('lr2', 'No art')]);
  assert.deepEqual(imgs(view()), []);
  bart(id, 'b8-0', 'lr1');
  await new Promise(r => setTimeout(r, browse.BROWSE_COUNT_REPAINT_MS + 50));
  assert.deepEqual(imgs(view()), [ART1], 'the Library page drew the cover without any other redraw');
  back();
});

test('a sidebar playlist that could not be opened keeps its cover, and Try again opens it', () => {
  connect();
  const list = lastId('libraryPlaylists');
  page(list, 'libraryPlaylists', [{ ...plCard('sb1', 'Road trip'), artKey: 'b9-0' }]);
  bart(list, 'b9-0', 'sb1');
  browseAct('appleSidebarOpen', { dataset: { id: 'apple:library.playlist.sb1' } });
  const detail = ref('playlist', 'sb1', 'library');
  assert.deepEqual(imgs(view()), [ART1]);
  failed(lastId('playlistTracks'), 'playlistTracks', 'notFound', { detail });
  // The list it came from now names another playlist of the same name, and that one is not opened in its place.
  page(lastId('libraryPlaylists'), 'libraryPlaylists', [plCard('sb2', 'Road trip')]);
  const html = view();
  assert.match(html, /Couldn&#39;t open this from Apple Music\./);
  assert.match(html, /<h1>Road trip<\/h1>/);
  assert.deepEqual(imgs(html), [ART1], 'the page keeps the cover of the row');
  const before = lastId('playlistTracks');
  browseAct('browseRetry', { dataset: { ai: /data-act="browseRetry" data-ai="(a\d+)"[^>]*>Try again</.exec(html)[1] } });
  const again = lastId('playlistTracks');
  assert.notEqual(again, before, 'one more read per press');
  page(again, 'playlistTracks', [row(960, { position: 0 })], { detail });
  assert.match(view(), /Song 960/);
  back();
});

test('a cover that fails to load draws the placeholder until the host sends that path again', async () => {
  const { markArtBroken, artBroken, artHtml } = await import('../../../ui/js/ui/art.js');
  const { rec } = connect();
  page(rec, 'recommendations', [shelf('g1', 'Mix', [card('bk1', 'Broken', { artKey: 'b5-0' })])]);
  bart(rec, 'b5-0', 'bk1', ART2);
  assert.deepEqual(imgs(viewHome()), [ART2]);
  // Let the first cover's redraw run, so the one below can only come from the second message.
  await new Promise(r => setTimeout(r, browse.BROWSE_COUNT_REPAINT_MS + 50));
  assert.equal(markArtBroken(ART2), true);
  assert.equal(markArtBroken(ART2), false, 'marked once');
  assert.equal(markArtBroken('https://x/a.jpg'), false, 'only local art paths');
  assert.deepEqual(imgs(viewHome()), [], 'a broken path is drawn as the placeholder, never a broken image');
  assert.match(artHtml({ cover: null, art: ART2 }), /<svg/);
  renderView({ keepFocus: true });
  assert.deepEqual(imgs(view()), [], 'the page on screen draws the placeholder');
  // The host sends the very same path again: the card already names it, yet the page still redraws on its own.
  bart(rec, 'b5-0', 'bk1', ART2);
  assert.equal(artBroken(ART2), false);
  await new Promise(r => setTimeout(r, browse.BROWSE_COUNT_REPAINT_MS + 50));
  assert.deepEqual(imgs(view()), [ART2]);
});

test('covers go with the account: after sign-out an old cover message changes nothing', () => {
  const { rec } = connect();
  page(rec, 'recommendations', [shelf('g1', 'Mix', [card('so1', 'Gone', { artKey: 'b6-0' })])]);
  status('signedOut');
  bart(rec, 'b6-0', 'so1');
  assert.equal(AB.cols.size, 0);
  assert.equal(AB.countTimer, 0);
  const { rec: rec2 } = connect();
  page(rec2, 'recommendations', [shelf('g1', 'Mix', [card('so1', 'Gone', { artKey: 'b6-0' })])]);
  bart(rec, 'b6-0', 'so1', ART1, { generation: GEN - 1 });
  assert.deepEqual(imgs(viewHome()), []);
});

// ---------- covers by token ----------

const hex = n => n.toString(16).padStart(32, '0');
const TOK = n => hex(5000 + n), PATH = n => '/art/' + hex(n) + '.jpg';
const named = (n, state = 'registered', path = PATH(n)) => ({ token: TOK(n), revision: 1, state, ...(state === 'ready' ? { artUrl: path } : {}) });
const artPage = (pageId, items, extra = {}) => onBridge({ op: 'appleArtPage', payload: { generation: 7, page: { kind: 'browse', generation: GEN, collection: { provider: 'appleMusic', key: 'k' + pageId, revision: 0 } }, items: items.map(([key, id, art]) => ({ slot: { kind: 'item', key, id }, art })), ...extra } });
const artStates = (...items) => onBridge({ op: 'appleArtState', payload: { generation: 7, items } });
const sentArt = op => env.calls.filter(c => c[0] === op).map(c => c[1]);
/* Lays the covers the view has drawn out in a column, 300 px each, in a window 600 px high. */
function laidOut(f) {
  const v = env.el('#view'), all = v.querySelectorAll, rect = v.getBoundingClientRect;
  let scrolled = 0;
  v.getBoundingClientRect = () => ({ top: 0, bottom: 600, left: 0, right: 1000, width: 1000 });
  v.querySelectorAll = sel => sel !== '.art[data-art]' ? [] : [...v.innerHTML.matchAll(/data-art="([0-9a-f]{32})"/g)].map((m, i) => ({ getAttribute: () => m[1], getBoundingClientRect: () => ({ top: i * 300 - scrolled, bottom: i * 300 + 290 - scrolled, left: 0, right: 290 }) }));
  try { return f(y => { scrolled = y; }); } finally { v.querySelectorAll = all; v.getBoundingClientRect = rect; }
}

test('a page asks only for the covers on screen, past the sixth of a shelf too, and draws each when it comes', () => {
  const { rec } = connect();
  const ids = Array.from({ length: 10 }, (_, i) => 'tk' + i);
  page(rec, 'recommendations', [shelf('g1', 'Mix', ids.map((id, i) => card(id, 'Card ' + i, { artKey: 'b1-' + i })))]);
  artPage(rec, ids.map((id, i) => ['b1-' + i, id, named(i)]));
  renderView({ keepFocus: true });
  assert.deepEqual(imgs(view()), [], 'a named cover is not downloaded by itself');
  env.take();
  laidOut(scroll => {
    syncDemand(0);
    const [ask] = sentArt('appleArtDemand');
    assert.equal(ask.generation, 7);
    assert.deepEqual(ask.add.map(w => [w.token, w.visibility]), [[TOK(0), 'visible'], [TOK(1), 'visible'], [TOK(2), 'near'], [TOK(3), 'near']]);
    syncDemand(1);
    assert.equal(sentArt('appleArtDemand').length, 1, 'asked once');
    // The last card of the shelf, which never got a cover before.
    scroll(9 * 300);
    syncDemand(10);
    const last = sentArt('appleArtDemand').at(-1);
    assert.equal(last.add.find(w => w.token === TOK(9)).visibility, 'visible');
    syncDemand(10 + RELEASE_MS);
    assert.ok(sentArt('appleArtDemand').at(-1).remove.includes(TOK(0)), 'released once it is gone for a moment');
  });
  artStates(named(9, 'ready'));
  assert.deepEqual(imgs(viewHome()), [PATH(9)]);
});

test('covers in view are asked for within a frame of being named, once for all the messages that name them', async t => {
  // A redraw that an earlier test left behind.
  await new Promise(r => setTimeout(r, 200));
  const { rec } = connect();
  page(rec, 'recommendations', [shelf('g1', 'Mix', ['nm0', 'nm1'].map((id, i) => card(id, 'Card ' + i, { artKey: 'b1-' + i })))]);
  env.take();
  t.mock.timers.enable({ apis: ['setTimeout'] });
  laidOut(() => {
    artPage(rec, [['b1-0', 'nm0', named(51)]]);
    artPage(rec, [['b1-1', 'nm1', named(52)]]);
    t.mock.timers.tick(20);
    assert.deepEqual(sentArt('appleArtDemand').map(m => m.add.map(w => [w.token, w.visibility])), [[[TOK(51), 'visible'], [TOK(52), 'visible']]]);
    t.mock.timers.tick(500);
    assert.equal(sentArt('appleArtDemand').length, 1, 'and not again');
  });
});

test('an item that gets another picture while it is on screen is asked for again under its new revision', () => {
  const { rec } = connect();
  page(rec, 'recommendations', [shelf('g1', 'Mix', [card('rv1', 'Renewed', { artKey: 'b1-0' })])]);
  artPage(rec, [['b1-0', 'rv1', named(41)]]);
  renderView({ keepFocus: true });
  env.take();
  laidOut(() => {
    syncDemand(0);
    artStates({ ...named(41), revision: 2 });
    syncDemand(1);
    syncDemand(2);
    assert.deepEqual(sentArt('appleArtDemand').map(m => m.add.map(w => w.revision)), [[1], [2]]);
  });
});

test('a lost page cover is reported once, falls back and comes back, also under the same list', () => {
  const { rec, recent } = connect();
  page(rec, 'recommendations', [shelf('g1', 'Mix', [card('ls1', 'Shared', { artKey: 'b1-0' })])]);
  page(recent, 'recent', [row(941, { artKey: 'b2-0' })]);
  artPage(rec, [['b1-0', 'ls1', named(21, 'ready', PATH(20))]]);
  artPage(recent, [['b2-0', 'w1-1-941', named(22, 'ready', PATH(20))]]);
  assert.deepEqual(imgs(viewHome()), [PATH(20), PATH(20)]);
  env.take();
  const broken = { tagName: 'IMG', getAttribute: () => PATH(20), classList: { contains: () => false }, closest: sel => sel === '.art' || sel.includes('#view') ? {} : null };
  onArtError({ target: broken });
  onArtError({ target: broken });
  assert.deepEqual(sentArt('appleArtMiss'), [{ generation: 7, token: TOK(21), revision: 1, art_url: PATH(20) }]);
  assert.deepEqual(env.calls.filter(c => c[0] === 'appleBrowse'), [], 'the list itself is not read again');
  assert.deepEqual(imgs(viewHome()), [], 'no broken picture anywhere');
  artStates(named(21, 'ready', PATH(29)), named(22, 'ready', PATH(29)));
  assert.deepEqual(imgs(viewHome()), [PATH(29), PATH(29)]);
});

test('covers of a page the page no longer holds, or of another account, change nothing', () => {
  const { rec } = connect();
  page(rec, 'recommendations', [shelf('g1', 'Mix', [card('fx1', 'Mine', { artKey: 'b1-0' })])]);
  const before = ART.tokens.size;
  const item = ['b1-0', 'fx1', named(31, 'ready')];
  artPage(rec + 500, [item]);
  artPage(rec, [['b1-9', 'fx1', named(31, 'ready')]]);
  artPage(rec, [['b1-0', 'other', named(31, 'ready')]]);
  artPage(rec, [item], { page: { kind: 'browse', generation: GEN - 1, collection: { provider: 'appleMusic', key: 'k' + rec, revision: 0 } } });
  artPage(rec, [['b1-0', 'fx1', { ...named(31, 'ready'), artUrl: 'https://is1-ssl.mzstatic.com/a.jpg' }]]);
  assert.deepEqual(imgs(viewHome()), []);
  assert.equal(ART.tokens.size, before);
  artPage(rec, [item]);
  assert.deepEqual(imgs(viewHome()), [PATH(31)]);
  status('signedOut');
  assert.equal(ART.tokens.size + ART.spots.size, 0, 'everything goes with the account');
});

// ---------- review fixes: the live player, account changes and the detail tint ----------

const sidOf = n => [...Lib.byIdent.entries()].find(([k]) => k.includes('c' + n))[1];

test('refreshing one page drops replaced cards but keeps other pages sharing the cover', () => {
  const { rec, recent } = connect();
  page(rec, 'recommendations', [shelf('g1', 'Mix', [card('a1', 'First', { artKey: 'b1-0' })])]);
  page(recent, 'recent', [card('a2', 'Second', { artKey: 'b2-0' })]);
  const entry = AB.cols.get('recommendations');
  const retired = entry.items[0].items[0];
  const bind = () => artPage(rec, [['b1-0', 'a1', named(42)]]);
  bind();
  artPage(recent, [['b2-0', 'a2', named(42)]]);
  for (let i = 0; i < 10; i++) {
    entry.items = structuredClone(entry.items);
    bind();
  }
  assert.equal(ART.spots.get(TOK(42)).length, 2);
  artStates(named(42, 'ready'));
  assert.equal(retired.art, undefined);
  assert.equal(entry.items[0].items[0].art, PATH(42));
  assert.equal(AB.cols.get('recent').items[0].art, PATH(42));
});

test('a shared Recent cover updates the last good sidebar playlist after an offline refresh', () => {
  const { recent } = connect();
  const playlists = lastId('libraryPlaylists'), id = 'apple:library.playlist.g0';
  const playlist = plCard('g0');
  try {
    page(playlists, 'libraryPlaylists', [{ ...playlist, artKey: 'b1-0' }]);
    artPage(playlists, [['b1-0', 'g0', named(44, 'ready')]]);
    assert.equal(browse.sidebarCard(id).card.art, PATH(44));

    browseAct('appleSidebarOpen', { dataset: { id } });
    failed(lastId('playlistTracks'), 'playlistTracks', 'notFound', { detail: playlist.reference });
    const refresh = lastId('libraryPlaylists');
    assert.notEqual(refresh, playlists);
    failed(refresh, 'libraryPlaylists', 'offline');
    assert.equal(AB.cols.get('libraryPlaylists').items.length, 0);
    assert.equal(browse.sidebarCard(id).card.art, PATH(44));

    page(recent, 'recent', [{ ...playlist, artKey: 'b2-0' }]);
    artPage(recent, [['b2-0', 'g0', { ...named(44, 'ready', PATH(45)), revision: 2 }]]);
    assert.equal(AB.cols.get('recent').items[0].art, PATH(45));
    assert.equal(browse.sidebarCard(id).card.art, PATH(45));
  } finally { status('signedOut'); }
});

test('a page card can supply a cover that the queue also holds by token', () => {
  const { rec } = connect();
  page(rec, 'recommendations', [shelf('g1', 'Mix', [card('a1', 'First', { artKey: 'b1-0' }), row(954)])]);
  const playing = sidOf(954);
  S.cur = { song: playing, key: 954 };
  try {
    onBridge({ op: 'appleArtBindings', payload: { generation: 7, reset: true, items: [{ entry: 954, art: named(43) }] } });
    artPage(rec, [['b1-0', 'a1', named(43, 'ready')]]);
    assert.equal(song(playing).boundArt, PATH(43));
  } finally { S.cur = null; status('signedOut'); }
});

test('a late browse cover for the song already playing redraws the player at once, and only for songs it shows', async () => {
  const { onPlayerChange } = await import('../../../ui/js/player/nowplaying.js');
  const { rec } = connect();
  page(rec, 'recommendations', [shelf('g1', 'Mix', [row(951, { artKey: 'b9-0' }), row(952, { artKey: 'b9-1' }), row(953, { artKey: 'b9-2' })])]);
  const playing = sidOf(951), queued = sidOf(952);
  S.cur = { song: playing, key: 'q951' }; S.up = [{ song: queued, key: 'q952' }];
  try {
    onPlayerChange();
    const np = () => env.el('#np').innerHTML, bar = () => env.el('#barNow').outerHTML;
    assert.doesNotMatch(np(), /<img/, 'the player drew the placeholder before the cover came');
    assert.doesNotMatch(bar(), /<img/);
    // The cover arrives after the player was drawn: Now playing and the player bar take it with no other redraw.
    bart(rec, 'b9-0', 'w1-1-951', ART1);
    assert.match(np(), new RegExp('<span class="art bigart" data-big="' + escRe(ART1) + '"(?: data-art="[0-9a-f]{32}")?><img alt="" src="' + escRe(ART1) + '" data-tint-src>'));
    assert.match(bar(), new RegExp('<img alt="" src="' + escRe(ART1) + '"'));
    // A song in Up next gets its cover in the list beside it.
    bart(rec, 'b9-1', 'w1-1-952', ART2);
    assert.match(np(), new RegExp('<div class="uprow" role="listitem" data-song="' + escRe(queued) + '"><button class="upbtn"[^>]*><span class="upgrip" aria-hidden="true"></span><span class="art "(?: data-art="[0-9a-f]{32}")?><img alt="" src="' + escRe(ART2) + '"'));
    // A song the player does not show changes nothing there.
    const before = np();
    bart(rec, 'b9-2', 'w1-1-953', ART2);
    assert.equal(np(), before);
  } finally { S.cur = null; S.up = []; onPlayerChange(); }
});

test('a cover that broke and is sent again draws in the player bar too, not only in Now playing', async () => {
  const { onPlayerChange } = await import('../../../ui/js/player/nowplaying.js');
  const { markArtBroken, artBroken } = await import('../../../ui/js/ui/art.js');
  const ART3 = '/art/' + '3'.repeat(32) + '.jpg';
  const { rec } = connect();
  page(rec, 'recommendations', [shelf('g1', 'Mix', [row(981, { artKey: 'b11-0' })])]);
  S.cur = { song: sidOf(981), key: 'q981' }; S.up = [];
  const np = () => env.el('#np').innerHTML, bar = () => env.el('#barNow').outerHTML;
  const drawn = html => html.includes('<img alt="" src="' + ART3 + '"');
  try {
    onPlayerChange();
    bart(rec, 'b11-0', 'w1-1-981', ART3);
    assert.ok(drawn(np()) && drawn(bar()), 'both covers drawn');
    // The picture fails to load; the next playback update draws the placeholder in both places.
    markArtBroken(ART3);
    onPlayerChange();
    assert.ok(!drawn(np()) && !drawn(bar()), 'both show the placeholder while the path is broken');
    // The host sends the very same path again: both draw the picture again.
    bart(rec, 'b11-0', 'w1-1-981', ART3);
    assert.equal(artBroken(ART3), false);
    assert.ok(drawn(np()), 'Now playing redrawn');
    assert.ok(drawn(bar()), 'the player bar redrawn too');
  } finally { S.cur = null; S.up = []; onPlayerChange(); }
});

test('a cover or credit redraw between Previous and its playback change keeps the Previous direction', async () => {
  const { onPlayerChange } = await import('../../../ui/js/player/nowplaying.js');
  const { noteSongDirection, takeSongDirection } = await import('../../../ui/js/player/songTransition.js');
  const ART4 = '/art/' + '4'.repeat(32) + '.jpg';
  const { rec } = connect();
  page(rec, 'recommendations', [shelf('g1', 'Mix', [row(991, { artKey: 'b12-0' })])]);
  S.cur = { song: sidOf(991), key: 'q991' }; S.up = [];
  try {
    onPlayerChange();
    takeSongDirection(null, null);
    // Previous is pressed; before its snapshot arrives the current song's cover and credits land.
    noteSongDirection('prev');
    bart(rec, 'b12-0', 'w1-1-991', ART4);
    assert.ok(env.el('#barNow').outerHTML.includes(ART4), 'the cover was drawn');
    onBridge({ op: 'appleTrackArtists', payload: { tracks: [{ id: 'c991', artist: '9101' }] } });
    assert.match(env.el('#np').innerHTML, /data-id="9101"/, 'the credit was drawn');
    assert.equal(takeSongDirection(null, null), 'prev', 'the hint is still there for the playback change');
    // A real playback update still consumes it, as before.
    noteSongDirection('prev');
    onPlayerChange();
    assert.equal(takeSongDirection(null, null), 'next', 'consumed by the playback redraw');
  } finally { S.cur = null; S.up = []; onPlayerChange(); }
});

test('a new account generation turns kept artist links into plain text, and the same generation keeps them', async () => {
  const { artistLinkHtml } = await import('../../../ui/js/ui/links.js');
  const { onPlayerChange } = await import('../../../ui/js/player/nowplaying.js');
  const { rec } = connect();
  page(rec, 'recommendations', [shelf('g1', 'Mix', [row(961), row(962)])]);
  const kept = sidOf(961);
  // The song stays in the player, so the page keeps it across the account change.
  S.cur = { song: kept, key: 'q961' };
  try {
    onBridge({ op: 'appleTrackArtists', payload: { tracks: [{ id: 'c961', artist: '7001' }] } });
    onPlayerChange();
    const link = '<button class="textlink" data-act="go" data-route="appleArtist" data-id="7001">Artist 961</button>';
    assert.equal(artistLinkHtml(song(kept)), link);
    assert.ok(env.el('#np').innerHTML.includes(link), 'Now playing links the artist');
    // The host repeats the same generation (a settings change): the links stay.
    bstate();
    assert.equal(artistLinkHtml(song(kept)), link);
    // The host moves to a new generation after reauthorizing (it cleared its artist allowlist): no stale link stays live.
    advanceGeneration(); bstate();
    assert.equal(song(kept).appleArtists, undefined);
    assert.equal(artistLinkHtml(song(kept)), 'Artist 961');
    assert.doesNotMatch(env.el('#np').innerHTML, /data-route="appleArtist"/, 'the player redrew without the link');
    // Named again, then the connection drops and comes back under a newer generation: also cleared.
    onBridge({ op: 'appleTrackArtists', payload: { tracks: [{ id: 'c961', artist: '7001' }] } });
    assert.equal(artistLinkHtml(song(kept)), link);
    status('unavailable');
    assert.equal(artistLinkHtml(song(kept)), link, 'a dropped connection alone does not decide it');
    status('connected'); advanceGeneration(); bstate();
    assert.equal(artistLinkHtml(song(kept)), 'Artist 961');
  } finally { S.cur = null; onPlayerChange(); }
});

test('an album opened from a card without a cover shows the cover of its songs', () => {
  const { rec } = connect();
  page(rec, 'recommendations', [shelf('g1', 'Mix', [card('nc1', 'Named album')])]);
  act('appleOpen', 'Open Named album');
  const id = lastId('albumTracks');
  page(id, 'albumTracks', [row(981, { position: 0, artKey: 'b11-0' })], { detail: ref('album', 'nc1') });
  assert.equal(imgs(view()).length, 0, 'the placeholder until the song cover arrives');
  bart(id, 'b11-0', 'w1-1-981', ART2);
  renderView({ keepFocus: true });
  assert.match(view(), new RegExp('^<div class="colhead"><span class="art cover" data-big="' + escRe(ART2) + '"'));
  back();
});

test('an Apple album page takes its tint from the header cover once that picture has loaded', async () => {
  const { tintCache } = await import('../../../ui/js/ui/art.js');
  const { rec } = connect();
  page(rec, 'recommendations', [shelf('g1', 'Mix', [card('tn1', 'Tinted album', { artKey: 'b10-0' })])]);
  bart(rec, 'b10-0', 'tn1', ART2);
  act('appleOpen', 'Open Tinted album');
  const id = lastId('albumTracks');
  const tint = env.el('#tint');
  const v = env.el('#view'), realAll = v.querySelectorAll;
  // The header picture is still loading when the page is drawn: the tint is the placeholder's.
  const listeners = {};
  const img = { complete: false, naturalWidth: 0, getAttribute: k => k === 'src' ? ART2 : null, addEventListener: (t, f) => { listeners[t] = f; } };
  v.querySelectorAll = sel => sel === 'img[data-tint-src]' ? [img] : [];
  try {
    page(id, 'albumTracks', [row(971, { position: 0 })], { detail: ref('album', 'tn1') });
    renderView({ keepFocus: true });
    const placeholderTint = tint.style.background;
    assert.ok(listeners.load, 'the header cover is waited for');
    // It loads and is sampled: the page tint follows the real cover.
    tintCache.set(ART2, 'rgb(200,40,40)');
    listeners.load();
    assert.match(tint.style.background, /rgba\(200, ?40, ?40/);
    assert.notEqual(tint.style.background, placeholderTint);
  } finally { v.querySelectorAll = realAll; tintCache.delete(ART2); back(); }
});
