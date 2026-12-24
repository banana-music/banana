import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  env, onBridge, renderView, Lib, browse, AB, browseAct, router, renderPlaylists, read, view, sentLog, browses,
  lastId, ALL, GEN, status, ref, songRow, card, page, failed, tok, el, connectApple, openLibrary, tableOf,
  sideHtml, art
} from './fixture.mjs';
const { listPages } = await import('../../../ui/js/browse/collections.js');

test('the 200-row cap follows the worker retained pages, stops Load more and says N of T loaded', () => {
 // The worker keeps only eight pages of 25 rows (200) for one collection; page nine retires the oldest rows and their
 // play/open bindings. The UI cap is derived from the same numbers and this parity check keeps them from drifting.
 const worker = read('crates/banana-desktop/src/apple/worker.rs');
 const ipc = read('crates/banana-ipc/src/lib.rs');
 const retainedPages = +/pub\(crate\) const MAX_BROWSE_PAGES_PER_COLLECTION: usize = (\d+);/.exec(worker)[1];
 const pageRows = +/pub\(crate\) const BROWSE_PAGE_ROWS: usize = (\d+);/.exec(worker)[1];
 const hostRows = +/pub const MAX_APPLE_BROWSE_ROWS: usize = (\d+);/.exec(ipc)[1];
 assert.equal(pageRows, hostRows, 'worker page rows match the host row cap');
 assert.equal(browse.LIST_MAX_PAGES, retainedPages, 'UI list pages match the worker retained pages');
 assert.equal(browse.LIST_PAGE_ROWS, pageRows, 'UI page rows match the worker page rows');
 assert.equal(browse.MAX_LIST_ITEMS, retainedPages * pageRows, 'UI cap equals the rows the worker still holds');
 assert.equal(browse.MAX_LIST_ITEMS, 200);
 connectApple({ ...ALL, libraryAlbums: true });
 openLibrary('albums', 'apple');
 const id = lastId('libraryAlbums');
 const total = 1245;
 const rows = pageNo => Array.from({ length: 25 }, (_, i) => card('album', 'cap' + (100 + pageNo * 25 + i), 'Album ' + (100 + pageNo * 25 + i), 'Artist', { ns: 'library' }));
 page(id, 'libraryAlbums', rows(0), { total, next_cursor: 'c2' });
 let html = view();
 assert.match(html, /<div class="meta">1,245 albums<\/div>/);
 assert.match(html, /data-act="appleLoadMore"/);
 assert.equal(browse.colOf('libraryAlbums').cursor, 'c2');
 for (let pageNo = 1; pageNo < retainedPages; pageNo++) {
  const entry = browse.colOf('libraryAlbums');
  const moreAi = /data-act="appleLoadMore" data-ai="(a\d+)"/.exec(view())[1];
  env.take(); sentLog.length = 0;
  browseAct('appleLoadMore', el(moreAi));
  assert.deepEqual(browses(), [{ view: 'libraryAlbums', cursor: 'c' + (pageNo + 1), refresh: false }], 'Load more asks the verified cursor');
  // Even when Apple still returns a next cursor on page eight, the UI cap clears it.
  page(lastId('libraryAlbums'), 'libraryAlbums', rows(pageNo), { more: true, next_cursor: 'c' + (pageNo + 2), total });
  assert.equal(entry.items.length, (pageNo + 1) * 25);
  if (pageNo < retainedPages - 1) {
   assert.equal(entry.cursor, 'c' + (pageNo + 2));
   assert.match(view(), /data-act="appleLoadMore"/);
  }
 }
 const capped = browse.colOf('libraryAlbums');
 assert.equal(capped.items.length, browse.MAX_LIST_ITEMS);
 assert.equal(capped.cursor, null, 'the UI cap cleared the display cursor at the worker retained row count');
 assert.equal(capped.rawCursor, 'c' + (retainedPages + 1), 'the raw host cursor stays separate, never offered as Load more');
 html = view();
 assert.match(html, /<div class="meta">200 of 1,245 albums loaded<\/div>/, 'the header says how many of Apple total are loaded');
 assert.doesNotMatch(html, /data-act="appleLoadMore"/, 'no Load more is offered past the cap');
 assert.ok(html.includes('Album ' + (100 + retainedPages * 25 - 1)), 'the last loaded card is present');
});

