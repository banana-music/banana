import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  env, Lib, loadLibrary, DEMO, browse, AB, browseAct, router, setRoute, renderPlaylists,
  applyPlaylistMenuChoice, read, view, browses, lastId, ALL, GEN, advanceGeneration, status, bstate,
  ref, songRow, card, page, failed, el, withDrawnFocus, connectApple, openLibrary, sideHtml,
  appleRowIds, sideTitles, NATE, appleOnly
} from './fixture.mjs';

/* Runs f with every timer caught; fire() runs the one quiet sidebar retry it left, if any. */
function catchTimers(f) {
 const timers = new Map(), real = [globalThis.setTimeout, globalThis.clearTimeout];
 globalThis.setTimeout = (fn, ms) => { const t = { unref() {} }; timers.set(t, [fn, ms]); return t; };
 globalThis.clearTimeout = t => { if (!timers.delete(t)) real[1](t); };
 try { f(); } finally { [globalThis.setTimeout, globalThis.clearTimeout] = real; }
 return [...timers.values()].filter(t => t[1] === browse.SIDEBAR_RETRY_MS).map(t => t[0]);
}
const LISTS = (from, n = 3) => Array.from({ length: n }, (_, i) => card('playlist', 'g' + (from + i), 'List ' + (from + i), null, { ns: 'library' }));
/* An account whose first page (g0 to g2) is loaded and whose second page is on its way. */
function firstOfTwo() {
 connectApple();
 loadLibrary({ ...DEMO, playlists: [] });
 for (const p of [...Lib.playlists.keys()]) Lib.playlists.delete(p);
 page(lastId('libraryPlaylists'), 'libraryPlaylists', LISTS(0), { next_cursor: 'c2' });
 env.take();
 return lastId('libraryPlaylists');
}
const IDS = (...n) => n.map(i => 'apple:library.playlist.g' + i);

