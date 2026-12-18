// Apple Music on Library, Liked songs and Apple playlist/album details: source and section routes in history, real
// browse pages in Apple rows next to the unchanged local views, the sidebar's one Apple Music playlists row, Favorites
// withheld or shown honestly, detail headers from known values only, upload-only rows, duplicate occurrences, queueing,
// account clear, focus, announcing, escaping and layout guards. All host data here is synthetic.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { installEnv } from './env.mjs';

const env = installEnv();
globalThis.innerWidth = 1920; globalThis.innerHeight = 1080;
const { onBridge, A, QUEUE_CAP } = await import('../../ui/js/host.js');
const { S, Lib, song, loadLibrary, store, KEY } = await import('../../ui/js/state.js');
const { DEMO } = await import('../../ui/js/demo.js');
loadLibrary(DEMO);
const wire = await import('../../ui/js/logic/appleWire.js');
const words = await import('../../ui/js/logic/appleText.js');
const libLogic = await import('../../ui/js/logic/appleLibrary.js');
const browse = await import('../../ui/js/appleBrowse.js');
const { AB, browseAct, browseRowPlay } = browse;
const providers = await import('../../ui/js/providers.js');
const { SIDEBAR, connectedServices, multiService, resetProviderState } = providers;
const router = await import('../../ui/js/router.js');
const { setRoute, go, back, fwd, backStack, fwdStack } = router;
const { renderView } = await import('../../ui/js/views/index.js');
const { viewLibrary, viewLiked, localLikedIds } = await import('../../ui/js/views/library.js');
const { renderPlaylists, PLS, applyPlaylistMenuChoice, playlistMenuItems, renderPlSearch } = await import('../../ui/js/views/sidebar.js');
const { openSettingsAt, closeSettings } = await import('../../ui/js/views/settings.js');
const { esc } = await import('../../ui/js/ui/dom.js');

const L = words.LIBRARY_LINES, W = words.BROWSE_LINES;
const BAD = '"><img src=x onerror=alert(1)>';
const ESCAPED = '&quot;&gt;&lt;img src=x onerror=alert(1)&gt;';
const read = rel => readFileSync(new URL('../../' + rel, import.meta.url), 'utf8');
const view = () => env.el('#view').innerHTML;
env.el('#view').clientWidth = 1340;

let nextId = 700;
const sentLog = [];
window.banana.appleBrowse = payload => { const id = ++nextId; env.calls.push(['appleBrowse', payload]); sentLog.push([id, payload]); return id; };
const browses = () => env.calls.filter(c => c[0] === 'appleBrowse').map(c => c[1]);
const lastId = v => { for (let i = sentLog.length - 1; i >= 0; i--) if (sentLog[i][1].view === v) return sentLog[i][0]; return null; };

const ALL = { recommendations: true, recent: true, librarySongs: true, favorites: false, libraryPlaylists: true, libraryAlbums: false, libraryArtists: false, playlistTracks: true, albumTracks: true, artistAlbums: false };
let GEN = 10;
const status = (state, extra = {}) => onBridge({ op: 'appleStatus', payload: { state, ...extra } });
const bstate = (generation = GEN, enabled = ALL) => onBridge({ op: 'appleBrowseState', payload: { provider: 'appleMusic', generation, enabled } });
const ref = (kind, id, ns = 'catalog') => ({ provider: 'appleMusic', namespace: ns, kind, id });
const track = (n, extra = {}) => ({ identity: { catalog: 'c' + n }, libraryId: null, title: 'Song ' + n, artist: 'Artist ' + n, album: 'Album ' + n, durationMs: 200000, ...extra });
let occ = 0;
const songRow = (n, { pos, key, title, artist, album, ms, availability = 'playable', identity } = {}) => ({
 kind: 'song', occurrenceKey: key || ('w' + (++occ)), position: pos !== undefined ? pos : ++occ, availability,
 track: { identity: identity || { catalog: 'c' + n }, libraryId: null, title: title || ('Song ' + n), artist: artist || ('Artist ' + n), album: album === undefined ? ('Album ' + n) : album, durationMs: ms === undefined ? 200000 : ms }
});
const card = (kind, id, title, subtitle, extra = {}) => ({ kind: 'card', reference: ref(kind, id, extra.ns || 'catalog'), title, subtitle: subtitle === undefined ? ('Sub ' + id) : subtitle, trackCount: extra.trackCount === undefined ? null : extra.trackCount });
const shelf = (id, title, items) => ({ kind: 'shelf', reference: ref('shelf', id), title, items });
const colByView = new Map();
/* A page for the first read of a view gets a fresh collection key; a next page (extra.more) keeps the key of the
   collection already loading, as the host does. */
const page = (id, v, items, extra = {}) => {
 const { more, ...rest } = extra;
 const key = more ? colByView.get(v) : 'k' + id;
 colByView.set(v, key);
 onBridge({ op: 'appleBrowsePage', payload: { id, provider: 'appleMusic', generation: GEN, view: v, collection: { provider: 'appleMusic', key, revision: 0 }, items, ...rest } });
};
const failed = (id, v, code, extra = {}) => onBridge({ op: 'appleBrowseFailed', payload: { id, provider: 'appleMusic', generation: GEN, view: v, code, ...extra } });
const escRe = s => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
const tok = (act, label) => { const m = new RegExp('data-act="' + act + '" data-ai="(a\\d+)"[^>]*aria-label="' + escRe(label) + '"').exec(view()); assert.ok(m, act + ' ' + label + ' is drawn'); return m[1]; };
const el = (ai, expanded = 'false') => ({ dataset: { ai }, getAttribute: () => expanded, getBoundingClientRect: () => ({ left: 0, right: 0, top: 0, bottom: 0 }), setAttribute() {}, focus() {} });
const tableOf = html => /<table class="tt covers atable"[^]*?<\/table>/.exec(html)[0];
const titlesOf = html => [...tableOf(html).matchAll(/<div class="tl ellipsis">([^<]*)<\/div>/g)].map(m => m[1]);

/* Runs f with the view answering [data-fk="k"] and [data-fk^="k"] from the markup it has actually drawn, in document
   order, and with the page heading recordable. Returns what took focus. */
function withDrawnFocus(f) {
 const v = env.el('#view'), h1 = env.el('#view h1'), focused = [], real = v.querySelector;
 v.querySelector = sel => {
  const m = /^\[data-fk(\^?)="([^"]*)"\]$/.exec(sel);
  if (!m) return null;
  for (const t of v.innerHTML.matchAll(/<(\w+)\b([^>]*)>/g)) {
   const fk = /\bdata-fk="([^"]*)"/.exec(t[2]);
   if (fk && (m[1] ? fk[1].startsWith(m[2]) : fk[1] === m[2])) return { tag: t[1], focus: () => focused.push([t[1], fk[1]]) };
  }
  return null;
 };
 h1.focus = () => focused.push(['h1']);
 document.activeElement = document.body;
 try { f(); } finally { v.querySelector = real; h1.focus = () => {}; document.activeElement = null; }
 return focused;
}

/* A fresh connected Apple account on Library (PC) with the browse state already in: no request has gone out yet. */
function connectApple(enabled = ALL) {
 resetProviderState();
 setRoute({ name: 'library', source: 'pc' });
 loadLibrary(DEMO);
 status('unavailable'); status('connected');
 GEN++;
 env.take(); sentLog.length = 0;
 bstate(GEN, enabled);
 env.take(); sentLog.length = 0;
 return GEN;
}
function openLibrary(section = 'songs', source = 'apple') { go(libLogic.libRoute(source, section)); }
function openLiked(filter = 'all') { go(libLogic.likedRoute(filter)); }
/* Connected Home with both feeds answered, so Home cards can start stale-reference recovery journeys. */
function openHome(recItems, recentItems = []) {
 connectApple({ ...ALL });
 setRoute({ name: 'home' });
 env.take(); sentLog.length = 0;
 renderView({ keepFocus: true });
 const rec = lastId('recommendations'), recent = lastId('recent');
 page(recent, 'recent', recentItems);
 page(rec, 'recommendations', recItems);
 return { rec, recent };
}

// ---------- pure rules and the page wire ----------