test('short pages still stop at the worker page cap before page nine can retire page one', () => {
 // The worker retires a cached page for every page loaded, not every 25 rows. Eight short pages can hold 160 rows,
 // well under MAX_LIST_ITEMS; the cap must still clear the display cursor at page eight so Load more never asks for
 // page nine and silently retires page one's play/open bindings.
 const retainedPages = browse.LIST_MAX_PAGES;
 assert.ok(retainedPages * 20 < browse.MAX_LIST_ITEMS, 'the short-page case stays below the row cap');
 connectApple({ ...ALL, libraryAlbums: true });
 openLibrary('albums', 'apple');
 const id = lastId('libraryAlbums');
 const total = 1245;
 const rows = pageNo => Array.from({ length: 20 }, (_, i) => card('album', 'cap' + (300 + pageNo * 20 + i), 'Album ' + (300 + pageNo * 20 + i), 'Artist', { ns: 'library' }));
 page(id, 'libraryAlbums', rows(0), { total, next_cursor: 's2' });
 assert.equal(browse.colOf('libraryAlbums').cursor, 's2');
 assert.match(view(), /data-act="appleLoadMore"/);
 for (let pageNo = 1; pageNo < retainedPages; pageNo++) {
  const entry = browse.colOf('libraryAlbums');
  const moreAi = /data-act="appleLoadMore" data-ai="(a\d+)"/.exec(view())[1];
  env.take(); sentLog.length = 0;
  browseAct('appleLoadMore', el(moreAi));
  assert.deepEqual(browses(), [{ view: 'libraryAlbums', cursor: 's' + (pageNo + 1), refresh: false }], 'Load more asks the verified cursor');
  page(lastId('libraryAlbums'), 'libraryAlbums', rows(pageNo), { more: true, next_cursor: 's' + (pageNo + 2), total });
  assert.equal(entry.items.length, (pageNo + 1) * 20);
  assert.equal(entry.pages, pageNo + 1);
  if (pageNo < retainedPages - 1) {
   assert.equal(entry.cursor, 's' + (pageNo + 2));
   assert.match(view(), /data-act="appleLoadMore"/, 'Load more stays until the page cap');
  }
 }
 const capped = browse.colOf('libraryAlbums');
 assert.equal(capped.items.length, retainedPages * 20);
 assert.equal(capped.cursor, null, 'the page cap clears the display cursor even under the row cap');
 assert.equal(capped.rawCursor, 's' + (retainedPages + 1), 'the raw host cursor stays separate, never offered as Load more');
 const html = view();
 assert.match(html, /<div class="meta">160 of 1,245 albums loaded<\/div>/, 'the header says how many of Apple total are loaded');
 assert.doesNotMatch(html, /data-act="appleLoadMore"/, 'no Load more is offered, so page nine cannot load');
});

