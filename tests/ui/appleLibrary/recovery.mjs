import { test } from 'node:test';
import assert from 'node:assert/strict';
import { eachSong } from '../env.mjs';
import {
  env, onBridge, browse, AB, browseAct, browseRowPlay, router, back, renderView, view, sentLog, browses,
  lastId, ALL, ref, songRow, card, shelf, page, failed, tok, el, tableOf, connectApple, openLibrary,
  openHome
} from './fixture.mjs';

// ---------- stale host references: refresh the owning feed once and retry ----------

test('a stale card in a Home shelf refreshes the recommendations feed and reopens the exact card reference once', () => {
 openHome([shelf('g1', 'Made for you', [card('album', 'd1', 'First album', 'Artist')])]);
 browseAct('appleOpen', el(tok('appleOpen', 'Open First album')));
 const first = lastId('albumTracks');
 assert.deepEqual(browses().slice(-1), [{ view: 'albumTracks', detail: ref('album', 'd1'), refresh: false }]);
 env.take(); sentLog.length = 0;
 // The worker evicted the recommendations collection that issued this detail handle.
 failed(first, 'albumTracks', 'notFound', { detail: ref('album', 'd1') });
 assert.deepEqual(browses(), [{ view: 'recommendations', refresh: true }], 'the nested shelf card refreshes its owning feed with refresh:true');
 assert.match(view(), /aria-busy="true"><div class="askrows"/, 'the detail waits on its skeleton while the owning feed is fresh');
 const refresh = lastId('recommendations');
 env.take(); sentLog.length = 0;
 page(refresh, 'recommendations', [shelf('g1', 'Made for you', [card('album', 'd1', 'First album', 'Artist')])]);
 assert.deepEqual(browses(), [{ view: 'albumTracks', detail: ref('album', 'd1'), refresh: false }], 'the same exact card reference is opened again');
 assert.equal(router.route.id, 'albumTracks:catalog.album.d1');
 assert.equal(router.route.ref.id, 'd1');
 page(lastId('albumTracks'), 'albumTracks', [songRow(501, { pos: 0, key: 'fresh-row' })], { detail: ref('album', 'd1') });
 let html = view();
 assert.match(html, /<div class="kind">Album<\/div><h1>First album<\/h1>/);
 assert.match(tableOf(html), /Song 501/);
 assert.doesNotMatch(html, /browseRetry/);
 back();
 assert.equal(router.route.name, 'home');
 assert.match(view(), /aria-label="Open First album"/, 'Back returns to the refreshed Home card');
});

test('Play on a card whose track read is stale refreshes the owning feed, reopens the exact tracks and starts them once', () => {
 openHome([shelf('g1', 'Mix', [card('album', 'p1', 'Play album', 'Artist')])]);
 env.take(); sentLog.length = 0;
 browseAct('applePlay', el(tok('applePlay', 'Play Play album')));
 assert.deepEqual(browses(), [{ view: 'albumTracks', detail: ref('album', 'p1'), refresh: false }], 'Play reads the collection tracks first');
 const first = lastId('albumTracks');
 env.take(); sentLog.length = 0;
 failed(first, 'albumTracks', 'notFound', { detail: ref('album', 'p1') });
 assert.deepEqual(browses(), [{ view: 'recommendations', refresh: true }], 'the owning feed is refreshed before the detail retry');
 const refresh = lastId('recommendations');
 env.take(); sentLog.length = 0;
 page(refresh, 'recommendations', [shelf('g1', 'Mix', [card('album', 'p1', 'Play album', 'Artist')])]);
 assert.deepEqual(browses(), [{ view: 'albumTracks', detail: ref('album', 'p1'), refresh: false }], 'the exact reference is read once');
 assert.equal(router.route.name, 'home', 'Play never leaves the page');
 const retried = lastId('albumTracks');
 env.take(); sentLog.length = 0;
 page(retried, 'albumTracks', [songRow(71, { pos: 0, key: 'p-1' }), songRow(72, { pos: 1, key: 'p-2' })], { detail: ref('album', 'p1') });
 assert.deepEqual(eachSong(env.take().filter(c => c[0] === 'startList')).map(c => [c[0], c[1].track.identity.catalog]),
  [['startList', 'c71'], ['startList', 'c72']], 'the queued Play waits for the fresh detail and runs once');
});