test('library views, sections and references are cleaned and gated; Favorites states are explicit', () => {
 assert.deepEqual(wire.BROWSE_VIEWS, ['recommendations', 'recent', 'librarySongs', 'libraryAlbums', 'libraryArtists', 'favorites', 'libraryPlaylists', 'playlistTracks', 'albumTracks', 'artistAlbums']);
 assert.ok(wire.REF_KINDS.includes('artist'), 'artist cards can carry a typed reference');
 assert.deepEqual(wire.browsePayload('librarySongs'), { view: 'librarySongs', refresh: false });
 assert.deepEqual(wire.browsePayload('libraryPlaylists', null, 'k2'), { view: 'libraryPlaylists', cursor: 'k2', refresh: false });
 assert.equal(wire.browsePayload('libraryAlbums', ref('album', 'a1')), null, 'album/artist lists are plain pages, never named details');
 assert.deepEqual(wire.browsePayload('artistAlbums', ref('artist', 'lib1', 'library'), null, true), { view: 'artistAlbums', detail: ref('artist', 'lib1', 'library'), refresh: true });
 assert.equal(wire.browsePayload('artistAlbums'), null, 'artist albums requires the library artist reference');
 assert.deepEqual(Object.keys(wire.cleanBrowseState({ provider: 'appleMusic', generation: 1, enabled: ALL }).enabled).sort(), Object.keys(ALL).sort());
 assert.equal(libLogic.cleanLibSource('nope'), 'pc');
 assert.equal(libLogic.cleanLibSection('nope'), 'songs');
 assert.equal(libLogic.cleanLikedFilter('nope'), 'all');
 assert.deepEqual(libLogic.libRoute('pc', 'playlists'), { name: 'library', source: 'pc' });
 assert.deepEqual(libLogic.libRoute('apple', 'playlists'), { name: 'library', source: 'apple', section: 'playlists' });
 assert.deepEqual(libLogic.libState({ name: 'library' }), { source: 'pc', section: null });
 assert.deepEqual(libLogic.libState({ name: 'library', source: 'apple', section: 'playlists' }), { source: 'apple', section: 'playlists' });
 assert.deepEqual(libLogic.likedState({ name: 'liked' }), { filter: 'all' });
 assert.deepEqual(libLogic.likedState({ name: 'liked', filter: 'apple' }), { filter: 'apple' });
 // Songs and Playlists are the confirmed reads; Albums and Artists appear only when flagged on.
 assert.deepEqual(libLogic.sectionsFor(null), []);
 assert.deepEqual(libLogic.sectionsFor({ ...ALL, favorites: true }), ['songs', 'playlists']);
 assert.deepEqual(libLogic.sectionsFor({ ...ALL, libraryAlbums: true, libraryArtists: true }), ['songs', 'albums', 'artists', 'playlists']);
 assert.equal(libLogic.activeSection('artists', ['songs', 'playlists']), 'songs');
 assert.equal(libLogic.activeSection('playlists', ['songs', 'playlists']), 'playlists');
 // Favorites states: off, signed out, waiting, withheld, loading, failed, empty, done.
 assert.equal(libLogic.favoritesState({ appleOn: false }), 'off');
 assert.equal(libLogic.favoritesState({ appleOn: true, connected: false }), 'signedOut');
 assert.equal(libLogic.favoritesState({ appleOn: true, connected: true, enabled: null, entry: null }), 'loading');
 assert.equal(libLogic.favoritesState({ appleOn: true, connected: true, enabled: null, entry: null, supported: false }), 'unavailable');
 assert.equal(libLogic.favoritesState({ appleOn: true, connected: true, enabled: { ...ALL, favorites: false }, entry: null }), 'unavailable');
 assert.equal(libLogic.favoritesState({ appleOn: true, connected: true, enabled: { ...ALL, favorites: true }, entry: null }), 'loading');
 assert.equal(libLogic.favoritesState({ appleOn: true, connected: true, enabled: { ...ALL, favorites: true }, entry: { state: 'failed', error: 'favoritesUnavailable' } }), 'unavailable');
 assert.equal(libLogic.favoritesState({ appleOn: true, connected: true, enabled: { ...ALL, favorites: true }, entry: { state: 'failed', error: 'offline' } }), 'failed');
 assert.equal(libLogic.favoritesState({ appleOn: true, connected: true, enabled: { ...ALL, favorites: true }, entry: { state: 'done', items: [] } }), 'empty');
 assert.equal(libLogic.favoritesState({ appleOn: true, connected: true, enabled: { ...ALL, favorites: true }, entry: { state: 'done', items: [{}] } }), 'done');
 // Detail header values come only from what is known.
 const r = { ref: ref('playlist', 'p1', 'library'), title: 'Mix', sub: 'Curator' };
 let m = libLogic.detailMeta(r, { state: 'done', cursor: 'k2', items: [{ kind: 'song', track: { durationMs: 200000 } }, { kind: 'song', track: { durationMs: 240000 } }] });
 assert.deepEqual(m.chips, ['2 songs shown']);
 assert.equal(m.footer, '');
 assert.equal(m.kind, 'Playlist');
 m = libLogic.detailMeta(r, { state: 'done', cursor: null, items: [{ kind: 'song', track: { durationMs: 200000 } }, { kind: 'song', track: { durationMs: 240000 } }] });
 assert.deepEqual(m.chips, ['2 songs', '7 min']);
 assert.equal(m.footer, '2 songs · 7 min');
 m = libLogic.detailMeta(r, { state: 'done', cursor: null, items: [{ kind: 'song', track: { durationMs: 200000 } }, { kind: 'song', track: { durationMs: 0 } }] });
 assert.deepEqual(m.chips, ['2 songs'], 'an unknown duration never becomes a made-up total');
 assert.equal(m.footer, '2 songs');
 // The sidebar row only exists for a connected live account whose playlists read is on (or still unknown).
 assert.equal(libLogic.sidebarAppleRow(null), null);
 assert.equal(libLogic.sidebarAppleRow({ on: true, connected: false, enabled: null }), null);
 assert.equal(libLogic.sidebarAppleRow({ on: true, connected: true, enabled: { ...ALL, libraryPlaylists: false } }), null);
 assert.deepEqual(libLogic.sidebarAppleRow({ on: true, connected: true, enabled: { ...ALL, libraryPlaylists: true }, state: 'done', count: 3 }), { id: 'apple.library.playlists', title: L.sidebarShortcut, source: 'apple', shortcut: true, count: 3 });
 assert.equal(libLogic.sidebarAppleRow({ on: true, connected: true, enabled: null, state: 'idle', count: null }).count, null);
});

// ---------- before Apple Music is on, or before an account ----------

test('with Apple Music off Library and Liked songs keep their exact local markup and no Apple row appears', () => {
 resetProviderState();
 setRoute({ name: 'library' });
 loadLibrary(DEMO);
 status('notInstalled');
 env.take();
 renderView({ keepFocus: true });
 const lib = view();
 assert.doesNotMatch(lib, /srctabs|Apple Music|data-act="libSource"/);
 assert.match(lib, /^<div class="pagehead"><div><h1>Library<\/h1><div class="meta">/);
 assert.match(lib, /<table class="tt covers" data-ctx="library"/);
 assert.match(lib, /data-act="like"/, 'local rows keep their hearts');
 setRoute({ name: 'liked' });
 renderView({ keepFocus: true });
 const liked = view();
 assert.doesNotMatch(liked, /likedFilter|Apple Music Favorites|data-act="likedFilter"/);
 assert.match(liked, /^<div class="pagehead"><div><h1>Liked songs<\/h1><div class="meta">/);
 assert.match(liked, /data-act="playCtx" data-ctx="liked"/);
 renderPlaylists();
 assert.doesNotMatch(env.el('#pllist').innerHTML, /plshortcut|Apple Music playlists/);
 assert.equal(multiService(), false);
 assert.deepEqual(browses(), [], 'nothing about Apple Music is asked for');
});

test('signed out, Apple Music is a source that explains how to connect; connected without a browse state it waits', () => {
 connectApple();
 status('signedOut', { click: 4 });
 setRoute({ name: 'library', source: 'apple', section: 'songs' });
 env.take();
 renderView({ keepFocus: true });
 let html = view();
 assert.match(html, /<div class="titleline"><h1>Library<\/h1><div class="srctabs" role="group" aria-label="Library source"><button class="srctab" data-act="libSource" data-source="pc" data-fk="lib:src:pc" aria-pressed="false">On this PC<\/button><button class="srctab" data-act="libSource" data-source="apple" data-fk="lib:src:apple" aria-pressed="true">Apple Music<\/button><\/div><\/div>/);
 assert.equal((html.match(/data-act="libSection"/g) || []).length, 0, 'no section tabs while signed out');
 assert.ok(html.includes('<p>Connect Apple Music to see your recommendations and library.</p><button class="btn ghost" data-act="appleSettings" data-fk="set">Open Settings</button>'));
 assert.deepEqual(browses(), [], 'no request before an account is connected');
 // On this PC beside the signed-out Apple source stays the local table.
 renderView({ keepFocus: true });
 const pc = viewLibrary({ name: 'library', source: 'pc' });
 assert.match(pc, /data-ctx="library"/);
 assert.match(pc, /aria-pressed="true">On this PC<\/button>/);
 // Liked songs: All keeps the local likes first and gives the Apple heading the connect line.
 setRoute({ name: 'liked', filter: 'all' });
 renderView({ keepFocus: true });
 html = view();
 assert.match(html, /<h1>Liked songs<\/h1><div class="pilltabs" role="group" aria-label="Liked songs source">/);
 assert.ok(html.indexOf('id="like-pc"') < html.indexOf('id="like-apple"'), 'On this PC then Apple Music');
 assert.match(html, /<h2 id="like-apple">Apple Music<span class="srcsub">Favorites<\/span><\/h2>/);
 assert.ok(html.indexOf('Connect Apple Music to see your recommendations and library.') > html.indexOf('id="like-apple"'));
 assert.equal((html.match(/data-act="browseRetry"/g) || []).length, 0, 'signed out has no Retry');
 assert.deepEqual(browses(), []);
 // Connected, but the browse state has not arrived: the Apple library waits with static rows and asks nothing yet.
 status('connected');
 setRoute({ name: 'library', source: 'apple', section: 'songs' });
 renderView({ keepFocus: true });
 html = view();
 assert.match(html, /aria-busy="true"><div class="askrows"/);
 assert.deepEqual(browses(), []);
 // The sidebar's Apple row appears as soon as the account is confirmed, without a count until the list loads.
 renderPlaylists();
 assert.match(env.el('#pllist').innerHTML, /class="plrow plshortcut" data-act="appleSidebarPlaylists" data-id="apple\.library\.playlists" data-fk="pl:apple:shortcut"><span class="art plappleart" aria-hidden="true"><svg class="svc-logo"/);
 assert.match(env.el('#pllist').innerHTML, /Apple Music playlists<\/span><span class="s plsub"><span class="cnt">Apple Music<\/span>/);
});

