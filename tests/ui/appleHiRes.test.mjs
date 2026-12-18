// Large Apple Music covers: the appleHiResArt wire, asking only from the large surfaces and only once, laying the
// high-resolution layer over the thumbnail, keeping the thumbnail on failure, dropping stale answers, and the fade that
// reduced motion turns off. All host data here is synthetic.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { installEnv } from './env.mjs';

const env = installEnv();
const { onBridge } = await import('../../ui/js/host.js');
const { Lib } = await import('../../ui/js/state.js');
const wire = await import('../../ui/js/logic/appleWire.js');
const hiRes = await import('../../ui/js/appleHiRes.js');
const { HR, bigArtHtml, playlistArtHtml, onAppleHiResArt, onHiResLoad, onHiResError } = hiRes;
const { bigCoverArt, barCoverHtml, sideCoverHtml, coverArt } = await import('../../ui/js/player/cover.js');
const { artHtml, artArrived, songCover } = await import('../../ui/js/ui/art.js');

const read = rel => readFileSync(new URL('../../' + rel, import.meta.url), 'utf8');
const A1 = '/art/' + 'a'.repeat(32) + '.jpg';
const A2 = '/art/' + 'b'.repeat(32) + '.jpg';
const H1 = '/art/' + 'c'.repeat(32) + '.jpg';
const H2 = '/art/' + 'd'.repeat(32) + '.png';

let nextId = 700;
const asked = [];
window.banana.appleHiResArt = payload => { const id = ++nextId; asked.push([id, payload]); return id; };
const askedFor = art => asked.filter(([, p]) => p.art_url === art);
const lastAsk = art => { const all = askedFor(art); return all.length ? all[all.length - 1][0] : null; };
const answer = (request, art_url, hires_url) => onBridge({ op: 'appleHiResArt', payload: { request, art_url, hires_url } });
let GEN = 1;
const connect = () => {
  onBridge({ op: 'appleStatus', payload: { state: 'connected' } });
  onBridge({ op: 'appleBrowseState', payload: { provider: 'appleMusic', generation: GEN++, enabled: { recommendations: true, recent: true, librarySongs: true, libraryAlbums: true, libraryArtists: true, favorites: true, libraryPlaylists: true, playlistTracks: true, albumTracks: true, artistAlbums: true } } });
};
const appleSong = (id, art) => { const s = { id, title: 'Song ' + id, apple: true, art, albumName: 'Album ' + id, artist: 'Artist', identity: { catalog: id } }; Lib.songs.set(id, s); return s; };
const localSong = (id, art) => { const s = { id, title: 'Local ' + id, art, albumName: 'Local album', identity: { local: id } }; Lib.songs.set(id, s); return s; };

/* A stand-in for the large covers on screen: each answers data-big and records the layer added to it. */
function screen(...arts) {
  const els = arts.map(art => {
    const el = { art, added: [] };
    el.getAttribute = k => k === 'data-big' ? art : null;
    el.querySelector = s => s === 'img.hi' && el.added.length ? {} : null;
    el.insertAdjacentHTML = (_where, html) => { el.added.push(html); };
    return el;
  });
  document.querySelectorAll = s => s === '.art[data-big]' ? els : [];
  return els;
}
/* A high-resolution layer as the browser hands it to the load and error listeners. */
function layer(src) {
  const classes = new Set(['hi']);
  const el = { tagName: 'IMG', classes, removed: false, getAttribute: k => k === 'src' ? src : null };
  el.classList = { contains: c => classes.has(c), add: c => { classes.add(c); } };
  el.remove = () => { el.removed = true; };
  return el;
}

