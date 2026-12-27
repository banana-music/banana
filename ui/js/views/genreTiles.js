import {AB, HOME_FEEDS, colOf, ensureCol, reg, retryCol, viewOn} from '../appleBrowse.js';
import {BROWSE_LINES as W, LIBRARY_LINES as L} from '../logic/appleText.js';
import {PER_PAGE, chartAlbums, clampPage, fanSlots, localGenreTiles, mergeCovers, pageCount, pageOf, pageRange, rankAlbums, songsText, zwsp} from '../logic/genreTiles.js';
import {fold} from '../logic/searchDiscovery.js';
import {go, route} from '../router.js';
import {pcOrMac} from '../shortcuts.js';
import {Lib, song, store} from '../state.js';
import {artHtml, fileCover} from '../ui/art.js';
import {demandSources, pageHooks, scheduleDemand} from '../ui/artRegistry.js';
import {esc} from '../ui/dom.js';
import {icon} from '../ui/icons.js';
import {coverOf, failureHtml} from './appleBrowse.js';
import {renderView} from './index.js';

/* ---------- Genre tiles on Home ----------
   Browse by genre (Apple Music) and Genres on this PC are rows of 2:1 tiles, five to a page, each with a name and up to three
   fanned album covers. The row slides one page at a time; tiles on other pages stay in the page (so Tab can reach them) but
   only the shown page draws covers. The covers of an Apple genre are the albums played most, then the albums of that genre's
   most played songs: two genres are read at once, only once the Home feeds have settled, and a genre is never asked twice.
   Rows are drawn as markup; paging, focus and late covers change the page in place, so focus, scroll and hover stay. */
export const GENRE = {
 rows: new Map(),      // row id -> {tiles, kind}: the tiles each row was drawn with
 page: new Map(),      // row id -> shown page, kept across redraws
 models: new Map(),    // genre id -> the Apple tile as last drawn
 per: PER_PAGE,       // tiles to a page as last measured: five, fewer in a narrow window
 gen: null, covers: new Map(), want: [], busy: new Map(), watch: 0, observer: null,   // busy: genre id -> the timer of a read that is out
 seen: new Set()       // genre ids of the See all tiles that came into view: a redraw draws their covers at once
};
/* How many genre reads are out at once: the host works on two reads at a time, so a second one keeps it busy while the first
   is answered, and a third would only wait in its queue. How long a genre read may take before the next genre is tried, how
   often a late cover is looked for, and how a read that failed is tried once more: not before this long, and no more than
   this many times. */
export const READS_AT_ONCE = 2;
export const READ_TIMEOUT_MS = 20000;
export const RETRY_MS = 30000;
export const RETRIES = 1;
export const ART_POLL_MS = 500;
export const ART_POLLS = 24;

const WAITING = new WeakSet();
const unref = t => { if (t && typeof t.unref === 'function') t.unref(); return t; };

/* ---------- Covers ---------- */
const coverSrc = c => (typeof c.src === 'function' ? c.src() : c.src);
export function coversHtml(list) {
 const slots = fanSlots(list);
 const order = ['f1', 'f3', 'f2'].filter(k => slots[k]);
 if (!order.length) return '';
 // A tile cover is 64px and takes no part in the page's tint: it is not sampled when it loads (that reads the whole picture).
 return '<span class="gcovers" aria-hidden="true">' + order.map(k => '<span class="gc ' + k + '">' + artHtml(coverSrc(slots[k]), 'gcart', {tint: false, px: 64}) + '</span>').join('') + '</span>';
}
const localCover = album => ({key: 'l:' + album.id, src: fileCover(album)});

/* The albums of one Apple genre's chart, each with the song they came from. A pick keeps that page song and its placeholder
   cover: the lists are few, so a chart list may leave the page (and take its songs with it) before the host names the covers.
   The registry holds the same song object for its spots, so a token or picture that arrives later still reaches the pick. */
