// Item 47 search discovery: field-tag parsing and filtering, real-data suggestions, local genre browsing,
// lyrics matches, source-filter honesty and the page actions that drive them.
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {installEnv} from './env.mjs';
import {search} from '../../ui/js/logic/searchRanking.js';
import {appleText, FIELD_TAGS, fieldTag, localGenres, parseSearchQuery, lyricHolds, lyricText, parseYearFilter, removeFieldTag, suggestions} from '../../ui/js/logic/searchDiscovery.js';

const env = installEnv();
const {resultsHtml, viewSearch} = await import('../../ui/js/views/search.js');
const S = (id, title, artist, album, pop = 0, src = 'apple') => ({id, title, artist, album, time: '3:00', pop, src});

test('field-tag queries parse quoted values, remove one tag and keep ordinary text and URLs intact', () => {
 const raw = 'artist:"Daft Punk" genre:Disco year:2013..2016 live';
 const p = parseSearchQuery(raw);
 assert.equal(p.freeText, 'live');
 assert.deepEqual(p.tags.map(t => [t.field, t.value]), [['artist', 'Daft Punk'], ['genre', 'Disco'], ['year', '2013..2016']]);
 assert.deepEqual(p.fields.map(t => t.field), ['artist', 'genre', 'year']);
 assert.equal(p.lyrics, false);
 assert.equal(removeFieldTag(raw, 0), 'genre:Disco year:2013..2016 live');
 assert.equal(removeFieldTag(raw, 2), 'artist:"Daft Punk" genre:Disco live');
 assert.equal(fieldTag('genre', 'Dream pop'), 'genre:"Dream pop"');
 assert.equal(fieldTag('title', 'Runaway'), 'title:Runaway');
 assert.deepEqual(parseYearFilter('2013..2016'), {from: 2013, to: 2016});
 assert.deepEqual(parseYearFilter('2013-2016'), {from: 2013, to: 2016});
 assert.equal(parseYearFilter('2016..2013'), null);
 assert.equal(parseSearchQuery('lyrics:Runaway').lyrics, true);
 assert.equal(parseSearchQuery('http://example.com').freeText, 'http://example.com', 'an unknown scheme is not mistaken for a field tag');
 // Spaced and unfinished known tags never leak into free text.
 let spaced = parseSearchQuery('lyrics: hello');
 assert.equal(spaced.lyrics, true);
 assert.equal(spaced.freeText, '');
 assert.deepEqual(spaced.tags.map(t => [t.field, t.value]), [['lyrics', 'hello']]);
 assert.equal(parseSearchQuery('other: lyrics:').lyrics, true, 'an unknown field cannot swallow a known tag');
 spaced = parseSearchQuery('lyrics:');
 assert.equal(spaced.lyrics, true);
 assert.equal(spaced.freeText, '');
 assert.deepEqual(spaced.tags, []);
 assert.equal(search(DISCOVERY_DATA, 'lyrics:', 'all').top, null, 'an empty lyrics tag finds nothing');
 spaced = parseSearchQuery('Low Tide artist:');
 assert.equal(spaced.freeText, 'Low Tide', 'an empty field tag is stripped from the free text');
 assert.deepEqual(spaced.tags, []);
 spaced = parseSearchQuery('artist: Daft Punk');
 assert.equal(spaced.freeText, '', 'a space after the colon starts an unquoted value that runs to the end');
 assert.deepEqual(spaced.fields.map(t => [t.field, t.value]), [['artist', 'Daft Punk']]);
 spaced = parseSearchQuery('artist: Daft Punk genre: Electronic Dance year: 2013 live');
 assert.deepEqual(spaced.fields.map(t => [t.field, t.value]), [['artist', 'Daft Punk'], ['genre', 'Electronic Dance'], ['year', '2013']], 'an unquoted value stops at the next tag, and a year is one word');
 assert.equal(spaced.freeText, 'live');
 assert.equal(removeFieldTag('artist: Daft Punk genre:Disco', 0), 'genre:Disco', 'a chip removes exactly its own spaced value');
 spaced = parseSearchQuery('artist:Daft Punk');
 assert.deepEqual(spaced.fields.map(t => [t.field, t.value]), [['artist', 'Daft']], 'without a space the value still ends at whitespace');
 assert.equal(spaced.freeText, 'Punk');
 spaced = parseSearchQuery('live artist:"Daft Pu');
 assert.deepEqual(spaced.fields.map(t => [t.field, t.value]), [['artist', 'Daft Pu']], 'an unfinished quote takes the rest of the input');
 assert.equal(spaced.freeText, 'live');
 spaced = parseSearchQuery('album:"Random Access" artist:"Daft');
 assert.deepEqual(spaced.fields.map(t => [t.field, t.value]), [['album', 'Random Access'], ['artist', 'Daft']]);
 spaced = parseSearchQuery('artist:"');
 assert.deepEqual(spaced.fields, [], 'an empty unfinished quote is an empty tag');
 assert.equal(spaced.freeText, '');
 spaced = parseSearchQuery('lyrics : hello world');
 assert.equal(spaced.lyrics, true, 'lyrics with a space before the colon is still the lyrics tag');
 assert.equal(spaced.freeText, '');
 assert.equal(parseSearchQuery('Low Tide lyrics :').lyrics, true);
 assert.equal(parseSearchQuery('Low Tide lyrics :').freeText, 'Low Tide');
 assert.equal(parseSearchQuery('artist : Daft').freeText, 'artist : Daft', 'only lyrics takes a space before its colon');
 spaced = parseSearchQuery('artist:   "Daft Punk" live');
 assert.equal(spaced.freeText, 'live');
 assert.deepEqual(spaced.fields.map(t => [t.field, t.value]), [['artist', 'Daft Punk']]);
 for (const t of FIELD_TAGS) {
  const e = parseSearchQuery(t.example);
  assert.equal(e.freeText, '', t.example + ' keeps its value in the tag');
  assert.deepEqual(e.fields.map(x => [x.field, x.value]), [[t.field, t.example.slice(t.field.length + 1).replace(/^"|"$/g, '')]], t.example);
 }
});