test('the wire: the page sends only the local path it shows and reads only an exact answer of local paths', () => {
  assert.equal(wire.WIRE.in.hiResArt, 'appleHiResArt');
  assert.equal(wire.WIRE.out.hiResArt, 'appleHiResArt');
  assert.deepEqual(wire.cleanHiResArt({ request: 4, art_url: A1, hires_url: H1 }), { request: 4, art: A1, hiRes: H1 });
  for (const bad of [
    { request: 4, art_url: A1 },
    { request: 4, art_url: A1, hires_url: H1, extra: 1 },
    { request: -1, art_url: A1, hires_url: H1 },
    { request: '4', art_url: A1, hires_url: H1 },
    { request: 4, art_url: A1, hires_url: 'https://is1-ssl.mzstatic.com/image/thumb/a/b/10000x10000-999.jpg' },
    { request: 4, art_url: 'https://example.com/x.jpg', hires_url: H1 },
    { request: 4, art_url: A1, hires_url: '/art/' + 'C'.repeat(32) + '.jpg' },
    { request: 4, art_url: A1, hires_url: '/art/../x.jpg' },
    Object.create({ request: 4, art_url: A1, hires_url: H1 }),
    null, [], 'x'
  ]) assert.equal(wire.cleanHiResArt(bad), null, JSON.stringify(bad));
});