test('a stale card directly in Recently played refreshes that top-level feed and reopens its exact reference', () => {
 openHome([], [card('album', 'r1', 'Recent album', 'Artist')]);
 browseAct('appleOpen', el(tok('appleOpen', 'Open Recent album')));
 const first = lastId('albumTracks');
 env.take(); sentLog.length = 0;
 failed(first, 'albumTracks', 'stale', { detail: ref('album', 'r1') });
 assert.deepEqual(browses(), [{ view: 'recent', refresh: true }], 'the direct Recent card refreshes the recent feed');
 const refresh = lastId('recent');
 env.take(); sentLog.length = 0;
 page(refresh, 'recent', [card('album', 'r1', 'Recent album', 'Artist')]);
 assert.deepEqual(browses(), [{ view: 'albumTracks', detail: ref('album', 'r1'), refresh: false }]);
 assert.equal(router.route.ref.id, 'r1');
 page(lastId('albumTracks'), 'albumTracks', [songRow(502, { pos: 0, key: 'recent-row' })], { detail: ref('album', 'r1') });
 assert.match(tableOf(view()), /Song 502/);
});

test('a stale detail recovery is bounded: a second refusal shows the honest item line and sends nothing more on its own', () => {
 openHome([shelf('g1', 'Mix', [card('album', 'e1', 'Gone album', 'Artist')])]);
 browseAct('appleOpen', el(tok('appleOpen', 'Open Gone album')));
 failed(lastId('albumTracks'), 'albumTracks', 'notFound', { detail: ref('album', 'e1') });
 const refresh = lastId('recommendations');
 env.take(); sentLog.length = 0;
 page(refresh, 'recommendations', [shelf('g1', 'Mix', [card('album', 'e1', 'Gone album', 'Artist')])]);
 assert.deepEqual(browses(), [{ view: 'albumTracks', detail: ref('album', 'e1'), refresh: false }]);
 const retry = lastId('albumTracks');
 env.take(); sentLog.length = 0;
 failed(retry, 'albumTracks', 'notFound', { detail: ref('album', 'e1') });
 assert.deepEqual(browses(), [], 'the owning feed is never refreshed a second time');
 const html = view();
 assert.match(html, /<div class="amsg"><p role="status">This Apple Music item is no longer available\.<\/p><button [^>]*data-act="browseRetry"[^>]*>Try again<\/button><\/div>/);
 renderView({ keepFocus: true });
 assert.deepEqual(browses(), [], 'only a press of Try again asks once more');
 assert.equal(router.route.ref.id, 'e1');
});

test('a stale card whose refreshed feed no longer lists it ends on the honest item line without looping', () => {
 openHome([shelf('g1', 'Mix', [card('album', 'm1', 'Missing album', 'Artist')])]);
 browseAct('appleOpen', el(tok('appleOpen', 'Open Missing album')));
 failed(lastId('albumTracks'), 'albumTracks', 'notFound', { detail: ref('album', 'm1') });
 const refresh = lastId('recommendations');
 env.take(); sentLog.length = 0;
 page(refresh, 'recommendations', [shelf('g1', 'Mix', [card('album', 'other', 'Another album', 'Artist')])]);
 assert.deepEqual(browses(), [], 'no detail request is sent for a card that is gone');
 assert.match(view(), /This Apple Music item is no longer available\./);
 assert.match(view(), /data-act="browseRetry"/);
 assert.equal(AB.cols.get('recommendations').state, 'done', 'the refreshed owning feed stays usable');
});

test('an uncorrelated rejected Play next never replays accepted browse commands', () => {
 connectApple();
 openLibrary('songs', 'apple');
 page(lastId('librarySongs'), 'librarySongs', [songRow(31, { pos: 0, key: 'old1' }), songRow(32, { pos: 1, key: 'old2' })]);
 const ai = /data-ai="(a\d+)" data-fk="i0"/.exec(tableOf(view()))[1];
 env.take(); sentLog.length = 0;
 assert.equal(browseRowPlay({ dataset: { ai } }), true);
 assert.deepEqual(env.take().map(c => c[0]), ['startList'], 'the row and what follows go as one command');
 // The host error has no command id: a refused command must not be treated as a failed batch and replay the list or any
 // accepted commands, nor refresh or retry the feed.
 onBridge({ op: 'error', payload: { code: 'notAllowed' } });
 assert.deepEqual(env.take().filter(c => c[0] === 'playNow' || c[0] === 'startList' || c[0] === 'appleBrowse'), [],
  'no accepted command is replayed and no browse refresh is started');
 assert.equal(browse.colOf('librarySongs').state, 'done');
});