test('trimmed and short null-cursor pages all keep neutral counts, duration and Play actions', () => {
 const rowsFrom = (from, count = 25) => Array.from({ length: count }, (_, i) => songRow(1000 + from + i, { pos: from + i, key: 'trim-' + (from + i), ms: 200000 }));
 let html;
 // Trimmed: the host can cut rows and drop the cursor to fit one frame, so a 24-row page with no cursor stays neutral.
 connectApple();
 openLibrary('playlists', 'apple');
 const trimPref = ref('playlist', 'ptrim', 'library');
 page(lastId('libraryPlaylists'), 'libraryPlaylists', [card('playlist', 'ptrim', 'Trimmed List', 'Curator', { ns: 'library' })]);
 browseAct('appleOpen', el(tok('appleOpen', 'Open Trimmed List')));
 page(lastId('playlistTracks'), 'playlistTracks', rowsFrom(0, 24), { detail: trimPref });
 const trimmed = browse.colOf('playlistTracks', trimPref);
 assert.equal(trimmed.items.length, 24);
 assert.equal(trimmed.cursor, null);
 assert.equal('complete' in trimmed, false);
 html = view();
 assert.match(html, /<div class="chips"><span class="chip">24 songs shown<\/span><span class="chip">Apple Music<\/span><\/div>/);
 assert.doesNotMatch(html, /<span class="chip">\d+ min<\/span>/, 'no duration total on a trimmed page');
 assert.doesNotMatch(html, /class="albfoot"/);
 assert.match(html, />Play<\/button>/, 'the action keeps the plain Play label on a partial list');
 assert.match(html, /Play<\/button>.*Shuffle<\/button>/);
 // Even a two-row page with no cursor stays neutral: the wire cannot distinguish exhaustion from trimming.
 connectApple();
 openLibrary('playlists', 'apple');
 const shortPref = ref('playlist', 'pshort', 'library');
 page(lastId('libraryPlaylists'), 'libraryPlaylists', [card('playlist', 'pshort', 'Short List', 'Curator', { ns: 'library' })]);
 browseAct('appleOpen', el(tok('appleOpen', 'Open Short List')));
 page(lastId('playlistTracks'), 'playlistTracks', [songRow(1101, { pos: 0, key: 'short-1', ms: 120000 }), songRow(1102, { pos: 1, key: 'short-2', ms: 180000 })], { detail: shortPref });
 const short = browse.colOf('playlistTracks', shortPref);
 assert.equal(short.cursor, null);
 assert.equal('complete' in short, false);
 html = view();
 assert.match(html, /<div class="chips"><span class="chip">2 songs shown<\/span><span class="chip">Apple Music<\/span><\/div>/);
 assert.doesNotMatch(html, /<span class="chip">\d+ min<\/span>/);
 assert.doesNotMatch(html, /class="albfoot"/);
 assert.match(html, />Play<\/button>/, 'the action keeps the plain Play label on a partial list');
 assert.match(html, /Play<\/button>.*Shuffle<\/button>/);
 // The sidebar rows also stay neutral on a full cursorless first page: Apple sent no counts, so none is made up.
 connectApple();
 openLibrary('playlists', 'apple');
 page(lastId('libraryPlaylists'), 'libraryPlaylists', Array.from({ length: 25 }, (_, i) => card('playlist', 'sc' + i, 'Shelf ' + i, 'Curator', { ns: 'library' })));
 const shelfEntry = browse.colOf('libraryPlaylists');
 assert.equal(shelfEntry.cursor, null);
 assert.equal('complete' in shelfEntry, false);
 renderPlaylists();
 const side = env.el('#pllist').innerHTML;
 assert.equal((side.match(/data-act="appleSidebarOpen"/g) || []).length, 25);
 assert.equal((side.match(/<span aria-hidden="true">Playlist<\/span>/g) || []).length, 25);
 const appleRowsHtml = [...side.matchAll(/<button class="plrow" data-act="appleSidebarOpen"[^]*?<\/button>/g)].map(m => m[0]);
 assert.equal(appleRowsHtml.length, 25);
 assert.ok(appleRowsHtml.every(r => !/\d+ songs?</.test(r)), 'no Apple row carries a made-up count');
 assert.match(view(), /<div class="meta">25 playlists loaded<\/div>/);
});

test('a real playlist count metadata event updates the card and sidebar row, and malformed ones are ignored', () => {
 connectApple();
 openLibrary('playlists', 'apple');
 const id = lastId('libraryPlaylists');
 page(id, 'libraryPlaylists', [card('playlist', 'r1', 'Road Trip', 'Curator', { ns: 'library' })]);
 renderPlaylists();
 assert.match(sideHtml(), /<span class="cnt"><span class="sr">Apple Music, playlist<\/span><span aria-hidden="true">Playlist<\/span>/);
 const base = { provider: 'appleMusic', generation: GEN, collection: { provider: 'appleMusic', key: 'k' + id, revision: 0 }, resource_id: 'r1', track_count: 12 };
 onBridge({ op: 'appleBrowseMeta', payload: { ...base, generation: GEN + 1 } });
 assert.match(sideHtml(), /<span aria-hidden="true">Playlist<\/span>/, 'another generation changes nothing');
 onBridge({ op: 'appleBrowseMeta', payload: { ...base, collection: { provider: 'appleMusic', key: 'wrong', revision: 0 } } });
 onBridge({ op: 'appleBrowseMeta', payload: { ...base, extra: 1 } });
 assert.match(sideHtml(), /<span aria-hidden="true">Playlist<\/span>/, 'a foreign collection or extra field is ignored');
 onBridge({ op: 'appleBrowseMeta', payload: base });
 assert.match(sideHtml(), /<span class="cnt"><span class="sr">Apple Music, 12 songs<\/span><span aria-hidden="true">12 songs<\/span>/, 'the real count replaces the neutral line on the live row');
});

