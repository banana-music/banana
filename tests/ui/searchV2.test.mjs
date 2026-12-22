// Search v2 handoff: one result for the same song on several sources, the source pill in the search field and the
// "Play songs from" setting. search-v2/ holds the handoff's demo catalog, its expected results and the design board's
// own ranking code (boardRanking.js, unchanged), so the board and the app run the same cases.
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {installEnv, localLibrary} from './env.mjs';

const env = installEnv();
// A value an older or newer build may have saved: the page must fall back to Apple Music instead of trusting it.
localStorage.setItem('banana.ui.v1', JSON.stringify({settings: {playFrom: 'tidal'}}));
const board = await import('./search-v2/boardRanking.js');
const {search, mergeSongs, preferOrder, sameSong, cleanPlayFrom} = await import('../../ui/js/logic/searchRanking.js');
const {store, KEY, loadLibrary} = await import('../../ui/js/state.js');
const {resultsHtml, viewSearch, selectSource, searchSource, onSearchInput, searchAction, renderSourcePill, sourcePillHtml, applySearchTopGlow, PLACEHOLDER} = await import('../../ui/js/views/search.js');
const {sectionHtml, setSetting} = await import('../../ui/js/views/settings.js');
const load = name => JSON.parse(readFileSync(new URL('./search-v2/' + name + '.json', import.meta.url)));
const catalog = load('demo-catalog'), expected = load('expected-results');
const pick = r => ({top: r.top ? r.top.kind + ':' + r.top.id : null, songs: r.songs.map(x => x.id + ' [' + x.srcs.join(', ') + ']'),
 artists: r.artists.map(x => x.id), albums: r.albums.map(x => x.id), yours: r.yours.map(x => x.id + '(' + x.hits + ')'),
 others: r.others.map(x => x.id + '(' + x.hits + ')'), counts: r.counts});
const sorted = list => list.slice().sort();

test('the design board itself still gives the handoff results (node run-tests.mjs)', () => {
 for (const c of expected.cases) {
  const {query, source, playFrom, ...want} = c;
  assert.deepEqual(pick(board.search(catalog, query, source, playFrom)), want, query + ' / ' + source + ' / ' + playFrom);
 }
});

test('the app merges, filters and picks the top result exactly as the board on every handoff case', () => {
 for (const c of expected.cases) {
  const got = pick(search(catalog, c.query, c.source, c.playFrom)), at = c.query + ' / ' + c.source + ' / ' + c.playFrom;
  assert.equal(got.top, c.top, at);
  assert.deepEqual(got.counts, c.counts, at);
  assert.deepEqual(got.artists, c.artists, at);
  assert.deepEqual(got.yours, c.yours, at);
  assert.deepEqual(got.others, c.others, at);
  // Which versions merge, the services of each result and their play order are the board's. The order of the rows
  // below the top follows the app's own relevance rules (exact and prefix ties, word starts), as it did before v2.
  assert.deepEqual(sorted(got.songs), sorted(c.songs), at);
  assert.deepEqual(sorted(got.albums), sorted(c.albums), at);
 }
 // The checks named in SPEC.md.
 const apple = search(catalog, 'His World', 'all', 'apple');
 assert.equal(apple.top.kind + ':' + apple.top.id, 'song:s2');
 const srcs = Object.fromEntries(apple.songs.map(s => [s.id, s.srcs]));
 assert.deepEqual([srcs.s2, srcs.s3, srcs.s6], [['apple', 'spotify', 'local'], ['apple', 'spotify'], ['spotify']]);
 assert.equal(search(catalog, 'His World', 'all', 'spotify').top.id, 's2b');
 assert.equal(search(catalog, 'crush', 'all', 'apple').top.id, 'crush40');
});

test('the app groups songs exactly like the board for every preferred source', () => {
 const scored = catalog.songs.map((s, i) => ({...s, score: 10 + (i % 7)}));
 for (const prefer of ['apple', 'spotify', 'soundcloud', 'local']) {
  const shape = list => list.map(x => [x.id, x.srcs, x.versions.map(v => v.id), x.score, x.pop]);
  assert.deepEqual(shape(mergeSongs(scored, preferOrder(prefer))), shape(board.mergeSongs(scored, board.preferOrder(prefer))), prefer);
 }
});

