import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  env, onBridge, Lib, AB, browseAct, router, backStack, routeValid, renderView, view, sentLog, browses,
  lastId, GEN, advanceGeneration, status, bstate, ref, track, row, card, shelf, page, el, act, connect,
  REC
} from './fixture.mjs';

// ---------- account lifecycle ----------

test('sign-out clears every Apple page at once and a late answer never shows', () => {
  const { rec, recent } = connect();
  page(recent, 'recent', [row(1)], { next_cursor: 'k2' });
  act('appleSeeAll', 'See all recently played');
  browseAct('appleLoadMore', el(/data-act="appleLoadMore" data-ai="(a\d+)"/.exec(view())[1]));
  const pendingMore = lastId('recent');
  const before = Lib.songs.size;
  status('signedOut');
  assert.equal(router.route.name, 'home', 'an Apple list returns to Home');
  assert.equal(backStack.some(e => e.route.name === 'appleList'), false, 'history forgets it');
  assert.equal(AB.cols.size, 0); assert.equal(AB.pending.size, 0);
  assert.ok(Lib.songs.size < before, 'rows the account gave are dropped');
  page(rec, 'recommendations', REC());
  page(pendingMore, 'recent', [row(5, { track: track(5, { title: 'Late private song' }) })]);
  renderView({ keepFocus: true });
  assert.doesNotMatch(view(), /Late private|Made for you|Top picks|class="src"/);
  assert.match(view(), /Connect Apple Music/);
  assert.equal(localStorage.getItem('banana.ui.v1') === null || !localStorage.getItem('banana.ui.v1').includes('Song 1'), true, 'nothing is saved');
});

test('a new account generation drops the old pages and refetches; an old page or a waiting Play never comes back', () => {
  const { rec, recent } = connect();
  page(rec, 'recommendations', [shelf('g1', 'Mix', [card('a1', 'Old album')])]);
  act('applePlay', 'Play Old album');
  const oldTracks = lastId('albumTracks');
  env.take(); sentLog.length = 0;
  advanceGeneration();
  bstate();
  assert.deepEqual(browses().map(b => b.view).sort(), ['libraryPlaylists', 'recent', 'recommendations'], 'the new account reads its own feeds and sidebar playlists');
  assert.doesNotMatch(view(), /Old album/);
  onBridge({ op: 'appleBrowsePage', payload: { id: oldTracks, provider: 'appleMusic', generation: GEN - 1, view: 'albumTracks', detail: ref('album', 'a1'), collection: { provider: 'appleMusic', key: 'x', revision: 0 }, items: [row(1)] } });
  onBridge({ op: 'appleBrowsePage', payload: { id: recent, provider: 'appleMusic', generation: GEN - 1, view: 'recent', collection: { provider: 'appleMusic', key: 'x', revision: 0 }, items: [row(4, { track: track(4, { title: 'Other account song' }) })] } });
  assert.deepEqual(env.take().filter(c => c[0] === 'playNow' || c[0] === 'startList'), [], 'the old Play never starts');
  assert.doesNotMatch(view(), /Other account song/);
  // A page stamped with another generation than the page holds is never drawn, even for a live request.
  onBridge({ op: 'appleBrowsePage', payload: { id: lastId('recent'), provider: 'appleMusic', generation: GEN + 5, view: 'recent', collection: { provider: 'appleMusic', key: 'x', revision: 0 }, items: [row(6, { track: track(6, { title: 'Future account' }) })] } });
  assert.doesNotMatch(view(), /Future account/);
  assert.equal(routeValid({ name: 'appleList', view: 'recent', gen: GEN - 1 }), false);
  assert.equal(routeValid({ name: 'appleList', view: 'recent', gen: GEN }), true);
});

test('a page for another view or detail than the one asked is refused', () => {
  const { recent } = connect();
  page(recent, 'librarySongs', [row(1, { track: track(1, { title: 'Wrong scope' }) })]);
  assert.doesNotMatch(view(), /Wrong scope/);
  assert.match(view(), /Couldn&#39;t load this shelf\./);
});