function coverNow(pick) {
 const live = song(pick.item.sid);
 if (live) { pick.song = live; return coverOf(pick.item); }
 if (!pick.song) return coverOf(pick.item);
 const c = {cover: pick.cover, art: pick.song.art};
 if (pick.song.artToken) c.token = pick.song.artToken;
 return c;
}
const artSig = pick => (pick.song ? (pick.song.art || '') + '\u0000' + (pick.song.artToken || '') : '');
function appleCovers(model) {
 const key = fold(model.name);
 const played = rankAlbums([...Lib.albums.values()].filter(a => fold(a.genre) === key), store.songPlays, undefined, {playedOnly: true}).map(localCover);
 const rec = GENRE.covers.get(model.gid);
 const chart = rec && rec.state === 'done' ? rec.picks.map(p => ({key: p.key, src: () => coverNow(p)})) : [];
 return mergeCovers(played, chart);
}

/* ---------- Reading the covers of an Apple genre ---------- */
function sync() {
 if (GENRE.gen === AB.gen) return;
 GENRE.gen = AB.gen;
 GENRE.covers.clear(); GENRE.want.length = 0; GENRE.seen.clear();
 for (const timer of GENRE.busy.values()) clearTimeout(timer);
 GENRE.busy.clear();
 clearTimeout(GENRE.watch); GENRE.watch = 0;
}
export function dropGenreCovers() { GENRE.gen = undefined; sync(); GENRE.models.clear(); }
const PARKED = new WeakSet();
/* False while a Home feed still loads; the reads then start when it ends, also on a page that does not repaint for it. */
function feedsSettled() {
 const feed = HOME_FEEDS.map(v => colOf(v)).find(e => e && (e.state === 'loading' || e.state === 'idle'));
 if (!feed) return true;
 if (!PARKED.has(feed)) {
  PARKED.add(feed);
  const run = () => { PARKED.delete(feed); pump(); };
  run.fail = run;
  feed.after.push(run);
 }
 return false;
}

/* A read that failed may be tried once more, a while later: on a later draw of the page, never in a loop. */
const retryable = rec => rec.state === 'failed' && rec.tries < RETRIES && Date.now() - rec.at >= RETRY_MS;
const failRec = rec => { rec.state = 'failed'; rec.at = Date.now(); };
function wantCovers(models) {
 sync();
 for (const m of models) {
  const rec = GENRE.covers.get(m.gid);
  if (m.ref && (!rec || retryable(rec)) && !GENRE.want.some(w => w.gid === m.gid)) GENRE.want.push(m);
 }
 pump();
}
/* Eight lists are kept, least recently used first. Touching the lists Home needs before a chart list is made keeps them from being
   the ones that go, so the chart lists push each other out, never Home's own. */
function keepHome() { for (const v of [...HOME_FEEDS, 'genres']) if (colOf(v)) ensureCol(v); }
function pump() {
 sync();
 if (!viewOn('charts') || !feedsSettled()) return;
 while (GENRE.busy.size < READS_AT_ONCE && GENRE.want.length) {
  const m = GENRE.want.shift();
  const old = GENRE.covers.get(m.gid);
  if (old && !retryable(old)) continue;
  const rec = {state: 'loading', picks: [], polls: 0, tries: old ? old.tries + 1 : 0, at: 0};
  GENRE.covers.set(m.gid, rec);
  keepHome();
  const entry = ensureCol('charts', m.ref);
  // The list that failed before is asked again, quietly: a redraw never does that by itself.
  if (entry && entry.state === 'failed' && old) retryCol(entry, {quiet: true});
  if (!entry || entry.state === 'failed') { failRec(rec); continue; }
  const done = e => { if (GENRE.covers.get(m.gid) === rec && rec.state === 'loading') settle(m, rec, e); };
  const run = e => done(e);
  run.fail = () => { if (GENRE.covers.get(m.gid) === rec && rec.state === 'loading') settle(m, rec, null); };
  GENRE.busy.set(m.gid, 0);
  // A list that is already in settles at once, and settling asks for the next genre.
  if (entry.state === 'done') { done(entry); continue; }
  entry.after.push(run);
  // A list that is dropped from the page while it loads never answers.
  GENRE.busy.set(m.gid, unref(setTimeout(() => run.fail(), READ_TIMEOUT_MS)));
 }
}
function settle(m, rec, entry) {
 clearTimeout(GENRE.busy.get(m.gid));
 GENRE.busy.delete(m.gid);
 if (entry) {
  rec.picks = chartAlbums(entry.items);
  rec.state = 'done';
  for (const p of rec.picks) { p.song = song(p.item.sid); p.cover = coverOf(p.item).cover; p.sig = artSig(p); }
  paintGenre(m.gid);
  watchArt();
 } else failRec(rec);
 pump();
}
/* A page names covers: the tiles whose picks just got a token are drawn with it now, not when the page is next drawn in full,
   so their covers are asked for at once. */
