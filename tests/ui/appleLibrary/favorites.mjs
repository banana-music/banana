import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  env, song, AB, browseAct, SIDEBAR, router, setRoute, backStack, renderView, viewLiked, localLikedIds,
  view, sentLog, browses, lastId, ALL, status, songRow, page, failed, el, tableOf, titlesOf,
  connectApple, openLiked, browse
} from './fixture.mjs';
const { toggleLike } = await import('../../../ui/js/actions.js');

// ---------- Liked songs and Apple Music Favorites ----------

test('Liked songs with Favorites unproven shows the withheld line with no Retry and keeps every local like usable', () => {
 connectApple({ ...ALL, favorites: false });
 setRoute({ name: 'liked', filter: 'all' });
 env.take();
 renderView({ keepFocus: true });
 let html = view();
 assert.match(html, /<h1>Liked songs<\/h1><div class="pilltabs" role="group" aria-label="Liked songs source"><button class="pilltab" data-act="likedFilter" data-filter="all" data-fk="liked:f:all" aria-pressed="true">All<\/button><button class="pilltab" data-act="likedFilter" data-filter="pc" data-fk="liked:f:pc" aria-pressed="false">On this PC<\/button><button class="pilltab" data-act="likedFilter" data-filter="apple" data-fk="liked:f:apple" aria-pressed="false">Apple Music<\/button><\/div>/);
 assert.ok(html.indexOf('id="like-pc"') < html.indexOf('id="like-apple"'), 'On this PC heading before Apple Music');
 assert.match(html, /<h2 id="like-pc">On this PC<\/h2><span class="groupacts"><button class="linkbtn" data-act="playCtx" data-ctx="liked:pc" data-fk="liked:g:pc:play">Play all<\/button>/);
 const localTable = /id="like-pc"[^]*?<\/section>/.exec(html)[0];
 assert.match(localTable, /<table class="tt covers" data-ctx="liked:pc"/);
 assert.match(localTable, /data-act="like"/, 'local rows keep working hearts');
 assert.match(html, /<section class="likesrc" aria-labelledby="like-apple"><div class="sechead"><h2 id="like-apple">Apple Music<span class="srcsub">Favorites<\/span><\/h2><\/div><div class="amsg"><p>Apple Music favorites are unavailable in Banana\.<\/p><\/div><\/section>/);
 assert.doesNotMatch(html, /browseRetry|data-act="appleListPlay"/, 'withheld Favorites has no Retry and no invented rows or actions');
 assert.deepEqual(browses(), [], 'an unproven favorites feed is never requested');
 // The dedicated Apple Music filter states the same withheld line in the page body.
 setRoute({ name: 'liked', filter: 'apple' });
 renderView({ keepFocus: true });
 html = view();
 assert.match(html, /data-filter="apple" data-fk="liked:f:apple" aria-pressed="true"/);
 assert.match(html, /<div class="amsg"><p>Apple Music favorites are unavailable in Banana\.<\/p><\/div>/);
 assert.doesNotMatch(html, /data-act="like"|appleListPlay|browseRetry/, 'no local hearts, play or Retry here');
 // On this PC is the old local list with its own actions.
 setRoute({ name: 'liked', filter: 'pc' });
 renderView({ keepFocus: true });
 html = view();
 assert.match(html, /<div class="acts"><button class="btn primary" data-act="playCtx" data-ctx="liked:pc" data-fk="liked:top:play">.*Play all<\/button><button class="btn ghost" data-act="shuffleCtx" data-ctx="liked:pc" data-fk="liked:top:shuffle">.*Shuffle<\/button><\/div>/);
 assert.doesNotMatch(html, /like-apple|Apple Music Favorites/);
 assert.equal(viewLiked({ name: 'liked', filter: 'pc' }), viewLiked({ name: 'liked', filter: 'pc' }));
});