test('nothing is asked while Apple Music is not connected; album or song cards, the player bar and table rows never ask', () => {
  hiRes.dropHiRes();
  assert.equal(bigArtHtml({ art: A1 }, 'cover'), '<span class="art cover" data-big="' + A1 + '"><img alt="" src="' + A1 + '" data-tint-src></span>');
  assert.equal(askedFor(A1).length, 0, 'not connected');
  connect();
  const s = appleSong('hr1', A1);
  // The small surfaces draw exactly as before and ask for nothing.
  assert.ok(!barCoverHtml(s).includes('data-big'));
  assert.equal(coverArt(s), artHtml(songCover('hr1')));
  assert.equal(askedFor(A1).length, 0);
  // Only the three large surfaces use the immediate large path: the album or playlist header, Now playing and the sidebar cover.
  const uses = {};
  for (const f of ['ui/js/views/appleBrowse.js', 'ui/js/player/nowplaying.js', 'ui/js/player/cover.js', 'ui/js/views/shared.js', 'ui/js/views/home.js', 'ui/js/views/appleLibrary.js', 'ui/js/views/appleArtist.js', 'ui/js/views/sidebar.js', 'ui/js/player/bar.js', 'ui/js/views/search.js']) {
    uses[f] = (read(f).match(/\bbig(?:ArtHtml|CoverArt)\(|coverOpen\(s, true\)/g) || []).length;
  }
  assert.deepEqual(uses, {
    'ui/js/views/appleBrowse.js': 1, 'ui/js/player/nowplaying.js': 1, 'ui/js/player/cover.js': 3, 'ui/js/views/shared.js': 0,
    'ui/js/views/home.js': 0, 'ui/js/views/appleLibrary.js': 0, 'ui/js/views/appleArtist.js': 0, 'ui/js/views/sidebar.js': 0,
    'ui/js/player/bar.js': 0, 'ui/js/views/search.js': 0
  });
  assert.match(read('ui/js/views/appleBrowse.js'), /'<div class="colhead">' \+ bigArtHtml\(cover, 'cover'\)/);
});

test('playlist cards use the queued high-resolution path while album cards and local covers stay thumbnails', async () => {
  hiRes.dropHiRes();
  connect();
  const { appleCard, applePlaylistCard } = await import('../../ui/js/views/appleBrowse.js');
  const ref = (kind, id) => ({ provider: 'appleMusic', namespace: 'catalog', kind, id });
  const A3 = '/art/' + '9'.repeat(32) + '.jpg', A4 = '/art/' + '8'.repeat(32) + '.jpg';
  const A5 = '/art/' + '7'.repeat(32) + '.jpg', A6 = '/art/' + '6'.repeat(32) + '.jpg';
  const A7 = '/art/' + '0'.repeat(32) + '.jpg';
  // A library playlist tile asks for its large form through the queue and carries the overlay marker.
  const timers = [], realSetTimeout = globalThis.setTimeout;
  globalThis.setTimeout = (fn, ms, ...args) => {
    if (ms === hiRes.HIRES_QUEUE_STEP_MS) { timers.push(fn); return timers.length; }
    return realSetTimeout(fn, ms, ...args);
  };
  try {
    const tile = applePlaylistCard({ kind: 'card', ref: ref('playlist', 'p3'), title: 'Rock', subtitle: 'Apple Music: rock', art: A3 }, null, 'i0');
    assert.ok(tile.includes('data-big="' + A3 + '"'));
    assert.equal(askedFor(A3).length, 1, 'the tile asks once');
    // A Home playlist card asks too, but an album card of the same shape does not.
    const homeList = appleCard({ kind: 'card', ref: ref('playlist', 'p4'), title: 'List', subtitle: null, art: A4 }, null, 'tp:/p4');
    assert.ok(homeList.includes('data-big="' + A4 + '"'));
    assert.equal(askedFor(A4).length, 1);
    const album = appleCard({ kind: 'card', ref: ref('album', 'a7'), title: 'Album', subtitle: 'Artist', art: A7 }, null, 'tp:/a7');
    assert.equal(album.includes('data-big'), false, 'album cards keep the thumbnail path');
    assert.equal(askedFor(A7).length, 0);
    // The queue holds at most MAX_HIRES_QUEUE_ACTIVE requests in flight; further playlist tiles wait without being dropped.
    const t1 = applePlaylistCard({ kind: 'card', ref: ref('playlist', 'p5'), title: 'One', subtitle: null, art: A5 }, null, 'i1');
    const t2 = applePlaylistCard({ kind: 'card', ref: ref('playlist', 'p6'), title: 'Two', subtitle: null, art: A6 }, null, 'i2');
    assert.ok(t1.includes('data-big="' + A5 + '"') && t2.includes('data-big="' + A6 + '"'));
    assert.equal(askedFor(A5).length, 0, 'both active slots are occupied, so the next tile is queued');
    assert.equal(askedFor(A6).length, 0, 'and the following one waits behind it');
    // Answering one active request frees its slot and starts exactly the next queued tile.
    answer(lastAsk(A3), A3, '/art/' + '1'.repeat(32) + '.jpg');
    assert.equal(askedFor(A5).length, 1, 'the queued tile asks as soon as a slot opens');
    assert.equal(askedFor(A6).length, 0, 'the other queued tile still waits for a slot');
    // A timed-out slot advances the queue too, without waiting forever on a silent host failure.
    timers[1]();
    assert.equal(askedFor(A6).length, 1, 'the slot timeout lets the next queued tile ask');
    // Once answers come back, the remaining queue drains and the layer is held for redraws.
    answer(lastAsk(A5), A5, '/art/' + '2'.repeat(32) + '.jpg');
    answer(lastAsk(A6), A6, '/art/' + '5'.repeat(32) + '.jpg');
    assert.equal(HR.queued.length, 0);
    assert.equal(HR.active.size, 0);
    assert.equal(HR.big.get(A5), '/art/' + '2'.repeat(32) + '.jpg');
  } finally { globalThis.setTimeout = realSetTimeout; hiRes.dropHiRes(); }
});

test('a large cover asks once for its high-resolution form, and a local song never asks', () => {
  connect();
  const s = appleSong('hr2', A1);
  const html = sideCoverHtml(s);
  assert.ok(html.includes('data-big="' + A1 + '"'));
  assert.deepEqual(askedFor(A1).map(([, p]) => p), [{ art_url: A1 }], 'exactly the shown path, nothing else');
  // Drawn again and again (redraws, Now playing and the sidebar together): still one request.
  bigCoverArt(s, 'bigart'); sideCoverHtml(s); bigArtHtml({ art: A1 }, 'cover');
  assert.equal(askedFor(A1).length, 1);
  const local = localSong('lo1', A2);
  assert.equal(bigCoverArt(local, 'bigart'), artHtml(songCover('lo1'), 'bigart'), 'local covers draw exactly as before');
  assert.equal(askedFor(A2).length, 0, 'and never ask');
  hiRes.dropHiRes();
});

test('the answer lays the layer over the thumbnail on screen; it fades in once loaded and stays shown on a redraw', () => {
  connect();
  const s = appleSong('hr3', A1);
  bigCoverArt(s, 'bigart');
  const id = lastAsk(A1);
  const [np, other] = screen(A1, A2);
  answer(id, A1, H1);
  assert.equal(HR.big.get(A1), H1);
  assert.deepEqual(np.added, ['<img class="hi" alt="" aria-hidden="true" src="' + H1 + '">'], 'over the cover that shows that thumbnail');
  assert.deepEqual(other.added, [], 'not over another cover');
  // Drawn from now on with the layer, not yet shown: it fades in when it has loaded.
  assert.equal(bigCoverArt(s, 'bigart'), '<span class="art bigart" data-big="' + A1 + '"><img alt="" src="' + A1 + '" data-tint-src><img class="hi" alt="" aria-hidden="true" src="' + H1 + '"></span>');
  const el = layer(H1);
  onHiResLoad({ target: el });
  assert.ok(el.classes.has('in'), 'loaded: shown');
  // A redraw draws it shown at once, so it does not fade again; the thumbnail underneath keeps the tint.
  const again = bigCoverArt(s, 'bigart');
  assert.ok(again.includes('<img class="hi in" alt="" aria-hidden="true" src="' + H1 + '">'));
  assert.ok(again.includes('src="' + A1 + '" data-tint-src>'));
  assert.ok(!/class="hi[^"]*"[^>]*data-tint-src/.test(again), 'the layer is never sampled for the tint');
  // Other images are not touched by the layer handlers.
  const plain = { tagName: 'IMG', classList: { contains: () => false, add() { throw new Error('touched'); } }, getAttribute: () => A1 };
  onHiResLoad({ target: plain }); onHiResError({ target: plain });
  assert.equal(HR.big.get(A1), H1);
  hiRes.dropHiRes();
});

test('stale answers are ignored: another request, another path, an earlier account or a song no longer shown', () => {
  connect();
  appleSong('hr4', A1);
  bigArtHtml({ art: A1 }, 'cover');
  const id = lastAsk(A1);
  const els = screen(A1);
  answer(id + 50, A1, H1);
  answer(id, A2, H1);
  assert.equal(HR.big.size, 0, 'an answer must name the request and the path it asked for');
  assert.deepEqual(els[0].added, []);
  // The account changes (a new browse generation): what it asked for is forgotten, and its late answer does nothing.
  connect();
  answer(id, A1, H1);
  assert.equal(HR.big.size, 0);
  // Signing out forgets too.
  bigArtHtml({ art: A1 }, 'cover');
  const id2 = lastAsk(A1);
  assert.notEqual(id2, id, 'asked again for the new account');
  onBridge({ op: 'appleStatus', payload: { state: 'signedOut' } });
  answer(id2, A1, H1);
  assert.equal(HR.big.size, 0);
  // The song moved on: its answer is kept for later but nothing on screen shows that thumbnail, so no layer is added.
  connect();
  bigArtHtml({ art: A1 }, 'cover');
  const id3 = lastAsk(A1);
  const now = screen(A2);
  answer(id3, A1, H1);
  assert.deepEqual(now[0].added, []);
  assert.equal(HR.big.get(A1), H1);
  // A malformed answer is dropped whole.
  onBridge({ op: 'appleHiResArt', payload: { request: id3, art_url: A1, hires_url: H2, x: 1 } });
  assert.equal(HR.big.get(A1), H1);
  hiRes.dropHiRes();
});

test('a cover asked for right after connecting is not asked for again when the first account state arrives', () => {
  onBridge({ op: 'appleStatus', payload: { state: 'signedOut' } });
  onBridge({ op: 'appleStatus', payload: { state: 'connected' } });
  const start = askedFor(A1).length;
  bigArtHtml({ art: A1 }, 'cover');
  const id = lastAsk(A1);
  connect();
  bigArtHtml({ art: A1 }, 'cover');
  assert.equal(askedFor(A1).length, start + 1);
  screen();
  answer(id, A1, H1);
  assert.equal(HR.big.get(A1), H1, 'and its answer is still used');
  // The next generation is another account: everything goes.
  connect();
  assert.equal(HR.big.size, 0);
  hiRes.dropHiRes();
});

test('a failure keeps the thumbnail and is not asked again; a dropped layer is asked again once', () => {
  connect();
  appleSong('hr5', A2);
  bigArtHtml({ art: A2 }, 'cover');
  assert.equal(askedFor(A2).length, 1);
  // The host does not answer a request that failed: the thumbnail stays and redraws ask nothing more.
  for (let i = 0; i < 5; i++) assert.equal(bigArtHtml({ art: A2 }, 'cover'), '<span class="art cover" data-big="' + A2 + '"><img alt="" src="' + A2 + '" data-tint-src></span>');
  assert.equal(askedFor(A2).length, 1);
  // A layer the host dropped from memory fails to load: it goes, the thumbnail stays, and the cover is asked for once more.
  bigArtHtml({ art: A1 }, 'cover');
  answer(lastAsk(A1), A1, H1);
  const before = askedFor(A1).length;
  const el = layer(H1);
  onHiResError({ target: el });
  assert.ok(el.removed, 'the broken layer is removed, never a broken image');
  assert.equal(HR.big.has(A1), false);
  assert.ok(!bigArtHtml({ art: A1 }, 'cover').includes(H1));
  assert.equal(askedFor(A1).length, before + 1, 'asked once more');
  const H3 = '/art/' + 'e'.repeat(32) + '.jpg';
  answer(lastAsk(A1), A1, H3);
  const el2 = layer(H3);
  onHiResError({ target: el2 });
  bigArtHtml({ art: A1 }, 'cover'); bigArtHtml({ art: A1 }, 'cover');
  assert.equal(askedFor(A1).length, before + 1, 'after a second drop the thumbnail stays and nothing is asked');
  artArrived(H1); artArrived(H3);
  hiRes.dropHiRes();
});

test('a cover that got no answer asks again when drawn much later, a few times at most', () => {
  connect();
  const real = Date.now;
  let now = real();
  Date.now = () => now;
  try {
    const draw = () => bigArtHtml({ art: A2 }, 'cover');
    const start = askedFor(A2).length;
    draw(); now += hiRes.HIRES_RETRY_MS - 1; draw();
    assert.equal(askedFor(A2).length, start + 1, 'not again so soon');
    now += 1; draw(); draw();
    assert.equal(askedFor(A2).length, start + 2);
    for (let i = 0; i < 10; i++) { now += hiRes.HIRES_RETRY_MS; draw(); }
    assert.equal(askedFor(A2).length, start + hiRes.MAX_HIRES_TRIES, 'and never in a loop');
  } finally { Date.now = real; hiRes.dropHiRes(); }
});

test('a cover that loaded between two drops can always be asked for again, and its fade waits for decoding', async () => {
  connect();
  const path = n => '/art/' + (0xabc000 + n).toString(16).padStart(32, '0') + '.jpg';
  const start = askedFor(A1).length;
  for (let n = 1; n <= 4; n++) {
    bigArtHtml({ art: A1 }, 'cover');
    assert.equal(askedFor(A1).length, start + n);
    answer(lastAsk(A1), A1, path(n));
    const el = layer(path(n));
    let decoded;
    el.decode = () => new Promise(r => { decoded = r; });
    onHiResLoad({ target: el });
    assert.ok(!el.classes.has('in'), 'not shown before it is decoded');
    decoded(); await Promise.resolve(); await Promise.resolve();
    assert.ok(el.classes.has('in'));
    onHiResError({ target: layer(path(n)) });
  }
  hiRes.dropHiRes();
});

test('requests and remembered layers stay bounded', () => {
  connect();
  const path = n => '/art/' + n.toString(16).padStart(32, '0') + '.jpg';
  for (let n = 1; n <= 100; n++) bigArtHtml({ art: path(n) }, 'cover');
  assert.ok(HR.pending.size <= hiRes.MAX_HIRES_PENDING);
  assert.ok(HR.asked.size <= hiRes.MAX_HIRES_ASKED);
  for (const [id, art] of [...HR.pending]) answer(id, art, path(1000 + id));
  assert.ok(HR.big.size <= hiRes.MAX_HIRES_KNOWN);
  // The playlist card/row queue is bounded too, and clearing drops every queued or active request.
  hiRes.dropHiRes(); connect();
  for (let n = 1; n <= 100; n++) playlistArtHtml({ art: path(n) }, '');
  assert.ok(HR.queued.length + HR.active.size <= hiRes.MAX_HIRES_QUEUED);
  assert.equal(HR.queuedSet.size, HR.queued.length);
  assert.ok(HR.active.size <= hiRes.MAX_HIRES_QUEUE_ACTIVE);
  hiRes.dropHiRes();
  assert.equal(HR.big.size + HR.asked.size + HR.pending.size + HR.loaded.size + HR.renewed.size, 0);
  assert.equal(HR.queued.length + HR.queuedSet.size + HR.active.size + HR.timers.size, 0);
});

test('a hidden Now playing cover asks for nothing, the visible sidebar cover still asks, and showing the panel asks then', async () => {
  const np = await import('../../ui/js/player/nowplaying.js');
  const { S, store } = await import('../../ui/js/state.js');
  const A4 = '/art/' + '4'.repeat(32) + '.jpg', A5 = '/art/' + '5'.repeat(32) + '.jpg';
  hiRes.dropHiRes();
  connect();
  // The breakpoint is the one the stylesheet hides the panel at.
  assert.equal(np.NP_NARROW, '(max-width:1180px)');
  assert.match(read('ui/styles/responsive.css'), /@media \(max-width:1180px\)\{[^\n]*\.app \.np\{display:none\}/);
  assert.match(read('ui/styles/layout.css'), /\.app\.no-np \.np\{display:none\}/);
  appleSong('hr9', A4);
  store.settings.showNowPlaying = false; store.coverInSidebar = false;
  S.cur = { song: 'hr9', key: 'q9' };
  try {
    np.onPlayerChange();
    assert.ok(env.el('#np').innerHTML.includes('data-big="' + A4 + '"'), 'the hidden panel is still drawn');
    assert.equal(askedFor(A4).length, 0, 'Now playing turned off: nothing asked');
    // Turned on, but the window is too narrow for the panel: still nothing.
    env.os.set(np.NP_NARROW, true);
    store.settings.showNowPlaying = true; np.syncNPShown();
    assert.equal(askedFor(A4).length, 0, 'squeezed out by the window: nothing asked');
    // The window widens: the panel shows and its cover asks, once.
    env.os.set(np.NP_NARROW, false);
    assert.deepEqual(askedFor(A4).map(([, p]) => p), [{ art_url: A4 }]);
    np.syncNPShown(); np.onPlayerChange();
    assert.equal(askedFor(A4).length, 1);
    // With the panel off, the big cover in the sidebar is on screen and asks for its own.
    appleSong('hr10', A5);
    store.settings.showNowPlaying = false; np.syncNPShown();
    store.coverInSidebar = true;
    S.cur = { song: 'hr10', key: 'q10' };
    np.onPlayerChange();
    assert.ok(env.el('#sideCover').innerHTML.includes('data-big="' + A5 + '"'));
    assert.equal(askedFor(A5).length, 1, 'the sidebar cover asks');
    assert.ok(!env.el('#np').innerHTML.includes('data-big'), 'the panel draws no cover of its own then');
    // The setting turned back on goes through applySettings, which tells the panel.
    assert.match(read('ui/js/appearance.js'), /\$\('#app'\)\.classList\.toggle\('no-np', !st\.showNowPlaying\);(?:\n [^\n]*){0,4}\n syncNPShown\(\);/);
  } finally {
    S.cur = null; store.settings.showNowPlaying = true; store.coverInSidebar = false; env.os.set(np.NP_NARROW, false);
    np.onPlayerChange(); hiRes.dropHiRes();
  }
});

test('the layer fades in over the same box, and reduced motion shows it at once', () => {
  const css = read('ui/styles/components.css');
  assert.match(css, /\.art>img\.hi\{position:absolute;inset:0;display:block;opacity:0;transition:opacity [^;}]+;pointer-events:none\}/);
  assert.match(css, /\.art>img\.hi\.in\{opacity:1\}/);
  assert.match(css, /\.art\{display:block;position:relative;overflow:hidden;/, 'the layer is held in the cover box: no layout shift');
  const motion = read('ui/styles/motion.css');
  assert.match(motion, /\.reduce-motion \*,\.reduce-motion \*::before,\.reduce-motion \*::after\{animation:none!important;transition:none!important\}/);
  // The page listens for every layer's load and error once, capturing (they do not bubble).
  assert.match(read('ui/js/main.js'), /installHiRes\(document\);/);
  const seen = [];
  hiRes.installHiRes({ addEventListener: (type, f, capture) => seen.push([type, f, capture]) });
  assert.deepEqual(seen, [['load', onHiResLoad, true], ['error', onHiResError, true]]);
  // No remote image ever reaches the page and the policy is unchanged.
  assert.match(read('crates/banana-desktop/src/config.rs'), /img-src 'self'/);
  assert.ok(env);
});