// ---------- Apple Music Library: songs ----------

test('Library Apple Music songs ask once, keep source order and duplicates, and leave uploads visible with Play disabled', () => {
 connectApple();
 openLibrary('songs', 'apple');
 assert.deepEqual(browses(), [{ view: 'librarySongs', refresh: false }], 'the chosen section is read once');
 const first = lastId('librarySongs');
 renderView({ keepFocus: true });
 let html = view();
 assert.deepEqual(browses().length, 1, 'a redraw never asks again');
 assert.match(html, /aria-busy="true"><div class="askrows"/);
 assert.equal(env.el('#announce').textContent, W.loading);
 html = view();
 assert.match(html, /<div class="titleline"><h1>Library<\/h1><div class="srctabs"[^]*?aria-pressed="true">Apple Music<\/button><\/div><\/div>/);
 assert.match(html, /<div class="pilltabs" role="group" aria-label="Apple Music library"><button class="pilltab" data-act="libSection" data-section="songs" data-fk="lib:sec:songs" aria-pressed="true">Songs<\/button><button class="pilltab" data-act="libSection" data-section="playlists" data-fk="lib:sec:playlists" aria-pressed="false">Playlists<\/button><\/div>/, 'only the confirmed reads are offered');
 assert.doesNotMatch(html, /data-section="albums"|data-section="artists"/, 'Albums and Artists stay hidden until the host flags them');
 // Source order with a repeated occurrence and an upload-only row in the middle.
 page(first, 'librarySongs', [
  songRow(1, { pos: 0, key: 'a1' }), songRow(2, { pos: 1, key: 'a2', availability: 'uploadOnly', identity: { libraryUpload: 'i.2' } }),
  songRow(1, { pos: 2, key: 'a3' }), songRow(3, { pos: 3, key: 'a4', ms: 180000 })
 ]);
 html = view();
 assert.deepEqual(titlesOf(html), ['Song 1', 'Song 2', 'Song 1', 'Song 3'], 'Apple order and the repeated song stay');
 assert.equal((html.match(/<table class="tt covers atable" aria-label="Apple Music Songs">/g) || []).length, 1);
 assert.match(html, /<div class="meta">4 songs<\/div>/);
 assert.doesNotMatch(html, /data-act="like"/, 'Apple rows never carry a local heart');
 assert.doesNotMatch(html, /data-act="playCtx"|data-act="shuffleCtx"/, 'no local Play all mixes into the Apple table');
 const body = tableOf(html);
 const rows = [...body.matchAll(/<tr [^>]*>.*?<\/tr>/g)].map(m => m[0]);
 assert.equal(rows.length, 4);
 assert.match(rows[0], /data-fk="i0"><td class="n"><span class="num">1<\/span>.*<button class="rowplay" data-act="applePlayRow"[^>]*aria-label="Play Song 1">/);
 assert.match(rows[0], /data-act="appleMore"[^>]*data-fk="i0:m"[^>]*aria-label="More options for Song 1"/);
 assert.match(rows[1], /data-fk="i1" class="off">.*<button class="rowplay" data-act="applePlayRow"[^>]*aria-label="Play Song 2" disabled aria-describedby="arn1">.*<div class="ar note" id="arn1">This song can&#39;t play in Banana\.<\/div>/);
 assert.doesNotMatch(rows[1], /appleMore/, 'an upload has no queue menu');
 assert.match(rows[2], /data-song="x\d+" data-ai="a\d+" data-fk="i2"><td class="n"><span class="num">3<\/span>.*aria-label="Play Song 1">/, 'the repeated Song 1 is a separate row with its own play control');
 // Playing the repeated occurrence starts at that occurrence, not at the first Song 1.
 env.take();
 const thirdAi = /data-ai="(a\d+)" data-fk="i2"/.exec(rows[2])[1];
 assert.equal(browseRowPlay({ dataset: { ai: thirdAi } }), true);
 let calls = env.take().filter(c => c[0] === 'playNow' || c[0] === 'playNext');
 assert.deepEqual(calls.map(c => [c[0], c[1].track.identity.catalog]), [['playNow', 'c1'], ['playNext', 'c3']], 'only the rows after the picked occurrence follow it');
 // A keyboard Enter on the upload row does nothing.
 env.take();
 const uploadAi = /data-ai="(a\d+)" data-fk="i1"/.exec(rows[1])[1];
 browseRowPlay({ dataset: { ai: uploadAi } });
 assert.deepEqual(env.take(), [], 'an upload row never plays');
 // The row More menu adds that single song to the queue.
 env.take();
 browseAct('appleMore', el(/data-act="appleMore" data-ai="(a\d+)"[^>]*aria-label="More options for Song 3"/.exec(view())[1]));
 assert.equal(env.el('#menu')._onPick !== null, true);
 env.el('#menu')._onPick('queue');
 calls = env.take().filter(c => c[0] === 'playNext');
 assert.deepEqual(calls.map(c => c[1].track.title), ['Song 3']);
});

test('Library Apple Music Load more appends without duplicates, asks with the verified cursor and focuses the first new row', () => {
 connectApple();
 openLibrary('songs', 'apple');
 const id = lastId('librarySongs');
 page(id, 'librarySongs', [songRow(1, { pos: 0, key: 'k1' }), songRow(2, { pos: 1, key: 'k2' })], { next_cursor: 'n2' });
 let html = view();
 assert.match(html, /<div class="amore"><button class="btn ghost" data-act="appleLoadMore" data-ai="a\d+" data-fk="lm">Load more<\/button><\/div>/);
 env.take();
 const moreAi = /data-act="appleLoadMore" data-ai="(a\d+)"/.exec(html)[1];
 browseAct('appleLoadMore', el(moreAi));
 assert.deepEqual(browses(), [{ view: 'librarySongs', cursor: 'n2', refresh: false }], 'Load more sends the host cursor, never an index');
 const second = lastId('librarySongs');
 env.el('#announce').textContent = 'other';
 // New page: one duplicate (k2) and three fresh rows. The first fresh row is item index 2.
 const focused = withDrawnFocus(() => {
  page(second, 'librarySongs', [songRow(2, { pos: 1, key: 'k2' }), songRow(3, { pos: 2, key: 'k3' }), songRow(4, { pos: 3, key: 'k4' }), songRow(5, { pos: 4, key: 'k5' })], { more: true });
 });
 assert.deepEqual(focused, [['tr', 'i2']], 'focus lands on the first row the new page added');
 assert.equal(env.el('#announce').textContent, '3 items added');
 html = view();
 assert.deepEqual(titlesOf(html), ['Song 1', 'Song 2', 'Song 3', 'Song 4', 'Song 5'], 'a repeated occurrence is dropped while order holds');
 // A final page with nothing new ends Load more instead of asking for the same page again.
 assert.doesNotMatch(html, /appleLoadMore/);
});

test('a failed or offline Apple library section keeps its heading and offers a scoped Retry; expired asks to reconnect', () => {
 connectApple();
 openLibrary('songs', 'apple');
 let id = lastId('librarySongs');
 failed(id, 'librarySongs', 'offline');
 env.el('#announce').textContent = 'other';
 let html = view();
 assert.match(html, /<h1>Library<\/h1>/);
 assert.match(html, /<div class="amsg"><p role="status">You&#39;re offline\. Apple Music playback needs a connection\.<\/p><button class="btn ghost" data-act="browseRetry" data-ai="a\d+" data-fk="retry:librarySongs">Retry<\/button><\/div>/);
 env.take();
 browseAct('browseRetry', el(/data-act="browseRetry" data-ai="(a\d+)"/.exec(view())[1]));
 assert.deepEqual(browses(), [{ view: 'librarySongs', refresh: false }], 'Retry reads just this section again');
 assert.equal(env.el('#announce').textContent, W.loading, 'the retry announces loading once');
 id = lastId('librarySongs');
 failed(id, 'librarySongs', 'expired');
 html = view();
 assert.match(html, /<div class="amsg"><p role="status">Reconnect Apple Music in Settings\.<\/p><button class="btn ghost" data-act="appleSettings" data-fk="set">Open Settings<\/button><\/div>/);
 assert.doesNotMatch(html, /browseRetry/, 'an expired sign in goes to Settings, not a Retry loop');
 // Local Library stays usable whatever the Apple section does.
 assert.match(viewLibrary({ name: 'library', source: 'pc' }), /data-ctx="library"/);
});

// ---------- Apple Music Library: playlists, albums, artists ----------

test('Library Apple Music playlists use plcard tiles with Play and More, open their detail and feed the sidebar shortcut', () => {
 connectApple();
 openLibrary('playlists', 'apple');
 const id = lastId('libraryPlaylists');
 page(id, 'libraryPlaylists', [
  card('playlist', 'p1', 'Road Trip', 'Curated by Sam', { ns: 'library', trackCount: 12 }),
  card('playlist', 'p2', 'Quiet Mix', null, { ns: 'library' })
 ]);
 let html = view();
 assert.deepEqual(browses(), [{ view: 'libraryPlaylists', refresh: false }]);
 assert.match(html, /<div class="plcards"><div class="card aplcard"><button class="plcard open" data-act="appleOpen" data-ai="a\d+" data-fk="i0:o" aria-label="Open Road Trip">/);
 assert.match(html, /data-act="appleOpen"[^>]*aria-label="Open Road Trip"[^>]*>.*<span class="t ellipsis db">Road Trip<\/span><span class="s ellipsis db">Curated by Sam<\/span>/);
 assert.match(html, /data-act="applePlay" data-ai="a\d+" data-fk="i0:p" aria-label="Play Road Trip"/, 'a separate Play control');
 assert.match(html, /data-act="appleMore" data-ai="a\d+" data-fk="i0:m" aria-haspopup="menu" aria-expanded="false" aria-label="More options for Road Trip"/, 'a More menu');
 assert.match(html, /aria-label="Open Quiet Mix"[^>]*>.*<span class="t ellipsis db">Quiet Mix<\/span><span class="s ellipsis db">Apple Music<\/span>/, 'no curator means Apple Music, never an invented name or count');
 assert.match(html, /<div class="meta">2 playlists<\/div>/);
 // The sidebar has one Apple Music playlists row whose subtitle now shows the loaded, complete count.
 renderPlaylists();
 let side = env.el('#pllist').innerHTML;
 assert.equal((side.match(/class="plrow plshortcut"/g) || []).length, 1);
 assert.match(side, /<span class="t ellipsis db">Apple Music playlists<\/span><span class="s plsub"><span class="cnt">2 playlists<\/span>/);
 assert.ok(!Lib.playlists.has('apple.library.playlists'), 'the shortcut is a view, not a library playlist');
 assert.equal(JSON.stringify(localStorage).includes('apple.library.playlists'), false, 'and it never reaches saved state');
 // The shortcut row follows the existing search and multi-service menu once another service is connected.
 PLS.filter = 'golden';
 renderPlaylists();
 assert.doesNotMatch(env.el('#pllist').innerHTML, /plshortcut/, 'sidebar search filters the Apple row by its title');
 PLS.filter = '';
 renderPlaylists();
 Lib.playlists.set('spotify.pl.one', { id: 'spotify.pl.one', title: 'Spotify list', source: 'spotify', cover: ['orb', '#333333', '#444444', '#555555'], songIds: [] });
 assert.deepEqual(connectedServices(), ['apple', 'spotify'], 'a live Apple account counts as a connected service beside a provider playlist');
 assert.equal(multiService(), true);
 assert.ok(playlistMenuItems().some(i => i.id === 'show:apple' && i.label === 'Apple Music'));
 assert.equal(applyPlaylistMenuChoice('show:apple'), true);
 side = env.el('#pllist').innerHTML;
 assert.match(env.el('#plFilterPill').innerHTML, /plfilter-t">Only Apple Music<\/span>/);
 assert.match(side, /plshortcut/, 'filtering to Apple Music keeps its row');
 assert.doesNotMatch(side, /Spotify list/);
 applyPlaylistMenuChoice('show:all');
 assert.equal(applyPlaylistMenuChoice('group:service'), true);
 side = env.el('#pllist').innerHTML;
 assert.match(side, /<section class="plgroup" aria-label="Apple Music"><button class="plgroup-head" data-act="plToggleGroup" data-group="apple"[^]*?<\/button><div class="plgroup-rows" id="plgroup-apple"[^>]*><button class="plrow plshortcut"/);
 assert.match(side, /data-group="spotify"/, 'the other service keeps its own group');
 assert.match(side, /data-group="banana"/, 'local Banana playlists keep their own group');
 applyPlaylistMenuChoice('group:service');
 applyPlaylistMenuChoice('show:all');
 Lib.playlists.delete('spotify.pl.one');
 // Opening a tile goes to its Apple playlist detail with the typed library reference.
 env.take();
 browseAct('appleOpen', el(tok('appleOpen', 'Open Road Trip')));
 assert.equal(router.route.name, 'appleList');
 assert.equal(router.route.view, 'playlistTracks');
 assert.deepEqual(router.route.ref, ref('playlist', 'p1', 'library'));
 assert.deepEqual(browses(), [{ view: 'playlistTracks', detail: ref('playlist', 'p1', 'library'), refresh: false }]);
});

test('Library albums and artists stay hidden until flagged, then draw album cards, artist circles and library artist albums', () => {
 const on = { ...ALL, libraryAlbums: true, libraryArtists: true, artistAlbums: true };
 connectApple(on);
 openLibrary('albums', 'apple');
 assert.deepEqual(browses(), [{ view: 'libraryAlbums', refresh: false }]);
 let id = lastId('libraryAlbums');
 page(id, 'libraryAlbums', [card('album', 'a1', 'Blonde', 'Frank Ocean', { ns: 'library' }), card('album', 'a2', 'Quiet Album', null, { ns: 'library' })]);
 let html = view();
 assert.match(html, /data-section="songs"[^>]*>Songs<\/button><button class="pilltab" data-act="libSection" data-section="albums"[^>]*aria-pressed="true">Albums<\/button><button class="pilltab" data-act="libSection" data-section="artists"[^>]*>Artists<\/button><button class="pilltab" data-act="libSection" data-section="playlists"[^>]*>Playlists<\/button>/);
 assert.match(html, /<div class="shelf agrid" data-cols="6"><div class="card acard"><button class="open" data-act="appleOpen" data-ai="a\d+" data-fk="i0:o" aria-label="Open Blonde">/);
 assert.match(html, /aria-label="Play Blonde"/);
 assert.match(html, /<div class="meta">2 albums<\/div>/);
 // Artists are circles with the placeholder avatar, never square cards: the library artist carries only its name.
 openLibrary('artists', 'apple');
 assert.deepEqual(browses().slice(-1), [{ view: 'libraryArtists', refresh: false }]);
 id = lastId('libraryArtists');
 page(id, 'libraryArtists', [
  { kind: 'card', reference: ref('artist', 'lib1', 'library'), title: 'Mitski', subtitle: null, trackCount: null },
  { kind: 'card', reference: ref('artist', 'lib2', 'library'), title: 'Bedroom Band', subtitle: null, trackCount: null }
 ]);
 html = view();
 assert.match(html, /<div class="shelf" data-cols="7"><div class="circ" data-fk="i0"><button class="open" data-act="appleOpen" data-ai="a\d+" data-fk="i0:o" aria-label="Open Mitski"><span class="art ">.*viewBox="0 0 100 100".*<\/svg><\/span><\/button><span class="t ellipsis">Mitski<\/span><\/div>/);
 assert.match(html, /<div class="circ" data-fk="i1"><button class="open" data-act="appleOpen" data-ai="a\d+" data-fk="i1:o" aria-label="Open Bedroom Band">.*Bedroom Band<\/span><\/div>/);
 assert.doesNotMatch(html, /<img|data-act="applePlay"[^>]*aria-label="Play Mitski"/, 'no fake artist art and artists are not playable cards');
 env.take();
 browseAct('appleOpen', el(/data-act="appleOpen" data-ai="(a\d+)"/.exec(html)[1]));
 assert.equal(router.route.name, 'appleList');
 assert.equal(router.route.view, 'artistAlbums');
 assert.deepEqual(router.route.ref, ref('artist', 'lib1', 'library'));
 assert.deepEqual(browses().slice(-1), [{ view: 'artistAlbums', detail: ref('artist', 'lib1', 'library'), refresh: false }]);
 const artistAlbumsId = lastId('artistAlbums');
 page(artistAlbumsId, 'artistAlbums', [card('album', 'a4', 'Puberty 2', 'Mitski', { ns: 'library' })], { detail: ref('artist', 'lib1', 'library') });
 html = view();
 assert.match(html, /<div class="eyebrow">Apple Music artist<\/div><h1>Mitski<\/h1><div class="meta">1 album<\/div>/);
 assert.match(html, /<div class="shelf agrid" data-cols="6"><div class="card acard"><button class="open" data-act="appleOpen" data-ai="a\d+" data-fk="i0:o" aria-label="Open Puberty 2">/);
 back();
 assert.deepEqual(router.route, { name: 'library', source: 'apple', section: 'artists' });
 // Empty sections use their own copy.
 openLibrary('playlists', 'apple');
 page(lastId('libraryPlaylists'), 'libraryPlaylists', []);
 assert.ok(view().includes('<div class="empty"><p>' + esc(L.emptyPlaylists) + '</p></div>'));
});

// ---------- Apple playlist and album detail ----------

test('an Apple playlist detail header shows only supplied values, labels partial collections honestly and queues through Apple', () => {
 connectApple();
 openLibrary('playlists', 'apple');
 page(lastId('libraryPlaylists'), 'libraryPlaylists', [card('playlist', 'p9', 'Late Night', 'Curated by Apple Music', { ns: 'library' })]);
 browseAct('appleOpen', el(tok('appleOpen', 'Open Late Night')));
 const first = lastId('playlistTracks');
 const pref = ref('playlist', 'p9', 'library');
 let html = view();
 assert.equal(router.route.name, 'appleList');
 assert.match(html, /^<div class="colhead"><span class="art cover">.*?<\/span><div class="info"><div class="kind">Playlist<\/div><h1>Late Night<\/h1><div class="madeby">Curated by Apple Music<\/div><div class="chips"><span class="chip">Apple Music<\/span><\/div>/, 'loading keeps the cover, kind, title, supplied byline and provider only');
 assert.doesNotMatch(html, /Made by you|contenteditable|data-act="libToggle"|data-act="more"/, 'no local ownership controls on an Apple collection');
 assert.match(html, /aria-busy="true"><div class="askrows"/);
 // First page: four occurrences with a repeat and an upload; one more page exists.
 page(first, 'playlistTracks', [
  songRow(11, { pos: 0, key: 'o0', ms: 200000 }), songRow(12, { pos: 1, key: 'o1', availability: 'uploadOnly', identity: { libraryUpload: 'i.12' } }),
  songRow(11, { pos: 2, key: 'o2', ms: 220000 }), songRow(13, { pos: 3, key: 'o3', ms: 180000 })
 ], { detail: pref, next_cursor: 'k2' });
 html = view();
 assert.match(html, /<div class="kind">Playlist<\/div><h1>Late Night<\/h1><div class="madeby">Curated by Apple Music<\/div><div class="chips"><span class="chip">4 songs shown<\/span><span class="chip">Apple Music<\/span><\/div><div class="colacts"><button class="btn primary" data-act="appleListPlay"[^>]*data-fk="lp">.*Play loaded songs<\/button><button class="btn ghost" data-act="appleListShuffle"[^>]*data-fk="ls">.*Shuffle loaded songs<\/button><span class="spacer"><\/span><button class="roundbtn" data-act="appleMore"[^>]*data-fk="cm" aria-haspopup="menu" aria-expanded="false" aria-label="More options for Late Night">/);
 assert.doesNotMatch(html, /data-act="libToggle"|data-act="more" data-kind="playlist"|contenteditable|Made by you/, 'no local edits, library add, rename or heart controls');
 assert.doesNotMatch(html, /class="albfoot"/, 'no totals while a page is missing');
 assert.deepEqual(titlesOf(html), ['Song 11', 'Song 12', 'Song 11', 'Song 13'], 'order and the repeated occurrence stay');
 assert.match(tableOf(html), /<div class="ar note" id="arn1">This song can&#39;t play in Banana\.<\/div>/, 'the upload row stays visible with the honest note');
 assert.match(tableOf(html), /data-fk="i1" class="off">.*aria-label="Play Song 12" disabled/, 'its Play control is disabled');
 // Tint and cover come from the deterministic palette, never a remote address.
 assert.match(env.el('#tint').style.background, /^radial-gradient\(/);
 assert.doesNotMatch(html, /<img|https?:\/\//);
 // Load more appends the second half; now the header stops saying loaded and the footer uses known totals only.
 browseAct('appleLoadMore', el(/data-act="appleLoadMore" data-ai="(a\d+)"/.exec(html)[1]));
 const second = lastId('playlistTracks');
 assert.deepEqual(browses().slice(-1), [{ view: 'playlistTracks', detail: pref, cursor: 'k2', refresh: false }]);
 page(second, 'playlistTracks', [songRow(14, { pos: 4, key: 'o4', ms: 160000 })], { detail: pref, more: true });
 html = view();
 assert.match(html, /<div class="chips"><span class="chip">5 songs<\/span><span class="chip">16 min<\/span><span class="chip">Apple Music<\/span><\/div>/);
 assert.match(html, /data-act="appleListPlay"[^>]*data-fk="lp">.*Play<\/button><button class="btn ghost" data-act="appleListShuffle"[^>]*data-fk="ls">.*Shuffle<\/button>/, 'a complete collection uses Play and Shuffle');
 assert.match(html, /<\/table><div class="albfoot">5 songs · 16 min<\/div>$/);
 assert.doesNotMatch(html, /appleLoadMore/);
 // Collection More -> Add to queue queues every playable loaded row, in order, with no new request.
 env.take();
 browseAct('appleMore', el(/data-act="appleMore" data-ai="(a\d+)"/.exec(html)[1]));
 env.el('#menu')._onPick('queue');
 let calls = env.take();
 assert.deepEqual(calls.filter(c => c[0] === 'appleBrowse'), [], 'the loaded list is reused');
 assert.deepEqual(calls.filter(c => c[0] === 'playNext').map(c => c[1].track.identity.catalog), ['c14', 'c13', 'c11', 'c11'], 'playNext is sent last first; the upload is skipped and the repeat is kept');
 assert.deepEqual(calls.filter(c => c[0] === 'playNow'), [], 'Add to queue never interrupts current playback');
 // Row Play on the repeated occurrence starts at that occurrence.
 env.take();
 const rowAi = /data-ai="(a\d+)" data-fk="i2"/.exec(tableOf(view()))[1];
 browseRowPlay({ dataset: { ai: rowAi } });
 calls = env.take().filter(c => c[0] === 'playNow' || c[0] === 'playNext');
 assert.deepEqual(calls.map(c => [c[0], c[1].track.identity.catalog]), [['playNow', 'c11'], ['playNext', 'c14'], ['playNext', 'c13']], 'the picked third row starts the queue, with only what follows');
});

test('an Apple album detail from the Albums grid omits an unknown duration and escapes hostile supplied text', () => {
 connectApple({ ...ALL, libraryAlbums: true });
 openLibrary('albums', 'apple');
 page(lastId('libraryAlbums'), 'libraryAlbums', [card('album', 'a7', BAD, BAD, { ns: 'library' })]);
 const html = view();
 assert.ok(html.includes(ESCAPED), 'the hostile title and byline are text');
 assert.doesNotMatch(html, /<img src=x/);
 assert.match(html, /<div class="shelf agrid" data-cols="6"><div class="card acard"><button class="open" data-act="appleOpen"/, 'the albums library draws square cards');
 browseAct('appleOpen', el(/data-act="appleOpen" data-ai="(a\d+)"/.exec(html)[1]));
 assert.equal(router.route.name, 'appleList');
 const id = lastId('albumTracks');
 assert.deepEqual(router.route.ref, ref('album', 'a7', 'library'));
 page(id, 'albumTracks', [songRow(21, { pos: 0, ms: 200000 }), songRow(22, { pos: 1, ms: 0 })], { detail: ref('album', 'a7', 'library') });
 const det = view();
 assert.match(det, /<div class="kind">Album<\/div><h1>/);
 assert.match(det, /<div class="chips"><span class="chip">2 songs<\/span><span class="chip">Apple Music<\/span><\/div>/, 'one unknown duration removes the total, not the song count');
 assert.match(det, /<div class="albfoot">2 songs<\/div>$/);
 back();
 assert.equal(router.route.name, 'library');
 assert.equal(router.route.source, 'apple');
 assert.equal(router.route.section, 'albums');
});

// ---------- Liked songs and Apple Music Favorites ----------

test('Liked songs with Favorites unproven shows the withheld line with no Retry and keeps every local like usable', () => {
 connectApple({ ...ALL, favorites: false });
 setRoute({ name: 'liked', filter: 'all' });
 env.take();
 renderView({ keepFocus: true });
 let html = view();
 assert.match(html, /<h1>Liked songs<\/h1><div class="pilltabs" role="group" aria-label="Liked songs source"><button class="pilltab" data-act="likedFilter" data-filter="all" data-fk="liked:f:all" aria-pressed="true">All<\/button><button class="pilltab" data-act="likedFilter" data-filter="pc" data-fk="liked:f:pc" aria-pressed="false">On this PC<\/button><button class="pilltab" data-act="likedFilter" data-filter="apple" data-fk="liked:f:apple" aria-pressed="false">Apple Music<\/button><\/div>/);
 assert.ok(html.indexOf('id="like-pc"') < html.indexOf('id="like-apple"'), 'On this PC heading before Apple Music');
 assert.match(html, /<h2 id="like-pc">On this PC<\/h2><span class="groupacts"><button class="linkbtn" data-act="playCtx" data-ctx="liked:pc" data-fk="liked:g:pc:play">Play all<\/button>/);
 const localTable = /id="like-pc"[^]*?<\/section>/.exec(html)[0];
 assert.match(localTable, /<table class="tt covers" data-ctx="liked:pc"/);
 assert.match(localTable, /data-act="like"/, 'local rows keep working hearts');
 assert.match(html, /<section class="likesrc" aria-labelledby="like-apple"><div class="sechead"><h2 id="like-apple">Apple Music<span class="srcsub">Favorites<\/span><\/h2><\/div><div class="amsg"><p>Apple Music favorites are unavailable in Banana\.<\/p><\/div><\/section>/);
 assert.doesNotMatch(html, /browseRetry|data-act="appleListPlay"/, 'withheld Favorites has no Retry and no invented rows or actions');
 assert.deepEqual(browses(), [], 'an unproven favorites feed is never requested');
 // The dedicated Apple Music filter states the same withheld line in the page body.
 setRoute({ name: 'liked', filter: 'apple' });
 renderView({ keepFocus: true });
 html = view();
 assert.match(html, /data-filter="apple" data-fk="liked:f:apple" aria-pressed="true"/);
 assert.match(html, /<div class="amsg"><p>Apple Music favorites are unavailable in Banana\.<\/p><\/div>/);
 assert.doesNotMatch(html, /data-act="like"|appleListPlay|browseRetry/, 'no local hearts, play or Retry here');
 // On this PC is the old local list with its own actions.
 setRoute({ name: 'liked', filter: 'pc' });
 renderView({ keepFocus: true });
 html = view();
 assert.match(html, /<div class="acts"><button class="btn primary" data-act="playCtx" data-ctx="liked:pc" data-fk="liked:top:play">.*Play all<\/button><button class="btn ghost" data-act="shuffleCtx" data-ctx="liked:pc" data-fk="liked:top:shuffle">.*Shuffle<\/button><\/div>/);
 assert.doesNotMatch(html, /like-apple|Apple Music Favorites/);
 assert.equal(viewLiked({ name: 'liked', filter: 'pc' }), viewLiked({ name: 'liked', filter: 'pc' }));
});

test('with Favorites enabled, All puts local likes first and Apple Favorites second, separate and read-only, with Apple queueing', () => {
 connectApple({ ...ALL, favorites: true });
 setRoute({ name: 'liked', filter: 'all' });
 env.take();
 renderView({ keepFocus: true });
 assert.deepEqual(browses(), [{ view: 'favorites', refresh: false }], 'Favorites is read once when its view is advertised');
 const id = lastId('favorites');
 renderView({ keepFocus: true });
 let html = view();
 assert.deepEqual(browses().length, 1, 'a redraw never asks again');
 assert.match(html, /aria-busy="true"><div class="askrows"/);
 // Favorites: Apple order, one repeated song, one upload-only favorite. Deliberately shares a title with a local like.
 const dup = localLikedIds()[0];
 const dupTitle = song(dup).title;
 page(id, 'favorites', [
  songRow(41, { pos: 0, key: 'f0', title: dupTitle, artist: 'Apple Artist', album: 'Apple Album', ms: 210000 }), songRow(42, { pos: 1, key: 'f1', availability: 'uploadOnly', identity: { libraryUpload: 'i.42' }, ms: 180000 }),
  songRow(41, { pos: 2, key: 'f2', title: dupTitle, artist: 'Apple Artist', album: 'Apple Album', ms: 210000 }), songRow(43, { pos: 3, key: 'f3', ms: 190000 })
 ], { next_cursor: 'n2' });
 html = view();
 assert.ok(html.indexOf('id="like-pc"') < html.indexOf('id="like-apple"'), 'local likes come first');
 const pcPart = /<section class="likesrc" aria-labelledby="like-pc">[^]*?<\/section>/.exec(html)[0];
 const applePart = /<section class="likesrc" aria-labelledby="like-apple">[^]*?<\/section>/.exec(html)[0];
 assert.match(pcPart, /data-act="like"/, 'local rows keep local hearts');
 assert.match(pcPart, /data-act="playCtx" data-ctx="liked:pc" data-fk="liked:g:pc:play">Play all<\/button><button class="linkbtn" data-act="shuffleCtx" data-ctx="liked:pc" data-fk="liked:g:pc:shuffle">Shuffle<\/button>/, 'local group gets its own Play and Shuffle');
 assert.match(applePart, /<h2 id="like-apple">Apple Music<span class="srcsub">Favorites<\/span><\/h2><span class="groupacts"><button class="linkbtn" data-act="appleListPlay" data-ai="a\d+" data-fk="liked:g:apple:play">Play loaded songs<\/button><button class="linkbtn" data-act="appleListShuffle" data-ai="a\d+" data-fk="liked:g:apple:shuffle">Shuffle loaded songs<\/button><\/span>/);
 assert.doesNotMatch(applePart, /data-act="like"|data-act="playCtx"|data-act="shuffleCtx"/, 'Apple favorites are read-only and never local hearts or local lists');
 assert.equal((applePart.match(/data-act="like"/g) || []).length, 0);
 assert.deepEqual(titlesOf(applePart), [dupTitle, 'Song 42', dupTitle, 'Song 43'], 'Apple order and a repeated favorite stay separate from local likes');
 assert.ok(pcPart.includes(dupTitle) && applePart.includes(dupTitle), 'a shared title is never collapsed without a verified recording map');
 assert.match(tableOf(applePart), /<div class="ar note" id="arn1">This song can&#39;t play in Banana\.<\/div>/, 'an upload-only favorite stays visible with the honest note');
 // Apple group Play queues only playable favorites, through the Apple queue path, in order.
 env.take();
 browseAct('appleListPlay', el(/data-act="appleListPlay" data-ai="(a\d+)"/.exec(applePart)[1]));
 let calls = env.take().filter(c => c[0] === 'playNow' || c[0] === 'playNext');
 assert.deepEqual(calls.map(c => [c[0], c[1].track.identity.catalog]), [['playNow', 'c41'], ['playNext', 'c43'], ['playNext', 'c41']], 'only playable favorites go, repeat kept');
 // The Apple filter page mirrors the same rows with a header action and count.
 setRoute({ name: 'liked', filter: 'apple' });
 renderView({ keepFocus: true });
 html = view();
 assert.match(html, /<div class="meta">4 songs shown<\/div>/);
 assert.match(html, /<div class="acts"><button class="btn primary" data-act="appleListPlay" data-ai="a\d+" data-fk="liked:top:play">.*Play loaded songs<\/button><button class="btn ghost" data-act="appleListShuffle" data-ai="a\d+" data-fk="liked:top:shuffle">.*Shuffle loaded songs<\/button><\/div>/);
 assert.doesNotMatch(html, /like-pc|data-act="like"/);
 // Complete final page: Play and Shuffle labels drop "loaded", count loses "shown".
 browseAct('appleLoadMore', el(/data-act="appleLoadMore" data-ai="(a\d+)"/.exec(html)[1]));
 const next = lastId('favorites');
 assert.deepEqual(sentLog[sentLog.length - 1][1], { view: 'favorites', cursor: 'n2', refresh: false }, 'Load more sends the host cursor');
 page(next, 'favorites', [songRow(44, { pos: 4, key: 'f4', ms: 150000 })], { more: true });
 html = view();
 assert.match(html, /Play<\/button>.*Shuffle<\/button>/, 'complete list uses Play and Shuffle');
 assert.match(html, /<div class="meta">5 songs<\/div>/);
 assert.doesNotMatch(html, /appleLoadMore/);
});

test('Favorites states: empty, a host answering favoritesUnavailable, offline failure with Retry, and new-account clears', () => {
 connectApple({ ...ALL, favorites: true });
 openLiked('apple');
 let id = lastId('favorites');
 page(id, 'favorites', []);
 renderView({ keepFocus: true });
 let html = view();
 assert.ok(html.includes('<p class="scmsg">No Apple Music favorites yet.</p>'));
 assert.doesNotMatch(html, /browseRetry|appleListPlay/);
 // The host advertises favorites but answers favoritesUnavailable: settled withheld copy, no Retry, and no second request.
 connectApple({ ...ALL, favorites: true });
 openLiked('apple');
 id = lastId('favorites');
 failed(id, 'favorites', 'favoritesUnavailable');
 html = view();
 assert.match(html, /<div class="amsg"><p>Apple Music favorites are unavailable in Banana\.<\/p><\/div>/);
 assert.doesNotMatch(html, /browseRetry/, 'withheld Favorites offers no misleading Retry');
 env.take();
 renderView({ keepFocus: true });
 assert.deepEqual(browses(), [], 'no automatic retry of a withheld favorites feed');
 // A real network failure is retriable, scoped to Favorites.
 connectApple({ ...ALL, favorites: true });
 openLiked('apple');
 id = lastId('favorites');
 failed(id, 'favorites', 'offline');
 html = view();
 assert.match(html, /You&#39;re offline\. Apple Music playback needs a connection\.<\/p><button class="btn ghost" data-act="browseRetry" data-ai="a\d+" data-fk="retry:favorites">Retry<\/button>/);
 env.take();
 browseAct('browseRetry', el(/data-act="browseRetry" data-ai="(a\d+)"/.exec(view())[1]));
 assert.deepEqual(browses(), [{ view: 'favorites', refresh: false }]);
 page(lastId('favorites'), 'favorites', [songRow(51, { pos: 0, key: 'x0', availability: 'unavailable' })]);
 html = view();
 assert.match(html, /class="off">.*aria-label="Play Song 51" disabled.*This song can&#39;t play in Banana\./);
 assert.match(html, /<div class="meta">1 song<\/div>/);
 // Leaving the account clears every favorite row and returns Apple's views to their local parents in history.
 assert.ok(AB.songs.size > 0);
 status('signedOut');
 assert.equal(AB.cols.size, 0);
 assert.equal(AB.songs.size, 0);
 assert.equal(router.route.name, 'liked');
 assert.equal(router.route.filter, 'all', 'Liked songs falls back from the Apple filter to All');
 assert.equal(backStack.some(e => e.route && ((e.route.name === 'liked' && e.route.filter === 'apple') || (e.route.name === 'library' && e.route.source === 'apple'))), false, 'Apple library/liked entries leave history on disconnect');
 html = view();
 assert.doesNotMatch(html, /Song 51|data-act="like"[^>]*data-id="x/, 'no favorite rows survive');
 assert.match(html, /id="like-pc"[^]*?data-act="like"/, 'local likes stay usable');
 assert.equal(SIDEBAR.apple.connected, false);
});

// ---------- stale host references: refresh the owning feed once and retry ----------

test('a stale card in a Home shelf refreshes the recommendations feed and reopens the card once with its fresh handle', () => {
 openHome([shelf('g1', 'Made for you', [card('album', 'd1', 'First album', 'Artist')])]);
 browseAct('appleOpen', el(tok('appleOpen', 'Open First album')));
 const first = lastId('albumTracks');
 assert.deepEqual(browses().slice(-1), [{ view: 'albumTracks', detail: ref('album', 'd1'), refresh: false }]);
 env.take(); sentLog.length = 0;
 // The worker evicted the recommendations collection that issued this detail handle.
 failed(first, 'albumTracks', 'notFound', { detail: ref('album', 'd1') });
 assert.deepEqual(browses(), [{ view: 'recommendations', refresh: true }], 'the nested shelf card refreshes its owning feed with refresh:true');
 assert.match(view(), /aria-busy="true"><div class="askrows"/, 'the detail waits on its skeleton while the owning feed is fresh');
 const refresh = lastId('recommendations');
 env.take(); sentLog.length = 0;
 page(refresh, 'recommendations', [shelf('g9', 'Made for you', [card('album', 'd2', 'First album', 'Artist')])]);
 assert.deepEqual(browses(), [{ view: 'albumTracks', detail: ref('album', 'd2'), refresh: false }], 'the same card is opened again with the fresh handle');
 assert.equal(router.route.id, 'albumTracks:catalog.album.d2');
 assert.equal(router.route.ref.id, 'd2');
 page(lastId('albumTracks'), 'albumTracks', [songRow(501, { pos: 0, key: 'fresh-row' })], { detail: ref('album', 'd2') });
 let html = view();
 assert.match(html, /<div class="kind">Album<\/div><h1>First album<\/h1>/);
 assert.match(tableOf(html), /Song 501/);
 assert.doesNotMatch(html, /browseRetry/);
 back();
 assert.equal(router.route.name, 'home');
 assert.match(view(), /aria-label="Open First album"/, 'Back returns to the refreshed Home card');
});

test('Play on a card whose track read is stale refreshes the owning feed, reopens the tracks and starts them once', () => {
 openHome([shelf('g1', 'Mix', [card('album', 'p1', 'Play album', 'Artist')])]);
 env.take(); sentLog.length = 0;
 browseAct('applePlay', el(tok('applePlay', 'Play Play album')));
 assert.deepEqual(browses(), [{ view: 'albumTracks', detail: ref('album', 'p1'), refresh: false }], 'Play reads the collection tracks first');
 const first = lastId('albumTracks');
 env.take(); sentLog.length = 0;
 failed(first, 'albumTracks', 'notFound', { detail: ref('album', 'p1') });
 assert.deepEqual(browses(), [{ view: 'recommendations', refresh: true }], 'the owning feed is refreshed before the detail retry');
 const refresh = lastId('recommendations');
 env.take(); sentLog.length = 0;
 page(refresh, 'recommendations', [shelf('g9', 'Mix', [card('album', 'p2', 'Play album', 'Artist')])]);
 assert.deepEqual(browses(), [{ view: 'albumTracks', detail: ref('album', 'p2'), refresh: false }], 'the fresh handle is read once');
 assert.equal(router.route.name, 'home', 'Play never leaves the page');
 const retried = lastId('albumTracks');
 env.take(); sentLog.length = 0;
 page(retried, 'albumTracks', [songRow(71, { pos: 0, key: 'p-1' }), songRow(72, { pos: 1, key: 'p-2' })], { detail: ref('album', 'p2') });
 assert.deepEqual(env.take().filter(c => c[0] === 'playNow' || c[0] === 'playNext').map(c => [c[0], c[1].track.identity.catalog]),
  [['playNow', 'c71'], ['playNext', 'c72']], 'the queued Play waits for the fresh detail and runs once');
});

test('a stale card directly in Recently played refreshes that top-level feed and reopens its fresh handle', () => {
 openHome([], [card('album', 'r1', 'Recent album', 'Artist')]);
 browseAct('appleOpen', el(tok('appleOpen', 'Open Recent album')));
 const first = lastId('albumTracks');
 env.take(); sentLog.length = 0;
 failed(first, 'albumTracks', 'stale', { detail: ref('album', 'r1') });
 assert.deepEqual(browses(), [{ view: 'recent', refresh: true }], 'the direct Recent card refreshes the recent feed');
 const refresh = lastId('recent');
 env.take(); sentLog.length = 0;
 page(refresh, 'recent', [card('album', 'r2', 'Recent album', 'Artist')]);
 assert.deepEqual(browses(), [{ view: 'albumTracks', detail: ref('album', 'r2'), refresh: false }]);
 assert.equal(router.route.ref.id, 'r2');
 page(lastId('albumTracks'), 'albumTracks', [songRow(502, { pos: 0, key: 'recent-row' })], { detail: ref('album', 'r2') });
 assert.match(tableOf(view()), /Song 502/);
});

test('a stale detail recovery is bounded: a second refusal shows the honest item line with no Retry and no more requests', () => {
 openHome([shelf('g1', 'Mix', [card('album', 'e1', 'Gone album', 'Artist')])]);
 browseAct('appleOpen', el(tok('appleOpen', 'Open Gone album')));
 failed(lastId('albumTracks'), 'albumTracks', 'notFound', { detail: ref('album', 'e1') });
 const refresh = lastId('recommendations');
 env.take(); sentLog.length = 0;
 page(refresh, 'recommendations', [shelf('g1', 'Mix', [card('album', 'e2', 'Gone album', 'Artist')])]);
 assert.deepEqual(browses(), [{ view: 'albumTracks', detail: ref('album', 'e2'), refresh: false }]);
 const retry = lastId('albumTracks');
 env.take(); sentLog.length = 0;
 failed(retry, 'albumTracks', 'notFound', { detail: ref('album', 'e2') });
 assert.deepEqual(browses(), [], 'the owning feed is never refreshed a second time');
 const html = view();
 assert.match(html, /<div class="amsg"><p role="status">This Apple Music item is no longer available\.<\/p><\/div>/);
 assert.doesNotMatch(html, /browseRetry/, 'no Retry button sends the dead handle again');
 assert.equal(router.route.ref.id, 'e2');
});

test('a stale card whose refreshed feed no longer lists it ends on the honest item line without looping', () => {
 openHome([shelf('g1', 'Mix', [card('album', 'm1', 'Missing album', 'Artist')])]);
 browseAct('appleOpen', el(tok('appleOpen', 'Open Missing album')));
 failed(lastId('albumTracks'), 'albumTracks', 'notFound', { detail: ref('album', 'm1') });
 const refresh = lastId('recommendations');
 env.take(); sentLog.length = 0;
 page(refresh, 'recommendations', [shelf('g1', 'Mix', [card('album', 'other', 'Another album', 'Artist')])]);
 assert.deepEqual(browses(), [], 'no detail request is sent for a card that is gone');
 assert.match(view(), /This Apple Music item is no longer available\./);
 assert.doesNotMatch(view(), /browseRetry/);
 assert.equal(AB.cols.get('recommendations').state, 'done', 'the refreshed owning feed stays usable');
});

test('a play refused with notAllowed refreshes the owning library feed and retries the row play once from fresh rows', () => {
 connectApple();
 openLibrary('songs', 'apple');
 page(lastId('librarySongs'), 'librarySongs', [songRow(31, { pos: 0, key: 'old1' }), songRow(32, { pos: 1, key: 'old2' })]);
 const ai = /data-ai="(a\d+)" data-fk="i0"/.exec(tableOf(view()))[1];
 env.take(); sentLog.length = 0; env.el('#toast').innerHTML = '';
 assert.equal(browseRowPlay({ dataset: { ai } }), true);
 assert.deepEqual(env.take().map(c => c[0]), ['playNow', 'playNext']);
 onBridge({ op: 'error', payload: { code: 'notAllowed' } });
 assert.deepEqual(browses(), [{ view: 'librarySongs', refresh: true }], 'the top-level library feed refreshes itself with refresh:true');
 assert.doesNotMatch(env.el('#toast').innerHTML, /Banana could not do that/, 'recovery replaces the generic error toast');
 const refresh = lastId('librarySongs');
 env.take(); sentLog.length = 0;
 page(refresh, 'librarySongs', [songRow(31, { pos: 0, key: 'new1' }), songRow(32, { pos: 1, key: 'new2' })]);
 assert.deepEqual(env.take().filter(c => c[0] === 'playNow' || c[0] === 'playNext').map(c => [c[0], c[1].track.identity.catalog]),
  [['playNow', 'c31'], ['playNext', 'c32']], 'the same action runs once from the fresh rows');
 assert.deepEqual(browses(), [], 'no second read until the retried action is refused');
 onBridge({ op: 'error', payload: { code: 'notAllowed' } });
 assert.equal(env.el('#toast').innerHTML, '<span>' + esc(W.itemGone) + '</span>', 'a second refusal says the item is gone');
 assert.deepEqual(browses(), [], 'the retry is bounded: no further refresh or play request');
});

test('a stale row play inside an album detail refreshes its owning Library feed, refreshes the detail and retries playback once', () => {
 connectApple({ ...ALL, libraryAlbums: true });
 openLibrary('albums', 'apple');
 page(lastId('libraryAlbums'), 'libraryAlbums', [card('album', 'a1', 'Blonde', 'Frank Ocean', { ns: 'library' })]);
 browseAct('appleOpen', el(tok('appleOpen', 'Open Blonde')));
 page(lastId('albumTracks'), 'albumTracks', [songRow(61, { pos: 0, key: 'a-old' })], { detail: ref('album', 'a1', 'library') });
 const ai = /data-ai="(a\d+)" data-fk="i0"/.exec(tableOf(view()))[1];
 env.take(); sentLog.length = 0; env.el('#toast').innerHTML = '';
 assert.equal(browseRowPlay({ dataset: { ai } }), true);
 env.take();
 onBridge({ op: 'error', payload: { code: 'notAllowed' } });
 assert.deepEqual(browses(), [{ view: 'libraryAlbums', refresh: true }], 'the owning library albums feed is refreshed');
 const feedRefresh = lastId('libraryAlbums');
 env.take(); sentLog.length = 0;
 page(feedRefresh, 'libraryAlbums', [card('album', 'a2', 'Blonde', 'Frank Ocean', { ns: 'library' })]);
 assert.deepEqual(browses(), [{ view: 'albumTracks', detail: ref('album', 'a2', 'library'), refresh: true }], 'the detail is refreshed with the fresh album handle');
 assert.equal(router.route.ref.id, 'a2');
 const detailRefresh = lastId('albumTracks');
 env.take(); sentLog.length = 0;
 page(detailRefresh, 'albumTracks', [songRow(61, { pos: 0, key: 'a-fresh' })], { detail: ref('album', 'a2', 'library') });
 assert.deepEqual(env.take().filter(c => c[0] === 'playNow' || c[0] === 'playNext').map(c => [c[0], c[1].track.identity.catalog]),
  [['playNow', 'c61']], 'playback is retried once from the refreshed detail rows');
 assert.match(tableOf(view()), /Song 61/);
});

// ---------- history, focus, settings and layout guards ----------

test('Library source and section and Liked filters live in history; Back and Forward restore them and their controls are focus keys', () => {
 connectApple();
 openLibrary('songs', 'apple');
 assert.deepEqual(router.route, { name: 'library', source: 'apple', section: 'songs' });
 go(libLogic.libRoute('apple', 'playlists'));
 assert.deepEqual(router.route, { name: 'library', source: 'apple', section: 'playlists' });
 go({ name: 'library', source: 'pc' });
 assert.deepEqual(router.route, { name: 'library', source: 'pc' });
 back();
 assert.deepEqual(router.route, { name: 'library', source: 'apple', section: 'playlists' });
 assert.match(view(), /data-section="playlists" data-fk="lib:sec:playlists" aria-pressed="true"/);
 back();
 assert.deepEqual(router.route, { name: 'library', source: 'apple', section: 'songs' });
 assert.match(view(), /data-source="apple" data-fk="lib:src:apple" aria-pressed="true"/);
 fwd();
 assert.equal(router.route.section, 'playlists');
 openLiked('all');
 go(libLogic.likedRoute('pc'));
 go(libLogic.likedRoute('apple'));
 back();
 assert.deepEqual(router.route, { name: 'liked', filter: 'pc' });
 assert.match(view(), /data-filter="pc" data-fk="liked:f:pc" aria-pressed="true"/);
 fwd();
 assert.deepEqual(router.route, { name: 'liked', filter: 'apple' });
 // Every new control has a stable data-fk and the main.js click wiring maps it to the route helpers.
 const main = read('ui/js/main.js');
 assert.match(main, /case 'libSource': go\(libRoute\(b\.dataset\.source === 'apple' \? 'apple' : 'pc', 'songs'\)\); break;/);
 assert.match(main, /case 'libSection': if \(route\.name === 'library' && route\.source === 'apple'\) go\(libRoute\('apple', b\.dataset\.section\)\); break;/);
 assert.match(main, /case 'likedFilter': go\(likedRoute\(b\.dataset\.filter\)\); break;/);
 assert.match(main, /case 'appleSidebarPlaylists': go\(libRoute\('apple', 'playlists'\)\); break;/);
 assert.match(main, /AB\.onSidebar = renderPlaylists;/);
 // A new account generation voids the old pages: the current route (Liked at Apple Music) asks Favorites for the new generation.
 env.take();
 const oldGen = GEN;
 GEN = oldGen + 9;
 status('unavailable'); status('connected');
 bstate(GEN, { ...ALL, favorites: true });
 assert.equal(AB.gen, GEN);
 assert.deepEqual(browses(), [{ view: 'favorites', refresh: false }], 'the new generation reads its own favorites');
 // Leave no pending browse timer behind for the test process to wait on.
 status('notInstalled');
});

test('styles and semantics: source/filter controls, Apple cards, upload rows and detail headers hold at every width', () => {
 const css = read('ui/styles/components.css'), resp = read('ui/styles/responsive.css');
 assert.match(css, /\.srctab\{[^}]*color:var\(--text2\)/);
 assert.match(css, /\.srctab\[aria-pressed="true"\]\{background:var\(--accent-soft\);color:var\(--accent-text\);font-weight:600\}/);
 assert.match(css, /\.pilltab\[aria-pressed="true"\]\{background:var\(--s5\);color:var\(--accent-text\);font-weight:600\}/);
 assert.match(css, /\.tt tbody tr\.off \.n \.rowplay,\.tt tbody tr\.off:hover \.n \.rowplay,\.tt tbody tr\.off:focus-within \.n \.rowplay\{display:none\}/);
 assert.match(css, /\.tt tbody tr\.off:hover \.n \.num,\.tt tbody tr\.off:focus-within \.n \.num\{visibility:visible\}/);
 assert.match(css, /\.aplcard \.plcard\{display:flex;align-items:center;gap:16px;width:100%;height:96px;padding:0 12px;border-radius:12px;background:var\(--s4\);text-align:left/);
 assert.match(css, /\.aplcard \.hoverplay\{top:26px;right:48px;width:44px;height:44px\}/);
 assert.match(css, /\.plrow \.art\.plappleart\{display:grid;place-items:center;background:var\(--s4\)\}/);
 assert.match(css, /@media \(hover:none\)\{\.card \.hoverplay,\.cardmore,\.tt \.lk \.iconbtn\{opacity:1;transform:none\}\}/, 'touch keeps card and row controls visible');
 const at760 = resp.slice(resp.indexOf('@container main (max-width:760px){'), resp.indexOf('\n}', resp.indexOf('@container main (max-width:760px){')));
 assert.match(at760, /\n \.tt th\.al,\.tt td\.al\{display:none\}/, 'the Album column leaves at 760px rather than squeezing');
 assert.match(at760, /\n \.colhead\{flex-direction:column;align-items:flex-start\}/, 'Apple detail headers stack at 760px');
 assert.match(at760, /\n \.colacts\{flex-wrap:wrap\}/, 'and their actions wrap');
 const at1000 = resp.slice(resp.indexOf('@container main (max-width:1000px){'), resp.indexOf('\n}', resp.indexOf('@container main (max-width:1000px){')));
 assert.match(at1000, /\.plcards\{grid-template-columns:repeat\(2,minmax\(0,1fr\)\)\}/, 'playlist tiles keep two columns on narrow panes');
 assert.match(at760, /\.aplcard \.hoverplay\{top:30px;right:44px;width:36px;height:36px\}/);
 // Every Apple Library/Liked row is built through esc(): hostile text stays text and no inline handlers or scripts appear.
 const src = read('ui/js/views/appleLibrary.js') + read('ui/js/views/appleBrowse.js') + read('ui/js/views/library.js') + read('ui/js/logic/appleLibrary.js');
 assert.doesNotMatch(src, /\son[a-z]+\s*=|<script|javascript:|style\s*=/i);
 assert.match(read('ui/js/views/appleBrowse.js'), /const t = esc\(it\.track\.title\)/, 'row titles are escaped');
 assert.match(read('ui/js/views/appleLibrary.js'), /esc\(it\.title\)/, 'card and artist labels are escaped');
 // The Apple Library/Liked helper modules are preloaded like every other page module.
 const page = read('ui/index.html');
 for (const mod of ['/js/logic/appleLibrary.js', '/js/views/appleLibrary.js']) assert.ok(page.includes('<link rel="modulepreload" href="' + mod + '">'), mod + ' is preloaded');
 // The local Apple Settings link still lands on Accounts, and Settings at Library still works.
 openSettingsAt('library');
 assert.match(env.el('#settings').innerHTML, /aria-labelledby="tab-library"/);
 closeSettings();
});