function onArtNamed() {
 for (const [gid, rec] of GENRE.covers) {
  if (rec.state !== 'done') continue;
  let changed = false;
  for (const p of rec.picks) {
   coverNow(p);
   const sig = artSig(p);
   if (sig !== p.sig) { p.sig = sig; changed = true; }
  }
  if (changed) paintGenre(gid);
 }
}
/* The Browse by genre tiles are far down Home, below the shelves, where a scroll would only bring them into view later. Their
   covers are asked for as soon as they are named, as `near` (the host fetches those after what is on screen), for the page each
   row shows. The covers of local albums are plain pictures and carry no token. */
function shownTokens() {
 const out = [];
 if (route.name !== 'home') return out;
 for (const [id, r] of GENRE.rows) {
  if (r.kind !== 'apple') continue;
  const [a, b] = pageRange(GENRE.page.get(id) ?? 0, r.tiles.length, r.per);
  for (const m of r.tiles.slice(a, b)) {
   const rec = GENRE.covers.get(m.gid);
   if (rec && rec.state === 'done') for (const p of rec.picks) { const token = coverNow(p).token; if (token) out.push(token); }
  }
 }
 return out;
}

/* A cover arrives after the list: the tiles that show the genre are drawn again with it, a bounded number of times. */
function watchArt() {
 if (GENRE.watch) return;
 GENRE.watch = unref(setTimeout(() => {
  GENRE.watch = 0;
  let more = false;
  for (const [gid, rec] of GENRE.covers) {
   if (rec.state !== 'done' || rec.polls >= ART_POLLS) continue;
   rec.polls++;
   let changed = false, missing = false;
   for (const p of rec.picks) {
    coverNow(p);
    const sig = artSig(p);
    if (sig !== p.sig) { p.sig = sig; changed = true; }
    if (!(p.song && p.song.art)) missing = true;
   }
   if (changed) paintGenre(gid);
   if (missing) more = true;
  }
  if (more) watchArt();
 }, ART_POLL_MS));
}

/* ---------- Drawing in place ---------- */
function fillTile(tile, model) {
 if (!tile || !model || typeof tile.querySelector !== 'function') return;
 const html = model.covers ? coversHtml(model.covers()) : '';
 const cur = tile.querySelector('.gcovers');
 if (!html) { if (cur && typeof cur.remove === 'function') cur.remove(); return; }
 if (cur) cur.outerHTML = html; else tile.insertAdjacentHTML('afterbegin', html);
}
function paintGenre(gid) {
 const model = GENRE.models.get(gid);
 if (!model) return;
 for (const tile of document.querySelectorAll('.gtile[data-gid]')) if (tile.dataset.gid === gid) fillTile(tile, model);
 scheduleDemand();
}
/* Gives the tiles of a page their covers and takes them from the tiles of every other page but the one just left. */
function syncCovers(row, page, from) {
 const r = GENRE.rows.get(row.dataset.grow);
 if (!r) return;
 const [a, b] = pageRange(page, r.tiles.length, r.per);
 const [c, d] = from === undefined ? [-1, -1] : pageRange(from, r.tiles.length, r.per);
 const need = [];
 for (const tile of row.querySelectorAll('.gtile')) {
  const i = Number(tile.dataset.gi), model = r.tiles[i];
  if (!model) continue;
  if (i >= a && i < b) { if (!tile.querySelector('.gcovers')) fillTile(tile, model); need.push(model); }
  else if (!(i >= c && i < d)) { const cur = tile.querySelector('.gcovers'); if (cur && typeof cur.remove === 'function') cur.remove(); }
 }
 // Covers put on a page that the host was asked for before, and let go of since, are asked for again.
 scheduleDemand();
 wantCovers(need.filter(m => m.ref));
}

/* ---------- Paging ---------- */
const arrowsOf = row => ({prev: row.querySelector('[data-act="genrePrev"]'), next: row.querySelector('[data-act="genreNext"]')});
/* How many tiles the row shows at its width: the `--gt-per` of genretiles.css. */
function perOf(el) {
 const css = typeof getComputedStyle === 'function' && el ? getComputedStyle(el) : null;
 const per = css && typeof css.getPropertyValue === 'function' ? parseInt(css.getPropertyValue('--gt-per'), 10) : NaN;
 return per >= 1 && per <= PER_PAGE ? per : PER_PAGE;
}
/* Puts a row on a page: the slide, the arrows, and the covers of the page (and of the one it comes from, which keeps its covers
   until the next page change). `instant`: the track goes there without sliding, for a row that was just drawn or resized. */
