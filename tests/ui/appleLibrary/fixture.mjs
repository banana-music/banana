import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { installEnv } from '../env.mjs';

const env = installEnv();
globalThis.innerWidth = 1920; globalThis.innerHeight = 1080;
const { onBridge, A, QUEUE_CAP } = await import('../../../ui/js/host.js');
const { S, Lib, song, loadLibrary, store, KEY, APPLE_SAVED_KEY, save, flushSave } = await import('../../../ui/js/state.js');
const { DEMO } = await import('../../../ui/js/demo.js');
loadLibrary(DEMO);
const wire = await import('../../../ui/js/logic/appleWire.js');
const words = await import('../../../ui/js/logic/appleText.js');
const libLogic = await import('../../../ui/js/logic/appleLibrary.js');
const browse = await import('../../../ui/js/appleBrowse.js');
const { AB, browseAct, browseRowPlay } = browse;
const providers = await import('../../../ui/js/providers.js');
const { SIDEBAR, connectedServices, multiService, resetProviderState } = providers;
const router = await import('../../../ui/js/router.js');
const { setRoute, go, back, fwd, backStack, fwdStack } = router;
const { renderView } = await import('../../../ui/js/views/index.js');
const { viewLibrary, viewLiked, localLikedIds } = await import('../../../ui/js/views/library.js');
const { renderPlaylists, PLS, applyPlaylistMenuChoice, playlistMenuItems, renderPlSearch } = await import('../../../ui/js/views/sidebar.js');
const { openSettingsAt, closeSettings } = await import('../../../ui/js/views/settings.js');
const { esc } = await import('../../../ui/js/ui/dom.js');
const rowMenus = await import('../../../ui/js/rowMenus.js');

const L = words.LIBRARY_LINES, W = words.BROWSE_LINES;
// As main.js wires it: the browse layer redraws the sidebar when its Apple rows change.
AB.onSidebar = renderPlaylists;
const BAD = '"><img src=x onerror=alert(1)>';
const ESCAPED = '&quot;&gt;&lt;img src=x onerror=alert(1)&gt;';
const read = rel => readFileSync(new URL('../../../' + rel, import.meta.url), 'utf8');
const view = () => env.el('#view').innerHTML;
env.el('#view').clientWidth = 1340;

let nextId = 700;
const sentLog = [];
window.banana.appleBrowse = payload => { const id = ++nextId; env.calls.push(['appleBrowse', payload]); sentLog.push([id, payload]); return id; };
const browses = () => env.calls.filter(c => c[0] === 'appleBrowse').map(c => c[1]);
const lastId = v => { for (let i = sentLog.length - 1; i >= 0; i--) if (sentLog[i][1].view === v) return sentLog[i][0]; return null; };

const ALL = { recommendations: true, recent: true, librarySongs: true, favorites: false, libraryPlaylists: true, libraryAlbums: false, libraryArtists: false, playlistTracks: true, albumTracks: true, artistAlbums: false, search: false, genres: false, charts: false };
let GEN = 10;
function advanceGeneration(by = 1) { GEN += by; }
const status = (state, extra = {}) => onBridge({ op: 'appleStatus', payload: { state, ...extra } });
const bstate = (generation = GEN, enabled = ALL) => onBridge({ op: 'appleBrowseState', payload: { provider: 'appleMusic', generation, enabled } });
const ref = (kind, id, ns = 'catalog') => ({ provider: 'appleMusic', namespace: ns, kind, id });
const track = (n, extra = {}) => ({ identity: { catalog: 'c' + n }, libraryId: null, title: 'Song ' + n, artist: 'Artist ' + n, album: 'Album ' + n, durationMs: 200000, ...extra });
let occ = 0;
const songRow = (n, { pos, key, title, artist, album, ms, availability = 'playable', identity } = {}) => ({
 kind: 'song', occurrenceKey: key || ('w' + (++occ)), position: pos !== undefined ? pos : ++occ, availability,
 track: { identity: identity || { catalog: 'c' + n }, libraryId: null, title: title || ('Song ' + n), artist: artist || ('Artist ' + n), album: album === undefined ? ('Album ' + n) : album, durationMs: ms === undefined ? 200000 : ms }
});
const card = (kind, id, title, subtitle, extra = {}) => ({ kind: 'card', reference: ref(kind, id, extra.ns || 'catalog'), title, subtitle: subtitle === undefined ? ('Sub ' + id) : subtitle, trackCount: extra.trackCount === undefined ? null : extra.trackCount, ...(extra.catalogId !== undefined ? { catalogId: extra.catalogId } : {}) });
const shelf = (id, title, items) => ({ kind: 'shelf', reference: ref('shelf', id), title, items });
const colByView = new Map();
/* A page for the first read of a view gets a fresh collection key; a next page (extra.more) keeps the key of the
   collection already loading, as the host does. */
