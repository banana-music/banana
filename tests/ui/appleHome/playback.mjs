import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  env, A, QUEUE_CAP, Lib, browse, AB, browseAct, browseRowPlay, router, back, renderView, view, browses,
  lastId, ref, track, row, card, plCard, shelf, page, el, act, loadMore, connect
} from './fixture.mjs';

// ---------- card and row actions ----------

test('cards: albums open their page, Play reads the tracks then queues only playable songs, songs play directly', () => {
  const { rec, recent } = connect();
  page(recent, 'recent', [row(1), row(7, { availability: 'uploadOnly', track: track(7, { identity: { libraryUpload: 'i.7' } }) })]);
  page(rec, 'recommendations', [shelf('g1', 'Mix', [card('a1', 'First album')])]);
  let html = view();
  // A song card has one Play control and a More menu.
  assert.match(html, /<button class="open" data-act="applePlay" data-ai="a\d+" data-fk="rp:sc:c1:o" aria-label="Play Song 1"><span class="art[^"]*">[^]*?<\/span><span class="hoverplay" aria-hidden="true">/);
  assert.match(html, /aria-label="More options for Song 1"/);
  // An upload keeps its card, with Play turned off and the reason beside it.
  assert.match(html, /<div class="card acard off" tabindex="-1" role="group" aria-label="Song 7" data-fk="rp:[^"]+"><span class="open">[^]*?<button class="hoverplay" disabled aria-label="Play Song 7" aria-describedby="(acn\d+)">[^]*?<span class="s note" id="\1">Can&#39;t play in Banana<\/span>/);
  assert.doesNotMatch(html, /data-act="applePlay"[^>]*aria-label="Play Song 7"/, 'no fake Play for an upload');
  // Album card: open, a separate Play and More.
  assert.match(html, /data-act="appleOpen"[^>]*aria-label="Open First album"/);
  assert.match(html, /data-act="applePlay"[^>]*aria-label="Play First album"/);
  env.take();
  act('applePlay', 'Play Song 1');
  const only = list => list.filter(c => ['playNow', 'playNext', 'addToEnd', 'appleBrowse'].includes(c[0]));
  let calls = only(env.take());
  assert.deepEqual(calls.map(c => c[0]), ['playNow']);
  assert.deepEqual(calls[0][1].track.identity, { catalog: 'c1' });
  act('applePlay', 'Play First album');
  assert.deepEqual(only(env.take()), [['appleBrowse', { view: 'albumTracks', detail: ref('album', 'a1'), refresh: false }]]);
  assert.equal(router.route.name, 'home', 'Play does not leave the page');
  page(lastId('albumTracks'), 'albumTracks', [row(11), row(12, { availability: 'unavailable' }), row(13)], { detail: ref('album', 'a1') });
  calls = only(env.take());
  assert.deepEqual(calls.map(c => [c[0], c[1].track.identity.catalog]), [['playNow', 'c11'], ['playNext', 'c13']], 'unavailable rows are never sent');
  // Add to queue from the More menu, with the page already loaded: no second read.
  act('appleMore', 'More options for First album');
  env.el('#menu')._onPick('queue');
  calls = only(env.take());
  assert.deepEqual(calls.map(c => [c[0], c[1].track.identity.catalog]), [['addToEnd', 'c11'], ['addToEnd', 'c13']], 'Add to queue appends in collection order (addToEnd is sent first to last)');
  // Open goes to the album page and reuses the loaded tracks.
  act('appleOpen', 'Open First album');
  assert.equal(router.route.name, 'appleList');
  assert.deepEqual(env.take().filter(c => c[0] === 'appleBrowse'), []);
  html = view();
  // An Apple album opens on the shared detail header: cover, kind, title, supplied byline, known chips and the provider.
  assert.match(html, /^<div class="colhead"><span class="art cover">[^]*?<\/span><div class="info"><div class="kind">Album<\/div><h1>First album<\/h1><div class="madeby">Curator a1<\/div><div class="chips"><span class="chip">3 songs shown<\/span><span class="chip">Apple Music<\/span><\/div><div class="colacts">/);
  assert.match(html, /<button class="btn primary" data-act="appleListPlay"/);
  assert.doesNotMatch(html, /class="albfoot"/, 'no footer totals while the wire cannot prove completion');
  assert.match(html, /<tr tabindex="0" data-song="[^"]+" data-ai="a\d+" data-fk="i1" class="off">[^]*?<button class="rowplay" data-act="applePlayRow" data-ai="a\d+" aria-label="Play Song 12" disabled aria-describedby="arn1">[^]*?<div class="ar note" id="arn1">This song can&#39;t play in Banana\.<\/div>/);
  back();
});

