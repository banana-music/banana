import { installBrowseEnv, BAD, ESCAPED, read, ref, track, shelf, escRe, el } from '../appleBrowseEnv.mjs';

const { env, view, sentLog, browses, lastId, tok, withDrawnFocus } = installBrowseEnv(900);
const { onBridge, A, QUEUE_CAP } = await import('../../../ui/js/host.js');
const { S, Lib, song, loadLibrary } = await import('../../../ui/js/state.js');
const { DEMO } = await import('../../../ui/js/demo.js');
loadLibrary(DEMO);
const wire = await import('../../../ui/js/logic/appleWire.js');
const words = await import('../../../ui/js/logic/appleText.js');
const browse = await import('../../../ui/js/appleBrowse.js');
const { AB, browseAct, browseRowPlay } = browse;
const { homeShelves, isHeavyRotation } = await import('../../../ui/js/views/appleBrowse.js');
const router = await import('../../../ui/js/router.js');
const { setRoute, go, back, backStack, routeValid } = router;
const { renderView } = await import('../../../ui/js/views/index.js');
const shared = await import('../../../ui/js/views/shared.js');
const { viewHome } = await import('../../../ui/js/views/home.js');
const { APPLE_FRUIT, SERVICE_PATHS } = await import('../../../ui/js/ui/icons.js');

const W = words.BROWSE_LINES;

const ALL = { recommendations: true, recent: true, librarySongs: true, libraryAlbums: false, libraryArtists: false, favorites: false, libraryPlaylists: true, playlistTracks: true, albumTracks: true, artistAlbums: false };
let GEN = 1;
function advanceGeneration(by = 1) { GEN += by; }
const status = state => onBridge({ op: 'appleStatus', payload: { state } });
const bstate = (generation = GEN, enabled = ALL) => onBridge({ op: 'appleBrowseState', payload: { provider: 'appleMusic', generation, enabled } });
const row = (n, extra = {}) => ({ kind: 'song', occurrenceKey: 'w1-1-' + n, position: n, track: track(n), availability: 'playable', ...extra });
const card = (id, title = 'Album ' + id, extra = {}) => ({ kind: 'card', reference: ref('album', id), title, subtitle: 'Curator ' + id, trackCount: 12, ...extra });
const plCard = (id, title = 'Playlist ' + id) => ({ kind: 'card', reference: ref('playlist', id, 'library'), title, subtitle: 'Made for you' });
const genreCard = (id, title) => ({ kind: 'card', reference: ref('genre', id), title, subtitle: null, trackCount: null });
const page = (id, view, items, extra = {}) => onBridge({ op: 'appleBrowsePage', payload: { id, provider: 'appleMusic', generation: GEN, view, collection: { provider: 'appleMusic', key: 'k' + id, revision: 0 }, items, ...extra } });
const failed = (id, view, code, extra = {}) => onBridge({ op: 'appleBrowseFailed', payload: { id, provider: 'appleMusic', generation: GEN, view, code, ...extra } });
const h3s = html => [...html.matchAll(/<h3 id="ash\d+">([^<]*)<\/h3>/g)].map(m => m[1]);
const act = (name, label) => browseAct(name, el(tok(name, label)));
const loadMore = () => browseAct('appleLoadMore', el(/data-act="appleLoadMore" data-ai="(a\d+)"/.exec(view())[1]));

/* A fresh connected Home: a new generation, both feeds asked once. */
function connect() {
  setRoute({ name: 'home' });
  status('unavailable');
  status('connected');
  advanceGeneration();
  env.take(); sentLog.length = 0;
  bstate();
  renderView({ keepFocus: true });
  return { rec: lastId('recommendations'), recent: lastId('recent') };
}
const REC = () => [
  shelf('g0', 'Nothing usable', []),
  shelf('g1', 'Made for you', [card('a1'), plCard('p1'), row(1), card('a2'), card('a3'), card('a4'), card('a5')]),
  shelf('g2', 'Heavy Rotation', [card('a1'), card('h1')]),
  shelf('g3', 'Chill', [card('a2'), card('x1')]),
  shelf('g4', '', [card('n1')]),
  shelf('g5', 'Rock', [card('a3'), card('r1')]),
  shelf('g6', 'Third extra', [card('t1')])
];

const { ART, onArtError, syncDemand, RELEASE_MS } = await import('../../../ui/js/ui/artRegistry.js');
let artMsg = 0;
for (const op of ['appleArtDemand', 'appleArtMiss']) window.banana[op] = payload => { env.calls.push([op, payload]); return ++artMsg; };

export {
  env, view, sentLog, browses, lastId, withDrawnFocus, onBridge, A, QUEUE_CAP, S, Lib, song, wire,
  browse, AB, browseAct, browseRowPlay, homeShelves, isHeavyRotation, router, setRoute, go, back,
  backStack, routeValid, renderView, shared, viewHome, APPLE_FRUIT, SERVICE_PATHS, W, ALL, GEN,
  advanceGeneration, status, bstate, row, card, plCard, genreCard, page, failed, h3s, act, loadMore,
  connect, REC, ART, onArtError, syncDemand, RELEASE_MS, BAD, ESCAPED, read, ref, track, shelf, escRe,
  el
};