const page = (id, v, items, extra = {}) => {
 const { more, hold, ...rest } = extra;
 const key = more ? colByView.get(v) : 'k' + id;
 colByView.set(v, key);
 // The page asks for a next page by itself only after the host's cooldown. That wait is over at once here, unless hold
 // leaves it to the test's own clock.
 const waits = [], real = globalThis.setTimeout;
 if (!hold) globalThis.setTimeout = (f, ms, ...a) => {
  if (ms !== browse.BROWSE_FOLLOW_MS) return real(f, ms, ...a);
  const t = {};
  // The helper advances sidebar follows as before; newer quiet Library first-load follows can be stepped explicitly by
  // a test through hold or by calling the saved timer.
  if (v === browse.SIDEBAR_VIEW) waits.push([t, f]);
  return t;
 };
 try { answer(); } finally { globalThis.setTimeout = real; }
 for (const [t, f] of waits) if ([...AB.cols.values()].some(e => e.follow === t)) f();
 function answer() { onBridge({ op: 'appleBrowsePage', payload: { id, provider: 'appleMusic', generation: GEN, view: v, collection: { provider: 'appleMusic', key, revision: 0 }, items, ...rest } }); }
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

/* A fresh connected Apple account on Library (PC) with the browse state already in. The only request out is the sidebar's
   library playlists read (still unanswered, its id kept for lastId('libraryPlaylists')); browses() starts empty. */
function connectApple(enabled = ALL) {
 resetProviderState();
 setRoute({ name: 'library', source: 'pc' });
 loadLibrary(DEMO);
 status('unavailable'); status('connected');
 advanceGeneration();
 env.take(); sentLog.length = 0;
 bstate(GEN, enabled);
 env.take();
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

// ---------- the sidebar's Apple Music playlists ----------

const ARTP = '/art/0123456789abcdef0123456789abcdef.jpg';
const sideHtml = () => env.el('#pllist').innerHTML;
const appleRowIds = html => [...html.matchAll(/data-act="appleSidebarOpen" data-id="([^"]+)"/g)].map(m => m[1]);
// The titles of the rows that show: a row a search folds away keeps its element (class plr gone) and is left out here. A
// matching title wraps its matched letters in <mark>, which the text of the title ignores.
const sideTitles = html => [...html.replace(/<div class="plr gone"[^]*?<\/button><\/div><\/div>/g, '').matchAll(/<span class="t ellipsis db">([^]*?)<\/span><span class="s plsub">/g)].map(m => m[1].replace(/<\/?mark>/g, ''));
/* One token per item, the same each time it is named. */
const tokens = new Map();
const tokenOf = item => { if (!tokens.has(item)) tokens.set(item, (tokens.size + 1).toString(16).padStart(32, '0')); return tokens.get(item); };
const art = (pageId, artKey, resourceId, url = ARTP) => onBridge({ op: 'appleArtPage', payload: { generation: 7, page: { kind: 'browse', generation: GEN, collection: { provider: 'appleMusic', key: 'k' + pageId, revision: 0 } }, items: [{ slot: { kind: 'item', key: artKey, id: resourceId }, art: { token: tokenOf([pageId, artKey, resourceId].join(' ')), revision: 1, state: 'ready', artUrl: url } }] } });
const NATE = () => ['Alternate Electronic', 'Eletrônica', 'Músicas favoritas', 'indie', 'JoJo\'s Bizarre Adventure: essenciais', 'kpop', 'pagode', 'rock', '2017']
 .map((t, i) => ({ ...card('playlist', 'n' + i, t, i === 4 ? 'Apple Music' : null, { ns: 'library', trackCount: i === 0 ? 9 : i === 1 ? 1 : undefined }), artKey: 'b1-' + i }));
/* Apple Music alone: no local playlists, so the sidebar looks like a one-service app. */
function appleOnly() {
 connectApple();
 loadLibrary({ ...DEMO, playlists: [] });
 for (const p of [...Lib.playlists.keys()]) Lib.playlists.delete(p);
 setRoute({ name: 'home' });
 const id = lastId('libraryPlaylists');
 page(id, 'libraryPlaylists', NATE());
 renderPlaylists();
 return id;
}

export {
  env, onBridge, Lib, song, loadLibrary, store, KEY, APPLE_SAVED_KEY, save, flushSave, DEMO, wire,
  words, libLogic, browse, AB, browseAct, browseRowPlay, SIDEBAR, connectedServices, multiService,
  resetProviderState, router, setRoute, go, back, fwd, backStack, renderView, viewLibrary, viewLiked,
  localLikedIds, renderPlaylists, PLS, applyPlaylistMenuChoice, playlistMenuItems, openSettingsAt,
  closeSettings, esc, rowMenus, L, W, BAD, ESCAPED, read, view, sentLog, browses, lastId, ALL, GEN,
  advanceGeneration, status, bstate, ref, songRow, card, shelf, page, failed, tok, el, tableOf,
  titlesOf, withDrawnFocus, connectApple, openLibrary, openLiked, openHome, ARTP, sideHtml, appleRowIds,
  sideTitles, art, NATE, appleOnly
};
