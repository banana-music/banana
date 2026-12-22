// Genre tiles on Home (Browse by genre and Genres on this PC): the pure rules (ranking, fan slots, paging), the markup of a
// row, paging and focus, the covers of an Apple genre and the See all page. All data here is synthetic.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { installEnv } from './env.mjs';

const env = installEnv();
globalThis.innerWidth = 1920; globalThis.innerHeight = 1080;
const read = rel => readFileSync(new URL('../../' + rel, import.meta.url), 'utf8');

const logic = await import('../../ui/js/logic/genreTiles.js');

// ---------- pure rules ----------

test('a name breaks after every slash and nowhere else', () => {
 assert.equal(logic.zwsp('Cantores/Compositores'), 'Cantores/\u200BCompositores');
 assert.equal(logic.zwsp('Hip-Hop/Rap/Trap'), 'Hip-Hop/\u200BRap/\u200BTrap');
 assert.equal(logic.zwsp('Rock'), 'Rock');
 assert.equal(logic.zwsp(undefined), '');
});

test('a row pages five tiles at a time and the last page may be partly filled', () => {
 assert.equal(logic.PER_PAGE, 5);
 assert.deepEqual([0, 1, 5, 6, 20, 21].map(n => logic.pageCount(n)), [0, 1, 1, 2, 4, 5]);
 assert.deepEqual([0, 4, 5, 9, 10].map(i => logic.pageOf(i)), [0, 0, 1, 1, 2]);
 assert.equal(logic.clampPage(-3, 20), 0);
 assert.equal(logic.clampPage(9, 20), 3);
 assert.equal(logic.clampPage(NaN, 20), 0);
 assert.equal(logic.clampPage(5, 0), 0);
 assert.deepEqual(logic.pageRange(1, 6), [5, 6], 'six genres: five, then one');
 assert.deepEqual(logic.pageRange(0, 3), [0, 3]);
 // A narrow window shows fewer tiles: the same rules with that many to a page.
 assert.deepEqual([logic.pageCount(7, 3), logic.pageCount(7, 1), logic.pageOf(5, 2), logic.clampPage(9, 7, 3)], [3, 7, 2, 2]);
 assert.deepEqual(logic.pageRange(2, 7, 3), [6, 7]);
 assert.deepEqual(logic.pageRange(1, 7, 1), [1, 2]);
 assert.equal(logic.pageCount(7, 0), 7, 'a count of nothing is one');
});

test('the most played album is the middle cover, the second the left one and the third the right one', () => {
 assert.deepEqual(logic.fanSlots(['a', 'b', 'c']), { f1: 'b', f2: 'a', f3: 'c' });
 assert.deepEqual(logic.fanSlots(['a', 'b']), { f1: 'b', f2: 'a' }, 'two albums: no right cover, nothing twice');
 assert.deepEqual(logic.fanSlots(['a']), { f2: 'a' });
 assert.deepEqual(logic.fanSlots([]), {}, 'no covers: no fan at all');
 assert.deepEqual(logic.fanSlots(['a', 'b', 'c', 'd']), { f1: 'b', f2: 'a', f3: 'c' });
});

test('albums are ranked by the plays of all their songs, ties keep the library order, unplayed albums are not ranked', () => {
 const albums = [
  { id: 'x', songIds: ['x1', 'x2'] }, { id: 'y', songIds: ['y1'] }, { id: 'z', songIds: ['z1'] }, { id: 'w', songIds: ['w1', 'w2'] }, { id: 'n', songIds: ['n1'] },
 ];
 const plays = { x1: 2, x2: 3, y1: 5, z1: 5, w1: '1', w2: 'abc', n1: 0 };
 assert.deepEqual(logic.rankAlbums(albums, plays).map(a => a.id), ['x', 'y', 'z'], 'x 5, y 5, z 5: the order given breaks the tie; the cap is three');
 assert.deepEqual(logic.rankAlbums(albums, { n1: 1 }).map(a => a.id), ['n', 'x', 'y'], 'one played album first, then the rest in library order');
 assert.deepEqual(logic.rankAlbums(albums, {}).map(a => a.id), ['x', 'y', 'z'], 'nothing played: the library order');
 assert.deepEqual(logic.rankAlbums(albums, { n1: 1 }, 3, { playedOnly: true }).map(a => a.id), ['n'], 'played only: the albums a service fills in after');
 assert.deepEqual(logic.rankAlbums(albums, {}, 3, { playedOnly: true }), []);
 assert.deepEqual(logic.rankAlbums(null, null), []);
 assert.equal(logic.albumPlays({ songIds: ['a', 'b'] }, { a: '4', b: 2 }), 6, 'stored plays may be numeric text');
});

test('local genres are counted in songs, ordered by them, not capped, and the same tag in another case is one genre', () => {
 const albums = [];
 for (let i = 0; i < 30; i++) albums.push({ id: 'g' + i, genre: 'Genre ' + String(i).padStart(2, '0'), songIds: ['s' + i] });
 albums.push({ id: 'r1', genre: 'Rock', songIds: ['r1a', 'r1b', 'r1c'] }, { id: 'r2', genre: ' rock ', songIds: ['r2a'] }, { id: 'e', genre: '', songIds: ['e1'] }, { id: 'f' });
 const tiles = logic.localGenreTiles(albums, { r1b: 9, r2a: 20, s3: 1 });
 assert.equal(tiles.length, 31, 'no sixteen-genre cap');
 assert.equal(tiles[0].name, 'Rock');
 assert.equal(tiles[0].songs, 4, 'songs, not albums');
 assert.deepEqual(tiles[0].ranked.map(a => a.id), ['r2', 'r1'], 'ranked by plays');
 assert.deepEqual(tiles[1].ranked.map(a => a.id), ['g0'], 'a genre nobody played keeps its albums in library order');
 assert.equal(tiles[1].name, 'Genre 00', 'equal songs: by name');
 assert.equal(logic.songsText(1), '1 song');
 assert.equal(logic.songsText(0), '0 songs');
 assert.equal(logic.songsText(74), '74 songs');
});

