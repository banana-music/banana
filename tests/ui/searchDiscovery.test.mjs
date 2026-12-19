// Item 47 search discovery: field-tag parsing and filtering, real-data suggestions, local genre browsing,
// honest lyrics unavailability, source-filter honesty and the page actions that drive them.
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {installEnv} from './env.mjs';
import {search} from '../../ui/js/logic/searchRanking.js';
import {fieldTag, localGenres, parseSearchQuery, parseYearFilter, removeFieldTag, suggestions} from '../../ui/js/logic/searchDiscovery.js';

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
 assert.equal(lyrics.lyricsUnavailable, true);
 assert.equal(lyrics.top, null);
 assert.equal(lyrics.counts.songs, 0);
 const html = resultsHtml('lyrics:dreams', DISCOVERY_DATA, 6);
 assert.match(html, /Lyrics search isn't available yet/);
 assert.match(html, /No lyrics source is connected/);
 assert.match(html, /data-act="findRemoveFilter"[^>]*aria-label="Remove lyrics filter dreams"/);
});

test('real-data suggestions, removable field chips and field help stay honest with the source filter', () => {
 assert.deepEqual(suggestions(DISCOVERY_DATA, 'Get'), [{kind: 'song', label: 'Get Lucky', query: 'Get Lucky'}]);
 assert.deepEqual(suggestions(DISCOVERY_DATA, 'artist:Get'), [], 'field-tag input does not suggest a query that drops the tag');
 assert.deepEqual(suggestions(DISCOVERY_DATA, 'Get', 5, 'apple'), [], 'suggestions respect the chosen source');
 const plain = resultsHtml('Get', DISCOVERY_DATA, 6);
 assert.match(plain, /class="findSuggestBar"/);
 assert.match(plain, /data-act="findSuggest" data-id="Get Lucky" data-kind="song"/);
 assert.match(plain, /class="findFieldChip" data-act="findFieldTag" data-id="artist"/);
 assert.match(plain, /class="findFieldChip" data-act="findFieldTag" data-id="genre"/);
 assert.match(plain, /class="findFieldChip" data-act="findFieldTag" data-id="year"/);
 assert.match(plain, /Lyrics search unavailable: no lyrics source connected\./);
 const filtered = resultsHtml('genre:Electronic', DISCOVERY_DATA, 6);
 assert.match(filtered, /class="findTagChip" data-act="findRemoveFilter" data-id="0"/);
 assert.match(filtered, /aria-label="Remove genre filter Electronic"/);
 assert.match(filtered, />genre: Electronic/);
 assert.doesNotMatch(filtered, /class="findSuggestBar"/, 'tagged searches do not offer suggestions that drop the tags');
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
  assert.match(html, /class="findSuggest" data-act="findSuggest" data-id="North Hall" data-kind="artist"/);
  searchAction('findSuggest', {dataset: {id: 'North Hall'}});
  assert.equal(env.el('#q').value, 'North Hall');
  assert.equal(router.route.q, 'North Hall');
  // A field button edits the query; removing the chip brings the free text back.
  env.el('#q').value = 'Low Tide ';
  onSearchInput('Low Tide ');
  searchAction('findFieldTag', {dataset: {id: 'artist'}});
  assert.equal(env.el('#q').value, 'Low Tide artist:');
  env.el('#q').value = 'Low Tide artist:North';
  onSearchInput('Low Tide artist:North');
  assert.match(env.el('#view').innerHTML, /data-act="findRemoveFilter"[^>]*aria-label="Remove artist filter North"/);
  searchAction('findRemoveFilter', {dataset: {id: '0'}});
  assert.equal(env.el('#q').value, 'Low Tide');
  // Lyrics search is reported unavailable and sends no search or Apple request.
  env.take();
  onSearchInput('lyrics:Low');
  t.mock.timers.tick(1000);
  const calls = env.calls.filter(([op]) => op === 'search' || op === 'appleBrowse' || op === 'appleSearch');
  assert.deepEqual(calls, [], 'lyrics search is not faked against another backend');
  assert.match(env.el('#view').innerHTML, /Lyrics search isn't available yet/);
  onSearchInput('');
  searchAction('findRecentClear', {dataset: {}});
  onBridge({op: 'appleStatus', payload: {state: 'signedOut'}});
 });
}
