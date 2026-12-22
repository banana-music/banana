import { test } from 'node:test';
import assert from 'node:assert/strict';
import { eachSong } from '../env.mjs';
import {
  env, words, browse, browseAct, browseRowPlay, renderView, viewLibrary, esc, W, view, browses, lastId,
  songRow, page, failed, el, tableOf, titlesOf, withDrawnFocus, connectApple, openLibrary
} from './fixture.mjs';

// ---------- Apple Music Library: songs ----------

test('Library Apple Music songs ask once, keep source order and duplicates, and leave uploads visible with Play disabled', () => {
 connectApple();
 openLibrary('songs', 'apple');
 assert.deepEqual(browses(), [{ view: 'librarySongs', refresh: false }], 'the chosen section is read once');
 const first = lastId('librarySongs');
 renderView({ keepFocus: true });
 let html = view();
 assert.deepEqual(browses().length, 1, 'a redraw never asks again');
 assert.match(html, /aria-busy="true"><div class="askrows"/);
 assert.equal(env.el('#announce').textContent, W.loading);
 html = view();
 assert.match(html, /<div class="titleline"><h1>Library<\/h1><div class="srctabs"[^]*?aria-pressed="true">Apple Music<\/button><\/div><\/div>/);
 assert.match(html, /<div class="pilltabs" role="group" aria-label="Apple Music library"><button class="pilltab" data-act="libSection" data-section="songs" data-fk="lib:sec:songs" aria-pressed="true">Songs<\/button><button class="pilltab" data-act="libSection" data-section="playlists" data-fk="lib:sec:playlists" aria-pressed="false">Playlists<\/button><\/div>/, 'only the confirmed reads are offered');
 assert.doesNotMatch(html, /data-section="albums"|data-section="artists"/, 'Albums and Artists stay hidden until the host flags them');
 // Source order with a repeated occurrence and an upload-only row in the middle.
 page(first, 'librarySongs', [
  songRow(1, { pos: 0, key: 'a1' }), songRow(2, { pos: 1, key: 'a2', availability: 'uploadOnly', identity: { libraryUpload: 'i.2' } }),
  songRow(1, { pos: 2, key: 'a3' }), songRow(3, { pos: 3, key: 'a4', ms: 180000 })
 ]);
 html = view();
 assert.deepEqual(titlesOf(html), ['Song 1', 'Song 2', 'Song 1', 'Song 3'], 'Apple order and the repeated song stay');
 assert.equal((html.match(/<table class="tt covers atable" aria-label="Apple Music Songs">/g) || []).length, 1);
 assert.match(html, /<div class="meta">4 songs loaded<\/div>/);
 assert.equal((tableOf(html).match(/data-act="like"/g) || []).length, 3, 'playable Apple catalog rows carry the shared Banana heart');
 assert.doesNotMatch(html, /data-act="playCtx"|data-act="shuffleCtx"/, 'no local Play all mixes into the Apple table');
 const body = tableOf(html);
 const rows = [...body.matchAll(/<tr [^>]*>.*?<\/tr>/g)].map(m => m[0]);
 assert.equal(rows.length, 4);
 assert.match(rows[0], /data-fk="i0"><td class="n"><span class="num">1<\/span>.*<button class="rowplay" data-act="applePlayRow"[^>]*aria-label="Play Song 1">/);
 assert.match(rows[0], /data-act="appleMore"[^>]*data-fk="i0:m"[^>]*aria-label="More options for Song 1"/);
 assert.match(rows[0], /<button class="heart " data-act="like" data-id="[^"]+" data-like-key="apple:c1" aria-pressed="false" aria-label="Like Song 1 in Banana and on Apple Music" data-library>/, 'a catalog Apple library row uses the shared Banana heart');
 assert.match(rows[1], /data-fk="i1" class="off">.*<button class="rowplay" data-act="applePlayRow"[^>]*aria-label="Play Song 2" disabled aria-describedby="arn1">.*<div class="ar note" id="arn1">This song can&#39;t play in Banana\.<\/div>/);
 assert.doesNotMatch(rows[1], /appleMore/, 'an upload has no queue menu');
 assert.doesNotMatch(rows[1], /data-act="like"/, 'an upload row has no local heart');
 assert.match(rows[2], /data-song="x\d+" data-ai="a\d+" data-fk="i2"><td class="n"><span class="num">3<\/span>.*aria-label="Play Song 1">/, 'the repeated Song 1 is a separate row with its own play control');
 assert.match(rows[2], /data-act="like" data-id="[^"]+" data-like-key="apple:c1"/, 'the repeated Song 1 gets its own heart for the shared catalog like');
 assert.match(rows[3], /data-act="like" data-id="[^"]+" data-like-key="apple:c3"/);
 // Playing the repeated occurrence starts at that occurrence, not at the first Song 1.
 env.take();
 const thirdAi = /data-ai="(a\d+)" data-fk="i2"/.exec(rows[2])[1];
 assert.equal(browseRowPlay({ dataset: { ai: thirdAi } }), true);
 let calls = eachSong(env.take());
 assert.deepEqual(calls.map(c => [c[0], c[1].track.identity.catalog]), [['startList', 'c1'], ['startList', 'c3']], 'only the rows after the picked occurrence follow it');
 // A keyboard Enter on the upload row does nothing.
 env.take();
 const uploadAi = /data-ai="(a\d+)" data-fk="i1"/.exec(rows[1])[1];
 browseRowPlay({ dataset: { ai: uploadAi } });
 assert.deepEqual(env.take(), [], 'an upload row never plays');
 // The row More menu adds that single song to the queue.
 env.take();
 browseAct('appleMore', el(/data-act="appleMore" data-ai="(a\d+)"[^>]*aria-label="More options for Song 3"/.exec(view())[1]));
 assert.equal(env.el('#menu')._onPick !== null, true);
 env.el('#menu')._onPick('queue');
 calls = env.take().filter(c => c[0] === 'addToEnd');
 assert.deepEqual(calls.map(c => c[1].track.title), ['Song 3']);
});

test('Library Apple Music first load quietly follows to 100, shows a known total, and keeps Load more beyond', () => {
 connectApple();
 openLibrary('songs', 'apple');
 const id = lastId('librarySongs');
 const real = globalThis.setTimeout;
 let waits = [];
 const capture = fn => {
  waits = [];
  globalThis.setTimeout = (f, ms, ...a) => {
   if (ms !== browse.BROWSE_FOLLOW_MS) return real(f, ms, ...a);
   const t = { unref() {} };
   waits.push([t, f]);
   return t;
  };
  try { return fn(); } finally { globalThis.setTimeout = real; }
 };
 const rows = (pageNo, n = 25) => Array.from({ length: n }, (_, i) => songRow(100 + pageNo * 25 + i, { pos: pageNo * 25 + i, key: 'af' + pageNo + '-' + i }));
 capture(() => page(id, 'librarySongs', rows(0), { next_cursor: 'n2', hold: true }));
 assert.equal(waits.length, 1, 'the first Library page schedules one quiet follow');
 for (let p = 1; p < 4; p++) {
  const [t, fire] = waits.shift();
  const entry = browse.colOf('librarySongs');
  assert.equal(entry.follow, t, 'the timer is the entry\'s pending follow');
  assert.equal(entry.more, 'idle', 'Load more stays usable while a quiet follow waits');
  capture(() => fire());
  assert.deepEqual(browses().slice(-1), [{ view: 'librarySongs', cursor: 'n' + (p + 1), refresh: false }]);
  capture(() => page(lastId('librarySongs'), 'librarySongs', rows(p), { more: true, next_cursor: p === 3 ? 'n5' : 'n' + (p + 2), hold: true }));
  if (p < 3) assert.equal(waits.length, 1, 'still under 100 so another page is followed');
  else assert.equal(waits.length, 0, '100 rows are enough: the next pages wait for Load more');
 }
 assert.equal(browse.colOf('librarySongs').items.length, 100);
 assert.match(view(), /<div class="meta">100\+ songs<\/div>/);
 assert.match(view(), /data-act="appleLoadMore"[^>]*>Load more<\/button>/);
 // The user can bring the rest after the first 100, one click at a time.
 browseAct('appleLoadMore', el(/data-act="appleLoadMore" data-ai="(a\d+)"/.exec(view())[1]));
 assert.deepEqual(browses().slice(-1), [{ view: 'librarySongs', cursor: 'n5', refresh: false }]);
 capture(() => page(lastId('librarySongs'), 'librarySongs', rows(4), { more: true, hold: true }));
 assert.equal(browse.colOf('librarySongs').items.length, 125);
 assert.equal(waits.length, 0, 'manual pages never start another automatic follow');
 assert.match(view(), /<div class="meta">125 songs loaded<\/div>/);
 assert.doesNotMatch(view(), /appleLoadMore/);
 // A real total from Apple wins over loaded wording.
 connectApple();
 openLibrary('songs', 'apple');
 capture(() => page(lastId('librarySongs'), 'librarySongs', rows(0, 3), { total: 1245, hold: true }));
 assert.match(view(), /<div class="meta">3 of 1,245 songs loaded<\/div>/, 'three loaded rows with no cursor say 3 of 1,245 loaded, never just the total');
});

test('Library Apple Music Load more appends without duplicates, asks with the verified cursor and focuses the first new row', () => {
 connectApple();
 openLibrary('songs', 'apple');
 const id = lastId('librarySongs');
 page(id, 'librarySongs', [songRow(1, { pos: 0, key: 'k1' }), songRow(2, { pos: 1, key: 'k2' })], { next_cursor: 'n2' });
 let html = view();
 assert.match(html, /<div class="amore"><button class="btn ghost" data-act="appleLoadMore" data-ai="a\d+" data-fk="lm">Load more<\/button><\/div>/);
 env.take();
 const moreAi = /data-act="appleLoadMore" data-ai="(a\d+)"/.exec(html)[1];
 browseAct('appleLoadMore', el(moreAi));
 assert.deepEqual(browses(), [{ view: 'librarySongs', cursor: 'n2', refresh: false }], 'Load more sends the host cursor, never an index');
 const second = lastId('librarySongs');
 env.el('#announce').textContent = 'other';
 // New page: one duplicate (k2) and three fresh rows. The first fresh row is item index 2.
 const focused = withDrawnFocus(() => {
  page(second, 'librarySongs', [songRow(2, { pos: 1, key: 'k2' }), songRow(3, { pos: 2, key: 'k3' }), songRow(4, { pos: 3, key: 'k4' }), songRow(5, { pos: 4, key: 'k5' })], { more: true });
 });
 assert.deepEqual(focused, [['tr', 'i2']], 'focus lands on the first row the new page added');
 assert.equal(env.el('#announce').textContent, '3 items added');
 html = view();
 assert.deepEqual(titlesOf(html), ['Song 1', 'Song 2', 'Song 3', 'Song 4', 'Song 5'], 'a repeated occurrence is dropped while order holds');
 // A final page with nothing new ends Load more instead of asking for the same page again.
 assert.doesNotMatch(html, /appleLoadMore/);
});

test('a failed or offline Apple library section keeps its heading and offers a scoped Retry; expired asks to reconnect', () => {
 connectApple();
 openLibrary('songs', 'apple');
 let id = lastId('librarySongs');
 failed(id, 'librarySongs', 'offline');
 env.el('#announce').textContent = 'other';
 let html = view();
 assert.match(html, /<h1>Library<\/h1>/);
 assert.match(html, /<div class="amsg"><p role="status">You&#39;re offline\. Apple Music playback needs a connection\.<\/p><button class="btn ghost" data-act="browseRetry" data-ai="a\d+" data-fk="retry:librarySongs">Retry<\/button><\/div>/);
 env.take();
 browseAct('browseRetry', el(/data-act="browseRetry" data-ai="(a\d+)"/.exec(view())[1]));
 assert.deepEqual(browses(), [{ view: 'librarySongs', refresh: false }], 'Retry reads just this section again');
 assert.equal(env.el('#announce').textContent, W.loading, 'the retry announces loading once');
 id = lastId('librarySongs');
 failed(id, 'librarySongs', 'expired');
 html = view();
 assert.match(html, /<div class="amsg"><p role="status">Reconnect Apple Music in Settings\.<\/p><button class="btn ghost" data-act="appleSettings" data-fk="set">Open Settings<\/button><\/div>/);
 assert.doesNotMatch(html, /browseRetry/, 'an expired sign in goes to Settings, not a Retry loop');
 // Local Library stays usable whatever the Apple section does.
 assert.match(viewLibrary({ name: 'library', source: 'pc' }), /data-ctx="library"/);
});

test('a failed Apple library section says why for a busy, slow or unreadable answer, and stays plain otherwise', () => {
 for (const code of ['busy', 'timeout', 'malformed', 'unavailable']) {
  connectApple();
  openLibrary('songs', 'apple');
  failed(lastId('librarySongs'), 'librarySongs', code);
  const m = /<div class="amsg"><p role="status">([^<]*)<\/p><button class="btn ghost" data-act="browseRetry"/.exec(view());
  assert.ok(m, code + ' keeps its scoped Retry');
  assert.match(m[1], /^Couldn&#39;t load /, code);
  const why = words.browseWhy(code);
  if (code === 'busy' || code === 'timeout' || code === 'malformed') {
   assert.ok(why, code + ' has a reason');
   assert.ok(m[1].endsWith(' ' + esc(why)), code + ': ' + m[1]);
  } else {
   assert.equal(why, '', code + ' adds nothing');
   assert.doesNotMatch(m[1], /busy|in time|couldn&#39;t read/, code);
  }
 }
 assert.equal(words.browseWhy('__proto__'), '', 'only its own codes');
 // The page waits longer than the host may spend on one read: queued behind two others, Apple's 10 s limit and one retry.
 assert.ok(browse.BROWSE_TIMEOUT_MS >= 35000);
});