test('the covers of an Apple genre are the albums played most, then the chart in its order, never one album twice', () => {
 const p = n => ({ key: 'p' + n }), c = n => ({ key: 'c' + n });
 assert.deepEqual(logic.mergeCovers([p(1)], [c(1), c(2), c(3)]).map(x => x.key), ['p1', 'c1', 'c2']);
 assert.deepEqual(logic.mergeCovers([], [c(1), c(1), c(2)]).map(x => x.key), ['c1', 'c2']);
 assert.deepEqual(logic.mergeCovers([p(1), p(2), p(3), p(4)], [c(1)]).map(x => x.key), ['p1', 'p2', 'p3']);
 assert.deepEqual(logic.mergeCovers(null, null), []);
});

test('a chart gives the albums of its songs in order, one per album and artist', () => {
 const song = (album, artist) => ({ kind: 'song', sid: album + artist, track: { album, artist } });
 const items = [song('One', 'A'), song('One', 'A'), { kind: 'card', track: { album: 'Card' } }, song('', 'B'), song('Two', 'A'), song('One', 'B'), song('Three', 'C')];
 const out = logic.chartAlbums(items);
 assert.deepEqual(out.map(x => x.item.sid), ['OneA', 'TwoA', 'OneB'], 'a song with no album, a card and a repeat are skipped');
 assert.equal(logic.chartAlbums(items, 5).length, 4);
 assert.deepEqual(logic.chartAlbums(null), []);
});

// ---------- the rows ----------

const { onBridge } = await import('../../ui/js/host.js');
const { Lib, loadLibrary, store } = await import('../../ui/js/state.js');
const { DEMO } = await import('../../ui/js/demo.js');
const router = await import('../../ui/js/router.js');
const { renderView } = await import('../../ui/js/views/index.js');
const browse = await import('../../ui/js/appleBrowse.js');
const tiles = await import('../../ui/js/views/genreTiles.js');
const registry = await import('../../ui/js/ui/artRegistry.js');
loadLibrary(DEMO);
const view = () => env.el('#view').innerHTML;