test('with Favorites enabled, All puts local likes first and Apple Favorites second, separate and read-only, with Apple queueing', () => {
 connectApple({ ...ALL, favorites: true });
 setRoute({ name: 'liked', filter: 'all' });
 env.take();
 renderView({ keepFocus: true });
 assert.deepEqual(browses(), [{ view: 'favorites', refresh: false }], 'Favorites is read once when its view is advertised');
 const id = lastId('favorites');
 renderView({ keepFocus: true });
 let html = view();
 assert.deepEqual(browses().length, 1, 'a redraw never asks again');
 assert.match(html, /aria-busy="true"><div class="askrows"/);
 // Favorites: Apple order, one repeated song, one upload-only favorite. Deliberately shares a title with a local like.
 const dup = localLikedIds()[0];
 const dupTitle = song(dup).title;
 page(id, 'favorites', [
  songRow(41, { pos: 0, key: 'f0', title: dupTitle, artist: 'Apple Artist', album: 'Apple Album', ms: 210000 }), songRow(42, { pos: 1, key: 'f1', availability: 'uploadOnly', identity: { libraryUpload: 'i.42' }, ms: 180000 }),
  songRow(41, { pos: 2, key: 'f2', title: dupTitle, artist: 'Apple Artist', album: 'Apple Album', ms: 210000 }), songRow(43, { pos: 3, key: 'f3', ms: 190000 })
 ], { next_cursor: 'n2' });
 html = view();
 assert.ok(html.indexOf('id="like-pc"') < html.indexOf('id="like-apple"'), 'local likes come first');
 const pcPart = /<section class="likesrc" aria-labelledby="like-pc">[^]*?<\/section>/.exec(html)[0];
 const applePart = /<section class="likesrc" aria-labelledby="like-apple">[^]*?<\/section>/.exec(html)[0];
 assert.match(pcPart, /data-act="like"/, 'local rows keep local hearts');
 assert.match(pcPart, /data-act="playCtx" data-ctx="liked:pc" data-fk="liked:g:pc:play">Play all<\/button><button class="linkbtn" data-act="shuffleCtx" data-ctx="liked:pc" data-fk="liked:g:pc:shuffle">Shuffle<\/button>/, 'local group gets its own Play and Shuffle');
 assert.match(applePart, /<h2 id="like-apple">Apple Music<span class="srcsub">Favorites<\/span><\/h2><span class="groupacts"><button class="linkbtn" data-act="appleListPlay" data-ai="a\d+" data-fk="liked:g:apple:play">Play<\/button><button class="linkbtn" data-act="appleListShuffle" data-ai="a\d+" data-fk="liked:g:apple:shuffle">Shuffle<\/button><\/span>/);
 assert.doesNotMatch(applePart, /data-act="like"|data-act="playCtx"|data-act="shuffleCtx"/, 'Apple favorites are read-only and never local hearts or local lists');
 assert.equal((applePart.match(/data-act="like"/g) || []).length, 0);
 assert.deepEqual(titlesOf(applePart), [dupTitle, 'Song 42', dupTitle, 'Song 43'], 'Apple order and a repeated favorite stay separate from local likes');
 assert.ok(pcPart.includes(dupTitle) && applePart.includes(dupTitle), 'a shared title is never collapsed without a verified recording map');
 assert.match(tableOf(applePart), /<div class="ar note" id="arn1">This song can&#39;t play in Banana\.<\/div>/, 'an upload-only favorite stays visible with the honest note');
 // Apple group Play queues only playable favorites, through the Apple queue path, in order.
 env.take();
 browseAct('appleListPlay', el(/data-act="appleListPlay" data-ai="(a\d+)"/.exec(applePart)[1]));
 let calls = env.take().filter(c => c[0] === 'playNow' || c[0] === 'playNext');
 assert.deepEqual(calls.map(c => [c[0], c[1].track.identity.catalog]), [['playNow', 'c41'], ['playNext', 'c43'], ['playNext', 'c41']], 'only playable favorites go, repeat kept');
 // The Apple filter page mirrors the same rows with a header action and count.
 setRoute({ name: 'liked', filter: 'apple' });
 renderView({ keepFocus: true });
 html = view();
 assert.match(html, /<div class="meta">4\+ songs<\/div>/);
 assert.match(html, /<div class="acts"><button class="btn primary" data-act="appleListPlay" data-ai="a\d+" data-fk="liked:top:play">.*Play<\/button><button class="btn ghost" data-act="appleListShuffle" data-ai="a\d+" data-fk="liked:top:shuffle">.*Shuffle<\/button><\/div>/);
 assert.doesNotMatch(html, /like-pc|data-act="like"/);
 // Final cursor page still keeps bounded wording: a cleared cursor cannot prove there were no trimmed rows.
 browseAct('appleLoadMore', el(/data-act="appleLoadMore" data-ai="(a\d+)"/.exec(html)[1]));
 const next = lastId('favorites');
 assert.deepEqual(sentLog[sentLog.length - 1][1], { view: 'favorites', cursor: 'n2', refresh: false }, 'Load more sends the host cursor');
 page(next, 'favorites', [songRow(44, { pos: 4, key: 'f4', ms: 150000 })], { more: true });
 html = view();
 assert.match(html, /Play<\/button>.*Shuffle<\/button>/, 'list actions stay loaded-only');
 assert.match(html, /<div class="meta">5 songs loaded<\/div>/);
 assert.doesNotMatch(html, /appleLoadMore/);
});

test('Favorites states: empty, a host answering favoritesUnavailable, offline failure with Retry, and new-account clears', () => {
 connectApple({ ...ALL, favorites: true });
 openLiked('apple');
 let id = lastId('favorites');
 page(id, 'favorites', []);
 renderView({ keepFocus: true });
 let html = view();
 assert.ok(html.includes('<p class="scmsg">No Apple Music favorites yet.</p>'));
 assert.doesNotMatch(html, /browseRetry|appleListPlay/);
 // The host advertises favorites but answers favoritesUnavailable: settled withheld copy, no Retry, and no second request.
 connectApple({ ...ALL, favorites: true });
 openLiked('apple');
 id = lastId('favorites');
 failed(id, 'favorites', 'favoritesUnavailable');
 html = view();
 assert.match(html, /<div class="amsg"><p>Apple Music favorites are unavailable in Banana\.<\/p><\/div>/);
 assert.doesNotMatch(html, /browseRetry/, 'withheld Favorites offers no misleading Retry');
 env.take();
 renderView({ keepFocus: true });
 assert.deepEqual(browses(), [], 'no automatic retry of a withheld favorites feed');
 // A real network failure is retriable, scoped to Favorites.
 connectApple({ ...ALL, favorites: true });
 openLiked('apple');
 id = lastId('favorites');
 failed(id, 'favorites', 'offline');
 html = view();
 assert.match(html, /You&#39;re offline\. Apple Music playback needs a connection\.<\/p><button class="btn ghost" data-act="browseRetry" data-ai="a\d+" data-fk="retry:favorites">Retry<\/button>/);
 env.take();
 browseAct('browseRetry', el(/data-act="browseRetry" data-ai="(a\d+)"/.exec(view())[1]));
 assert.deepEqual(browses(), [{ view: 'favorites', refresh: false }]);
 page(lastId('favorites'), 'favorites', [songRow(51, { pos: 0, key: 'x0', availability: 'unavailable' })]);
 html = view();
 assert.match(html, /class="off">.*aria-label="Play Song 51" disabled.*This song can&#39;t play in Banana\./);
 assert.match(html, /<div class="meta">1 song loaded<\/div>/);
 // Leaving the account clears every favorite row and returns Apple's views to their local parents in history.
 assert.ok(AB.songs.size > 0);
 status('signedOut');
 assert.equal(AB.cols.size, 0);
 assert.equal(AB.songs.size, 0);
 assert.equal(router.route.name, 'liked');
 assert.equal(router.route.filter, 'all', 'Liked songs falls back from the Apple filter to All');
 assert.equal(backStack.some(e => e.route && ((e.route.name === 'liked' && e.route.filter === 'apple') || (e.route.name === 'library' && e.route.source === 'apple'))), false, 'Apple library/liked entries leave history on disconnect');
 html = view();
 assert.doesNotMatch(html, /Song 51|data-act="like"[^>]*data-id="x/, 'no favorite rows survive');
 assert.match(html, /id="like-pc"[^]*?data-act="like"/, 'local likes stay usable');
 assert.equal(SIDEBAR.apple.connected, false);
});

test('a favorite that is also a Banana like is listed once, fills either heart test, and Liked songs reads again on return', () => {
 connectApple({ ...ALL, favorites: true });
 openLiked('all');
 page(lastId('favorites'), 'favorites', [songRow(61, { pos: 0, key: 'd0' }), songRow(62, { pos: 1, key: 'd1' })]);
 assert.equal(browse.isAppleFavorite('c61'), true);
 assert.equal(browse.isAppleFavorite('c99'), false);
 toggleLike(AB.cols.get('favorites').items[0].sid);
 renderView({ keepFocus: true });
 let parts = view().split('id="like-apple"');
 assert.deepEqual(titlesOf(parts[1]), ['Song 62'], 'the liked favorite is not listed a second time');
 assert.ok(parts[0].includes('Song 61'));
 setRoute({ name: 'liked', filter: 'apple' });
 renderView({ keepFocus: true });
 assert.deepEqual(titlesOf(view()), ['Song 61', 'Song 62'], 'the Apple Music filter shows everything Apple has');
 // Coming back soon asks nothing; coming back later reads again.
 router.go({ name: 'home' });
 env.take();
 router.go({ name: 'liked', filter: 'all' });
 assert.deepEqual(browses(), []);
 router.go({ name: 'home' });
 AB.cols.get('favorites').askedAt -= browse.FAVORITES_FRESH_MS;
 env.take();
 router.go({ name: 'liked', filter: 'all' });
 assert.deepEqual(browses(), [{ view: 'favorites', refresh: true }]);
});