test('an unrelated notAllowed error after a browse song play does not restart playback or refresh the feed', () => {
 openHome([shelf('g1', 'Mix', [songRow(81, { pos: 0, key: 'mix-81' })])]);
 env.take(); sentLog.length = 0;
 browseAct('applePlay', el(tok('applePlay', 'Play Song 81')));
 assert.deepEqual(env.take().map(c => c[0]), ['playNow']);
 onBridge({ op: 'error', payload: { code: 'notAllowed' } });
 assert.deepEqual(env.take().filter(c => c[0] === 'playNow' || c[0] === 'startList' || c[0] === 'appleBrowse'), [],
  'an unrelated refusal neither restarts playback nor refreshes the owning feed');
});

test('stale card recovery prefers the exact reference when duplicate-title cards reorder', () => {
 connectApple({ ...ALL, libraryAlbums: true });
 openLibrary('albums', 'apple');
 page(lastId('libraryAlbums'), 'libraryAlbums', [card('album', 'x1', 'Same album', 'Artist', { ns: 'library' }), card('album', 'x2', 'Same album', 'Artist', { ns: 'library' })]);
 const opens = [...view().matchAll(/data-act="appleOpen" data-ai="(a\d+)"[^>]*aria-label="Open Same album"/g)].map(m => m[1]);
 assert.equal(opens.length, 2);
 browseAct('appleOpen', el(opens[1]));
 const first = lastId('albumTracks');
 assert.deepEqual(browses().slice(-1), [{ view: 'albumTracks', detail: ref('album', 'x2', 'library'), refresh: false }]);
 env.take(); sentLog.length = 0;
 failed(first, 'albumTracks', 'notFound', { detail: ref('album', 'x2', 'library') });
 const refresh = lastId('libraryAlbums');
 env.take(); sentLog.length = 0;
 // Same two cards reordered with the same opaque handles: the exact reference chooses x2, not whichever comes first.
 page(refresh, 'libraryAlbums', [card('album', 'x2', 'Same album', 'Artist', { ns: 'library' }), card('album', 'x1', 'Same album', 'Artist', { ns: 'library' })]);
 assert.deepEqual(browses(), [{ view: 'albumTracks', detail: ref('album', 'x2', 'library'), refresh: false }]);
 assert.equal(router.route.ref.id, 'x2');
 page(lastId('albumTracks'), 'albumTracks', [songRow(511, { pos: 0, key: 'x2-row' })], { detail: ref('album', 'x2', 'library') });
 assert.match(tableOf(view()), /Song 511/);
});