const hex = n => n.toString(16).padStart(32, '0');
const artOf = n => '/art/' + hex(n) + '.jpg';
let albumN = 0;
/* A local album of a genre, with its own picture and songs, whose songs were played `plays` times in all. */
function album(genre, songs, plays = 0) {
 const n = ++albumN, ids = Array.from({ length: songs }, (_, i) => 'sg' + n + '-' + i);
 store.songPlays[ids[0]] = plays;
 return { id: 'al' + n, genre, songIds: ids, cover: ['orb', '#111111', '#222222', '#333333'], art: artOf(n), n };
}
function setAlbums(list) { Lib.albums.clear(); for (const a of list) Lib.albums.set(a.id, a); }
const tilesIn = html => [...html.matchAll(/<button class="gtile"[^>]*>.*?<\/button>/gs)].map(m => m[0]);
const coverPaths = tile => Object.fromEntries([...tile.matchAll(/<span class="gc (f\d)"><span class="art gcart"><img alt="" src="([^"]+)"/g)].map(m => [m[1], m[2]]));

test('Genres on this PC: tiles with song counts, the most played album in the middle, and no inline style', () => {
 const rock = [album('Rock', 3, 1), album('Rock', 2, 9), album('Rock', 4, 4), album('Rock', 1, 2), album('rock', 1, 0)];
 setAlbums([...rock, album('Hip-Hop/Rap', 1, 0), album('Jazz', 1, 5), album('Metal', 2, 0), album('Pop', 1, 0), album('Folk', 1, 0), album('Blues', 1, 0)]);
 const html = tiles.localGenreRowHtml('h3');
 assert.doesNotMatch(html, /\sstyle\s*=/);
 assert.match(html, /^<section class="sec genredisc gtrow gt-local findGenreSec" data-grow="local" aria-labelledby="localGenreHeading">/);
 assert.match(html, /<h3 class="gttitle" id="localGenreHeading">Genres on this PC<\/h3>/);
 assert.doesNotMatch(html, /See all|genreAll/, 'no See all on this row');
 assert.match(html, /data-act="genrePrev"[^>]*aria-label="Previous genres" disabled>/, 'the first page: Previous is off');
 assert.match(html, /data-act="genreNext"[^>]*aria-label="Next genres">/, 'seven genres are two pages: Next is on');
 const all = tilesIn(html);
 assert.equal(all.length, 7, 'all genres, no cap');
 assert.match(all[0], /aria-label="Rock, 11 songs"/);
 assert.match(all[0], /class="gname"><span class="gn">Rock<\/span><span class="gcount">11 songs<\/span>/);
 assert.match(all[0], /data-act="findGenre" data-id="Rock" data-fk="genre-local-rock"/);
 // Plays: 9 (al2), 4 (al3), 2 (al4): al2 in the middle, al3 on the left, al4 on the right.
 assert.deepEqual(coverPaths(all[0]), { f1: artOf(rock[2].n), f3: artOf(rock[3].n), f2: artOf(rock[1].n) });
 assert.match(all[0], /<span class="gcovers" aria-hidden="true"><span class="gc f1">.*<span class="gc f3">.*<span class="gc f2">/s, 'back to front: left, right, middle');
 const hip = all.find(t => t.includes('data-id="Hip-Hop/Rap"'));
 assert.match(hip, /Hip-Hop\/\u200BRap/, 'a break after the slash');
 assert.match(hip, /aria-label="Hip-Hop\/Rap, 1 song"/, 'the name read out has no break');
 assert.match(hip, /<span class="gcount">1 song<\/span>/);
 assert.equal(all[1].includes('data-id="Metal"'), true, 'two songs come before the one-song genres');
 assert.match(all[1], /<span class="gc f2">/, 'a genre nobody played still shows its album, in library order');
});

test('a genre with two played albums draws two covers and one with one draws one', () => {
 const two = [album('Two', 1, 3), album('Two', 1, 8)], one = album('One', 1, 1);
 setAlbums([...two, one]);
 const all = tilesIn(tiles.localGenreRowHtml());
 assert.deepEqual(coverPaths(all[0]), { f1: artOf(two[0].n), f2: artOf(two[1].n) });
 assert.deepEqual(coverPaths(all[1]), { f2: artOf(one.n) });
 assert.doesNotMatch(all[1], /gc f1|gc f3/);
});

test('only the shown page draws covers, and a row with no genres draws nothing', () => {
 const list = Array.from({ length: 12 }, (_, i) => album('G' + String(i).padStart(2, '0'), 1, 5));
 setAlbums(list);
 tiles.GENRE.page.clear();
 const html = tiles.localGenreRowHtml();
 const all = tilesIn(html);
 assert.deepEqual(all.map(t => t.includes('gcovers')), [true, true, true, true, true, false, false, false, false, false, false, false]);
 tiles.GENRE.page.set('local', 1);
 assert.deepEqual(tilesIn(tiles.localGenreRowHtml()).map(t => t.includes('gcovers')), [false, false, false, false, false, true, true, true, true, true, false, false], 'the page kept across a redraw');
 assert.match(tiles.localGenreRowHtml(), /data-act="genrePrev"[^>]*aria-label="Previous genres">/, 'on page two Previous is on');
 tiles.GENRE.page.set('local', 2);
 assert.match(tiles.localGenreRowHtml(), /data-act="genreNext"[^>]*aria-label="Next genres" disabled>/, 'the last page: Next is off');
 tiles.GENRE.page.set('local', 99);
 assert.equal(tilesIn(tiles.localGenreRowHtml()).filter(t => t.includes('gcovers')).length, 2, 'a page past the end is the last page');
 setAlbums([]);
 assert.equal(tiles.localGenreRowHtml(), '');
 tiles.GENRE.page.clear();
});

// ---------- paging, in place ----------

/* A row as the page draws it, with just what the paging code touches. */
function fakeRow(id, count, { page = 0 } = {}) {
 const vars = {}, log = [];
 const row = { dataset: { grow: id }, vars, log };
 const makeTile = i => {
  const t = { dataset: { gi: String(i) }, covers: null, html: '' };
  t.querySelector = sel => sel === '.gcovers' ? t.covers : null;
  t.insertAdjacentHTML = (_pos, html) => { t.html = html; t.covers = { outerHTML: html, remove: () => { t.covers = null; } }; };
  t.closest = sel => sel === '.gtile' ? t : sel === '[data-grow]' ? row : null;
  return t;
 };
 row.tiles = Array.from({ length: count }, (_, i) => makeTile(i));
 // `ops` is the order the track was touched in: a page set, and the transition turned off and back on around it.
 const ops = [];
 row.track = { ops, style: { setProperty: (k, v) => { vars[k] = v; ops.push('page ' + v); }, set transition(v) { ops.push('transition ' + v); }, get transition() { return ''; } }, get offsetWidth() { ops.push('layout'); return 1000; } };
 row.view = { scrollLeft: 99 };
 const button = name => ({ name, disabled: false, closest: sel => sel === '[data-grow]' ? row : null, focus() { document.activeElement = this; log.push('focus ' + name); } });
 row.prev = button('prev'); row.next = button('next');
 row.querySelector = sel => ({ '[data-gtrack]': row.track, '[data-gview]': row.view, '[data-act="genrePrev"]': row.prev, '[data-act="genreNext"]': row.next })[sel] || null;
 row.querySelectorAll = sel => sel === '.gtile' ? row.tiles : [];
 tiles.GENRE.page.set(id, page);
 return row;
}
function drawLocal(count) {
 setAlbums(Array.from({ length: count }, (_, i) => album('G' + String(i).padStart(2, '0'), 1, 5)));
 tiles.GENRE.page.clear();
 tiles.localGenreRowHtml();
}

test('Next and Previous move one page: the track slides, the arrows follow, the new page gets its covers', () => {
 drawLocal(12);
 const row = fakeRow('local', 12);
 row.tiles.slice(0, 5).forEach(t => t.insertAdjacentHTML('afterbegin', 'x'));
 assert.equal(tiles.genreAction('genreNext', row.next), true);
 assert.equal(row.vars['--page'], '1');
 assert.equal(row.view.scrollLeft, 0);
 assert.equal(row.prev.disabled, false);
 assert.equal(row.next.disabled, false);
 assert.deepEqual(row.tiles.map(t => !!t.covers), [true, true, true, true, true, true, true, true, true, true, false, false], 'the page left stays for the slide, the page entered is drawn');
 tiles.genreAction('genreNext', row.next);
 assert.equal(row.vars['--page'], '2');
 assert.equal(row.next.disabled, true, 'the last page: Next is off');
 assert.deepEqual(row.tiles.map(t => !!t.covers), [false, false, false, false, false, true, true, true, true, true, true, true], 'two pages away: its covers are taken out');
 tiles.genreAction('genreNext', row.next);
 assert.equal(row.vars['--page'], '2', 'no page past the last');
 tiles.genreAction('genrePrev', row.prev);
 tiles.genreAction('genrePrev', row.prev);
 assert.equal(row.vars['--page'], '0');
 assert.equal(row.prev.disabled, true);
 tiles.genreAction('genrePrev', row.prev);
 assert.equal(row.vars['--page'], '0', 'no page before the first');
});

test('an arrow that turns off hands its focus to the other one', () => {
 drawLocal(7);
 const row = fakeRow('local', 7);
 document.activeElement = row.next;
 tiles.genreAction('genreNext', row.next);
 assert.equal(row.next.disabled, true);
 assert.deepEqual(row.log, ['focus prev']);
 document.activeElement = row.prev;
 row.log.length = 0;
 tiles.genreAction('genrePrev', row.prev);
 assert.deepEqual(row.log, ['focus next']);
 document.activeElement = null;
});

test('a tile that takes keyboard focus on another page brings its page, and the viewport never scrolls by itself', () => {
 drawLocal(12);
 const row = fakeRow('local', 12);
 tiles.onGenreFocus({ target: row.tiles[7] });
 assert.equal(row.vars['--page'], '1');
 assert.equal(row.view.scrollLeft, 0, 'the native scroll to the focused tile is undone');
 row.view.scrollLeft = 40;
 tiles.onGenreFocus({ target: row.tiles[6] });
 assert.equal(row.vars['--page'], '1');
 assert.equal(row.view.scrollLeft, 0);
 tiles.onGenreFocus({ target: row.tiles[11] });
 assert.equal(row.vars['--page'], '2');
 tiles.onGenreFocus({ target: row.tiles[0] });
 assert.equal(row.vars['--page'], '0');
 tiles.onGenreFocus({ target: { closest: () => null } });
 tiles.onGenreFocus(null);
});

test('a redraw puts every row on its page without waiting for the slide', () => {
 drawLocal(12);
 const row = fakeRow('local', 12, { page: 2 });
 const v = { querySelectorAll: sel => sel === '[data-grow]' ? [row] : [], querySelector: () => null };
 tiles.afterGenreRender(v);
 assert.equal(row.vars['--page'], '2');
 tiles.afterGenreRender(null);
 tiles.afterGenreRender({});
});

test('a redraw puts the track on its page with no transition, so it does not slide in again; a click slides', () => {
 drawLocal(12);
 const row = fakeRow('local', 12, { page: 2 });
 const v = { querySelectorAll: sel => sel === '[data-grow]' ? [row] : [], querySelector: () => null };
 tiles.afterGenreRender(v);
 assert.deepEqual(row.track.ops, ['transition none', 'page 2', 'layout', 'transition '], 'the move is applied, then laid out, then the transition is back');
 row.track.ops.length = 0;
 tiles.genreAction('genrePrev', row.prev);
 assert.deepEqual(row.track.ops, ['page 1'], 'a click on an arrow keeps the slide');
});

test('a narrower window shows fewer tiles to a page, and the row keeps the page that holds its first tile', () => {
 drawLocal(12);
 const row = fakeRow('local', 12, { page: 1 });
 row.tiles.slice(5, 10).forEach(t => t.insertAdjacentHTML('afterbegin', 'x'));
 const real = globalThis.getComputedStyle;
 const per = n => { globalThis.getComputedStyle = () => ({ getPropertyValue: name => name === '--gt-per' ? String(n) : '' }); };
 const v = { querySelectorAll: sel => sel === '[data-grow]' ? [row] : [], querySelector: () => null };
 try {
  per(3);
  tiles.afterGenreRender(v);
  assert.equal(row.vars['--page'], '1', 'tile 5 is on page 1 with three to a page');
  assert.deepEqual(row.tiles.map(t => !!t.covers), [false, false, false, true, true, true, false, false, false, false, false, false], 'covers of the three tiles shown, none elsewhere');
  assert.equal(row.next.disabled, false);
  tiles.genreAction('genreNext', row.next);
  tiles.genreAction('genreNext', row.next);
  assert.equal(row.vars['--page'], '3');
  assert.equal(row.next.disabled, true, 'twelve tiles, three to a page: four pages');
  per(1);
  tiles.afterGenreRender(v);
  assert.equal(row.vars['--page'], '9', 'the first tile shown (nine) stays shown');
  tiles.onGenreFocus({ target: row.tiles[2] });
  assert.equal(row.vars['--page'], '2');
  per(5);
  tiles.afterGenreRender(v);
  assert.equal(row.vars['--page'], '0');
  assert.equal(row.prev.disabled, true);
  per(99);
  tiles.afterGenreRender(v);
  assert.equal(row.vars['--page'], '0', 'a count it cannot use is five');
  globalThis.getComputedStyle = () => ({});
  tiles.afterGenreRender(v);
 } finally { globalThis.getComputedStyle = real; }
});

test('the styles carry the handoff numbers and turn the movement off for reduced motion', () => {
 const css = read('ui/styles/genretiles.css');
 for (const want of [
  'aspect-ratio:2/1', 'border-radius:14px', 'transition:transform 320ms cubic-bezier(.2,.8,.2,1)', 'translateX(calc(-1 * var(--page, 0) * (100% + var(--gt-gap))))',
  'width:calc((100% - (var(--gt-per) - 1) * var(--gt-gap)) / var(--gt-per))', '--gt-per:5', '@container main (max-width:1339px){.gtrow,.gtgridpage{--gt-per:4}}', '@container main (max-width:599px){.gtrow,.gtgridpage{--gt-per:1}}', '.srchead+.sec.gtrow{margin-top:0}', '.gtview{overflow:hidden;padding:4px;margin:-4px}', 'background:var(--s5);border-color:var(--q-div)', 'transition:background 160ms ease-out,border-color 160ms ease-out',
  'outline:2px solid var(--accent);outline-offset:3px', 'top:36px;width:64px;height:64px;border-radius:8px', 'box-shadow:0 8px 20px rgba(0,0,0,.5)', 'transition:transform 200ms cubic-bezier(.2,.8,.2,1)',
  '.gc.f1{right:58px;transform:rotate(-10deg)}', '.gc.f3{right:14px;transform:rotate(10deg)}', '.gc.f2{right:36px;transform:translateY(-4px)}',
  'translateX(-14px) rotate(-16deg)', 'translateX(14px) rotate(16deg)', 'translateY(-10px) scale(1.06)',
  'left:18px;top:0;bottom:0;width:48%', '-webkit-line-clamp:2', 'font:700 17px/1.2', 'font:600 13px/1.2', 'font:700 22px/1.2', 'font-size:26px', 'width:32px;height:32px', 'color:#4A453A'.replace('color:#4A453A', '--gt-off:#4A453A'),
  '.reduce-motion .gttrack,.reduce-motion .gtile,.reduce-motion .gc{transition:none}', '@media (prefers-reduced-motion:reduce){.gttrack,.gtile,.gc{transition:none}}',
 ]) assert.ok(css.includes(want), want);
 assert.doesNotMatch(css, /!important/, 'nothing fights the global reduced-motion rule');
 const index = read('ui/index.html');
 assert.match(index, /href="\/styles\/genretiles\.css"/);
});

// ---------- Browse by genre ----------

let GEN = 40, nextId = 5000;
const sentLog = [];
window.banana.appleBrowse = payload => { const id = ++nextId; env.calls.push(['appleBrowse', payload]); sentLog.push([id, payload]); return id; };
const reads = () => sentLog.filter(([, p]) => p.view === 'charts' && p.detail).map(([, p]) => p.detail.id);
const idOf = (viewName, detailId) => { for (let i = sentLog.length - 1; i >= 0; i--) { const [id, p] = sentLog[i]; if (p.view === viewName && (detailId === undefined || (p.detail && p.detail.id === detailId))) return id; } return null; };
const ENABLED = { recommendations: true, recent: true, charts: true, genres: true, librarySongs: false, libraryAlbums: false, libraryArtists: false, favorites: false, libraryPlaylists: false, playlistTracks: false, albumTracks: false, artistAlbums: false, search: false };
const ref = (kind, id) => ({ provider: 'appleMusic', namespace: 'catalog', kind, id });
const genreCard = (id, title) => ({ kind: 'card', reference: ref('genre', id), title, subtitle: null, trackCount: null });
const songRow = (n, album, artist, extra = {}) => ({ kind: 'song', occurrenceKey: 'w-' + n, position: n, track: { identity: { catalog: 'c' + n }, libraryId: null, title: 'Song ' + n, artist, album, durationMs: 200000 }, availability: 'playable', ...extra });
/* The host names the cover of a song of a chart it just sent. */
const artFor = (chartId, n, token, path) => onBridge({ op: 'appleArtPage', payload: { generation: 7, page: { kind: 'browse', generation: GEN, collection: { provider: 'appleMusic', key: 'k' + chartId, revision: 0 } }, items: [{ slot: { kind: 'item', key: 'ak' + n, id: 'w-' + n }, art: { token, revision: 1, state: 'ready', artUrl: path } }] } });
const page = (id, viewName, items, extra = {}) => onBridge({ op: 'appleBrowsePage', payload: { id, provider: 'appleMusic', generation: GEN, view: viewName, collection: { provider: 'appleMusic', key: 'k' + id, revision: 0 }, items, ...extra } });
const failedRead = (id, viewName, code, extra = {}) => onBridge({ op: 'appleBrowseFailed', payload: { id, provider: 'appleMusic', generation: GEN, view: viewName, code, ...extra } });
const NAMES = ['Pop', 'Rock', 'Hip-Hop/Rap', 'Jazz', 'Metal', 'Forró', 'Reggae'];
function connect() {
 router.setRoute({ name: 'home' });
 tiles.dropGenreCovers(); tiles.GENRE.page.clear();
 setAlbums([]);
 onBridge({ op: 'appleStatus', payload: { state: 'unavailable' } });
 onBridge({ op: 'appleStatus', payload: { state: 'connected' } });
 GEN++;
 env.take(); sentLog.length = 0;
 onBridge({ op: 'appleBrowseState', payload: { provider: 'appleMusic', generation: GEN, enabled: ENABLED } });
 renderView({ keepFocus: true });
 for (const v of ['recommendations', 'recent', 'charts']) assert.ok(idOf(v), v + ' is read');
 return { feeds: ['recommendations', 'recent', 'charts'].map(v => [idOf(v), v]), genres: idOf('genres') };
}
const settleFeeds = feeds => { for (const [id, v] of feeds) page(id, v, []); };
const appleTiles = () => tilesIn(view().split('data-grow="apple"')[1] || '');

test('Browse by genre: tiles with See all and arrows; no cover is read before the Home feeds have settled', () => {
 const { feeds, genres } = connect();
 assert.match(view(), /<section class="sec genredisc gtrow gt-apple" aria-labelledby="appleGenreHeading" aria-busy="true">/);
 assert.equal((view().match(/class="gtile skel"/g) || []).length, 5);
 page(genres, 'genres', NAMES.map((n, i) => genreCard('g' + i, n)));
 assert.deepEqual(reads(), [], 'the feeds are still loading');
 const html = view();
 assert.match(html, /<section class="sec genredisc gtrow gt-apple" data-grow="apple" aria-labelledby="appleGenreHeading">/);
 assert.match(html, /<h3 class="gttitle" id="appleGenreHeading">Browse by genre<\/h3>/);
 assert.match(html, /<button class="gtall" data-act="genreAll" data-fk="genre-all">See all<\/button>/);
 assert.match(html, /data-act="genrePrev"[^>]*disabled>/);
 assert.match(html, /data-act="genreNext"[^>]*aria-label="Next genres">/);
 const all = appleTiles();
 assert.equal(all.length, 7);
 assert.match(all[2], /data-act="appleGenreOpen" data-ai="a\d+" data-fk="genre:g2" aria-label="Hip-Hop\/Rap"/);
 assert.match(all[2], /Hip-Hop\/\u200BRap/);
 assert.doesNotMatch(all[2], /gcount/, 'no song count on Apple genres');
 assert.doesNotMatch(all.join(''), /gcovers/, 'no covers before any chart was read');
 settleFeeds(feeds);
 assert.deepEqual(reads(), ['g0', 'g1'], 'two genres at once (the host works on two reads), in tile order');
});

test('the covers of an Apple genre come from the albums of its most played songs, two genres are read at once, and none twice', () => {
 const { feeds, genres } = connect();
 page(genres, 'genres', NAMES.map((n, i) => genreCard('g' + i, n)));
 settleFeeds(feeds);
 assert.deepEqual(reads(), ['g0', 'g1']);
 page(idOf('charts', 'g0'), 'charts', [songRow(1, 'Album A', 'Artist A'), songRow(2, 'Album A', 'Artist A'), songRow(3, 'Album B', 'Artist B'), songRow(4, '', 'Nobody'), songRow(5, 'Album C', 'Artist C'), songRow(6, 'Album D', 'Artist D')], { detail: ref('genre', 'g0') });
 assert.deepEqual(reads(), ['g0', 'g1', 'g2'], 'the next genre is asked as soon as one of the two is in');
 renderView({ keepFocus: true });
 let first = appleTiles()[0];
 assert.equal((first.match(/<span class="gc f\d">/g) || []).length, 3, 'three albums, not four songs');
 assert.match(first, /<span class="gc f1">.*<span class="gc f3">.*<span class="gc f2">/s);
 // The page asks for no more while two reads are out, and never again for a genre that was asked.
 renderView({ keepFocus: true }); renderView({ keepFocus: true });
 assert.deepEqual(reads(), ['g0', 'g1', 'g2']);
 failedRead(idOf('charts', 'g1'), 'charts', 'busy', { detail: ref('genre', 'g1') });
 assert.deepEqual(reads(), ['g0', 'g1', 'g2', 'g3'], 'a failed genre does not stop the others');
 page(idOf('charts', 'g2'), 'charts', [songRow(7, 'Album E', 'Artist E')], { detail: ref('genre', 'g2') });
 page(idOf('charts', 'g3'), 'charts', [], { detail: ref('genre', 'g3') });
 page(idOf('charts', 'g4'), 'charts', [songRow(8, 'Album F', 'Artist F'), songRow(9, 'Album G', 'Artist G')], { detail: ref('genre', 'g4') });
 assert.deepEqual(reads(), ['g0', 'g1', 'g2', 'g3', 'g4'], 'only the five tiles on the shown page are read');
 renderView({ keepFocus: true });
 const all = appleTiles();
 assert.doesNotMatch(all[1], /gcovers/, 'a failed read leaves the clean tile');
 assert.deepEqual([all[2], all[3], all[4]].map(t => (t.match(/<span class="gc f\d">/g) || []).length), [1, 0, 2]);
 assert.match(all[2], /<span class="gc f2">/);
 assert.doesNotMatch(all[2], /gc f1|gc f3/);
 assert.doesNotMatch(all[5] + all[6], /gcovers/, 'tiles on the next page draw nothing yet');
 for (let i = 0; i < 3; i++) renderView({ keepFocus: true });
 assert.deepEqual(reads(), ['g0', 'g1', 'g2', 'g3', 'g4'], 'nothing is asked twice');
});

test('moving to the next page of genres reads that page, two genres at once', () => {
 const { feeds, genres } = connect();
 page(genres, 'genres', NAMES.map((n, i) => genreCard('g' + i, n)));
 settleFeeds(feeds);
 for (let i = 0; i < 5; i++) page(idOf('charts', 'g' + i), 'charts', [songRow(20 + i, 'Album ' + i, 'Artist ' + i)], { detail: ref('genre', 'g' + i) });
 assert.deepEqual(reads(), ['g0', 'g1', 'g2', 'g3', 'g4']);
 const row = fakeRow('apple', 7);
 row.tiles.slice(0, 5).forEach(t => t.insertAdjacentHTML('afterbegin', 'x'));
 tiles.genreAction('genreNext', row.next);
 assert.deepEqual(reads(), ['g0', 'g1', 'g2', 'g3', 'g4', 'g5', 'g6'], 'g5 and g6 are read together: the page has the two left');
 assert.equal(row.tiles[5].covers, null, 'the tile is drawn when its chart is in');
 page(idOf('charts', 'g5'), 'charts', [songRow(30, 'Album 5', 'Artist 5')], { detail: ref('genre', 'g5') });
 assert.deepEqual(reads().slice(-2), ['g5', 'g6']);
});

test('a new account generation drops what was learned about covers', () => {
 const { feeds, genres } = connect();
 page(genres, 'genres', NAMES.map((n, i) => genreCard('g' + i, n)));
 settleFeeds(feeds);
 page(idOf('charts', 'g0'), 'charts', [songRow(40, 'Album Z', 'Artist Z')], { detail: ref('genre', 'g0') });
 assert.ok(tiles.GENRE.covers.size > 0);
 const was = tiles.GENRE.gen;
 onBridge({ op: 'appleBrowseState', payload: { provider: 'appleMusic', generation: GEN + 1, enabled: ENABLED } });
 GEN++;
 renderView({ keepFocus: true });
 assert.notEqual(tiles.GENRE.gen, was);
 assert.equal([...tiles.GENRE.covers.values()].filter(r => r.state === 'done').length, 0);
});

test('five genres with songs of their own keep their covers when the later charts push the first lists out', () => {
 const { feeds, genres } = connect();
 page(genres, 'genres', NAMES.map((n, i) => genreCard('g' + i, n)));
 settleFeeds(feeds);
 const songs = i => [0, 1, 2].map(j => 100 + i * 10 + j);
 for (let i = 0; i < 5; i++) {
  const id = idOf('charts', 'g' + i);
  page(id, 'charts', songs(i).map(n => songRow(n, 'Album ' + n, 'Artist ' + n, { artKey: 'ak' + n })), { detail: ref('genre', 'g' + i) });
  for (const n of songs(i)) artFor(id, n, hex(7000 + n), artOf(n));
 }
 assert.ok(!browse.colOf('charts', ref('genre', 'g0')), 'the first chart list was pushed out by the later ones: its songs are gone from the page');
 renderView({ keepFocus: true });
 const all = appleTiles();
 for (let i = 0; i < 5; i++) {
  assert.equal((all[i].match(/data-art="/g) || []).length, 3, 'genre ' + i + ' names its three covers');
  assert.deepEqual([...all[i].matchAll(/src="(\/art\/[^"]+)"/g)].map(m => m[1]).sort(), songs(i).map(artOf).sort(), 'genre ' + i + ' draws its own pictures');
 }
});

test('a page change and a chart that comes in late ask for the covers they put on the page', () => {
 const { feeds, genres } = connect();
 page(genres, 'genres', NAMES.map((n, i) => genreCard('g' + i, n)));
 settleFeeds(feeds);
 const id = idOf('charts', 'g0');
 page(id, 'charts', [songRow(900, 'Album N', 'Artist N', { artKey: 'ak900' })], { detail: ref('genre', 'g0') });
 artFor(id, 900, hex(7900), artOf(900));
 const row = fakeRow('apple', 7);
 row.tiles.slice(0, 5).forEach(t => t.insertAdjacentHTML('afterbegin', 'x'));
 clearTimeout(registry.ART.timer); registry.ART.timer = 0;
 tiles.genreAction('genreNext', row.next);
 assert.notEqual(registry.ART.timer, 0, 'the covers of the new page are asked for, not left until something scrolls');
 clearTimeout(registry.ART.timer); registry.ART.timer = 0;
 // A chart that comes in later draws its tiles in place and asks for those covers too.
 page(idOf('charts', 'g1'), 'charts', [songRow(901, 'Album M', 'Artist M', { artKey: 'ak901' })], { detail: ref('genre', 'g1') });
 assert.notEqual(registry.ART.timer, 0);
 clearTimeout(registry.ART.timer); registry.ART.timer = 0;
});

test('the covers of the tiles shown are asked for as soon as they are named, as near, and let go with their page', () => {
 const { feeds, genres } = connect();
 tiles.installGenreTiles({ addEventListener() {} });
 const asked = [];
 window.banana.appleArtDemand = p => { asked.push(p); return ++nextId; };
 page(genres, 'genres', NAMES.map((n, i) => genreCard('g' + i, n)));
 settleFeeds(feeds);
 const id = idOf('charts', 'g0');
 page(id, 'charts', [songRow(960, 'Album P', 'Artist P', { artKey: 'ak960' }), songRow(961, 'Album R', 'Artist R', { artKey: 'ak961' })], { detail: ref('genre', 'g0') });
 artFor(id, 960, hex(7960), artOf(960)); artFor(id, 961, hex(7961), artOf(961));
 clearTimeout(registry.ART.timer); registry.ART.timer = 0;
 asked.length = 0;
 // Nothing is on screen (the page has no layout here): only the Home tiles ask.
 registry.syncDemand(1000);
 assert.deepEqual(asked.flatMap(p => p.add.map(a => [a.token, a.visibility])).sort(), [[hex(7960), 'near'], [hex(7961), 'near']]);
 // Another page of tiles is shown: the covers of the first page are let go once the host's grace is over.
 tiles.GENRE.page.set('apple', 1);
 asked.length = 0;
 registry.syncDemand(1000 + 1);
 registry.syncDemand(1000 + registry.RELEASE_MS + 2);
 assert.deepEqual(asked.flatMap(p => p.remove).sort(), [hex(7960), hex(7961)]);
 tiles.GENRE.page.clear();
 // Away from Home nothing is held for the tiles.
 router.setRoute({ name: 'appleGenres' });
 registry.syncDemand(5000);
 router.setRoute({ name: 'home' });
 delete window.banana.appleArtDemand;
 clearTimeout(registry.ART.timer); registry.ART.timer = 0;
});

test('a page that names the covers of a chart draws the tiles of that genre with them at once', () => {
 const { feeds, genres } = connect();
 tiles.installGenreTiles({ addEventListener() {} });
 page(genres, 'genres', NAMES.map((n, i) => genreCard('g' + i, n)));
 settleFeeds(feeds);
 // The tile as it is on the page: it takes the covers drawn for it, and keeps them until they are drawn again.
 const tile = { dataset: { gid: 'g0' }, html: '', covers: null };
 tile.querySelector = sel => sel === '.gcovers' ? tile.covers : null;
 tile.insertAdjacentHTML = (_pos, html) => { tile.html = html; tile.covers = { remove() { tile.covers = null; }, set outerHTML(h) { tile.html = h; } }; };
 const real = document.querySelectorAll;
 document.querySelectorAll = sel => sel === '.gtile[data-gid]' ? [tile] : [];
 try {
  const id = idOf('charts', 'g0');
  page(id, 'charts', [songRow(970, 'Album Q', 'Artist Q', { artKey: 'ak970' })], { detail: ref('genre', 'g0') });
  assert.match(tile.html, /<span class="gc f2">/, 'the tile is drawn when its chart is in');
  assert.doesNotMatch(tile.html, /data-art=/, 'the cover has no name yet');
  artFor(id, 970, hex(7970), artOf(970));
  assert.match(tile.html, new RegExp('data-art="' + hex(7970) + '"'), 'its name comes with the page of covers: the tile is drawn again then');
  assert.match(tile.html, new RegExp('src="' + artOf(970) + '"'));
 } finally { document.querySelectorAll = real; }
 clearTimeout(registry.ART.timer); registry.ART.timer = 0;
});

test('the covers of a genre tile are not sampled for tint, the other covers still are', async () => {
 setAlbums([album('Rock', 1, 3), album('Rock', 1, 2)]);
 const html = tiles.localGenreRowHtml();
 assert.match(html, /<img alt="" src="\/art\//, 'the covers are pictures');
 assert.doesNotMatch(html, /data-tint-src/);
 const { artHtml } = await import('../../ui/js/ui/art.js');
 assert.match(artHtml({ art: artOf(1) }), /data-tint-src/);
 assert.doesNotMatch(artHtml({ art: artOf(1) }, 'x', { tint: false }), /data-tint-src/);
 setAlbums([]);
});

test('a genre read that failed is tried once more, a while later and on a later draw, never in a loop', () => {
 const { feeds, genres } = connect();
 page(genres, 'genres', NAMES.map((n, i) => genreCard('g' + i, n)));
 settleFeeds(feeds);
 const count = () => reads().filter(x => x === 'g0').length;
 failedRead(idOf('charts', 'g0'), 'charts', 'busy', { detail: ref('genre', 'g0') });
 for (let i = 1; i < 5; i++) page(idOf('charts', 'g' + i), 'charts', [], { detail: ref('genre', 'g' + i) });
 assert.equal(count(), 1);
 renderView({ keepFocus: true });
 assert.equal(count(), 1, 'a redraw right after the failure does not ask again');
 tiles.GENRE.covers.get('g0').at = 0;
 renderView({ keepFocus: true });
 assert.equal(count(), 2, 'some time later, the next draw asks once more');
 failedRead(idOf('charts', 'g0'), 'charts', 'busy', { detail: ref('genre', 'g0') });
 tiles.GENRE.covers.get('g0').at = 0;
 renderView({ keepFocus: true }); renderView({ keepFocus: true });
 assert.equal(count(), 2, 'one more try, no more');
});

test('a chart that never answers holds one place only, and gives it up after the time allowed', async t => {
 t.mock.timers.enable({ apis: ['setTimeout'] });
 const { feeds, genres } = connect();
 page(genres, 'genres', NAMES.map((n, i) => genreCard('g' + i, n)));
 settleFeeds(feeds);
 assert.deepEqual(reads(), ['g0', 'g1']);
 page(idOf('charts', 'g1'), 'charts', [], { detail: ref('genre', 'g1') });
 assert.deepEqual(reads(), ['g0', 'g1', 'g2'], 'g0 is still out, the other place goes on');
 page(idOf('charts', 'g2'), 'charts', [], { detail: ref('genre', 'g2') });
 assert.deepEqual(reads(), ['g0', 'g1', 'g2', 'g3']);
 t.mock.timers.tick(tiles.READ_TIMEOUT_MS + 1);
 assert.deepEqual(reads(), ['g0', 'g1', 'g2', 'g3', 'g4'], 'the next genre goes after the time allowed');
});

// ---------- See all ----------

test('See all opens a page with every Apple genre as a tile, covers read as the tiles come into view', () => {
 const { feeds, genres } = connect();
 page(genres, 'genres', NAMES.map((n, i) => genreCard('g' + i, n)));
 settleFeeds(feeds);
 assert.equal(tiles.genreAction('genreAll', {}), true);
 assert.equal(router.route.name, 'appleGenres');
 const html = tiles.viewGenreGrid();
 assert.match(html, /<h1 class="gttitle">Browse by genre<\/h1>/);
 assert.match(html, /data-ggrid role="group" aria-label="Browse by genre"/);
 assert.equal(tilesIn(html).length, 7, 'every genre');
 assert.match(html, /data-act="appleGenreOpen" data-ai="a\d+" data-fk="genre:g5" aria-label="Forró"/);
 assert.doesNotMatch(html, /gcovers/, 'covers come with the tiles that are seen');
 assert.doesNotMatch(html, /\sstyle\s*=/);
 assert.equal(tiles.genreAction('nothingToDoWithGenres', {}), false);
});

test('See all draws again the covers of the tiles it has shown, so a redraw never shows a frame without them', () => {
 const { feeds, genres } = connect();
 page(genres, 'genres', NAMES.map((n, i) => genreCard('g' + i, n)));
 settleFeeds(feeds);
 page(idOf('charts', 'g0'), 'charts', [songRow(950, 'Album S', 'Artist S')], { detail: ref('genre', 'g0') });
 router.setRoute({ name: 'appleGenres' });
 assert.doesNotMatch(tiles.viewGenreGrid(), /gcovers/, 'nothing was seen yet');
 // The grid as the page has it: every tile is in view.
 const cells = Array.from({ length: 7 }, (_, i) => {
  const t = { dataset: { gi: String(i), gid: 'g' + i }, covers: null };
  t.querySelector = sel => sel === '.gcovers' ? t.covers : null;
  t.insertAdjacentHTML = () => { t.covers = {}; };
  return t;
 });
 const grid = { querySelectorAll: sel => sel === '.gtile[data-gid]' ? cells : [] };
 tiles.afterGenreRender({ querySelectorAll: () => [], querySelector: sel => sel === '[data-ggrid]' ? grid : null });
 const html = tilesIn(tiles.viewGenreGrid());
 assert.match(html[0], /<span class="gc f2">/, 'the tile whose chart is in has its cover in the markup of the redraw');
 assert.doesNotMatch(html[1], /gcovers/);
 router.setRoute({ name: 'home' });
});

test('See all is drawn again when Apple Music disconnects or the account changes', () => {
 const { feeds, genres } = connect();
 page(genres, 'genres', NAMES.map((n, i) => genreCard('g' + i, n)));
 settleFeeds(feeds);
 router.setRoute({ name: 'appleGenres' });
 renderView({ keepFocus: true });
 assert.match(view(), /data-ggrid/);
 onBridge({ op: 'appleBrowseState', payload: { provider: 'appleMusic', generation: GEN + 1, enabled: ENABLED } });
 GEN++;
 assert.match(view(), /aria-busy="true"/, 'another account: the old tiles are gone and the page waits for its own');
 onBridge({ op: 'appleStatus', payload: { state: 'unavailable' } });
 assert.match(view(), /Apple Music isn&#39;t connected\./, 'disconnected: the tiles do not stay');
 router.setRoute({ name: 'home' });
});

test('See all says so when Apple Music is off, while it loads and when the genres failed', () => {
 router.setRoute({ name: 'appleGenres' });
 onBridge({ op: 'appleStatus', payload: { state: 'notInstalled' } });
 assert.match(tiles.viewGenreGrid(), /Apple Music isn&#39;t connected\./);
 const { genres } = connect();
 assert.match(tiles.viewGenreGrid(), /aria-busy="true"/);
 assert.equal((tiles.viewGenreGrid().match(/class="gtile skel"/g) || []).length, 10);
 failedRead(genres, 'genres', 'busy');
 assert.match(tiles.viewGenreGrid(), /Couldn&#39;t load genres\./);
 router.setRoute({ name: 'home' });
});

test('See all opened before the Home feeds are in reads its covers once they are, without another draw', () => {
 const { feeds, genres } = connect();
 page(genres, 'genres', NAMES.map((n, i) => genreCard('g' + i, n)));
 router.setRoute({ name: 'appleGenres' });
 const cells = Array.from({ length: 7 }, (_, i) => {
  const t = { dataset: { gi: String(i), gid: 'g' + i }, covers: null };
  t.querySelector = sel => sel === '.gcovers' ? t.covers : null;
  t.insertAdjacentHTML = () => { t.covers = {}; };
  return t;
 });
 tiles.viewGenreGrid();
 const grid = { querySelectorAll: sel => sel === '.gtile[data-gid]' ? cells : [] };
 tiles.afterGenreRender({ querySelectorAll: () => [], querySelector: sel => sel === '[data-ggrid]' ? grid : null });
 assert.deepEqual(reads(), [], 'the feeds are still loading');
 settleFeeds(feeds);
 assert.deepEqual(reads(), ['g0', 'g1']);
 router.setRoute({ name: 'home' });
});
