import { installBrowseEnv, BAD, ESCAPED, read, ref, shelf, el } from '../appleBrowseEnv.mjs';

const { env, view, sentLog, browses, lastId, tok, withDrawnFocus } = installBrowseEnv(700);
const { onBridge, A } = await import('../../../ui/js/host.js');
const { Lib, song, loadLibrary, store, KEY, APPLE_SAVED_KEY, save, flushSave } = await import('../../../ui/js/state.js');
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
const { setRoute, go, back, fwd, backStack } = router;
const { renderView } = await import('../../../ui/js/views/index.js');
const { viewLibrary, viewLiked, localLikedIds } = await import('../../../ui/js/views/library.js');
const { renderPlaylists, PLS, applyPlaylistMenuChoice, playlistMenuItems } = await import('../../../ui/js/views/sidebar.js');
const { openSettingsAt, closeSettings } = await import('../../../ui/js/views/settings.js');
const { esc } = await import('../../../ui/js/ui/dom.js');
const rowMenus = await import('../../../ui/js/rowMenus.js');

const L = words.LIBRARY_LINES, W = words.BROWSE_LINES;
// As main.js wires it: the browse layer redraws the sidebar when its Apple rows change.
AB.onSidebar = renderPlaylists;

const ALL = { recommendations: true, recent: true, librarySongs: true, favorites: false, libraryPlaylists: true, libraryAlbums: false, libraryArtists: false, playlistTracks: true, albumTracks: true, artistAlbums: false, artistSingles: false, artistAppearsOn: false, search: false, genres: false, charts: false };
let GEN = 10;
function advanceGeneration(by = 1) { GEN += by; }
const status = (state, extra = {}) => onBridge({ op: 'appleStatus', payload: { state, ...extra } });
const bstate = (generation = GEN, enabled = ALL) => onBridge({ op: 'appleBrowseState', payload: { provider: 'appleMusic', generation, enabled } });
let occ = 0;
const songRow = (n, { pos, key, title, artist, album, ms, availability = 'playable', identity } = {}) => ({
 kind: 'song', occurrenceKey: key || ('w' + (++occ)), position: pos !== undefined ? pos : ++occ, availability,
 track: { identity: identity || { catalog: 'c' + n }, libraryId: null, title: title || ('Song ' + n), artist: artist || ('Artist ' + n), album: album === undefined ? ('Album ' + n) : album, durationMs: ms === undefined ? 200000 : ms }
});
const card = (kind, id, title, subtitle, extra = {}) => ({ kind: 'card', reference: ref(kind, id, extra.ns || 'catalog'), title, subtitle: subtitle === undefined ? ('Sub ' + id) : subtitle, trackCount: extra.trackCount === undefined ? null : extra.trackCount, ...(extra.catalogId !== undefined ? { catalogId: extra.catalogId } : {}) });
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
const tableOf = html => /<table class="tt covers atable"[^]*?<\/table>/.exec(html)[0];
const titlesOf = html => [...tableOf(html).matchAll(/<div class="tl ellipsis">([^<]*)<\/div>/g)].map(m => m[1]);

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
  env, view, sentLog, browses, lastId, tok, withDrawnFocus, onBridge, Lib, song, loadLibrary, store,
  KEY, APPLE_SAVED_KEY, save, flushSave, DEMO, wire, words, libLogic, browse, AB, browseAct,
  browseRowPlay, SIDEBAR, connectedServices, multiService, resetProviderState, router, setRoute, go,
  back, fwd, backStack, renderView, viewLibrary, viewLiked, localLikedIds, renderPlaylists, PLS,
  applyPlaylistMenuChoice, playlistMenuItems, openSettingsAt, closeSettings, esc, rowMenus, L, W, ALL,
  GEN, advanceGeneration, status, bstate, songRow, card, page, failed, tableOf, titlesOf, connectApple,
  openLibrary, openLiked, openHome, ARTP, sideHtml, appleRowIds, sideTitles, art, NATE, appleOnly, BAD,
  ESCAPED, read, ref, shelf, el
};