test('Apple rows: a followed page that fails keeps the rows, says some are missing and recovers by the quiet retry and by Retry', () => {
 const second = firstOfTwo();
 const [quiet, ...rest] = catchTimers(() => failed(second, 'libraryPlaylists', 'busy'));
 assert.ok(quiet, 'a quiet retry is scheduled');
 assert.equal(rest.length, 0);
 let html = sideHtml();
 assert.match(html, /didn&#39;t sync<\/span><\/div><p>Some of your Apple Music playlists couldn&#39;t load\. Banana retries in a minute\.<\/p>.*data-act="appleSidebarRetry"/);
 assert.deepEqual(appleRowIds(html), IDS(0, 1, 2), 'the loaded rows stay');
 // The quiet retry asks for the missing page only; failing again offers Retry again.
 quiet();
 assert.deepEqual(browses(), [{ view: 'libraryPlaylists', cursor: 'c2', refresh: false }]);
 assert.doesNotMatch(sideHtml(), /plsync/, 'no failure while it is asked again');
 catchTimers(() => failed(lastId('libraryPlaylists'), 'libraryPlaylists', 'offline'));
 assert.match(sideHtml(), /<p>You&#39;re offline\. Some of your Apple Music playlists couldn&#39;t load\. Banana retries in a minute\.<\/p>/);
 // Retry in the sidebar, with the same list open in Library: the page arrives without moving focus or speaking.
 openLibrary('playlists', 'apple');
 env.take(); env.el('#announce').textContent = 'quiet';
 browseAct('appleSidebarRetry', {});
 assert.deepEqual(browses(), [{ view: 'libraryPlaylists', cursor: 'c2', refresh: false }]);
 const focused = withDrawnFocus(() => page(lastId('libraryPlaylists'), 'libraryPlaylists', LISTS(3), { more: true }));
 assert.deepEqual(focused, []);
 assert.equal(env.el('#announce').textContent, 'quiet');
 html = sideHtml();
 assert.deepEqual(appleRowIds(html), IDS(0, 1, 2, 3, 4, 5));
 assert.doesNotMatch(html, /plsync/);
 assert.equal(AB.sideRetry, 0);
 // An expired sign in on a further page is not retried.
 assert.deepEqual(catchTimers(() => failed(firstOfTwo(), 'libraryPlaylists', 'expired')), []);
 assert.match(sideHtml(), /<p>Sign in again to load the rest of your Apple Music playlists\.<\/p>/);
 assert.doesNotMatch(sideHtml(), /appleSidebarRetry|retries in a minute/);
 // A page the bridge refuses to send at all is a failed page too.
 connectApple();
 const real = window.banana.appleBrowse, first = lastId('libraryPlaylists');
 window.banana.appleBrowse = () => null;
 try { assert.equal(catchTimers(() => page(first, 'libraryPlaylists', LISTS(0), { next_cursor: 'c2' })).length, 1); } finally { window.banana.appleBrowse = real; }
 assert.match(sideHtml(), /Some of your Apple Music playlists couldn&#39;t load\. Banana retries in a minute/);
});

test('Apple rows: quiet retries stay bounded when the first page loads and the next one always fails', () => {
 let timers = catchTimers(() => failed(firstOfTwo(), 'libraryPlaylists', 'stale'));
 let rounds = 0;
 while (timers.length && rounds < 10) {
  rounds++;
  const fire = timers[0];
  timers = catchTimers(() => {
   fire();
   page(lastId('libraryPlaylists'), 'libraryPlaylists', LISTS(0), { next_cursor: 'c2' });
   failed(lastId('libraryPlaylists'), 'libraryPlaylists', 'stale');
  });
 }
 assert.equal(rounds, browse.SIDEBAR_RETRIES);
 assert.match(sideHtml(), /Some of your Apple Music playlists couldn&#39;t load\.<\/p>/, 'no retry is promised any more, Retry stays');
 assert.match(sideHtml(), /appleSidebarRetry/);
});

/* A clock the test moves by hand, and a host that answers like the desktop worker: a next page asked for within 250 ms of the
   last stored page is refused as busy and keeps its cursor. fails(offset) makes that page fail for real. */
function withWorker(total, fails, f) {
 const real = [globalThis.setTimeout, globalThis.clearTimeout, window.banana.appleBrowse];
 let now = 0, n = 0, stored = -Infinity, busy = 0, sends = 0;
 const timers = new Map();
 globalThis.setTimeout = (fn, ms = 0) => { const t = { unref() {}, n: ++n }; timers.set(t, [now + ms, fn]); return t; };
 globalThis.clearTimeout = t => { timers.delete(t); };
 const advance = ms => {
  const end = now + ms;
  for (;;) {
   const due = [...timers].filter(([, [at]]) => at <= end).sort((a, b) => a[1][0] - b[1][0] || a[0].n - b[0].n)[0];
   if (!due) break;
   timers.delete(due[0]); now = due[1][0]; due[1][1]();
  }
  now = end;
 };
 const serve = (id, p) => {
  sends++;
  const at = p.cursor ? Number(p.cursor.slice(1)) : 0;
  if (p.cursor && now - stored < 250) { busy++; setTimeout(() => failed(id, p.view, 'busy'), 0); return; }
  setTimeout(() => {
   if (fails(at)) { failed(id, p.view, 'timeout'); return; }
   stored = now;
   page(id, p.view, LISTS(at, Math.min(25, total - at)), { hold: true, more: at > 0, ...(at + 25 < total ? { next_cursor: 'w' + (at + 25) } : {}) });
  }, 40);
 };
 try {
  window.banana.appleBrowse = p => { const id = real[2](p); if (p.view === 'libraryPlaylists') serve(id, p); return id; };
  connectApple();
  loadLibrary({ ...DEMO, playlists: [] });
  for (const p of [...Lib.playlists.keys()]) Lib.playlists.delete(p);
  f({ advance, get busy() { return busy; }, get sends() { return sends; } });
 } finally {
  status('signedOut');
  [globalThis.setTimeout, globalThis.clearTimeout, window.banana.appleBrowse] = real;
 }
}

test('Apple rows: eight pages load on their own past the host\'s Load more cooldown, without one refusal', () => {
 const cooldown = /load_more_cooldown: Duration::from_millis\((\d+)\)/.exec(read('crates/banana-desktop/src/apple/worker.rs'));
 assert.ok(browse.BROWSE_FOLLOW_MS >= Number(cooldown[1]) + 50, 'the wait stays clear of the worker\'s real cooldown');
 withWorker(260, () => false, w => {
  w.advance(40);
  assert.equal(appleRowIds(sideHtml()).length, 25);
  // While the next page waits, the list counts as loading more: a click on Load more sends nothing early.
  assert.equal(browse.colOf('libraryPlaylists').more, 'loading');
  assert.equal(browse.request(browse.colOf('libraryPlaylists'), 'more'), false);
  w.advance(5000);
  assert.equal(appleRowIds(sideHtml()).length, browse.SIDEBAR_MAX_PAGES * 25);
  assert.equal(w.busy, 0, 'no routine refusal');
  assert.equal(w.sends, browse.SIDEBAR_MAX_PAGES, 'one request a page, up to the bound');
  assert.doesNotMatch(sideHtml(), /plsync/);
  w.advance(10 * browse.SIDEBAR_RETRY_MS);
  assert.equal(w.sends, browse.SIDEBAR_MAX_PAGES, 'and nothing after it');
 });
});

test('Apple rows: new rows give the quiet retries back, a page that always fails uses them up', () => {
 // Every next page fails once before it loads: more failures than the budget, but each is followed by progress.
 const once = new Set();
 withWorker(200, at => at > 0 && !once.has(at) && !!once.add(at), w => {
  w.advance(9 * browse.SIDEBAR_RETRY_MS);
  assert.equal(once.size, 7);
  assert.equal(appleRowIds(sideHtml()).length, browse.SIDEBAR_MAX_PAGES * 25);
  assert.doesNotMatch(sideHtml(), /plsync/);
 });
 // Page three never loads: the first request and three retries, then only Retry asks again.
 let tries = 0;
 withWorker(200, at => at === 50 && !!++tries, w => {
  w.advance(20 * browse.SIDEBAR_RETRY_MS);
  assert.equal(tries, 1 + browse.SIDEBAR_RETRIES);
  assert.equal(appleRowIds(sideHtml()).length, 50);
  assert.match(sideHtml(), /Some of your Apple Music playlists couldn&#39;t load\.<\/p>.*appleSidebarRetry/);
 });
});

test('a next page waiting for the cooldown is dropped with its account, its read or a refresh', () => {
 withWorker(200, () => false, w => {
  w.advance(40);
  const sends = w.sends;
  bstate(GEN, { ...ALL, libraryPlaylists: false });
  w.advance(5000);
  assert.equal(w.sends, sends, 'the read was turned off');
  bstate(GEN, ALL);
  w.advance(40);
  browse.request(browse.colOf('libraryPlaylists'), 'refresh');
  w.advance(5000);
  assert.equal(w.sends, sends + 1 + browse.SIDEBAR_MAX_PAGES, 'a refresh starts over with one chain of pages');
  assert.equal(w.busy, 0);
  advanceGeneration(); bstate();
  w.advance(40);
  const before = w.sends;
  status('signedOut');
  w.advance(5000);
  assert.equal(w.sends, before, 'signed out');
 });
});

test('recovery of a dead playlist reference waits for the cooldown too', () => {
 withWorker(50, () => false, w => {
  w.advance(5000);
  assert.equal(appleRowIds(sideHtml()).length, 50);
  browseAct('appleSidebarOpen', { dataset: { id: IDS(30)[0] } });
  const target = ref('playlist', 'g30', 'library');
  failed(lastId('playlistTracks'), 'playlistTracks', 'notFound', { detail: target });
  env.take();
  w.advance(5000);
  assert.equal(w.busy, 0);
  assert.deepEqual(browses(), [{ view: 'libraryPlaylists', cursor: 'w25', refresh: false }, { view: 'playlistTracks', detail: target, refresh: false }], 'found on the second page and read again');
  assert.doesNotMatch(sideHtml(), /plsync/);
 });
});

test('Apple rows: a row kept after a failed refresh still opens its playlist; another account\'s never does', () => {
 catchTimers(() => failed(firstOfTwo(), 'libraryPlaylists', 'stale'));
 browseAct('appleSidebarRetry', {});
 assert.deepEqual(browses(), [{ view: 'libraryPlaylists', refresh: true }], 'a dead cursor reads the list again');
 catchTimers(() => failed(lastId('libraryPlaylists'), 'libraryPlaylists', 'busy'));
 assert.deepEqual(browse.colOf('libraryPlaylists').items, []);
 assert.deepEqual(appleRowIds(sideHtml()), IDS(0, 1, 2));
 env.take();
 browseAct('appleSidebarOpen', { dataset: { id: IDS(1)[0] } });
 assert.deepEqual(router.route.ref, ref('playlist', 'g1', 'library'));
 assert.equal(router.route.title, 'List 1');
 assert.deepEqual(browses(), [{ view: 'playlistTracks', detail: ref('playlist', 'g1', 'library'), refresh: false }]);
 assert.match(sideHtml(), /data-id="apple:library\.playlist\.g1"[^>]*aria-current="page"/);
 // Playing it counts too, although the list itself has not come back.
 page(lastId('playlistTracks'), 'playlistTracks', [songRow(921, { pos: 0, key: 'kept-1' })], { detail: ref('playlist', 'g1', 'library') });
 browseAct('appleListPlay', el(/data-act="appleListPlay" data-ai="(a\d+)"/.exec(view())[1]));
 assert.equal(appleRowIds(sideHtml())[0], IDS(1)[0]);
 // The next account generation: the same row id opens nothing, before and after its own list fails.
 setRoute({ name: 'home' });
 advanceGeneration();
 bstate();
 const before = router.route;
 browseAct('appleSidebarOpen', { dataset: { id: IDS(1)[0] } });
 catchTimers(() => failed(lastId('libraryPlaylists'), 'libraryPlaylists', 'busy'));
 browseAct('appleSidebarOpen', { dataset: { id: IDS(1)[0] } });
 assert.equal(router.route, before);
});

test('Apple rows: Retry still asks after a failed next page is followed by a failed refresh', () => {
 // A card from the list meets a dead reference after page two failed; recovery refreshes the list and that fails too.
 catchTimers(() => failed(firstOfTwo(), 'libraryPlaylists', 'timeout'));
 browseAct('appleSidebarOpen', { dataset: { id: IDS(0)[0] } });
 failed(lastId('playlistTracks'), 'playlistTracks', 'notFound', { detail: ref('playlist', 'g0', 'library') });
 assert.deepEqual(browses().slice(-1), [{ view: 'libraryPlaylists', refresh: true }], 'recovery refreshes the list');
 const [quiet] = catchTimers(() => failed(lastId('libraryPlaylists'), 'libraryPlaylists', 'offline'));
 assert.match(sideHtml(), /retries in a minute/);
 env.take();
 quiet();
 assert.deepEqual(browses(), [{ view: 'libraryPlaylists', refresh: false }], 'the promised retry is really sent');
 catchTimers(() => failed(lastId('libraryPlaylists'), 'libraryPlaylists', 'offline'));
 env.take();
 browseAct('appleSidebarRetry', {});
 assert.deepEqual(browses(), [{ view: 'libraryPlaylists', refresh: false }], 'and so is Retry');
});

test('Recently played keeps same-named Apple playlists apart, orders plays in the same millisecond and survives new references', () => {
 const twins = p => [card('playlist', p + '0', 'Mix', null, { ns: 'library' }), card('playlist', p + '1', 'Mix', null, { ns: 'library' }), card('playlist', p + '2', 'Other', null, { ns: 'library' })];
 const ids = (...k) => k.map(x => 'apple:library.playlist.' + x);
 const played = k => browse.noteApplePlayed(ref('playlist', k, 'library'));
 connectApple();
 loadLibrary({ ...DEMO, playlists: [] });
 for (const p of [...Lib.playlists.keys()]) Lib.playlists.delete(p);
 page(lastId('libraryPlaylists'), 'libraryPlaylists', twins('t'));
 const now = Date.now;
 Date.now = () => 1800000000000;
 try {
  played('t0'); played('t1');
  assert.deepEqual(appleRowIds(sideHtml()), ids('t1', 't0', 't2'), 'the second of two same-named playlists leads once it is played last');
  played('t2'); played('t0');
  assert.deepEqual(appleRowIds(sideHtml()), ids('t0', 't2', 't1'));
  // The host names every playlist anew when the list is read again; each keeps its own place.
  browse.request(browse.colOf('libraryPlaylists'), 'refresh');
  page(lastId('libraryPlaylists'), 'libraryPlaylists', twins('u'));
  assert.deepEqual(appleRowIds(sideHtml()), ids('u0', 'u2', 'u1'));
  played('u1');
  assert.deepEqual(appleRowIds(sideHtml()), ids('u1', 'u0', 'u2'));
  assert.equal(AB.played.size, 3, 'a play under the old reference is replaced, not kept beside the new one');
 } finally { Date.now = now; }
});

test('a quiet redraw keeps the keyboard on a group header', () => {
 appleOnly();
 Lib.playlists.set('spotify.pl.one', { id: 'spotify.pl.one', title: 'Spotify list', source: 'spotify', cover: ['orb', '#333333', '#444444', '#555555'], songIds: ['s1'] });
 applyPlaylistMenuChoice('group:service');
 const list = env.el('#pllist'), calls = [];
 assert.match(sideHtml(), /data-group="apple" data-fk="plg:apple" aria-expanded="true"/);
 assert.match(sideHtml(), /data-group="spotify" data-fk="plg:spotify"/);
 list.contains = () => true;
 list.querySelector = sel => (calls.push(sel), { focus: o => calls.push(o) });
 document.activeElement = { dataset: { fk: 'plg:apple' } };
 try {
  Lib.playlists.get('spotify.pl.one').title = 'Renamed';
  renderPlaylists();
  assert.deepEqual(calls, ['[data-fk="plg:apple"]', { preventScroll: true }]);
 } finally {
  delete list.contains; delete list.querySelector; document.activeElement = null;
  applyPlaylistMenuChoice('group:service');
  Lib.playlists.delete('spotify.pl.one');
 }
});

test('turning the playlists read off and on within one generation starts over: no old rows, play order or retry', () => {
 const second = firstOfTwo();
 browse.noteApplePlayed(ref('playlist', 'g2', 'library'));
 const [quiet] = catchTimers(() => failed(second, 'libraryPlaylists', 'busy'));
 // A playlist page waiting for this list settles instead of loading for good.
 browseAct('appleSidebarOpen', { dataset: { id: IDS(0)[0] } });
 failed(lastId('playlistTracks'), 'playlistTracks', 'notFound', { detail: ref('playlist', 'g0', 'library') });
 const late = lastId('libraryPlaylists');
 bstate(GEN, { ...ALL, libraryPlaylists: false });
 assert.equal(appleRowIds(sideHtml()).length, 0);
 assert.equal(browse.colOf('libraryPlaylists'), null);
 assert.equal(browse.colOf('playlistTracks', ref('playlist', 'g0', 'library')).state, 'failed');
 assert.deepEqual([AB.played.size, AB.sideLast.length, AB.sideRetry, AB.sideRetries], [0, 0, 0, 0]);
 env.take();
 quiet();
 page(late, 'libraryPlaylists', LISTS(0));
 assert.deepEqual(browses(), [], 'the old retry asks for nothing');
 assert.equal(appleRowIds(sideHtml()).length, 0);
 bstate(GEN, ALL);
 assert.deepEqual(browses().filter(b => b.view === 'libraryPlaylists'), [{ view: 'libraryPlaylists', refresh: false }]);
 page(lastId('libraryPlaylists'), 'libraryPlaylists', LISTS(0));
 assert.deepEqual(appleRowIds(sideHtml()), IDS(0, 1, 2), 'Apple\'s own order again');
});

test('failed covers of a full sidebar beside a full list page all stay marked, so the page settles', async () => {
 const { markArtBroken, artBroken, artArrived } = await import('../../../ui/js/ui/art.js');
 const urls = Array.from({ length: 2 * browse.MAX_LIST_ITEMS + 1 }, (_, i) => '/art/' + (i + 1).toString(16).padStart(32, '0') + '.png');
 for (const u of urls) assert.equal(markArtBroken(u), true);
 assert.ok(urls.every(artBroken), 'no mark pushes out another that is on screen');
 assert.ok(urls.every(u => !markArtBroken(u)), 'so a redraw finds nothing new to draw');
 urls.forEach(artArrived);
});

test('Apple rows go with sign-out, a new account or a disabled read, and come back only for the confirmed account', () => {
 appleOnly();
 browseAct('appleSidebarOpen', { dataset: { id: 'apple:library.playlist.n2' } });
 page(lastId('playlistTracks'), 'playlistTracks', [songRow(911, { pos: 0, key: 'o-1' })], { detail: ref('playlist', 'n2', 'library') });
 browseAct('appleListPlay', el(/data-act="appleListPlay" data-ai="(a\d+)"/.exec(view())[1]));
 assert.equal(browse.AB.played.size, 1);
 // Sign-out: every Apple row and its order go at once; a late page never brings them back.
 const late = lastId('libraryPlaylists');
 status('signedOut');
 assert.equal(appleRowIds(sideHtml()).length, 0);
 assert.doesNotMatch(sideHtml(), /plskel|plsync|Apple Music/);
 assert.equal(browse.AB.played.size, 0, 'the play order went with the account');
 page(late, 'libraryPlaylists', NATE());
 assert.equal(appleRowIds(sideHtml()).length, 0);
 // A new account generation: the old rows go and the new account's playlists are read.
 appleOnly();
 env.take();
 advanceGeneration();
 bstate();
 assert.equal(appleRowIds(sideHtml()).length, 0, 'old account rows are gone at once');
 assert.deepEqual(browses().filter(b => b.view === 'libraryPlaylists'), [{ view: 'libraryPlaylists', refresh: false }]);
 page(lastId('libraryPlaylists'), 'libraryPlaylists', [card('playlist', 'z1', 'New account list', null, { ns: 'library' })]);
 assert.deepEqual(sideTitles(sideHtml()), ['New account list']);
 // A browse state without the playlists read: no rows and nothing asked.
 env.take();
 advanceGeneration();
 bstate(GEN, { ...ALL, libraryPlaylists: false });
 assert.equal(appleRowIds(sideHtml()).length, 0);
 assert.deepEqual(browses().filter(b => b.view === 'libraryPlaylists'), []);
 assert.doesNotMatch(sideHtml(), /plskel/);
});
