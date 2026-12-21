// The search header: the suggestions dropdown under the field and the Artist, Year and Genre pills after the tabs.
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {installEnv} from './env.mjs';
import {search} from '../../ui/js/logic/searchRanking.js';
import {PILLS, emptyPills, pillTags, pillValues} from '../../ui/js/logic/searchPills.js';

const env = installEnv();
const {onSearchInput, resultsHtml, searchAction, searchKeys, suggestFocus, syncSuggest} = await import('../../ui/js/views/search.js');
const router = await import('../../ui/js/router.js');

const S = (id, title, artist, year, genre, pop) => ({id, title, artist, album: 'Album ' + id, time: '3:00', pop, src: 'local', year, genre});
const DATA = {
 songs: [
  S('l1', 'Love Song', 'Alpha', 2001, 'Rock', 9),
  S('l2', 'Love Again', 'Alpha', 2002, 'Rock', 8),
  S('l3', 'Love Me', 'Beta', 2001, 'Pop', 7),
  S('l4', 'Love You', 'Gamma', 2003, 'Pop', 6),
  S('l5', 'Love Lost', 'Beta', 1999, 'Jazz', 5)
 ],
 artists: [], albums: [], playlists: []
};
const ids = r => r.songs.map(s => s.id).sort();
const pillBtn = (html, field) => new RegExp('data-act="findPill" data-id="' + field + '"').test(html);

test('a pill filters like the typed field filter, and leaves the typed query alone', () => {
 for (const [field, value] of [['artist', 'Alpha'], ['year', '2001'], ['genre', 'Pop']]) {
  const pilled = search(DATA, 'love', 'all', 'local', [{field, value}]);
  const typed = search(DATA, 'love ' + field + ':' + value, 'all', 'local');
  assert.deepEqual(ids(pilled), ids(typed), field);
  assert.deepEqual(pilled.counts, typed.counts, field);
 }
 assert.deepEqual(search(DATA, 'love', 'all', 'local', []).counts, search(DATA, 'love', 'all', 'local').counts);
 assert.equal(search(DATA, 'love', 'all', 'local', [{field: 'artist', value: 'Alpha'}]).parsed.fields.length, 0, 'the query itself is not edited');
});

test('pill values count songs and albums, most first and then A to Z, and ignore empty ones', () => {
 const items = [...DATA.songs.map(s => ({...s, kind: 'song'})), {kind: 'album', id: 'x', title: 'X', artist: 'Beta', year: 2001, genre: 'pop', src: 'local'}, {kind: 'song', id: 'n', title: 'N', artist: '', src: 'local'}];
 assert.deepEqual(pillValues('artist', items), [{value: 'Beta', count: 3}, {value: 'Alpha', count: 2}, {value: 'Gamma', count: 1}]);
 assert.deepEqual(pillValues('year', items).map(v => v.value + ':' + v.count), ['2001:3', '1999:1', '2002:1', '2003:1']);
 assert.deepEqual(pillValues('genre', items).map(v => v.value + ':' + v.count), ['Pop:3', 'Rock:2', 'Jazz:1'], 'genres match without regard to case');
 assert.deepEqual(PILLS.map(p => p.field), ['artist', 'year', 'genre']);
 assert.deepEqual(pillTags({...emptyPills(), artist: 'Alpha', year: '2001'}, 'artist'), [{field: 'year', value: '2001'}]);
});