const DISCOVERY_DATA = {
 songs: [
  {...S('lucky', 'Get Lucky', 'Daft Punk', 'Random Access Memories', 10, 'local'), genre: 'Electronic', year: 2013},
  {...S('harder', 'Harder Better', 'Daft Punk', 'Discovery', 5, 'local'), genre: 'Electronic', year: 2001},
  {...S('dreams', 'Dreams', 'Fleetwood Mac', 'Rumours', 8, 'local'), genre: 'Rock', year: 1977},
 ],
 artists: [{id: 'daft', name: 'Daft Punk', srcs: ['local'], pop: 10, genres: ['Electronic'], avatar: ['#34404D', '#D9DDE2', '#1C232B']}, {id: 'fleet', name: 'Fleetwood Mac', srcs: ['local'], pop: 8, genres: ['Rock'], avatar: ['#34404D', '#D9DDE2', '#1C232B']}],
 albums: [{id: 'ram', title: 'Random Access Memories', artist: 'Daft Punk', year: 2013, genre: 'Electronic', src: 'local', pop: 10}, {id: 'rum', title: 'Rumours', artist: 'Fleetwood Mac', year: 1977, genre: 'Rock', src: 'local', pop: 8}],
 playlists: [{id: 'pdaft', name: 'Daft Favorites', songs: ['lucky', 'harder'], genres: ['Electronic'], src: 'library', pop: 6}],
};

