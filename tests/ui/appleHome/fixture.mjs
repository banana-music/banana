import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { installEnv } from '../env.mjs';

const env = installEnv();
globalThis.innerWidth = 1920; globalThis.innerHeight = 1080;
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
const BAD = '"><img src=x onerror=alert(1)>';
const ESCAPED = '&quot;&gt;&lt;img src=x onerror=alert(1)&gt;';
const read = rel => readFileSync(new URL('../../../' + rel, import.meta.url), 'utf8');
const view = () => env.el('#view').innerHTML;
env.el('#view').clientWidth = 1340;

let nextId = 900;
const sentLog = [];
window.banana.appleBrowse = payload => { const id = ++nextId; env.calls.push(['appleBrowse', payload]); sentLog.push([id, payload]); return id; };
const browses = () => env.calls.filter(c => c[0] === 'appleBrowse').map(c => c[1]);
const lastId = view => { for (let i = sentLog.length - 1; i >= 0; i--) if (sentLog[i][1].view === view) return sentLog[i][0]; return null; };

const ALL = { recommendations: true, recent: true, librarySongs: true, libraryAlbums: false, libraryArtists: false, favorites: false, libraryPlaylists: true, playlistTracks: true, albumTracks: true, artistAlbums: false };
let GEN = 1;
function advanceGeneration(by = 1) { GEN += by; }
const status = state => onBridge({ op: 'appleStatus', payload: { state } });
const bstate = (generation = GEN, enabled = ALL) => onBridge({ op: 'appleBrowseState', payload: { provider: 'appleMusic', generation, enabled } });
const ref = (kind, id, namespace = 'catalog') => ({ provider: 'appleMusic', namespace, kind, id });
const track = (n, extra = {}) => ({ identity: { catalog: 'c' + n }, libraryId: null, title: 'Song ' + n, artist: 'Artist ' + n, album: 'Album ' + n, durationMs: 200000, ...extra });
const row = (n, extra = {}) => ({ kind: 'song', occurrenceKey: 'w1-1-' + n, position: n, track: track(n), availability: 'playable', ...extra });
const card = (id, title = 'Album ' + id, extra = {}) => ({ kind: 'card', reference: ref('album', id), title, subtitle: 'Curator ' + id, trackCount: 12, ...extra });
const plCard = (id, title = 'Playlist ' + id) => ({ kind: 'card', reference: ref('playlist', id, 'library'), title, subtitle: 'Made for you' });
const genreCard = (id, title) => ({ kind: 'card', reference: ref('genre', id), title, subtitle: null, trackCount: null });
const shelf = (id, title, items) => ({ kind: 'shelf', reference: ref('shelf', id), title, items });
const page = (id, view, items, extra = {}) => onBridge({ op: 'appleBrowsePage', payload: { id, provider: 'appleMusic', generation: GEN, view, collection: { provider: 'appleMusic', key: 'k' + id, revision: 0 }, items, ...extra } });
const failed = (id, view, code, extra = {}) => onBridge({ op: 'appleBrowseFailed', payload: { id, provider: 'appleMusic', generation: GEN, view, code, ...extra } });
const h3s = html => [...html.matchAll(/<h3 id="ash\d+">([^<]*)<\/h3>/g)].map(m => m[1]);
const escRe = s => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
const tok = (act, label) => { const m = new RegExp('data-act="' + act + '" data-ai="(a\\d+)"[^>]*aria-label="' + escRe(label) + '"').exec(view()); assert.ok(m, act + ' ' + label + ' is drawn'); return m[1]; };
const el = (ai, expanded = 'false') => ({ dataset: { ai }, getAttribute: () => expanded, getBoundingClientRect: () => ({ left: 0, right: 0, top: 0, bottom: 0 }), setAttribute() {}, focus() {} });
const act = (name, label) => browseAct(name, el(tok(name, label)));
const loadMore = () => browseAct('appleLoadMore', el(/data-act="appleLoadMore" data-ai="(a\d+)"/.exec(view())[1]));
/* Runs f with the view answering [data-fk="k"] and [data-fk^="k"] from the markup it has actually drawn at that moment, in
   document order (any other selector finds nothing), and with the page heading recordable. Returns what took focus, as
   [tag, data-fk] or ['h1']. The page body is the active element throughout, as after a redraw drops the focused button. */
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
  env, onBridge, A, QUEUE_CAP, S, Lib, song, wire, browse, AB, browseAct, browseRowPlay, homeShelves,
  isHeavyRotation, router, setRoute, go, back, backStack, routeValid, renderView, shared, viewHome,
  APPLE_FRUIT, SERVICE_PATHS, W, BAD, ESCAPED, read, view, sentLog, browses, lastId, ALL, GEN,
  advanceGeneration, status, bstate, ref, track, row, card, plCard, genreCard, shelf, page, failed, h3s,
  escRe, el, act, loadMore, withDrawnFocus, connect, REC, ART, onArtError, syncDemand, RELEASE_MS
};
