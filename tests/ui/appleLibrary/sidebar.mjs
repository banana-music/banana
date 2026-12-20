import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  env, Lib, loadLibrary, store, DEMO, browse, browseAct, connectedServices, multiService, router, back,
  renderView, renderPlaylists, PLS, applyPlaylistMenuChoice, playlistMenuItems, view, browses, lastId,
  ref, songRow, card, page, failed, el, withDrawnFocus, connectApple, openLibrary, ARTP, sideHtml,
  appleRowIds, sideTitles, art, NATE, appleOnly
} from './fixture.mjs';

test('Apple rows: covers arrive without a page redraw, a failed cover falls back, search, sort and the open row', async () => {
 const id = appleOnly();
 art(id, 'b1-0', 'n0');
 art(id, 'b1-5', 'n5', '/art/fedcba9876543210fedcba9876543210.png');
 await new Promise(r => setTimeout(r, browse.BROWSE_COUNT_REPAINT_MS + 50));
 let html = sideHtml();
 assert.match(html, /data-id="apple:library\.playlist\.n0"[^>]*><span class="art "(?: data-art="[0-9a-f]{32}")?><img alt="" src="\/art\/0123456789abcdef0123456789abcdef\.jpg" data-tint-src><\/span>/, 'the real cover is drawn');
 assert.match(html, /data-id="apple:library\.playlist\.n5"[^>]*><span class="art "(?: data-art="[0-9a-f]{32}")?><img alt="" src="\/art\/fedcba9876543210fedcba9876543210\.png" data-tint-src><\/span>/);
 assert.match(html, /data-id="apple:library\.playlist\.n1"[^>]*><span class="art "><svg/, 'one without a cover keeps its placeholder');
 // A cover the host no longer holds is drawn as the placeholder, never as a broken image, and comes back when resent.
 const { markArtBroken } = await import('../../../ui/js/ui/art.js');
 markArtBroken(ARTP);
 renderPlaylists();
 assert.match(sideHtml(), /data-id="apple:library\.playlist\.n0"[^>]*><span class="art "(?: data-art="[0-9a-f]{32}")?><svg/);
 art(id, 'b1-0', 'n0');
 await new Promise(r => setTimeout(r, browse.BROWSE_COUNT_REPAINT_MS + 50));
 assert.match(sideHtml(), /data-id="apple:library\.playlist\.n0"[^>]*><span class="art "(?: data-art="[0-9a-f]{32}")?><img alt="" src="\/art\/0123/, 'the resent path is drawn again');
 // Search covers Apple rows by title.
 PLS.filter = 'pag';
 renderPlaylists();
 assert.deepEqual(sideTitles(sideHtml()), ['pagode']);
 PLS.filter = '';
 // Sort by name and by Most songs (unknown counts last).
 applyPlaylistMenuChoice('sort:name');
 assert.deepEqual(sideTitles(sideHtml()).slice(0, 3), ['2017', 'Alternate Electronic', 'Eletrônica']);
 applyPlaylistMenuChoice('sort:songs');
 assert.deepEqual(sideTitles(sideHtml()).slice(0, 2), ['Alternate Electronic', 'Eletrônica'], 'known counts first');
 applyPlaylistMenuChoice('sort:recent');
 // A row opens its Apple playlist page, exactly like its Library card, and is the open row while that page shows.
 env.take();
 browseAct('appleSidebarOpen', { dataset: { id: 'apple:library.playlist.n6' } });
 assert.equal(router.route.name, 'appleList');
 assert.equal(router.route.view, 'playlistTracks');
 assert.deepEqual(router.route.ref, ref('playlist', 'n6', 'library'));
 assert.equal(router.route.title, 'pagode');
 assert.deepEqual(browses(), [{ view: 'playlistTracks', detail: ref('playlist', 'n6', 'library'), refresh: false }]);
 html = sideHtml();
 assert.match(html, /data-id="apple:library\.playlist\.n6" data-fk="pl:apple:library\.playlist\.n6" aria-current="page"/);
 assert.equal((html.match(/aria-current="page"/g) || []).length, 1, 'only that row');
 // Playing it moves it to the top of Recently played; the order lives in memory only.
 page(lastId('playlistTracks'), 'playlistTracks', [songRow(901, { pos: 0, key: 'pg-1' }), songRow(902, { pos: 1, key: 'pg-2' })], { detail: ref('playlist', 'n6', 'library') });
 browseAct('appleListPlay', el(/data-act="appleListPlay" data-ai="(a\d+)"/.exec(view())[1]));
 assert.equal(sideTitles(sideHtml())[0], 'pagode', 'the played Apple playlist leads Recently played');
 assert.equal(Object.keys(store.plPlayed).some(k => k.startsWith('apple:')), false, 'not written to the saved play order');
 // An unknown or stale row id opens nothing.
 const before = router.route;
 browseAct('appleSidebarOpen', { dataset: { id: 'apple:library.playlist.gone' } });
 browseAct('appleSidebarOpen', { dataset: { id: 'pl.golden-hour' } });
 assert.equal(router.route, before);
 back();
});

test('Apple rows join the merged list with their mark, and follow Show, Group and the filter pill', () => {
 appleOnly();
 Lib.playlists.set('spotify.pl.one', { id: 'spotify.pl.one', title: 'Spotify list', source: 'spotify', cover: ['orb', '#333333', '#444444', '#555555'], songIds: ['s1', 's2'] });
 assert.deepEqual(connectedServices(), ['apple', 'spotify']);
 assert.equal(multiService(), true);
 renderPlaylists();
 let html = sideHtml();
 assert.match(html, /Alternate Electronic<\/span><span class="s plsub"><svg class="svc-logo sm"[^]*?<\/svg><span class="cnt"><span class="sr">Apple Music, 9 songs<\/span><span aria-hidden="true">9 songs<\/span><\/span>/, 'the 12px Apple mark before the count, the service for screen readers');
 assert.match(html, /kpop<\/span><span class="s plsub"><svg class="svc-logo sm"[^]*?<span class="sr">Apple Music, playlist<\/span><span aria-hidden="true">Playlist<\/span>/);
 assert.ok(playlistMenuItems().some(i => i.id === 'show:apple' && i.label === 'Apple Music'));
 assert.equal(applyPlaylistMenuChoice('show:apple'), true);
 html = sideHtml();
 assert.match(env.el('#plFilterPill').innerHTML, /plfilter-t">Only Apple Music<\/span>/);
 assert.equal(appleRowIds(html).length, 9, 'filtering to Apple Music keeps every Apple row');
 assert.doesNotMatch(html, /Spotify list/);
 applyPlaylistMenuChoice('show:spotify');
 assert.equal(appleRowIds(sideHtml()).length, 0, 'and filtering to Spotify leaves them out');
 applyPlaylistMenuChoice('show:all');
 assert.equal(applyPlaylistMenuChoice('group:service'), true);
 html = sideHtml();
 const appleGroup = /<section class="plgroup" aria-label="Apple Music"[^>]*>[^]*?<\/section>/.exec(html)[0];
 assert.match(appleGroup, /<span class="plgroup-name">Apple Music<\/span><span class="plgroup-count">9<\/span>/);
 assert.equal(appleRowIds(appleGroup).length, 9, 'Apple rows sit in the Apple Music group');
 assert.equal((appleGroup.slice(appleGroup.indexOf('plgroup-rows')).match(/<svg class="svc-logo sm"/g) || []).length, 9, 'grouped Apple rows keep the provider mark');
 assert.match(appleGroup.slice(appleGroup.indexOf('plgroup-rows')), /<span class="sr">Apple Music, 9 songs<\/span>/);
 assert.match(html, /data-group="spotify"/);
 applyPlaylistMenuChoice('group:service');
 Lib.playlists.delete('spotify.pl.one');
 renderPlaylists();
 assert.equal((sideHtml().match(/<svg class="svc-logo sm"/g) || []).length, 9, 'back to one service still keeps the marks');
});

test('Apple rows follow further pages quietly, within the bound, and never move focus', () => {
 connectApple();
 loadLibrary({ ...DEMO, playlists: [] });
 for (const p of [...Lib.playlists.keys()]) Lib.playlists.delete(p);
 openLibrary('playlists', 'apple');
 const batch = (from, n = 25) => Array.from({ length: n }, (_, i) => card('playlist', 'f' + (from + i), 'List ' + (from + i), null, { ns: 'library' }));
 env.take();
 page(lastId('libraryPlaylists'), 'libraryPlaylists', batch(0), { next_cursor: 'c2' });
 assert.deepEqual(browses(), [{ view: 'libraryPlaylists', cursor: 'c2', refresh: false }], 'the next page is asked on its own, so the sidebar is not stuck at 25');
 env.el('#announce').textContent = 'quiet';
 const focused = withDrawnFocus(() => page(lastId('libraryPlaylists'), 'libraryPlaylists', batch(25), { more: true, next_cursor: 'c3' }));
 assert.deepEqual(focused, [], 'a followed page moves no focus');
 assert.equal(env.el('#announce').textContent, 'quiet', 'and says nothing');
 assert.equal(appleRowIds(sideHtml()).length, 50);
 for (let n = 3; n <= browse.SIDEBAR_MAX_PAGES; n++) page(lastId('libraryPlaylists'), 'libraryPlaylists', batch(n * 25 - 25), { more: true, next_cursor: 'c' + (n + 1) });
 const e = browse.colOf('libraryPlaylists');
 assert.equal(e.items.length, browse.SIDEBAR_MAX_PAGES * 25, 'eight followed pages bring 200 rows');
 env.take();
 renderView({ keepFocus: true });
 assert.deepEqual(browses(), [], 'stops at the page bound');
 assert.equal(appleRowIds(sideHtml()).length, browse.SIDEBAR_MAX_PAGES * 25);
 // A page that adds nothing new ends the follow too.
 connectApple();
 env.take();
 page(lastId('libraryPlaylists'), 'libraryPlaylists', batch(0, 3), { next_cursor: 'd2' });
 const again = lastId('libraryPlaylists');
 page(again, 'libraryPlaylists', batch(0, 3), { more: true, next_cursor: 'd3' });
 assert.deepEqual(browses(), [{ view: 'libraryPlaylists', cursor: 'd2', refresh: false }], 'a duplicate-only page asks for nothing more');
 // A redraw keeps a focused sidebar row focused.
 renderPlaylists();
 const list = env.el('#pllist'), calls = [];
 list.contains = () => true;
 list.querySelector = sel => (calls.push(sel), { focus: o => calls.push(o) });
 document.activeElement = { dataset: { fk: 'pl:apple:library.playlist.f1' } };
 list._plHtml = '';
 renderPlaylists();
 assert.deepEqual(calls, ['[data-fk="pl:apple:library.playlist.f1"]', { preventScroll: true }], 'focus returns to the same row without scrolling');
 delete list.contains; delete list.querySelector; document.activeElement = null;
});

test('Apple rows: a failed read keeps local playlists, says so honestly, retries quietly and by Retry; expired asks to sign in again', () => {
 connectApple();
 renderPlaylists();
 assert.match(sideHtml(), /<div class="plskelrows" aria-hidden="true">/, 'loading rows while the first read runs');
 const timers = [];
 const real = globalThis.setTimeout;
 globalThis.setTimeout = (f, ms) => { timers.push([f, ms]); return { unref() {} }; };
 try { failed(lastId('libraryPlaylists'), 'libraryPlaylists', 'busy'); } finally { globalThis.setTimeout = real; }
 let html = sideHtml();
 assert.match(html, /^<div class="plsync" role="status"><div class="plsynchead"><svg class="svc-logo lg muted"[^]*?<span class="plsynctitle">Apple Music didn&#39;t sync<\/span><\/div><p>Your Apple Music playlists couldn&#39;t load\. Banana retries in a minute\.<\/p><div class="plsyncacts"><button class="plsyncbtn primary" data-act="appleSidebarRetry" data-fk="pl:apple:retry">Retry<\/button><button class="plsyncbtn" data-act="appleSettings" data-fk="pl:apple:signin">Sign in again<\/button><\/div><\/div>/);
 assert.match(html, /data-id="pl\.golden-hour"/, 'local playlists stay usable');
 assert.doesNotMatch(html, /plskelrows|No playlists yet/);
 assert.deepEqual(timers.map(t => t[1]).filter(ms => ms === browse.SIDEBAR_RETRY_MS), [browse.SIDEBAR_RETRY_MS], 'one quiet retry is scheduled');
 env.take();
 timers.find(t => t[1] === browse.SIDEBAR_RETRY_MS)[0]();
 assert.deepEqual(browses(), [{ view: 'libraryPlaylists', refresh: false }], 'the quiet retry reads the list again');
 page(lastId('libraryPlaylists'), 'libraryPlaylists', NATE().slice(0, 2));
 assert.deepEqual(appleRowIds(sideHtml()), ['apple:library.playlist.n0', 'apple:library.playlist.n1']);
 assert.doesNotMatch(sideHtml(), /plsync/);
 // A later failed Retry keeps the rows from the last good read under the card.
 browse.retryCol(browse.colOf('libraryPlaylists'));
 failed(lastId('libraryPlaylists'), 'libraryPlaylists', 'offline');
 html = sideHtml();
 assert.match(html, /<p>You&#39;re offline\. Showing your Apple Music playlists from the last sync\./);
 assert.deepEqual(appleRowIds(html), ['apple:library.playlist.n0', 'apple:library.playlist.n1'], 'the list never blanks');
 env.take();
 browseAct('appleSidebarRetry', {});
 assert.deepEqual(browses(), [{ view: 'libraryPlaylists', refresh: false }], 'Retry reads the list again now');
 // An expired sign in is never retried: Sign in again opens Settings.
 failed(lastId('libraryPlaylists'), 'libraryPlaylists', 'expired');
 html = sideHtml();
 assert.match(html, /<p>Sign in again to bring your Apple Music playlists back\.<\/p><div class="plsyncacts"><button class="plsyncbtn primary" data-act="appleSettings" data-fk="pl:apple:signin">Sign in again<\/button><\/div>/);
 assert.doesNotMatch(html, /appleSidebarRetry|retries in a minute/);
});