test('the pills open a menu, set one value, narrow every count, hide with fewer than two values and reset on a new search', t => {
 t.mock.timers.enable({apis: ['setTimeout']});
 router.setRoute({name: 'search', q: 'love'});
 onSearchInput('love');
 let html = resultsHtml('love', DATA, 6);
 assert.doesNotMatch(html, /findSuggest|Field filters|Suggestions/);
 assert.match(html, /<div class="findFilters"><div role="tablist"[^]*?<\/div><div class="findPills" role="group" aria-label="Filter results"><span class="findPillDiv" aria-hidden="true"><\/span>/);
 assert.deepEqual(PILLS.filter(p => pillBtn(html, p.field)).map(p => p.field), ['artist', 'year', 'genre'], 'Artist, Year, Genre in that order');
 assert.match(html, /data-fk="pill-artist" aria-haspopup="listbox" aria-expanded="false">/);
 assert.doesNotMatch(html, /class="fmenu/, 'no menu until a pill is opened');

 searchAction('findPill', {dataset: {id: 'artist'}});
 html = resultsHtml('love', DATA, 6);
 assert.match(html, /aria-expanded="true" aria-controls="pillMenu-artist"/);
 assert.match(html, /role="listbox" aria-label="Artists in these results"/);
 const rows = [...html.matchAll(/class="frow[^"]*" role="option"[^>]*data-v="([^"]*)"[^]*?<span class="fc">(\d+)<\/span>/g)].map(m => m[1] + ':' + m[2]);
 assert.deepEqual(rows, ['Alpha:2', 'Beta:2', 'Gamma:1']);
 searchAction('findPill', {dataset: {id: 'artist'}});
 assert.doesNotMatch(resultsHtml('love', DATA, 6), /class="fmenu/, 'a second click closes it');

 // Choosing Beta: one value, the menu closes, and the results and tab counts shrink the way `artist:Beta` would.
 searchAction('findPillPick', {dataset: {id: 'artist', v: 'Beta'}});
 html = resultsHtml('love', DATA, 6);
 assert.match(html, /<span class="fpill set"><button class="fval"[^>]*>[^]*?<span>Beta<\/span><\/button><button class="frm" data-act="findPillClear" data-id="artist"[^>]*aria-label="Remove artist filter">/);
 assert.doesNotMatch(html, /class="fmenu/);
 assert.match(html, /data-tab="songs"[^>]*>Songs<span>2<\/span>/);
 assert.doesNotMatch(html, /Love Song|Love You/, 'other artists are gone from every section');
 // The other pills list what Beta leaves; with Year chosen too, Genre has one value left and hides.
 assert.ok(pillBtn(html, 'year') && pillBtn(html, 'genre'));
 searchAction('findPillPick', {dataset: {id: 'year', v: '2001'}});
 html = resultsHtml('love', DATA, 6);
 assert.match(html, /data-tab="songs"[^>]*>Songs<span>1<\/span>/);
 assert.ok(!pillBtn(html, 'genre'), 'a pill that is not set and has fewer than two values is hidden');
 searchAction('findPill', {dataset: {id: 'artist'}});
 html = resultsHtml('love', DATA, 6);
 const own = [...html.matchAll(/class="frow[^"]*" role="option"[^>]*data-v="([^"]*)"/g)].map(m => m[1]);
 assert.deepEqual(own, ['Alpha', 'Beta'], 'a pill menu lists what the other pills leave, so its own value can be swapped');
 assert.match(html, /class="frow on" role="option" aria-selected="true"[^>]*data-v="Beta"/);
 // Clicking the checked value clears it.
 searchAction('findPillPick', {dataset: {id: 'artist', v: 'Beta'}});
 html = resultsHtml('love', DATA, 6);
 assert.ok(pillBtn(html, 'artist'));
 assert.match(html, /<span class="fpill set"><button class="fval"[^>]*>[^]*?<span>2001<\/span>/);
 searchAction('findPillClear', {dataset: {id: 'year'}});
 assert.doesNotMatch(resultsHtml('love', DATA, 6), /class="fpill set/);
 // The remove button never opens the menu, and a new search starts every pill idle.
 searchAction('findPillPick', {dataset: {id: 'genre', v: 'Pop'}});
 assert.match(resultsHtml('love', DATA, 6), /class="fpill set/);
 onSearchInput('love');
 assert.doesNotMatch(resultsHtml('love', DATA, 6), /class="fpill set/);
 assert.equal(env.el('#q').value, '', 'the pills never wrote into the search field');
});

test('the dropdown opens under the field with no row lit, takes arrow keys and closes on Escape, Enter and a pick', t => {
 t.mock.timers.enable({apis: ['setTimeout']});
 const q = env.el('#q'), box = env.el('#qSuggest'), attrs = {};
 q.id = 'q';
 q.setAttribute = (k, v) => { attrs[k] = v; };
 q.removeAttribute = k => { delete attrs[k]; };
 env.el('#view').contains = () => false;
 document.activeElement = q;
 router.setRoute({name: 'search', q: 'Lo'});
 q.value = 'Lo';
 onSearchInput('Lo');
 const key = (k, extra = {}) => { const e = {key: k, target: q, prevented: false, preventDefault() { this.prevented = true; }, ...extra}; return [searchKeys(e), e]; };
 resultsHtml('Lo', DATA, 6);
 syncSuggest();
 assert.equal(box.hidden, false);
 assert.equal((box.innerHTML.match(/role="option"/g) || []).length, 4, 'at most four rows');
 assert.match(box.innerHTML, /Love Song<\/span><span class="sgsub">Song · Alpha</);
 assert.doesNotMatch(box.innerHTML, /class="sgrow on"/, 'nothing is lit when it opens');
 assert.match(box.innerHTML, /<kbd>:<\/kbd><span>to filter by artist, album or year<\/span>/);
 assert.equal(attrs['aria-expanded'], 'true');
 assert.equal(attrs['aria-activedescendant'], undefined);

 let [handled, ev] = key('ArrowDown');
 assert.ok(handled && ev.prevented);
 assert.match(box.innerHTML, /class="sgrow on" role="option" id="qSuggest-0" aria-selected="true"/);
 assert.equal(attrs['aria-activedescendant'], 'qSuggest-0');
 key('ArrowUp');
 assert.match(box.innerHTML, /class="sgrow on" role="option" id="qSuggest-3"/, 'up from the first row wraps to the last');
 [handled] = key('Escape');
 assert.ok(handled);
 assert.equal(box.hidden, true, 'Escape closes it and the field keeps its text');
 assert.equal(q.value, 'Lo');
 assert.equal(attrs['aria-expanded'], 'false');

 // Enter with nothing lit closes it and lets the search run as before.
 suggestFocus();
 assert.equal(box.hidden, false);
 [handled] = key('Enter');
 assert.equal(handled, false);
 assert.equal(box.hidden, true);

 // Enter on a lit row runs that suggestion like the chip did, and the dropdown goes.
 suggestFocus();
 key('ArrowDown');
 [handled, ev] = key('Enter');
 assert.ok(handled && ev.prevented);
 assert.equal(q.value, 'Love Song');
 assert.equal(router.route.q, 'Love Song');
 assert.equal(box.hidden, true);
 document.activeElement = null;
});

test('the stylesheet puts the dropdown 8px under the field and gives the menu six visible rows', () => {
 const css = readFileSync(new URL('../../ui/styles/search.css', import.meta.url), 'utf8');
 assert.match(css, /\.qsuggest\{position:absolute;z-index:30;left:-1px;right:-1px;top:calc\(100% \+ 9px\)\}/, 'the field border is 1px, so 9px from its padding edge is 8px from its outer edge');
 assert.match(css, /\.fmenu\{[^}]*width:300px;max-height:292px;overflow-y:auto\}/, 'six 44px rows with 2px gaps, 8px padding and a 1px border');
 assert.match(css, /\.findFilters\{gap:8px 14px;margin:24px 0 32px\}/, '24px under the heading, 14px to the divider and the pills');
 assert.match(css, /\.findPills\[data-wrapped\] \.findPillDiv\{display:none\}/);
 assert.match(css, /\.findPills\[data-wrapped\]\{flex-basis:100%\}/, 'a wrapped group always takes its own line, so it cannot creep back up without its divider');
});

test('a year filter goes by the year of the merged song: a release year before the year of an upload', () => {
 const v = (id, src, title, len, extra) => ({id, src, title, artist: 'Band', album: '', time: '', len, pop: 5, genre: '', year: '', ...extra});
 const data = {artists: [], albums: [], playlists: [], songs: [
  v('l1', 'local', 'Love One', 100, {year: 2013}), v('s1', 'soundcloud', 'Love One', 100, {year: '2019', yearUploaded: true}),
  v('a2', 'apple', 'Love Two', 200), v('s2', 'soundcloud', 'Love Two', 200, {year: '2019', yearUploaded: true}),
  v('s3', 'soundcloud', 'Love Three', 300, {year: '2019'}),
  v('s4', 'soundcloud', 'Love Four', 400)
 ]};
 const all = search(data, 'love', 'all', 'apple');
 assert.equal(all.songs.length, 4);
 assert.deepEqual(pillValues('year', all.songs).map(y => y.value + ':' + y.count), ['2019:2', '2013:1'], 'the song without a year is in no year');
 for (const {value, count} of pillValues('year', all.songs)) {
  assert.equal(search(data, 'love', 'all', 'apple', [{field: 'year', value}]).counts.songs, count, value);
  assert.equal(search(data, 'love year:' + value, 'all', 'apple').counts.songs, count, value);
 }
 // The upload stays out of the way of the year the song came out, and the merged row keeps both versions.
 const [one] = search(data, 'love year:2013', 'all', 'apple').songs;
 assert.deepEqual(one.versions.map(x => x.id), ['s1', 'l1']);
 // With only SoundCloud picked there is no other version, so the year is the upload's.
 assert.deepEqual(ids(search(data, 'love year:2019', 'soundcloud', 'apple')), ['s1', 's2', 's3']);
});

test('SoundCloud songs with a day are in the Year menu, its count, the pill and a typed year', async t => {
 t.mock.timers.enable({apis: ['setTimeout', 'Date']});
 const {onAddons, resetAddons} = await import('../../ui/js/addons.js');
 const {onBridge} = await import('../../ui/js/host.js');
 const {viewSearch} = await import('../../ui/js/views/search.js');
 const bridge = globalThis.window.banana, had = bridge.providerSearch;
 let query = 900;
 bridge.providerSearch = () => ++query;
 t.after(() => { bridge.providerSearch = had; resetAddons(); router.setRoute({name: 'home'}); });
 onAddons({addons: [{id: 'soundcloud-web', name: 'SoundCloud (unofficial)', source: 'soundcloud', capabilities: ['search'], state: 'on'}]});
 const songs = html => [...html.matchAll(/class="findRow[^"]*" data-song="([^"]*)"/g)].map(m => m[1].split('/').at(-1)).sort();
 const track = n => ({title: 'Stress Relief ' + n, artist: 'Uploader ' + n, duration_ms: 1000 * n, identity: {soundCloud: 'https://soundcloud.com/uploader/song-' + n}});
 // Runs a query to its answer. The songs: released 2003, uploaded 2012, uploaded 2012, a broken day, and no day at all.
 const answered = (q, dates = [{day: '2003-06-02'}, {day: '2012-05-23', uploaded: true}, {day: '2012', uploaded: true}, {day: 'soon'}, null]) => {
  router.setRoute({name: 'search', q});
  onSearchInput(q);
  viewSearch(q);
  t.mock.timers.tick(300);
  onBridge({op: 'providerSearchResults', payload: {source: 'soundcloud', query_id: query, failed: false, tracks: [1, 2, 3, 4, 5].map(track), ...(dates ? {dates} : {})}});
  return viewSearch(q);
 };
 const tab = () => searchAction('findTab', {dataset: {tab: 'songs'}});
 assert.ok(pillBtn(answered('stress relief'), 'year'));
 searchAction('findPill', {dataset: {id: 'year'}});
 let html = viewSearch('stress relief');
 assert.deepEqual([...html.matchAll(/data-v="(\d+)"[^]*?<span class="fc">(\d+)<\/span>/g)].map(m => m[1] + ':' + m[2]), ['2012:2', '2003:1'], 'no year is made up for the other two');
 searchAction('findPillPick', {dataset: {id: 'year', v: '2012'}});
 tab();
 assert.deepEqual(songs(viewSearch('stress relief')), ['song-2', 'song-3']);
 // The top card shows a year only when it is the one the song came out.
 assert.doesNotMatch(viewSearch('stress relief'), / · 2012/);

 html = answered('stress relief year:2003');
 tab();
 assert.deepEqual(songs(viewSearch('stress relief year:2003')), ['song-1']);
 assert.match(html, / · 2003/);

 // An add-on that sends no days (0.2.0): the songs are found as before, and there is no Year pill to offer.
 html = answered('stress', null);
 assert.ok(!pillBtn(html, 'year'));
 tab();
 assert.equal(songs(viewSearch('stress')).length, 5);
});