test('Library albums forbidden failure names the refusal with Settings and Retry', () => {
 connectApple({ ...ALL, libraryAlbums: true });
 openLibrary('albums', 'apple');
 failed(lastId('libraryAlbums'), 'libraryAlbums', 'forbidden');
 const html = view();
 assert.match(html, /<div class="amsg"><p role="status">Apple Music refused this library read with the current sign in\.<\/p><button class="btn ghost" data-act="appleSettings" data-fk="set">Open Settings<\/button><button class="btn ghost" data-act="browseRetry" data-ai="a\d+" data-fk="retry:[^"]+">Retry<\/button><\/div>/);
 assert.doesNotMatch(html, /Couldn&#39;t load Albums/);
});

test('library artist cards draw Apple\'s real avatar when supplied and keep the placeholder fallback', async () => {
 connectApple({ ...ALL, libraryArtists: true });
 openLibrary('artists', 'apple');
 const id = lastId('libraryArtists');
 page(id, 'libraryArtists', [
  { kind: 'card', reference: ref('artist', 'r1', 'library'), title: 'Mitski', subtitle: null, trackCount: null, artKey: 'k1' },
  { kind: 'card', reference: ref('artist', 'r2', 'library'), title: 'Fallback', subtitle: null, trackCount: null }
 ]);
 art(id, 'k1', 'r1', '/art/' + 'a'.repeat(32) + '.jpg');
 await new Promise(r => setTimeout(r, browse.BROWSE_COUNT_REPAINT_MS + 60));
 const html = view();
 assert.match(html, /<span class="open"><span class="art "(?: data-art="[0-9a-f]{32}")?><img alt="" src="\/art\/a{32}\.jpg" data-tint-src><\/span><\/span><span class="t ellipsis">Mitski<\/span>/, 'the real avatar is an image inside the artist circle');
 assert.match(html, /<span class="open"><span class="art "><svg viewBox="0 0 100 100".*<\/svg><\/span><\/span><span class="t ellipsis">Fallback<\/span>/, 'an artist without artwork keeps the deterministic placeholder');
});

test('refresh prunes removed rows and LRU eviction drops origins with no retained route', () => {
 connectApple();
 openLibrary('songs', 'apple');
 page(lastId('librarySongs'), 'librarySongs', [songRow(91, { pos: 0, key: 'ref-1' }), songRow(92, { pos: 1, key: 'ref-2' })]);
 const songsEntry = browse.colOf('librarySongs');
 const oldSid = songsEntry.items[0].sid;
 assert.ok(Lib.songs.has(oldSid) && AB.songs.has(oldSid));
 env.take(); sentLog.length = 0;
 assert.equal(browse.request(songsEntry, 'refresh'), true);
 assert.deepEqual(browses(), [{ view: 'librarySongs', refresh: true }]);
 page(lastId('librarySongs'), 'librarySongs', [songRow(93, { pos: 0, key: 'ref-3' })]);
 assert.equal(songsEntry.items.length, 1);
 assert.equal(Lib.songs.has(oldSid), false, 'the removed row leaves the page song set');
 assert.equal(AB.songs.has(oldSid), false);
 assert.equal(songsEntry.songs.size, 1);
 assert.ok(Lib.songs.has(songsEntry.items[0].sid));
 // A route-less Play detail keeps its origin only while its collection entry lives.
 connectApple({ ...ALL, libraryAlbums: true });
 openLibrary('albums', 'apple');
 page(lastId('libraryAlbums'), 'libraryAlbums', [card('album', 'orphan', 'Orphan album', 'Artist', { ns: 'library' }), card('album', 'kept', 'Kept album', 'Artist', { ns: 'library' })]);
 env.take(); sentLog.length = 0;
 browseAct('applePlay', el(tok('applePlay', 'Play Orphan album')));
 const playKey = 'albumTracks:library.album.orphan';
 assert.ok(AB.cols.has(playKey) && AB.origins.has(playKey));
 for (let n = 1; n <= 8; n++) browse.ensureCol('albumTracks', ref('album', 'ev' + n, 'library'));
 assert.equal(AB.cols.has(playKey), false);
 assert.equal(AB.origins.has(playKey), false, 'LRU eviction prunes a route-less origin');
 // A detail called out in the current or retained history keeps its origin for a later Back or refresh.
 connectApple({ ...ALL, libraryAlbums: true });
 openLibrary('albums', 'apple');
 page(lastId('libraryAlbums'), 'libraryAlbums', [card('album', 'rk', 'Kept route album', 'Artist', { ns: 'library' })]);
 browseAct('appleOpen', el(tok('appleOpen', 'Open Kept route album')));
 const keptKey = 'albumTracks:library.album.rk';
 assert.equal(router.route.id, keptKey);
 assert.ok(AB.origins.has(keptKey));
 for (let n = 1; n <= 8; n++) browse.ensureCol('albumTracks', ref('album', 'kk' + n, 'library'));
 assert.equal(AB.cols.has(keptKey), false);
 assert.ok(AB.origins.has(keptKey), 'a retained route keeps its origin across LRU eviction');
 status('notInstalled');
});

test('Liked songs reads every Apple favorite by itself, and a song that two pages share is listed once', t => {
 t.mock.timers.enable({ apis: ['setTimeout'] });
 const worker = read('crates/banana-desktop/src/apple/worker.rs');
 for (const list of ['favorites', 'librarySongs']) assert.equal(listPages(list), +/const MAX_LONG_LIST_PAGES: usize = (\d+);/.exec(worker)[1], 'the host keeps as many pages');
 connectApple({ ...ALL, favorites: true });
 router.setRoute({ name: 'liked', filter: 'apple' });
 renderView();
 const total = 812, last = Math.ceil(total / 25) - 1;
 const answer = n => page(lastId('favorites'), 'favorites', Array.from({ length: Math.min(25, total - n * 25) }, (_, i) => songRow(5000 + n * 25 + i - (n === 1 && i === 0 ? 1 : 0), { pos: n * 25 + i, key: 'fav' + n + '-' + i })), { hold: true, more: n > 0, total, next_cursor: n < last ? 'f' + (n + 1) : null });
 answer(0);
 for (let n = 1; n <= last; n++) { t.mock.timers.tick(browse.BROWSE_FOLLOW_MS); answer(n); }
 const list = browse.colOf('favorites');
 assert.equal(list.cursor, null);
 assert.equal(list.items.length, total - 1);
 assert.match(view(), /811 of 812 songs loaded/);
 // Reading again keeps the rows on screen until as many are back.
 browse.request(list, 'refresh');
 answer(0);
 assert.ok(list.redrawAt >= 811);
 for (let n = 1; n <= last; n++) { t.mock.timers.tick(browse.BROWSE_FOLLOW_MS); answer(n); }
 assert.equal(list.redrawAt, 0);
 assert.equal(list.items.length, total - 1);
 router.setRoute({ name: 'home' });
});

test('a list that Apple refuses says why, and only a lost connection is called offline', () => {
 for (const [code, line] of [
  ['expired', 'Reconnect Apple Music in Settings.'],
  ['forbidden', 'Apple Music refused this library read with the current sign in.'],
  ['busy', 'Apple Music is busy. Try again in a moment.'],
  ['offline', 'You&#39;re offline.']
 ]) {
  connectApple({ ...ALL, libraryAlbums: true });
  openLibrary('albums');
  failed(lastId('libraryAlbums'), 'libraryAlbums', code);
  const html = view();
  assert.ok(html.includes(line), code + ': ' + html.slice(0, 400));
  assert.equal(html.includes('You&#39;re offline'), code === 'offline', code);
  // Apple can refuse in passing, so every one of them can be tried again on the spot.
  env.take(); sentLog.length = 0;
  browseAct('browseRetry', el(/data-act="browseRetry" data-ai="(a\d+)"/.exec(view())[1]));
  assert.deepEqual(browses().map(b => b.view), ['libraryAlbums'], code);
  page(lastId('libraryAlbums'), 'libraryAlbums', [card('album', 'back', 'Back again', 'Artist', { ns: 'library' })]);
  assert.match(view(), /Back again/, code);
 }
});

test('a playlist that was deleted on Apple says it is gone, and Try again looks once more', () => {
 const gone = ref('playlist', 'pgone', 'library');
 const list = [card('playlist', 'pgone', 'Gone List', 'Curator', { ns: 'library' })];
 connectApple();
 openLibrary('playlists', 'apple');
 page(lastId('libraryPlaylists'), 'libraryPlaylists', list);
 browseAct('appleOpen', el(tok('appleOpen', 'Open Gone List')));
 failed(lastId('playlistTracks'), 'playlistTracks', 'notFound', { detail: gone });
 // The list it came from is read again, and no longer has it.
 page(lastId('libraryPlaylists'), 'libraryPlaylists', []);
 const html = view();
 assert.match(html, /This Apple Music item is no longer available\./);
 assert.doesNotMatch(html, /offline/);
 browseAct('browseRetry', el(/data-act="browseRetry" data-ai="(a\d+)"[^>]*>Try again</.exec(html)[1]));
 const again = lastId('playlistTracks');
 failed(again, 'playlistTracks', 'notFound', { detail: gone });
 page(lastId('libraryPlaylists'), 'libraryPlaylists', list);
 page(lastId('playlistTracks'), 'playlistTracks', [songRow(702, { pos: 0, key: 'back' })], { detail: gone });
 assert.match(tableOf(view()), /Song 702/, 'it was listed again');
});
