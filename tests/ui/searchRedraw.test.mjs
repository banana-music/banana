// A search page is drawn again for every answer that comes in. What it knows of the songs on this PC is worked out once for a
// text, and what is on the page must be the same as if it were worked out each time.
import {beforeEach, test} from 'node:test';
import assert from 'node:assert/strict';
import {installEnv, localId, localLibrary} from './env.mjs';

const env = installEnv();
const {L, onBridge} = await import('../../ui/js/host.js');
const {setRoute} = await import('../../ui/js/router.js');
const {Lib, loadLibrary, store} = await import('../../ui/js/state.js');
const {searchAction} = await import('../../ui/js/views/search.js');
const {renderView} = await import('../../ui/js/views/index.js');

// Twelve albums of four songs by six artists. A song's length is read only to make its row, and every such read counts.
const WORDS = ['River', 'Night River', 'Riverside', 'Golden', 'Rivers of Gold', 'Echo'], GENRES = ['Rock', 'Pop', 'Jazz', ''];
let made = 0;
function library() {
 const lib = localLibrary(Array.from({length: 12}, (_, i) => ({id: 'al.' + i, size: 4, title: WORDS[i % 6] + ' ' + i})));
 lib.artists = Array.from({length: 6}, (_, i) => ({id: 'ar.' + i, name: ['Echo', 'Golden Hour', 'River Kids', 'Mara', 'Nils', 'The Rivers'][i], avatar: ['#111111', '#222222', '#333333']}));
 lib.albums.forEach((a, i) => Object.assign(a, {artistId: 'ar.' + i % 6, genre: GENRES[i % 4], released: String(1998 + i) + '-01-01'}));
 lib.songs.forEach((s, i) => { s.title = WORDS[(i * 5) % 6] + ' ' + i; s.artistId = lib.albums[Math.floor(i / 4)].artistId; Object.defineProperty(s, 'durationMs', {get() { made++; return 180000 + i * 1000; }}); });
 lib.playlists = [{id: 'pl.' + 'a'.repeat(32), title: 'River list', songIds: lib.songs.slice(0, 9).map(s => s.id)}];
 return lib;
}
const page = env.el('#view');
let html = '', draws = 0;
Object.defineProperty(page, 'innerHTML', {get: () => html, set: v => { html = v; draws++; }});
const draw = () => { renderView({keepFocus: true}); return html; };
/* The same page with nothing kept: the library arrives once more, so every row is new. */
const fresh = () => { loadLibrary(library()); return draw(); };
const open = q => { setRoute({name: 'search', q}); L.term = q; L.results = null; L.query = null; L.lyrics = null; L.lyricsAnswers = null; L.lyricsAsked = null; };
const songs = answer => onBridge({op: 'searchResults', payload: {queryId: L.query = 7, tracks: answer}});
const lyrics = (lines, done = true) => { L.lyricsAsked = {id: 8, text: L.term}; onBridge({op: 'lyricsMatches', payload: {queryId: 8, songs: lines.map(([n, line]) => ({id: localId(n), line})), done}}); };

beforeEach(() => { store.songPlays = {}; loadLibrary(library()); open(''); draw(); });

test('the same text draws the same page however often it is drawn, with filters, an open menu and lyrics too', () => {
 for (const q of ['river', 'r', 'golden river', 'the rivers', 'river 7', 'artist: echo', 'river genre: rock', 'year: 2001', 'lyrics: some line', 'nothing like it']) {
  open(q);
  const first = draw();
  assert.equal(draw(), first, q);
  assert.equal(fresh(), first, q + ', all worked out again');
 }
 open('river');
 draw();
 for (const [act, data] of [['findPill', {id: 'genre'}], ['findPillPick', {id: 'genre', v: 'Rock'}], ['findPill', {id: 'artist'}], ['findPill', {id: 'genre'}], ['findPillClear', {id: 'genre'}]]) {
  searchAction(act, {dataset: data});
  const now = draw();
  assert.equal(draw(), now, act);
  assert.equal(fresh(), now, act + ', all worked out again');
 }
 // Words that are in no name, only in lyrics.
 open('down by the');
 lyrics([[3, 'down by the water'], [40, 'going down by the train']]);
 const lined = draw();
 assert.match(lined, /down by the water[^]*going down by the train/);
 assert.equal(fresh(), lined);
});

test('the rows of the songs on this PC are made once, and again for a play, another library or after leaving the search', () => {
 const since = act => { made = 0; act(); return made; };
 open('river');
 const all = since(draw);
 assert.ok(all >= Lib.songs.size);
 assert.equal(since(draw), 0);
 assert.equal(since(() => { open('golden'); draw(); }), 0, 'another text needs the same rows');
 const played = [...html.matchAll(/data-song="([^"]+)"/g)].at(-1)[1];
 store.songPlays[played] = 25;
 assert.equal(since(draw), all);
 assert.equal(fresh(), draw());
 assert.equal(since(() => { loadLibrary(library()); draw(); }), all);
 setRoute({name: 'home'}); draw(); open('golden');
 assert.equal(since(draw), all, 'nothing is kept once the search is left');
});

test('an answer that changes nothing on the page does not draw it again', () => {
 const drew = act => { draws = 0; act(); return draws; };
 open('down by the'); draw();
 const known = {identity: {local: localId(1)}, title: 'Whatever', artist: 'Echo', durationMs: 1000};
 assert.equal(drew(() => songs([known])), 0, 'the library shows its songs already');
 assert.equal(drew(() => lyrics([])), 0, 'the text is in no lyrics');
 assert.equal(drew(() => lyrics([[4, 'down by the water']])), 1);
 assert.match(html, /down by the water/);
 assert.equal(drew(() => lyrics([[4, 'down by the water']])), 0, 'the same line again');
 assert.equal(drew(() => lyrics([[4, 'down by the water']], false)), 1, 'the page says that lyrics are still read');
 assert.match(html, /Searching lyrics on this PC/);
 assert.equal(drew(() => lyrics([[4, 'down by the water']])), 1, 'and stops saying so');
 assert.doesNotMatch(html, /Searching lyrics/);
 assert.equal(drew(() => songs([{identity: {local: 'l.' + 'f'.repeat(32)}, title: 'Down by the Bay', artist: 'Someone', durationMs: 1000}])), 1, 'a song the library does not hold');
 assert.match(html, /Down by the Bay/);
 setRoute({name: 'home'}); draw();
 assert.equal(drew(() => { songs([]); lyrics([[5, 'river']]); }), 0, 'no other page');
});