test('field filters narrow titles, artists, albums, genres and years and keep tabs and source filters honest', () => {
 let r = search(DISCOVERY_DATA, 'artist:"daft punk"', 'all');
 assert.deepEqual(r.songs.map(s => s.id), ['lucky', 'harder']);
 assert.deepEqual(r.artists.map(a => a.id), ['daft']);
 assert.deepEqual(r.albums.map(a => a.id), ['ram']);
 assert.equal(r.yours.length, 0, 'a playlist with no artist field is not guessed into the artist filter');
 r = search(DISCOVERY_DATA, 'artist:daft title:lucky', 'all');
 assert.deepEqual(r.songs.map(s => s.id), ['lucky']);
 assert.equal(r.albums.length, 0);
 assert.equal(r.artists.length, 0);
 assert.equal(r.top && r.top.kind + ':' + r.top.id, 'song:lucky');
 r = search(DISCOVERY_DATA, 'genre:electronic', 'all');
 assert.deepEqual(r.songs.map(s => s.id), ['lucky', 'harder']);
 assert.deepEqual(r.artists.map(a => a.id), ['daft']);
 assert.deepEqual(r.albums.map(a => a.id), ['ram']);
 assert.deepEqual(r.yours.map(p => p.id), ['pdaft']);
 assert.equal(r.counts.songs, 2);
 r = search(DISCOVERY_DATA, 'year:1977', 'all');
 assert.deepEqual(r.songs.map(s => s.id), ['dreams']);
 assert.deepEqual(r.albums.map(a => a.id), ['rum']);
 assert.equal(r.artists.length, 0);
 r = search(DISCOVERY_DATA, 'genre:rock artist:fleetwood', 'all');
 assert.deepEqual(r.songs.map(s => s.id), ['dreams']);
 assert.equal(r.counts.artists, 1);
 assert.equal(r.counts.albums, 1);
 r = search(DISCOVERY_DATA, 'artist:daft', 'spotify');
 assert.equal(r.counts.songs + r.counts.artists + r.counts.albums + r.counts.playlists, 0, 'field filters never bypass the source filter');
 const lyrics = search(DISCOVERY_DATA, 'lyrics:dreams', 'all');
 assert.equal(lyrics.top, null, 'a title alone is no lyrics match');
 assert.equal(lyrics.counts.songs, 0);
 const html = resultsHtml('lyrics:dreams', DISCOVERY_DATA, 6);
 assert.match(html, /No matching line was found/);
 assert.match(html, /data-act="findRemoveFilter"[^>]*aria-label="Remove lyrics filter dreams"/);
});

// Made-up songs and words.
const LINES = {artists: [], albums: [], playlists: [], songs: [
 {...S('full', 'Paper Boats Go Home', 'Ines Vale', 'Harbour', 0, 'local')},
 {...S('line', 'Tin Roof', 'The Cardboard Owls', 'Weather', 0, 'local'), lyric: 'The paper boats go home at night'},
 {...S('part', 'Boats', 'Marlo', 'Docks', 30, 'local')}
]};

test('text becomes a lyrics search from three words, or with a lyrics: tag', () => {
 assert.equal(lyricText('paper boats'), '');
 assert.equal(lyricText('paper boats go'), 'paper boats go');
 assert.equal(lyricText('artist:owls paper boats go'), 'paper boats go');
 assert.equal(lyricText('lyrics: boats'), 'boats');
 assert.equal(lyricText('lyrics:'), '');
 assert.equal(lyricText('genre:pop'), '');
});

test('a lyrics: value runs to the next tag with or without a space after the colon', () => {
 const read = raw => { const p = parseSearchQuery(raw); return [p.freeText, p.tags.map(x => [x.field, x.value])]; };
 assert.deepEqual(read('lyrics:paper boats'), ['', [['lyrics', 'paper boats']]]);
 assert.deepEqual(read('LYRICS:paper boats artist:Owls'), ['', [['lyrics', 'paper boats'], ['artist', 'Owls']]]);
 assert.deepEqual(read('artist:Owls lyrics:paper boats'), ['', [['artist', 'Owls'], ['lyrics', 'paper boats']]]);
 assert.deepEqual(read('lyrics:"paper boats" owls'), ['owls', [['lyrics', 'paper boats']]]);
 assert.deepEqual(read('artist:paper boats'), ['boats', [['artist', 'paper']]], 'other tags still end at the space');
 assert.equal(lyricText('lyrics:paper boats'), 'paper boats');
 assert.equal(appleText('lyrics:paper boats'), 'paper boats');
 assert.equal(removeFieldTag('lyrics:paper boats artist:Owls', 0), 'artist:Owls');
});