test('the same song from two sources is one result: ISRC first, then title, artist and length', () => {
 const v = (id, src, extra) => ({id, src, title: 'His World', artist: 'Crush 40', len: 316, score: 50, pop: 10, ...extra});
 assert.ok(sameSong(v('a', 'apple', {isrc: 'X1'}), v('b', 'spotify', {isrc: 'X1', title: 'Other name'})), 'same ISRC merges');
 assert.ok(!sameSong(v('a', 'apple', {isrc: 'X1'}), v('b', 'spotify', {isrc: 'X2'})), 'different ISRCs never merge');
 assert.ok(sameSong(v('a', 'apple', {isrc: 'X1'}), v('b', 'local', {title: 'HIS  WORLD!', len: 318})), 'no ISRC: normalized title, artist, 2 s');
 assert.ok(!sameSong(v('a', 'apple'), v('b', 'local', {len: 319})), 'three seconds apart is another recording');
 assert.ok(!sameSong(v('a', 'apple'), v('b', 'local', {artist: 'Someone else'})));
 assert.ok(!sameSong(v('a', 'apple', {len: null}), v('b', 'local', {len: null})), 'an unknown length never merges on title alone');

 const versions = [v('l', 'local', {score: 90, pop: 3}), v('a', 'apple', {score: 40, pop: 25}), v('s', 'spotify', {score: 60, pop: 5})];
 const [merged] = mergeSongs(versions, preferOrder('apple'));
 assert.equal(merged.id, 'a', 'plays from the preferred source');
 assert.deepEqual(merged.srcs, ['apple', 'spotify', 'local'], 'every service, in play order');
 assert.equal(merged.score, 90);
 assert.equal(merged.pop, 25);
 const [fallback] = mergeSongs([versions[0], versions[2]], preferOrder('soundcloud'));
 assert.equal(fallback.id, 's', 'without the preferred source it goes down the list: Apple Music, Spotify, SoundCloud, this computer');
 const [copies] = mergeSongs([v('l1', 'local'), v('a', 'apple'), v('l2', 'local')], preferOrder('apple'));
 assert.deepEqual(copies.srcs, ['apple', 'local'], 'two files on this computer show its logo once');
 assert.deepEqual(copies.versions.map(x => x.id), ['a', 'l1', 'l2'], 'and both still count as playing');
 assert.deepEqual(preferOrder('local'), ['local', 'apple', 'spotify', 'soundcloud']);
 assert.equal(cleanPlayFrom('tidal'), 'apple');
});

test('a merged row shows every logo in play order, the first brighter, and plays from the preferred version', () => {
 const html = resultsHtml('His World', catalog, 6, 'all', 'songs', '', 'apple');
 const row = id => html.match(new RegExp('<div class="findRow" data-song="' + id + '"[^]*?</div>\\s*</div>'))?.[0] || '';
 assert.match(row('s2'), /data-versions="s2 s2b s2c"/, 'the row knows its versions, so it counts as playing when any of them plays');
 assert.match(row('s2'), /<span class="findLogos lead" role="img" aria-label="Plays from Apple Music\. Also on Spotify, this computer">(<svg[^]*?<\/svg>){3}<\/span>/);
 assert.match(row('s2'), /data-act="playTop" data-ctx="search" data-id="s2"/);
 assert.match(row('s2'), /<span>\d+<\/span><span class="bn-np bn-np--s"/, 'the brand mark takes the number\'s place while the song plays');
 assert.match(row('s6'), /<span class="findLogos" role="img" aria-label="Spotify">/, 'a song on one service has no bright first logo');
 assert.doesNotMatch(row('s6'), /data-versions/);
 assert.equal((html.match(/data-song="s2b"/g) || []).length, 0, 'the Spotify copy is not a second row');

 const spotify = resultsHtml('His World', catalog, 6, 'all', 'songs', '', 'spotify');
 assert.match(spotify, /data-song="s2b" data-versions="s2b s2 s2c"/, 'changing the preference changes the version at once');
 assert.match(spotify, /aria-label="Plays from Spotify\. Also on Apple Music, this computer"/, 'and the order of its logos');
 assert.match(spotify, /data-act="playTop" data-ctx="search" data-id="s2b"/);
});