function place(row, page, from, instant) {
 const r = GENRE.rows.get(row.dataset.grow);
 const track = row.querySelector('[data-gtrack]');
 syncCovers(row, page, from);
 if (track) {
  if (instant) track.style.transition = 'none';
  track.style.setProperty('--page', String(page));
  // The new position is applied under no transition before the transition comes back.
  if (instant) { void track.offsetWidth; track.style.transition = ''; }
 }
 const {prev, next} = arrowsOf(row), last = pageCount(r.tiles.length, r.per) - 1, now = page;
 const focused = typeof document !== 'undefined' ? document.activeElement : null;
 if (prev) prev.disabled = now <= 0;
 if (next) next.disabled = now >= last;
 // An arrow that turns off cannot keep focus: the other one takes it.
 if (focused && focused === prev && prev.disabled && next && !next.disabled) next.focus();
 else if (focused && focused === next && next.disabled && prev && !prev.disabled) prev.focus();
}
export function setGenrePage(row, page) {
 const id = row.dataset.grow, r = GENRE.rows.get(id);
 if (!r) return;
 const was = clampPage(GENRE.page.get(id) ?? 0, r.tiles.length, r.per), now = clampPage(page, r.tiles.length, r.per);
 GENRE.page.set(id, now);
 const view = row.querySelector('[data-gview]');
 // The browser scrolls a clipped box to a focused child; the page is the transform, so that scroll is undone.
 if (view) view.scrollLeft = 0;
 place(row, now, now !== was ? was : undefined);
}
/* The window changed or the row was just drawn: if it shows another number of tiles now, the page that holds its first tile
   stays, and the row goes there without sliding. */
function reconcile(row) {
 const id = row.dataset.grow, r = GENRE.rows.get(id);
 if (!r || typeof row.querySelector !== 'function') return;
 const per = perOf(row);
 if (per !== r.per) {
  const first = (GENRE.page.get(id) ?? 0) * r.per;
  r.per = per; GENRE.per = per;
  GENRE.page.set(id, clampPage(Math.floor(first / per), r.tiles.length, per));
 }
 place(row, GENRE.page.get(id) ?? 0, undefined, true);
}
export function genreAction(act, el) {
 if (act === 'genreAll') { go({name: 'appleGenres'}); return true; }
 if (act !== 'genrePrev' && act !== 'genreNext') return false;
 const row = el && typeof el.closest === 'function' ? el.closest('[data-grow]') : null;
 if (!row) return true;
 const r = GENRE.rows.get(row.dataset.grow);
 if (r) setGenrePage(row, (GENRE.page.get(row.dataset.grow) ?? 0) + (act === 'genreNext' ? 1 : -1));
 return true;
}
/* A tile that takes keyboard focus on another page brings its page into view. */
export function onGenreFocus(e) {
 const tile = e && e.target && typeof e.target.closest === 'function' ? e.target.closest('.gtile') : null;
 const row = tile ? tile.closest('[data-grow]') : null;
 if (!row || !GENRE.rows.has(row.dataset.grow)) return;
 const view = row.querySelector('[data-gview]');
 if (view) view.scrollLeft = 0;
 const page = pageOf(Number(tile.dataset.gi), GENRE.rows.get(row.dataset.grow).per);
 if (page !== (GENRE.page.get(row.dataset.grow) ?? 0)) setGenrePage(row, page);
}
let resizeFrame = 0;
export function installGenreTiles(root) {
 root.addEventListener('focusin', onGenreFocus);
 // Joined here, not when the module loads: the cover registry and this module import each other.
 demandSources.add(shownTokens);
 pageHooks.add(onArtNamed);
 // A narrower or wider window shows fewer or more tiles: the rows move to the page that still holds their first tile.
 if (typeof addEventListener === 'function') addEventListener('resize', () => {
  if (resizeFrame) return;
  resizeFrame = requestAnimationFrame(() => {
   resizeFrame = 0;
   const v = typeof document !== 'undefined' ? document.querySelector('#view') : null;
   if (v && typeof v.querySelectorAll === 'function') for (const row of v.querySelectorAll('[data-grow]')) reconcile(row);
  });
 });
}