test('a lyrics match comes after full title matches and before partial ones, and names its line', () => {
 const r = search(LINES, 'paper boats go', 'all');
 assert.deepEqual(r.songs.map(s => s.id), ['full', 'line', 'part']);
 assert.equal(r.top.id, 'full');
 assert.deepEqual(r.songs.map(s => !!s.lyricOnly), [false, true, false]);
 const html = resultsHtml('paper boats go', LINES, 6);
 assert.equal(html.match(/findLyric /g).length, 1);
 assert.match(html, /The paper boats go home at night/);
 const only = search({...LINES, songs: LINES.songs.slice(1)}, 'paper boats go', 'all');
 assert.equal(only.top.id, 'line', 'it beats a song with only some of the words');
 assert.deepEqual(search(LINES, 'lyrics:paper boats', 'all').songs.map(s => s.id), ['line']);
 assert.deepEqual(search(LINES, 'paper boats go', 'apple').songs, [], 'the source filter still applies');
});

test('real-data suggestions, removable field chips and field help stay honest with the source filter', () => {
 assert.deepEqual(suggestions(DISCOVERY_DATA, 'Get'), [{kind: 'song', label: 'Get Lucky', query: 'Get Lucky'}]);
 assert.deepEqual(suggestions(DISCOVERY_DATA, 'artist:Get'), [], 'field-tag input does not suggest a query that drops the tag');
 assert.deepEqual(suggestions(DISCOVERY_DATA, 'Get', 5, 'apple'), [], 'suggestions respect the chosen source');
 const plain = resultsHtml('Get', DISCOVERY_DATA, 6);
 assert.doesNotMatch(plain, /findSuggest|Suggestions|findFieldChip|findFieldTag|Field filters/, 'the Suggestions and Field filters rows are gone from the results');
 assert.doesNotMatch(plain, /Lyrics search unavailable: no lyrics source connected\./);
 assert.doesNotMatch(plain, /class="findLyricsNote"/);
 assert.doesNotMatch(plain, /class="findFieldNote"/);
 const filtered = resultsHtml('genre:Electronic', DISCOVERY_DATA, 6);
 assert.match(filtered, /class="findTagChip" data-act="findRemoveFilter" data-id="0"/);
 assert.match(filtered, /aria-label="Remove genre filter Electronic"/);
 assert.match(filtered, />genre: Electronic/);
 assert.doesNotMatch(filtered, /findSuggest/, 'tagged searches do not offer suggestions that drop the tags');
 assert.deepEqual(localGenres([{genre: 'Electronic'}, {genre: ' electronic '}, {genre: 'Rock'}, {genre: ''}, {}]), [
  {key: 'electronic', name: 'Electronic', count: 2}, {key: 'rock', name: 'Rock', count: 1},
 ]);
});