test('stale card recovery stops on ambiguous duplicate-title cards instead of opening or playing the wrong one', () => {
 connectApple({ ...ALL, libraryAlbums: true });
 openLibrary('albums', 'apple');
 page(lastId('libraryAlbums'), 'libraryAlbums', [card('album', 'y1', 'Twin album', 'Artist', { ns: 'library' })]);
 browseAct('appleOpen', el(tok('appleOpen', 'Open Twin album')));
 failed(lastId('albumTracks'), 'albumTracks', 'notFound', { detail: ref('album', 'y1', 'library') });
 const refresh = lastId('libraryAlbums');
 env.take(); sentLog.length = 0;
 // Both fresh cards have new handles and identical supplied fields, so neither can be chosen safely by label or position.
 page(refresh, 'libraryAlbums', [card('album', 'y2', 'Twin album', 'Artist', { ns: 'library' }), card('album', 'y3', 'Twin album', 'Artist', { ns: 'library' })]);
 assert.deepEqual(browses(), [], 'ambiguous duplicates do not send a detail request');
 const html = view();
 assert.match(html, /<div class="amsg"><p role="status">Couldn&#39;t open this from Apple Music\.<\/p><button [^>]*data-act="browseRetry"[^>]*>Try again<\/button><\/div>/);
});

test('stale card recovery refuses a unique metadata-only match when handles rotate and a cursorless page cannot prove exhaustion', () => {
 connectApple({ ...ALL, libraryAlbums: true });
 openLibrary('albums', 'apple');
 page(lastId('libraryAlbums'), 'libraryAlbums', [card('album', 'u1', 'First card', 'Artist', { ns: 'library' }), card('album', 'u2', 'Second card', 'Artist', { ns: 'library' })]);
 browseAct('appleOpen', el(tok('appleOpen', 'Open Second card')));
 failed(lastId('albumTracks'), 'albumTracks', 'notFound', { detail: ref('album', 'u2', 'library') });
 const refresh = lastId('libraryAlbums');
 env.take(); sentLog.length = 0;
 // A cursorless page may mean upstream exhaustion or host frame trimming, so it cannot attest that the scan is complete.
 page(refresh, 'libraryAlbums', [card('album', 'u4', 'Second card', 'Artist', { ns: 'library' }), card('album', 'u3', 'First card', 'Artist', { ns: 'library' })]);
 assert.deepEqual(browses(), [], 'a unique metadata match with a new handle is not proof of the same item');
 const html = view();
 assert.match(html, /<div class="amsg"><p role="status">Couldn&#39;t open this from Apple Music\.<\/p><button [^>]*data-act="browseRetry"[^>]*>Try again<\/button><\/div>/);
});

test('stale card recovery follows the raw host cursor past a duplicate-only page and never opens its metadata-only candidate', () => {
 connectApple();
 openLibrary('playlists', 'apple');
 const pref = ref('playlist', 'target', 'library');
 page(lastId('libraryPlaylists'), 'libraryPlaylists', [card('playlist', 'target', 'Target List', 'Curator', { ns: 'library' })]);
 browseAct('appleOpen', el(tok('appleOpen', 'Open Target List')));
 failed(lastId('playlistTracks'), 'playlistTracks', 'notFound', { detail: pref });
 const refresh = lastId('libraryPlaylists');
 env.take(); sentLog.length = 0;
 // Fresh page one carries a unique same-title candidate with a new handle and a live raw cursor.
 page(refresh, 'libraryPlaylists', [card('playlist', 'fake', 'Target List', 'Curator', { ns: 'library' })], { next_cursor: 'n2' });
 assert.deepEqual(browses(), [{ view: 'libraryPlaylists', cursor: 'n2', refresh: false }], 'the fresh page is followed before trusting any metadata');
 const pageTwo = lastId('libraryPlaylists');
 env.take(); sentLog.length = 0;
 // Page two only repeats the duplicate, so Load more loses its cursor while the raw host cursor stays live.
 page(pageTwo, 'libraryPlaylists', [card('playlist', 'fake', 'Target List', 'Curator', { ns: 'library' })], { more: true, next_cursor: 'n3' });
 const parent = browse.colOf('libraryPlaylists');
 assert.equal(parent.cursor, null, 'a duplicate-only more page clears the display cursor');
 assert.equal(parent.rawCursor, 'n3', 'the raw host cursor is kept separately');
 assert.deepEqual(browses(), [{ view: 'libraryPlaylists', cursor: 'n3', refresh: false }], 'recovery keeps following the raw cursor instead of opening the unverified candidate');
 const pageThree = lastId('libraryPlaylists');
 env.take(); sentLog.length = 0;
 page(pageThree, 'libraryPlaylists', [card('playlist', 'target', 'Target List', 'Curator', { ns: 'library' })], { more: true });
 assert.deepEqual(browses(), [{ view: 'playlistTracks', detail: pref, refresh: false }], 'the exact reference on page three is retried');
 assert.equal(router.route.ref.id, 'target');
 page(lastId('playlistTracks'), 'playlistTracks', [songRow(541, { pos: 0, key: 'target-row' })], { detail: pref });
 assert.match(tableOf(view()), /Song 541/);
});

test('stale card recovery refuses a metadata-only candidate when the UI row cap clears the display cursor', () => {
 connectApple();
 openLibrary('playlists', 'apple');
 const pref = ref('playlist', 'cap-target', 'library');
 page(lastId('libraryPlaylists'), 'libraryPlaylists', [card('playlist', 'cap-target', 'Cap List', 'Curator', { ns: 'library' })]);
 browseAct('appleOpen', el(tok('appleOpen', 'Open Cap List')));
 failed(lastId('playlistTracks'), 'playlistTracks', 'notFound', { detail: pref });
 const refresh = lastId('libraryPlaylists');
 env.take(); sentLog.length = 0;
 const batch = (start, fake) => Array.from({ length: 25 }, (_, i) => {
  const isFake = fake && i === 0;
  return card('playlist', isFake ? 'cap-fake' : 'cap-' + (start + i), isFake ? 'Cap List' : 'Shelf ' + (start + i), 'Curator', { ns: 'library' });
 });
 page(refresh, 'libraryPlaylists', batch(0, true), { next_cursor: 'q2' });
 assert.deepEqual(browses(), [{ view: 'libraryPlaylists', cursor: 'q2', refresh: false }]);
 for (let n = 2; n <= browse.RECOVERY_MAX_PAGES; n++) {
  const req = sentLog[sentLog.length - 1];
  assert.deepEqual(req[1], { view: 'libraryPlaylists', cursor: 'q' + n, refresh: false });
  page(req[0], 'libraryPlaylists', batch(n * 100, false), { more: true, next_cursor: 'q' + (n + 1) });
 }
 const parent = browse.colOf('libraryPlaylists');
 assert.equal(parent.items.length, browse.MAX_LIST_ITEMS);
 assert.equal(parent.cursor, null, 'the row cap clears Load more');
 assert.equal(parent.rawCursor, 'q' + (browse.RECOVERY_MAX_PAGES + 1), 'the raw host cursor remains separate');
 assert.equal(browses().some(b => b.view === 'playlistTracks'), false, 'the unique same-title candidate is never opened after a capped scan');
 const html = view();
 assert.match(html, /<div class="amsg"><p role="status">Couldn&#39;t open this from Apple Music\.<\/p><button [^>]*data-act="browseRetry"[^>]*>Try again<\/button><\/div>/);
});

test('stale card recovery follows the fresh feed cursor to a later page and finds the exact reference there', () => {
 connectApple();
 openLibrary('playlists', 'apple');
 const pref = ref('playlist', 'pg1', 'library');
 page(lastId('libraryPlaylists'), 'libraryPlaylists', [card('playlist', 'other1', 'Other One', 'Curator', { ns: 'library' })], { next_cursor: 'n2' });
 browseAct('appleLoadMore', el(/data-act="appleLoadMore" data-ai="(a\d+)"/.exec(view())[1]));
 page(lastId('libraryPlaylists'), 'libraryPlaylists', [card('playlist', 'pg1', 'Page Two List', 'Curator', { ns: 'library' })], { more: true, next_cursor: 'n3' });
 browseAct('appleOpen', el(tok('appleOpen', 'Open Page Two List')));
 const firstDetail = lastId('playlistTracks');
 assert.deepEqual(browses().slice(-1), [{ view: 'playlistTracks', detail: pref, refresh: false }]);
 failed(firstDetail, 'playlistTracks', 'notFound', { detail: pref });
 const refresh = lastId('libraryPlaylists');
 env.take(); sentLog.length = 0;
 page(refresh, 'libraryPlaylists', [card('playlist', 'other2', 'Other Two', 'Curator', { ns: 'library' })], { next_cursor: 'n9' });
 assert.deepEqual(browses(), [{ view: 'libraryPlaylists', cursor: 'n9', refresh: false }], 'the fresh parent cursor is followed automatically');
 const moreId = lastId('libraryPlaylists');
 env.take(); sentLog.length = 0;
 page(moreId, 'libraryPlaylists', [card('playlist', 'pg1', 'Page Two List', 'Curator', { ns: 'library' })], { more: true });
 assert.deepEqual(browses(), [{ view: 'playlistTracks', detail: pref, refresh: false }], 'the exact card is found on fresh page two and the detail is retried once');
 assert.equal(router.route.ref.id, 'pg1');
 page(lastId('playlistTracks'), 'playlistTracks', [songRow(521, { pos: 0, key: 'pg1-row' })], { detail: ref('playlist', 'pg1', 'library') });
 assert.match(tableOf(view()), /Song 521/);
});

test('stale card recovery keeps scanning past a page-one metadata match for the exact reference on page two', () => {
 connectApple();
 openLibrary('playlists', 'apple');
 const pref = ref('playlist', 'dup2', 'library');
 page(lastId('libraryPlaylists'), 'libraryPlaylists', [card('playlist', 'first', 'Other', 'Curator', { ns: 'library' })], { next_cursor: 'n2' });
 browseAct('appleLoadMore', el(/data-act="appleLoadMore" data-ai="(a\d+)"/.exec(view())[1]));
 page(lastId('libraryPlaylists'), 'libraryPlaylists', [card('playlist', 'dup2', 'Same List', 'Curator', { ns: 'library' })], { more: true });
 browseAct('appleOpen', el(tok('appleOpen', 'Open Same List')));
 failed(lastId('playlistTracks'), 'playlistTracks', 'notFound', { detail: pref });
 const refresh = lastId('libraryPlaylists');
 env.take(); sentLog.length = 0;
 page(refresh, 'libraryPlaylists', [card('playlist', 'dup1', 'Same List', 'Curator', { ns: 'library' })], { next_cursor: 'n9' });
 assert.deepEqual(browses(), [{ view: 'libraryPlaylists', cursor: 'n9', refresh: false }], 'a unique page-one metadata match is not used while the exact reference may still be on page two');
 const moreId = lastId('libraryPlaylists');
 env.take(); sentLog.length = 0;
 page(moreId, 'libraryPlaylists', [card('playlist', 'dup2', 'Same List', 'Curator', { ns: 'library' })], { more: true });
 assert.deepEqual(browses(), [{ view: 'playlistTracks', detail: pref, refresh: false }], 'the exact page-two reference is opened instead of the page-one fallback');
 assert.equal(router.route.ref.id, 'dup2');
 page(lastId('playlistTracks'), 'playlistTracks', [songRow(531, { pos: 0, key: 'dup2-row' })], { detail: pref });
 assert.match(tableOf(view()), /Song 531/);
});

test('stale card recovery refuses an unverified metadata fallback when the scan stops at the page bound', () => {
 connectApple();
 openLibrary('playlists', 'apple');
 const pref = ref('playlist', 'bound-target', 'library');
 page(lastId('libraryPlaylists'), 'libraryPlaylists', [card('playlist', 'first', 'Other', 'Curator', { ns: 'library' })], { next_cursor: 'n2' });
 browseAct('appleLoadMore', el(/data-act="appleLoadMore" data-ai="(a\d+)"/.exec(view())[1]));
 page(lastId('libraryPlaylists'), 'libraryPlaylists', [card('playlist', 'bound-target', 'Bound List', 'Curator', { ns: 'library' })], { more: true });
 browseAct('appleOpen', el(tok('appleOpen', 'Open Bound List')));
 failed(lastId('playlistTracks'), 'playlistTracks', 'notFound', { detail: pref });
 const refresh = lastId('libraryPlaylists');
 env.take(); sentLog.length = 0;
 page(refresh, 'libraryPlaylists', [card('playlist', 'fallback-one', 'Bound List', 'Curator', { ns: 'library' })], { next_cursor: 'p1' });
 for (let n = 2; n <= browse.RECOVERY_MAX_PAGES; n++) {
  const req = sentLog[sentLog.length - 1];
  assert.deepEqual(req[1], { view: 'libraryPlaylists', cursor: 'p' + (n - 1), refresh: false });
  page(req[0], 'libraryPlaylists', [card('playlist', 'other-' + n, 'Other ' + n, 'Curator', { ns: 'library' })], { more: true, next_cursor: 'p' + n });
 }
 assert.equal(browses().some(b => b.view === 'playlistTracks'), false, 'no unverified metadata fallback is opened at the bound');
 const html = view();
 assert.match(html, /<div class="amsg"><p role="status">Couldn&#39;t open this from Apple Music\.<\/p><button [^>]*data-act="browseRetry"[^>]*>Try again<\/button><\/div>/);
});

test('stale card recovery stops honestly when fresh cursor pages are exhausted or hit the page bound', () => {
 connectApple();
 openLibrary('playlists', 'apple');
 page(lastId('libraryPlaylists'), 'libraryPlaylists', [card('playlist', 'other1', 'Other One', 'Curator', { ns: 'library' })], { next_cursor: 'n2' });
 browseAct('appleLoadMore', el(/data-act="appleLoadMore" data-ai="(a\d+)"/.exec(view())[1]));
 page(lastId('libraryPlaylists'), 'libraryPlaylists', [card('playlist', 'pe1', 'Vanishing List', 'Curator', { ns: 'library' })], { more: true });
 browseAct('appleOpen', el(tok('appleOpen', 'Open Vanishing List')));
 failed(lastId('playlistTracks'), 'playlistTracks', 'notFound', { detail: ref('playlist', 'pe1', 'library') });
 const exhaustedRefresh = lastId('libraryPlaylists');
 page(exhaustedRefresh, 'libraryPlaylists', [card('playlist', 'other2', 'Other Two', 'Curator', { ns: 'library' })], { next_cursor: 'n9' });
 const exhaustedMore = lastId('libraryPlaylists');
 env.take(); sentLog.length = 0;
 page(exhaustedMore, 'libraryPlaylists', [card('playlist', 'other3', 'Other Three', 'Curator', { ns: 'library' })], { more: true });
 assert.deepEqual(browses(), [], 'an exhausted fresh feed sends no detail request');
 assert.match(view(), /This Apple Music item is no longer available\./);
 assert.match(view(), /data-act="browseRetry"/);
 // Bounded follow: a cursor that never ends stops after RECOVERY_MAX_PAGES fresh pages.
 connectApple();
 openLibrary('playlists', 'apple');
 page(lastId('libraryPlaylists'), 'libraryPlaylists', [card('playlist', 'loop-other', 'Loop Other', 'Curator', { ns: 'library' })], { next_cursor: 'n2' });
 browseAct('appleLoadMore', el(/data-act="appleLoadMore" data-ai="(a\d+)"/.exec(view())[1]));
 page(lastId('libraryPlaylists'), 'libraryPlaylists', [card('playlist', 'loop-target', 'Loop Target', 'Curator', { ns: 'library' })], { more: true });
 browseAct('appleOpen', el(tok('appleOpen', 'Open Loop Target')));
 failed(lastId('playlistTracks'), 'playlistTracks', 'notFound', { detail: ref('playlist', 'loop-target', 'library') });
 const loopRefresh = lastId('libraryPlaylists');
 env.take(); sentLog.length = 0;
 page(loopRefresh, 'libraryPlaylists', [card('playlist', 'loop-0', 'Loop Zero', 'Curator', { ns: 'library' })], { next_cursor: 'p1' });
 for (let n = 2; n <= browse.RECOVERY_MAX_PAGES; n++) {
  const req = sentLog[sentLog.length - 1];
  assert.deepEqual(req[1], { view: 'libraryPlaylists', cursor: 'p' + (n - 1), refresh: false });
  page(req[0], 'libraryPlaylists', [card('playlist', 'loop-' + n, 'Loop ' + n, 'Curator', { ns: 'library' })], { more: true, next_cursor: 'p' + n });
 }
 assert.equal(sentLog[sentLog.length - 1][1].cursor, 'p' + (browse.RECOVERY_MAX_PAGES - 1), 'fresh pages were followed only up to the bound');
 const before = sentLog.length;
 assert.equal(browses().filter(b => b.cursor === 'p' + browse.RECOVERY_MAX_PAGES).length, 0, 'the cursor on the last bounded page is never requested');
 renderView({ keepFocus: true });
 assert.equal(sentLog.length, before);
 assert.match(view(), /This Apple Music item is no longer available\./);
});

test('two sidebar playlists with the same name: after their list was read again, each opens by its own reference', () => {
 connectApple();
 const twins = () => [card('playlist', 'twin1', 'Twin', 'Me', { ns: 'library' }), card('playlist', 'twin2', 'Twin', 'Me', { ns: 'library' })];
 page(lastId('libraryPlaylists'), 'libraryPlaylists', twins());
 for (const id of ['twin1', 'twin2']) {
  const detail = ref('playlist', id, 'library');
  browseAct('appleSidebarOpen', { dataset: { id: 'apple:library.playlist.' + id } });
  failed(lastId('playlistTracks'), 'playlistTracks', 'notFound', { detail });
  env.take(); sentLog.length = 0;
  // The host gives a library item the same reference each time it is listed; here in another order.
  page(lastId('libraryPlaylists') || AB.cols.get('libraryPlaylists').reqId, 'libraryPlaylists', twins().reverse());
  assert.deepEqual(browses(), [{ view: 'playlistTracks', detail, refresh: false }], id + ' opens itself, not its namesake');
  page(lastId('playlistTracks'), 'playlistTracks', [songRow(701, { pos: 0, key: 'row-' + id })], { detail });
  assert.match(tableOf(view()), /Song 701/);
 }
});