test('the source filter shows only that source\'s version, and the header has nothing right of the chips', () => {
 const html = resultsHtml('His World', catalog, 6, 'spotify', 'songs', '', 'apple');
 assert.match(html, /data-song="s2b"/);
 assert.doesNotMatch(html, /data-song="s2"[ >]/);
 assert.doesNotMatch(html, /data-versions/, 'one source: nothing to merge');
 const all = resultsHtml('His World', catalog, 6);
 assert.match(all, /<div class="findFilters"><div role="tablist" aria-label="Result types">[^]*?<\/div><\/div>/);
 assert.doesNotMatch(all, /data-act="findSource"/, 'the source menu left the results header');
 assert.match(resultsHtml('zzzz', catalog, 6, 'local'), /Nothing from On this computer\. Try All sources\./);
 // Sources with no search in Banana yet say so, instead of looking like a search that found nothing.
 assert.match(resultsHtml('zzzz', catalog, 6, 'spotify'), /Nothing from Spotify\. Banana can't search Spotify yet\. Try All sources\./);
 assert.match(resultsHtml('zzzz', catalog, 6, 'soundcloud'), /Banana can't search SoundCloud yet\./);
});

test('the source pill shows all four logos or the picked source, names the filter and keeps it while typing', t => {
 t.mock.timers.enable({apis: ['setTimeout']});
 const pill = env.el('#qSource');
 selectSource('all');
 assert.equal((pill.innerHTML.match(/class="srcdot"/g) || []).length, 4);
 assert.doesNotMatch(pill.innerHTML, /srcname/, 'All sources is logos only');
 assert.equal(pill.dataset.source, 'all');
 assert.equal(env.el('#q').placeholder, PLACEHOLDER);
 assert.match(sourcePillHtml('spotify'), /^<span class="srcdots"><span class="srcdot"><svg[^]*<span class="srcname">Spotify<\/span><svg class="srcchev"/);

 // The list opens under the whole field, 240px wide (data-kind="source"), with a check on the chosen source.
 globalThis.innerWidth = 1920; globalThis.innerHeight = 1080;
 Object.assign(env.el('#menu'), {offsetWidth: 240, offsetHeight: 216});
 const field = {getBoundingClientRect: () => ({left: 400, right: 920, top: 16, bottom: 60})};
 searchAction('findSource', {getAttribute: () => 'false', setAttribute() {}, closest: () => field, getBoundingClientRect: () => ({left: 406, right: 500, top: 22, bottom: 54})});
 const menu = env.el('#menu');
 assert.equal(menu.dataset.kind, 'source');
 assert.equal(menu.style.left, '400px', 'left aligned with the field');
 assert.equal(menu.style.top, '67px', '7px below the field');
 assert.deepEqual([...menu.innerHTML.matchAll(/data-mi="([^"]+)"/g)].map(m => m[1]), ['all', 'apple', 'spotify', 'soundcloud', 'local']);
 assert.match(menu.innerHTML, /aria-checked="true"[^>]*data-mi="all"/);
 menu._onPick('spotify');
 assert.equal(searchSource(), 'spotify');
 assert.equal(pill.dataset.source, 'spotify');
 assert.match(pill.innerHTML, /<span class="srcname">Spotify<\/span>/);
 assert.equal(env.el('#q').placeholder, 'Search Spotify');

 onSearchInput('His');
 onSearchInput('His World');
 assert.equal(searchSource(), 'spotify', 'typing a new query keeps the source');
 assert.equal(env.el('#q').placeholder, 'Search Spotify');
 selectSource('nowhere');
 assert.equal(searchSource(), 'spotify', 'an unknown source is ignored');
 selectSource('all');
 onSearchInput('');
 renderSourcePill();
 assert.equal(env.el('#q').placeholder, PLACEHOLDER);
});

test('Play songs from is saved with the page settings, falls back to Apple Music and drives search at once', async () => {
 const {onBridge} = await import('../../ui/js/host.js');
 assert.equal(store.settings.playFrom, 'apple', 'a saved value Banana does not know reads as Apple Music');
 // Both streaming add-ons are installed, on and signed in, so both can play.
 const addon = (id, source, extra = {}) => ({id, name: source, version: '1', kind: 'provider', source, capabilities: ['search', 'play'], disclaimer: 'x', official: true, enabled: true, state: 'on', ...extra});
 onBridge({op: 'addons', payload: {addons: [addon('spotify-librespot', 'spotify', {capabilities: ['search', 'play', 'account'], account: {state: 'signedIn'}}), addon('soundcloud-web', 'soundcloud')]}});
 const html = sectionHtml('accounts');
 assert.match(html, /<div class="lt" id="lbl-playFrom">Play songs from<\/div>/);
 assert.match(html, /Preferred service when a song is on more than one\./);
 // Apple Music is not on in this test, so it is not offered, and the check sits on the next service down the list.
 assert.deepEqual([...html.matchAll(/data-set="playFrom" data-val="([^"]+)"/g)].map(m => m[1]), ['spotify', 'soundcloud', 'local']);
 assert.match(html, /data-val="spotify" aria-checked="true" tabindex="0"/);

 setSetting('playFrom', 'local');
 assert.equal(store.settings.playFrom, 'local');
 assert.equal(JSON.parse(localStorage.getItem(KEY)).settings.playFrom, 'local', 'saved at once');
 assert.match(sectionHtml('accounts'), /data-val="local" aria-checked="true"/);
 setSetting('playFrom', 'tidal');
 assert.equal(store.settings.playFrom, 'local', 'an unknown service is refused');
 assert.match(resultsHtml('His World', catalog, 6, 'all', 'songs'), /data-song="s2c" data-versions="s2c s2 s2b"/, 'search reads the saved choice');
 setSetting('playFrom', 'apple');
 onBridge({op: 'addons', payload: {addons: []}});
});

test('live data: an Apple Music search result and the same local file show once, with both logos', async () => {
 const {onBridge} = await import('../../ui/js/host.js');
 const {setRoute} = await import('../../ui/js/router.js');
 const {requestCatalog} = await import('../../ui/js/appleBrowse.js');
 const lib = localLibrary([{id: 'al.one', size: 2}]);
 lib.songs[0].title = 'Neon Harbor';
 lib.songs[0].durationMs = 201000;
 loadLibrary(lib);
 const provider = 'appleMusic', generation = 7, view = 'search', collection = {provider, key: 'k1', revision: 0};
 const ref = (kind, id) => ({provider, kind, id, namespace: 'catalog'});
 const song = (n, title, artist, durationMs) => ({kind: 'song', occurrenceKey: 'o' + n, position: n, availability: 'playable', track: {identity: {catalog: String(n)}, title, artist, durationMs}});
 const calls = [];
 window.banana.appleBrowse = p => calls.push(p);
 const emit = (op, payload) => onBridge({op, payload});
 setRoute({name: 'search', q: 'Neon Harbor'});
 emit('appleStatus', {state: 'connected'});
 emit('appleBrowseState', {generation, provider, enabled: {search: true}});
 requestCatalog('Neon Harbor');
 emit('appleBrowsePage', {id: calls.length, provider, generation, collection, view, items: [{kind: 'shelf', title: 'Songs', reference: ref('shelf', 's1'),
  // The same song a second longer, and a cover by someone else.
  items: [song(1, 'Neon Harbor', 'Artist One', 202000), song(2, 'Neon Harbor', 'Another Band', 201000)]}]});

 const local = lib.songs[0].id;
 let html = viewSearch('Neon Harbor');
 // The merged song is the top result here, so the card carries the versions and the rows leave it out.
 const merged = html.match(/<div class="findCard findTop song"[^>]* data-song="([^"]+)" data-versions="([^"]+)"/);
 assert.ok(merged, 'one merged result');
 assert.equal((html.match(/data-versions=/g) || []).length, 1);
 assert.deepEqual(merged[2].split(' ').slice(1), [local], 'the Apple Music version first, then the file on this computer');
 assert.match(html, /aria-label="Plays from Apple Music\. Also on this computer"/);
 assert.match(html, /data-tab="songs"[^>]*>Songs<span>2</, 'the cover by another artist stays its own song');

 setSetting('playFrom', 'local');
 html = viewSearch('Neon Harbor');
 assert.match(html, new RegExp('data-song="' + local + '" data-versions="' + local + ' '), 'Play songs from: On this computer');
 assert.match(html, /aria-label="Plays from this computer\. Also on Apple Music"/);
 setSetting('playFrom', 'apple');
 emit('appleStatus', {state: 'signedOut'});
});

test('sameSong refuses zero or missing lengths and mergeSongs prevents transitive length chaining', () => {
 assert.ok(!sameSong({title: 'Track', artist: 'Artist', len: 0}, {title: 'Track', artist: 'Artist', len: 0}), 'zero length never merges');
 assert.ok(!sameSong({title: 'Track', artist: 'Artist', len: 0}, {title: 'Track', artist: 'Artist', len: 1}), 'zero vs positive never merges');
 assert.ok(!sameSong({title: 'Track', artist: 'Artist', len: null}, {title: 'Track', artist: 'Artist', len: 200}), 'null length never merges');
 const chain = [
  {id: 'a', src: 'apple', title: 'Chain', artist: 'Band', len: 200, score: 50, pop: 10},
  {id: 'b', src: 'spotify', title: 'Chain', artist: 'Band', len: 202, score: 50, pop: 10},
  {id: 'c', src: 'local', title: 'Chain', artist: 'Band', len: 204, score: 50, pop: 10},
 ];
 const merged = mergeSongs(chain, preferOrder('apple'));
 assert.equal(merged.length, 2, '204s must not transitively merge with 200s via 202s');
 assert.deepEqual(merged[0].versions.map(v => v.id), ['a', 'b']);
 assert.deepEqual(merged[1].versions.map(v => v.id), ['c']);
});

test('applySearchTopGlow sets --glow for hex, rgb, and artist avatar arrays without inline style attributes', () => {
 const makeRoot = accent => {
  const vars = {};
  const hero = {dataset: {accent}, style: {setProperty(k, v) { vars[k] = v; }}, querySelector: () => null};
  return {vars, querySelector: sel => sel === '.findTop' ? hero : null};
 };
 const hex = makeRoot('#E0533D');
 applySearchTopGlow(hex);
 assert.equal(hex.vars['--glow'], '#E0533D57');

 const rgb = makeRoot('rgb(224, 83, 61)');
 applySearchTopGlow(rgb);
 assert.equal(rgb.vars['--glow'], 'rgba(224, 83, 61, 0.34)');

 // Lib.artists uses avatar: [bg, c1, c2]; resultsHtml puts c1 in data-accent without an inline style attribute.
 const avatarCatalog = {songs: [], albums: [], playlists: [], artists: [{id: 'art1', name: 'Crush', srcs: ['local'], avatar: ['#223344', '#E0533D', '#F5F1E6'], pop: 20}]};
 const html = resultsHtml('Crush', avatarCatalog, 6, 'all', 'all', '', 'apple');
 assert.match(html, /class="findCard findTop artist" data-accent="#E0533D"/);
 assert.doesNotMatch(html, /class="findCard findTop[^"]*"[^>]*style=/);
});

test('artist navigation skips unavailable pages independently of play order', async () => {
 const {preferredArtistSource} = await import('../../ui/js/views/search.js');
 const pages = new Map(['local','soundcloud','apple','spotify'].map(id => [id,{id}]));
 for (const src of ['spotify','apple','soundcloud','local']) {
  assert.equal(preferredArtistSource(pages),src);
  pages.set(src,{id:null});
 }
 assert.equal(preferredArtistSource(pages),undefined);
});

test('Spotify needs browse access and valid artist credits to take priority', async () => {
 const {artistPage,preferredArtistSource} = await import('../../ui/js/views/search.js');
 const id = '0123456789ABCDEFGHIJKL';
 const s = {artistName:'North Hall',addonArtists:[{name:'North Hall',id}]};
 const apple = {id:'123'};
 for (const page of [artistPage('spotify',s,()=>false),
  artistPage('spotify',{artistName:s.artistName},()=>true),
  artistPage('spotify',{...s,addonArtists:[{name:s.artistName,id:'bad'}]},()=>true)]) {
  assert.equal(page,null);
  assert.equal(preferredArtistSource(new Map([['spotify',page],['apple',apple]])),'apple');
 }
 const page = artistPage('spotify',s,()=>true);
 assert.equal(page.route,'spotifyArtist');
 assert.equal(page.id,id);
 assert.equal(preferredArtistSource(new Map([['apple',apple],['spotify',page]])),'spotify');
});