test('Apple song cards carry the shared Banana heart, uploads and album cards have none, and likes persist locally', async () => {
  const { rec, recent } = connect();
  page(recent, 'recent', []);
  page(rec, 'recommendations', [shelf('g1', 'Mix', [row(2), row(8, { availability: 'uploadOnly', track: track(8, { identity: { libraryUpload: 'i.8' } }) }), card('a1', 'First album')])]);
  let html = view();
  assert.match(html, /<button class="open" data-act="applePlay"[^>]*aria-label="Play Song 2">[^]*?<\/button><button class="heart cardheart" data-act="like" data-id="[^"]+" data-like-key="apple:c2" aria-pressed="false" aria-label="Like Song 2 in Banana and on Apple Music">[^]*?<\/button><button class="cardmore" data-act="appleMore"[^>]*aria-label="More options for Song 2">/, 'a catalog Apple song card has the shared heart beside More');
  assert.equal((html.match(/class="heart cardheart"/g) || []).length, 1, 'only the playable catalog song card has a heart');
  assert.doesNotMatch(html, /data-like-key="apple:c8"/, 'an Apple upload card has no heart');
  const { toggleLike } = await import('../../../ui/js/actions.js');
  const { store, flushSave } = await import('../../../ui/js/state.js');
  const id = [...Lib.songs.values()].find(s => s.apple && s.identity && s.identity.catalog === 'c2').id;
  delete store.appleLikes.c2;
  try {
    toggleLike(id);
    flushSave();
    assert.equal(store.appleLikes.c2.title, 'Song 2', 'the Apple catalog like is stored locally');
    assert.equal(JSON.parse(localStorage.getItem('banana.ui.v1')).appleLikes.c2.title, 'Song 2', 'and saved on this PC');
    renderView({ keepFocus: true });
    html = view();
    assert.match(html, /<button class="heart cardheart" data-act="like" data-id="[^"]+" data-like-key="apple:c2" aria-pressed="true" aria-label="Unlike Song 2 in Banana( and on Apple Music)?">/);
    toggleLike(id);
    renderView({ keepFocus: true });
    assert.match(view(), /data-like-key="apple:c2" aria-pressed="false" aria-label="Like Song 2 in Banana and on Apple Music"/);
    assert.equal('c2' in store.appleLikes, false);
  } finally {
    delete store.appleLikes.c2;
    flushSave();
  }
});