for (const expanded of [false, true]) {
 test('search field chips, genre browse, suggestions and lyrics stay honest with Apple ' + (expanded ? 'browse' : 'legacy'), async t => {
  const {onBridge} = await import('../../ui/js/host.js');
  const router = await import('../../ui/js/router.js');
  const {loadLibrary} = await import('../../ui/js/state.js');
  const {DEMO} = await import('../../ui/js/demo.js');
  const {onSearchInput, searchAction} = await import('../../ui/js/views/search.js');
  t.mock.timers.enable({apis: ['setTimeout']});
  loadLibrary(DEMO);
  env.el('#q').value = '';
  document.activeElement = env.el('#q');
  env.el('#view').contains = () => false;
  router.setRoute({name: 'search', q: ''});
  onBridge({op: 'appleStatus', payload: {state: 'connected'}});
  onBridge({op: 'appleBrowseState', payload: {generation: expanded ? 31 : 30, provider: 'appleMusic', enabled: {search: expanded, genres: false, charts: false}}});
  searchAction('findRecentClear', {dataset: {}});
  env.take();
  const appleRequests = () => env.calls.filter(([op]) => op === 'appleBrowse' || op === 'appleSearch');
  // The empty search page lists real local genres; choosing one applies a removable field tag and sends no Apple request.
  const empty = viewSearch('');
  assert.match(empty, /data-act="findGenre" data-id="Indie"/);
  searchAction('findGenre', {dataset: {id: 'Indie'}});
  assert.equal(router.route.q, 'genre:Indie');
  assert.equal(env.el('#q').value, 'genre:Indie');
  assert.match(env.el('#view').innerHTML, /data-act="findRemoveFilter"[^>]*aria-label="Remove genre filter Indie"/);
  t.mock.timers.tick(500);
  assert.deepEqual(appleRequests(), [], 'tag-only genre search never sends a broken Apple query');
  assert.equal(env.calls.filter(([op]) => op === 'search').length, 0, 'tag-only search stays local without a backend request');
  searchAction('findRemoveFilter', {dataset: {id: '0'}});
  assert.equal(router.route.q, '');
  assert.equal(env.el('#q').value, '');
  // Suggestions come from the loaded library and choosing one runs that real query.
  env.el('#q').value = 'North Ha';
  onSearchInput('North Ha');
  let html = env.el('#view').innerHTML;
  assert.doesNotMatch(html, /Apple Music songs carry no genre or year, so genre: and year: filters hide them\./);
  assert.doesNotMatch(html, /class="findFieldNote"/);
  assert.match(env.el('#qSuggest').innerHTML, /data-act="findSuggest" data-id="North Hall"/, 'the dropdown under the field offers it');
  assert.doesNotMatch(html, /findSuggest/, 'and the results no longer carry a Suggestions row');
  searchAction('findSuggest', {dataset: {id: 'North Hall'}});
  assert.equal(env.el('#q').value, 'North Hall');
  assert.equal(router.route.q, 'North Hall');
  // Removing the chip brings the free text back.
  env.el('#q').value = 'Low Tide artist:North';
  onSearchInput('Low Tide artist:North');
  assert.match(env.el('#view').innerHTML, /data-act="findRemoveFilter"[^>]*aria-label="Remove artist filter North"/);
  searchAction('findRemoveFilter', {dataset: {id: '0'}});
  assert.equal(env.el('#q').value, 'Low Tide');
  for (const [input, term, apple = term] of [
   ['lyrics: hello', '', 'hello'], ['lyrics:', ''], ['artist: Daft Punk', '', 'Daft Punk'], ['Low Tide artist:', 'Low Tide'],
   // Apple is also asked for the artist:, title: and album: values; the local engine gets the free text alone.
   ...FIELD_TAGS.map(t => [t.example, '', appleText(t.example)])
  ]) {
   // An emptied field starts over, so each input is paced from a fresh start.
   onSearchInput('');
   env.take();
   onSearchInput(input);
   t.mock.timers.tick(300);
   const requests = env.take().filter(([op]) => op === 'search' || op === 'appleSearch' || op === 'appleBrowse');
   requests.sort(([a], [b]) => (a === 'search' ? 0 : 1) - (b === 'search' ? 0 : 1));
   assert.deepEqual(requests, [
    ...(term ? [['search', {query: term}]] : []),
    ...(apple ? [expanded ? ['appleBrowse', {view: 'search', query: apple, refresh: false}] : ['appleSearch', {query: apple}]] : [])
   ], input);
  }
  if (expanded) {
   const {AB} = await import('../../ui/js/appleBrowse.js');
   const saved = {kind: 'card', title: 'Zephyr mix', ref: {provider: 'appleMusic', namespace: 'library', kind: 'playlist', id: 'zephyr'}};
   const old = {kind: 'card', title: 'Zephyr editorial', ref: {provider: 'appleMusic', namespace: 'catalog', kind: 'playlist', id: 'editorial'}};
   AB.cols.set('libraryPlaylists', {view: 'libraryPlaylists', state: 'done', items: [saved]});
   AB.cols.set('search', {view: 'search', query: 'Ze', state: 'done', items: [{items: [old]}]});
   onSearchInput('Zeph');
   assert.match(env.el('#view').innerHTML, /Zephyr mix/, 'library match remains visible while the new query is debounced');
   assert.match(env.el('#view').innerHTML, /Zephyr editorial/, 'matching catalog results remain visible while typing');
   onSearchInput('title:zephyr');
   assert.match(env.el('#view').innerHTML, /Zephyr mix/, 'tag-only title still matches the loaded Apple playlist');
   assert.match(env.el('#view').innerHTML, /Zephyr editorial/, 'title: is search text for Apple, so a catalog card it names stays');
   onSearchInput('genre:zephyr');
   assert.doesNotMatch(env.el('#view').innerHTML, /Zephyr editorial/, 'a genre alone is no search text, so the old catalog cards go');
  }
  // A lyrics search asks for lyrics matches, on this PC and from Apple's catalog search: no title search.
  env.take();
  onSearchInput('lyrics:Low');
  t.mock.timers.tick(1000);
  const calls = env.calls.filter(([op]) => op === 'search');
  assert.deepEqual(calls, [], 'lyrics search is no title search');
  const asked = env.calls.filter(([op]) => op === 'lyricsSearch');
  assert.deepEqual(asked.map(([, p]) => p.query), ['Low']);
  assert.match(env.el('#view').innerHTML, /Searching lyrics on this PC/);
  // Another search replaces it before its answer; going Back asks again, once.
  onSearchInput('lyrics:High');
  t.mock.timers.tick(1000);
  env.take();
  viewSearch('lyrics:Low');
  viewSearch('lyrics:Low');
  assert.deepEqual(env.take().filter(([op]) => op === 'lyricsSearch').map(([, p]) => p.query), ['Low']);
  onSearchInput('');
  searchAction('findRecentClear', {dataset: {}});
  onBridge({op: 'appleStatus', payload: {state: 'signedOut'}});
 });
}

