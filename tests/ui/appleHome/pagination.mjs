import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  env, browseAct, router, back, renderView, view, browses, lastId, ref, row, card, plCard, page, failed,
  el, act, loadMore, withDrawnFocus, connect, REC
} from './fixture.mjs';

// ---------- See all, list pages and Load more ----------

test('See all opens the full shelf in the same order, and Back returns to Home', () => {
  const { rec, recent } = connect();
  page(recent, 'recent', Array.from({ length: 3 }, (_, n) => row(n)), { next_cursor: 'k2' });
  page(rec, 'recommendations', REC());
  assert.match(view(), /aria-label="See all recently played">See all/);
  env.take();
  act('appleSeeAll', 'See all Top picks for you');
  assert.equal(router.route.name, 'appleList');
  assert.deepEqual(browses(), [{ view: 'recommendations', detail: ref('shelf', 'g1'), refresh: false }], 'the shelf is read by its typed reference');
  assert.match(view(), /<div class="eyebrow">Apple Music<\/div><h1>Top picks for you<\/h1>/);
  page(lastId('recommendations'), 'recommendations', [card('a1'), plCard('p1'), row(1), card('a2'), card('a3'), card('a4'), card('a5'), card('a6')], { detail: ref('shelf', 'g1') });
  const html = view();
  assert.match(html, /<div class="shelf agrid" data-cols="6">/);
  assert.deepEqual([...html.matchAll(/aria-label="(?:Open|Play) ([^"]+)"/g)].map(m => m[1]).filter((x, i, a) => a.indexOf(x) === i), ['Album a1', 'Playlist p1', 'Song 1', 'Album a2', 'Album a3', 'Album a4', 'Album a5', 'Album a6']);
  back();
  assert.equal(router.route.name, 'home');
  // Recently played reuses the Home feed: no new request, and its cursor gives Load more.
  env.take();
  act('appleSeeAll', 'See all recently played');
  assert.deepEqual(browses(), []);
  assert.match(view(), /<div class="meta">3 songs shown<\/div>/);
  assert.match(view(), /data-act="appleLoadMore"[^>]*data-fk="lm">Load more<\/button>/);
});

test('Load more asks once, adds only new rows, says how many and moves focus to the first one', () => {
  const { recent } = connect();
  page(recent, 'recent', [row(1), row(2)], { next_cursor: 'k2' });
  act('appleSeeAll', 'See all recently played');
  env.take();
  const ai = /data-act="appleLoadMore" data-ai="(a\d+)"/.exec(view())[1];
  browseAct('appleLoadMore', el(ai));
  assert.deepEqual(browses(), [{ view: 'recent', cursor: 'k2', refresh: false }]);
  assert.match(view(), /aria-disabled="true" aria-busy="true">Loading more…<\/button>/, 'the button stays focusable while it waits');
  browseAct('appleLoadMore', el(/data-act="appleLoadMore" data-ai="(a\d+)"/.exec(view())[1]));
  assert.equal(browses().length, 1, 'no double request');
  // Focus moves to the first new row once it is drawn.
  const focused = withDrawnFocus(() => page(lastId('recent'), 'recent', [row(2), row(3), row(2)], { collection: { provider: 'appleMusic', key: 'k' + recent, revision: 0 } }));
  assert.deepEqual(focused, [['tr', 'i2']]);
  assert.equal(env.el('#announce').textContent, '1 item added');
  const html = view();
  assert.equal((html.match(/data-act="applePlayRow"/g) || []).length, 3, 'a repeated recording is not added twice');
  assert.doesNotMatch(html, /appleLoadMore/, 'no further page was verified');
});

test('Load more on a card grid focuses the first new card through its drawn control, to the end of the cursor', () => {
  const { recent } = connect();
  const col = { collection: { provider: 'appleMusic', key: 'k' + recent, revision: 0 } };
  page(recent, 'recent', [card('ga1', 'Grid one'), row(31)], { next_cursor: 'k2' });
  act('appleSeeAll', 'See all recently played');
  assert.match(view(), /<div class="shelf agrid" data-cols="6">/, 'a list with cards is a grid');
  assert.doesNotMatch(view(), /data-fk="i\d+"[ >]/, 'no grid card control has the bare item key');
  // A playlist card first: focus goes to its open button, the first control drawn for that item.
  loadMore();
  let focused = withDrawnFocus(() => page(lastId('recent'), 'recent', [plCard('gp2', 'Grid two'), row(32)], { ...col, next_cursor: 'k3' }));
  assert.deepEqual(focused, [['button', 'i2:o']]);
  assert.equal(env.el('#announce').textContent, '2 items added');
  // The last page ends the cursor and Load more goes away; its first new item is a song that can't play, which has no
  // working control, so the card itself takes focus. Focus never falls to the page.
  loadMore();
  focused = withDrawnFocus(() => page(lastId('recent'), 'recent', [row(33, { availability: 'unavailable' }), card('ga4', 'Grid four')], col));
  assert.deepEqual(focused, [['div', 'i4']]);
  const html = view();
  assert.doesNotMatch(html, /appleLoadMore/, 'the cursor ended');
  assert.match(html, /<div class="card acard off" tabindex="-1" role="group" aria-label="Song 33" data-fk="i4">/);
  assert.match(html, /<button class="open" data-act="appleOpen" data-ai="a\d+" data-fk="i5:o" aria-label="Open Grid four">/);
});

test('a Load more page that adds nothing moves focus to the last item, not the page body', () => {
  const { recent } = connect();
  const col = { collection: { provider: 'appleMusic', key: 'k' + recent, revision: 0 } };
  page(recent, 'recent', [card('gb1', 'Only one'), row(41)], { next_cursor: 'k2' });
  act('appleSeeAll', 'See all recently played');
  loadMore();
  const focused = withDrawnFocus(() => page(lastId('recent'), 'recent', [card('gb1', 'Only one')], { ...col, next_cursor: 'k3' }));
  assert.equal(env.el('#announce').textContent, 'No more items');
  assert.doesNotMatch(view(), /appleLoadMore/);
  assert.deepEqual(focused, [['button', 'i1:o']], 'the last card, where the button was');
});

test('a failed Load more keeps the rows and leaves focus on Retry', () => {
  const { recent } = connect();
  page(recent, 'recent', [row(1)], { next_cursor: 'k2' });
  act('appleSeeAll', 'See all recently played');
  browseAct('appleLoadMore', el(/data-act="appleLoadMore" data-ai="(a\d+)"/.exec(view())[1]));
  failed(lastId('recent'), 'recent', 'busy');
  const html = view();
  assert.match(html, /aria-label="Play Song 1"/);
  assert.match(html, /<div class="amore"><p role="status">Couldn&#39;t load Recently played\.<\/p><button class="btn ghost" data-act="browseRetry" data-ai="a\d+" data-fk="lm">Retry<\/button><\/div>/, 'Retry takes the Load more focus key');
  env.take();
  browseAct('browseRetry', el(/data-act="browseRetry" data-ai="(a\d+)"/.exec(html)[1]));
  assert.deepEqual(browses(), [{ view: 'recent', cursor: 'k2', refresh: false }]);
});

test('a redraw puts focus back on the same control', () => {
  const { recent } = connect();
  page(recent, 'recent', [row(1)], { next_cursor: 'k2' });
  act('appleSeeAll', 'See all recently played');
  const v = env.el('#view'), active = { dataset: { fk: 'lm' } }, focused = [];
  document.activeElement = active;
  v.contains = a => a === active;
  v.querySelector = sel => ({ focus: () => focused.push(sel) });
  try { renderView({ keepFocus: true }); } finally { document.activeElement = null; delete v.contains; delete v.querySelector; }
  assert.deepEqual(focused, ['[data-fk="lm"]']);
});

test('a redraw tries the data-fk key first and falls back to the artist page focus key', () => {
  const { recent } = connect();
  page(recent, 'recent', [row(1)], { next_cursor: 'k2' });
  act('appleSeeAll', 'See all recently played');
  const v = env.el('#view');
  const control = attrs => ({ dataset: { ...(attrs['data-fk'] ? { fk: attrs['data-fk'] } : {}) }, tagName: 'BUTTON', getAttribute: a => a in attrs ? attrs[a] : null });
  const run = (active, found) => {
    const asked = [], focused = [];
    document.activeElement = active;
    v.contains = a => a === active;
    v.querySelector = sel => { asked.push(sel); return found(sel) ? { focus: () => focused.push(sel) } : null; };
    try { renderView({ keepFocus: true }); } finally { document.activeElement = null; delete v.contains; delete v.querySelector; }
    return { asked, focused };
  };
  // Both keys would match: the data-fk key wins and focus moves once.
  let r = run(control({ 'data-fk': 'lm', 'data-act': 'appleLoadMore' }), () => true);
  assert.deepEqual(r.focused, ['[data-fk="lm"]']);
  // A control with no data-fk key comes back through focus.js.
  r = run(control({ 'data-act': 'someAction', 'aria-label': 'Some control' }), sel => sel.startsWith('button['));
  assert.deepEqual(r.focused, ['button[data-act="someAction"][aria-label="Some control"]']);
  // A data-fk key that is gone also falls back.
  r = run(control({ 'data-fk': 'gone', 'data-act': 'other' }), sel => sel.startsWith('button['));
  assert.deepEqual(r.focused, ['button[data-act="other"]']);
});