/* After a view is drawn: every row goes to its page without sliding (it is new), and the See all page draws covers as its tiles
   come into view. */
export function afterGenreRender(v) {
 if (!v || typeof v.querySelectorAll !== 'function') return;
 for (const row of v.querySelectorAll('[data-grow]')) reconcile(row);
 if (route.name === 'appleGenres') observeGrid(v);
}
function observeGrid(v) {
 const grid = typeof v.querySelector === 'function' ? v.querySelector('[data-ggrid]') : null;
 if (!grid || typeof grid.querySelectorAll !== 'function') return;
 const tiles = [...grid.querySelectorAll('.gtile[data-gid]')];
 const r = GENRE.rows.get('grid');
 if (!r) return;
 const show = tile => {
  const m = r.tiles[Number(tile.dataset.gi)];
  if (!m) return m;
  if (m.gid) GENRE.seen.add(m.gid);
  if (!tile.querySelector('.gcovers')) fillTile(tile, m);
  return m;
 };
 if (typeof IntersectionObserver !== 'function') { wantCovers(tiles.slice(0, 10).map(show).filter(Boolean)); scheduleDemand(); return; }
 if (GENRE.observer) GENRE.observer.disconnect();
 GENRE.observer = new IntersectionObserver(items => {
  const seen = [];
  for (const it of items) if (it.isIntersecting) { const m = show(it.target); if (m) seen.push(m); GENRE.observer.unobserve(it.target); }
  if (seen.length) { scheduleDemand(); wantCovers(seen); }
 }, {rootMargin: '200px'});
 // The tiles seen before this draw already carry their covers: only the others are watched.
 for (const tile of tiles) if (!GENRE.seen.has(tile.dataset.gid) || !tile.querySelector('.gcovers')) GENRE.observer.observe(tile);
 scheduleDemand();
}

/* ---------- Markup ---------- */
function tileHtml(m, i, covers) {
 const sub = m.sub ? '<span class="gcount">' + esc(m.sub) + '</span>' : '';
 return '<button class="gtile" data-gi="' + i + '"' + (m.gid ? ' data-gid="' + esc(m.gid) + '"' : '') + ' ' + m.attrs + ' aria-label="' + esc(m.label) + '">'
  + (covers ? coversHtml(m.covers()) : '') + '<span class="gname"><span class="gn">' + esc(zwsp(m.name)) + '</span>' + sub + '</span></button>';
}
const arrowHtml = (act, label, name, off, id) => '<button class="gtarrow" data-act="' + act + '" data-fk="genre-' + name + ':' + id + '" aria-label="' + label + '"' + (off ? ' disabled' : '') + '>' + icon(name === 'prev' ? 'left' : 'right', 2) + '</button>';

/* One row. `row`: id, kind ('apple' or 'local'), tag, headId, title, label, tiles, seeAll. */
function rowHtml(row) {
 sync();
 const per = GENRE.per, n = row.tiles.length, page = clampPage(GENRE.page.get(row.id) ?? 0, n, per), last = pageCount(n, per) - 1;
 GENRE.rows.set(row.id, {tiles: row.tiles, kind: row.kind, per});
 GENRE.page.set(row.id, page);
 const [a, b] = pageRange(page, n, per);
 const tiles = row.tiles.map((m, i) => tileHtml(m, i, i >= a && i < b)).join('');
 const t = row.tag;
 wantCovers(row.tiles.slice(a, b).filter(m => m.ref));
 return '<section class="sec genredisc gtrow gt-' + row.kind + (row.kind === 'local' ? ' findGenreSec' : '') + '" data-grow="' + row.id + '" aria-labelledby="' + row.headId + '">'
  + '<div class="gthead"><' + t + ' class="gttitle" id="' + row.headId + '">' + esc(row.title) + '</' + t + '><div class="gtctl">'
  + (row.seeAll ? '<button class="gtall" data-act="genreAll" data-fk="genre-all">See all</button>' : '')
  + arrowHtml('genrePrev', 'Previous genres', 'prev', page <= 0, row.id) + arrowHtml('genreNext', 'Next genres', 'next', page >= last, row.id) + '</div></div>'
  + '<div class="gtview" data-gview><div class="gttrack" data-gtrack role="group" aria-label="' + esc(row.label) + '">' + tiles + '</div></div></section>';
}