test('a lyrics answer is taken only for the newest request, and kept by its text', async () => {
 const {L, onBridge} = await import('../../ui/js/host.js');
 const reply = (queryId, id) => onBridge({op: 'lyricsMatches', payload: {queryId, done: true, songs: [{id, line: 'made up words'}]}});
 L.lyricsAnswers = undefined;
 L.lyricsAsked = {id: 71, text: 'made up words'};
 reply(70, 'late');
 assert.equal(L.lyricsAnswers, undefined);
 reply(71, 'a');
 L.lyricsAsked = {id: 72, text: 'other made up'};
 reply(72, 'b');
 assert.deepEqual([...L.lyricsAnswers.get('made up words').hits.keys()], ['a'], 'going Back finds the earlier songs');
 assert.deepEqual([...L.lyrics.hits.keys()], ['b']);
});

test("Apple's matching line must hold two typed words, unless a lyrics: tag asks", () => {
 const line = "Don't count the paper lanterns";
 assert.equal(lyricHolds('lanterns over water', line), false, 'one shared word is too weak');
 assert.equal(lyricHolds('lanterns lanterns water', line), false, 'the same word twice is one word');
 assert.equal(lyricHolds('dont count them', line), true);
 assert.equal(lyricHolds('the river pap', line), true, 'the last word may be half typed');
 assert.equal(lyricHolds('pap river the', line), false, 'an earlier word may not');
 assert.equal(lyricHolds('lyrics: lanterns', line), true);
 assert.equal(lyricHolds('paper lantern night', undefined), false);
 assert.equal(lyricText('\u304c\u3063\u3053\u3046'), '\u304c\u3063\u3053\u3046', 'voiced kana stay one word');
});