test('a row plays from its own occurrence, so a repeated song starts at the row that was picked', () => {
  const { rec } = connect();
  page(rec, 'recommendations', [shelf('g1', 'Mix', [plCard('p9', 'Repeat list')])]);
  act('appleOpen', 'Open Repeat list');
  assert.deepEqual(browses().slice(-1), [{ view: 'playlistTracks', detail: ref('playlist', 'p9', 'library'), refresh: false }]);
  page(lastId('playlistTracks'), 'playlistTracks', [row(1, { position: 0 }), row(2, { position: 1 }), row(1, { occurrenceKey: 'w1-1-9', position: 2 }), row(3, { position: 3 })], { detail: ref('playlist', 'p9', 'library'), next_cursor: 'k5' });
  const html = view();
  assert.match(html, />Play<\/button>/, 'the action is labelled Play; the chips carry the loaded-only limit');
  assert.match(html, /<span class="chip">4 songs shown<\/span>/, 'a partial list still says how many songs are loaded');
  assert.match(html, /<div class="kind">Playlist<\/div><h1>Repeat list<\/h1><div class="madeby">Made for you<\/div><div class="chips"><span class="chip">4 songs shown<\/span><span class="chip">Apple Music<\/span><\/div>/, 'a partial collection shows only the loaded count, never a made-up total or duration');
  assert.doesNotMatch(html, /class="albfoot"/, 'no complete-collection footer while another page exists');
  env.take();
  const third = [...html.matchAll(/<tr tabindex="0" data-song="[^"]+" data-ai="(a\d+)"/g)][2][1];
  browseRowPlay({ dataset: { ai: third } });
  const calls = env.take();
  assert.deepEqual(calls.map(c => [c[0], c[1].track.identity.catalog]), [['playNow', 'c1'], ['playNext', 'c3']], 'starts at the third row, not the first Song 1');
  back();
});

test('a partial or long list names how many songs really go to the queue', async () => {
  const { rec } = connect();
  const pref = ref('playlist', 'p70', 'library');
  page(rec, 'recommendations', [shelf('g1', 'Mix', [plCard('p70', 'Long list')])]);
  act('appleOpen', 'Open Long list');
  const first = lastId('playlistTracks');
  const col = { detail: pref, collection: { provider: 'appleMusic', key: 'k' + first, revision: 0 } };
  const rows = from => Array.from({ length: 25 }, (_, n) => row(500 + from + n, { position: from + n }));
  page(first, 'playlistTracks', rows(0), { ...col, next_cursor: 'k2' });
  loadMore(); page(lastId('playlistTracks'), 'playlistTracks', rows(25), { ...col, next_cursor: 'k3' });
  loadMore(); page(lastId('playlistTracks'), 'playlistTracks', rows(50), { ...col, next_cursor: 'k4' });
  assert.match(view(), /<span class="chip">75 songs shown<\/span><span class="chip">Apple Music<\/span>/);
  const titles = [];
  const real = A.playList;
  A.playList = (ids, at, src, ...rest) => { titles.push(src.title); return real.call(A, ids, at, src, ...rest); };
  try {
    env.take();
    browseAct('appleListPlay', el(/data-act="appleListPlay" data-ai="(a\d+)"/.exec(view())[1]));
    const queueOp = c => c[0] === 'playNow' || c[0] === 'playNext' || c[0] === 'playNextRun';
    const firstBatch = env.take().filter(queueOp);
    assert.equal(firstBatch.length, QUEUE_CAP + 1, 'the pick and the first batch of QUEUE_CAP more are sent at once');
    const deadline = Date.now() + 4000;
    while (env.calls.filter(queueOp).length < 75 - firstBatch.length) {
      assert.ok(Date.now() < deadline, 'the rest of the long list arrives in the next paced batch');
      await new Promise(resolve => setTimeout(resolve, 20));
    }
    const sent = firstBatch.concat(env.take().filter(queueOp));
    assert.equal(sent.length, 75, 'every loaded song reaches the queue, not just the first 61');
    const visible = Array.from({ length: 75 }, (_, n) => 'c' + (500 + n));
    assert.equal(sent[0][1].track.identity.catalog, visible[0], 'the first row plays now');
    assert.ok(sent.slice(1).every(([op]) => op === 'playNextRun'), 'the rest of a long list is one run');
    assert.deepEqual(sent.slice(1).map(([, p]) => p.track.identity.catalog), visible.slice(1), 'the rest follow in visible order across batches, nearest first');
    assert.deepEqual(sent.slice(1).map(([, p]) => p.join), sent.slice(1).map((_, n) => n > 0), 'only the first song of the run starts it, later batches join behind it');
    // A row near the end sends only the rows after it.
    const rowsAi = [...view().matchAll(/<tr tabindex="0" data-song="[^"]+" data-ai="(a\d+)"/g)].map(m => m[1]);
    browseRowPlay({ dataset: { ai: rowsAi[70] } });
    assert.equal(env.take().filter(queueOp).length, 5);
  } finally { A.playList = real; }
  assert.deepEqual(titles, ['Long list (75 songs)', 'Long list (5 songs)']);
  back();
});

test('a list that leaves Apple Music\'s eight loaded lists drops its rows unless another list still has them', () => {
  connect();
  const rows = (...ns) => ns.map((n, i) => row(n, { position: i }));
  const open = (id, ns) => {
    const r = ref('album', id);
    browse.ensureCol('albumTracks', r);
    page(lastId('albumTracks'), 'albumTracks', rows(...ns), { detail: r });
    return browse.colOf('albumTracks', r);
  };
  const e1 = open('ev1', [601, 602]);
  open('ev2', [602, 603]);
  const [only, shared] = e1.items.map(i => i.sid);
  assert.ok(Lib.songs.has(only) && Lib.songs.has(shared));
  renderView({ keepFocus: true });
  // Home keeps its two feeds and the sidebar its library playlists (the oldest entry, never evicted); four more lists push
  // the first album out.
  for (const id of ['ev3', 'ev4', 'ev5', 'ev6']) browse.ensureCol('albumTracks', ref('album', id));
  assert.equal(AB.cols.size, browse.COL_LIMIT);
  assert.equal(browse.colOf('albumTracks', ref('album', 'ev1')), null);
  assert.ok(browse.colOf('libraryPlaylists'), 'the sidebar read stays although it is the least recently used');
  assert.equal(Lib.songs.has(only), false, 'its own row is gone');
  assert.equal(AB.songs.has(only), false);
  assert.ok(Lib.songs.has(shared), 'a row the second album still lists stays');
  assert.ok(AB.songs.has(shared), 'and is still dropped at sign-out');
});

test('Play and Add to queue on a card that is still loading both run once, in the order asked', () => {
  const { rec } = connect();
  page(rec, 'recommendations', [shelf('g1', 'Mix', [card('aq1', 'Waiting album')])]);
  env.take();
  act('applePlay', 'Play Waiting album');
  act('applePlay', 'Play Waiting album');
  act('appleMore', 'More options for Waiting album');
  env.el('#menu')._onPick('queue');
  act('appleMore', 'More options for Waiting album');
  env.el('#menu')._onPick('queue');
  assert.equal(env.take().filter(c => c[0] === 'appleBrowse').length, 1, 'one read for the collection');
  assert.equal(browse.colOf('albumTracks', ref('album', 'aq1')).after.length, 2, 'a repeat of the same action is not kept twice');
  page(lastId('albumTracks'), 'albumTracks', [row(711, { position: 0 }), row(712, { position: 1 })], { detail: ref('album', 'aq1') });
  assert.deepEqual(env.take().filter(c => c[0] === 'playNow' || c[0] === 'playNext' || c[0] === 'addToEnd').map(c => [c[0], c[1].track.identity.catalog]),
    [['playNow', 'c711'], ['playNext', 'c712'], ['addToEnd', 'c711'], ['addToEnd', 'c712']], 'Play starts at the picks, then Add to queue appends in list order');
  assert.deepEqual(browse.colOf('albumTracks', ref('album', 'aq1')).after, []);
});