/* Browse by genre. `cards` are the genre cards of the Apple genres read, each with the token its click resolves. */
export function appleGenreRowHtml({tag, headId, label, cards}) {
 const tiles = cards.map(({it, entry}) => {
  const model = {gid: it.ref.id, ref: it.ref, name: it.title, label: it.title, sub: '', attrs: 'data-act="appleGenreOpen" data-ai="' + reg({item: it, entry}) + '" data-fk="genre:' + esc(it.ref.id) + '"'};
  model.covers = () => appleCovers(model);
  GENRE.models.set(model.gid, model);
  return model;
 });
 return rowHtml({id: 'apple', kind: 'apple', tag, headId, title: label, label, tiles, seeAll: true});
}
export function appleGenreSkeletonHtml({tag, headId, label}) {
 sync();
 return '<section class="sec genredisc gtrow gt-apple" aria-labelledby="' + headId + '" aria-busy="true"><div class="gthead"><' + tag + ' class="gttitle" id="' + headId + '">' + esc(label) + '</' + tag + '></div>'
  + '<div class="gtview"><div class="gttrack" aria-hidden="true">' + Array.from({length: PER_PAGE}, () => '<span class="gtile skel"></span>').join('') + '</div></div></section>';
}

/* Genres on this PC: the albums of each genre, ranked by plays. */
export function localGenreRowHtml(tag = 'h3') {
 const plays = store.songPlays;
 const tiles = localGenreTiles([...Lib.albums.values()], plays).map(g => {
  const sub = songsText(g.songs);
  const model = {gid: '', name: g.name, label: g.name + ', ' + sub, sub, attrs: 'data-act="findGenre" data-id="' + esc(g.name) + '" data-fk="genre-local-' + esc(g.key) + '"'};
  model.covers = () => g.ranked.map(localCover);
  return model;
 });
 if (!tiles.length) return '';
 return rowHtml({id: 'local', kind: 'local', tag, headId: 'localGenreHeading', title: 'Genres on this ' + pcOrMac(), label: 'Browse local albums by genre', tiles, seeAll: false});
}

/* See all: every Apple genre as a tile, on a page of its own. */
export function viewGenreGrid() {
 sync();
 const head = '<div class="gthead"><h1 class="gttitle">' + esc(W.genres) + '</h1></div>';
 const entry = viewOn('genres') ? colOf('genres') || ensureCol('genres') : null;
 if (!entry) return '<section class="gtgridpage">' + head + '<div class="amsg"><p role="status">' + esc(L.notConnected) + '</p></div></section>';
 if (entry.state === 'loading' || entry.state === 'idle') {
  // The page does not repaint for this list by itself: it draws when the read ends, once for each list.
  if (!WAITING.has(entry)) {
   WAITING.add(entry);
   const again = () => { WAITING.delete(entry); if (route.name === 'appleGenres') renderView({keepFocus: true}); };
   const run = () => again();
   run.fail = again;
   entry.after.push(run);
  }
  return '<section class="gtgridpage" aria-busy="true">' + head + '<div class="gtgrid" aria-hidden="true">' + Array.from({length: 10}, () => '<span class="gtile skel"></span>').join('') + '</div></section>';
 }
 if (entry.state === 'failed') return '<section class="gtgridpage">' + head + failureHtml([entry], W.genresFailed) + '</section>';
 const cards = entry.items.filter(it => it.kind === 'card' && it.ref && it.ref.kind === 'genre');
 const tiles = cards.map(it => {
  const model = {gid: it.ref.id, ref: it.ref, name: it.title, label: it.title, sub: '', attrs: 'data-act="appleGenreOpen" data-ai="' + reg({item: it, entry}) + '" data-fk="genre:' + esc(it.ref.id) + '"'};
  model.covers = () => appleCovers(model);
  GENRE.models.set(model.gid, model);
  return model;
 });
 GENRE.rows.set('grid', {tiles, kind: 'grid'});
 return '<section class="gtgridpage">' + head + '<div class="gtgrid" data-ggrid role="group" aria-label="' + esc(W.genres) + '">' + tiles.map((m, i) => tileHtml(m, i, GENRE.seen.has(m.gid))).join('') + '</div></section>';
}
