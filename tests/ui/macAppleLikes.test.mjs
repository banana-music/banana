import test from 'node:test';
import assert from 'node:assert/strict';
import { installEnv, localId, localLibrary, onMac } from './env.mjs';

const env = installEnv();
const state = await import('../../ui/js/state.js');
const { Lib, song, store } = state;
const actions = await import('../../ui/js/actions.js');
const { runSongPick, songMenuItems, toggleLike } = actions;
const { A, onBridge } = await import('../../ui/js/host.js');
const { MAC_APPLE_SONG_NOTE } = await import('../../ui/js/logic/settingsModel.js');
const { resetAddons } = await import('../../ui/js/addons.js');
const { setRoute } = await import('../../ui/js/router.js');
const { eligible, tipFor } = await import('../../ui/js/dragdrop.js');
const { ctxs, measureCols } = await import('../../ui/js/views/shared.js');
const { viewHome } = await import('../../ui/js/views/home.js');
const { viewLiked } = await import('../../ui/js/views/library.js');

env.el('#view').clientWidth = 1340;
measureCols();

const NOTE = 'This Mac build does not include the Apple Music helper.', shownNote = '<div class="ar note">This Mac build does not include the Apple Music helper.</div>';
const HERE = localId(1), APPLE = 'appleLike:42';
const LIKED = { name: 'liked' };
const text = () => env.el('#toast').innerHTML.replace(/<[^>]*>/g, '').replace(/&#39;/g, '\'');
const ops = () => env.take().map(([op, p]) => [op, p?.track?.identity ?? p?.tracks?.map(t => t.identity) ?? null]);
/** What `act` sends to the app, and what the page says. */
function doing(act) {
  env.take();
  env.el('#toast').innerHTML = '';
  act();
  return { sent: ops(), said: text() };
}

/** A liked song from the folder and one of Apple Music, newest first in the list, or the Apple one alone. */
function start({ alone = false } = {}) {
  resetAddons();
  for (const key of Object.keys(store.appleLikes)) delete store.appleLikes[key];
  store.likes.clear();
  Lib.songs.delete(APPLE);
  delete globalThis.window.__bananaMash;
  store.appleLikes['42'] = { catalog: '42', title: 'From Apple', artist: 'Band', album: '', durationMs: 200000, likedAt: 1 };
  onBridge({ op: 'library', payload: localLibrary([{ id: 'al.one', size: 3 }]) });
  onBridge({ op: 'settings', payload: { mode: 'local', keepInTray: true, mediaKeys: true, volume: 50, muted: false, folders: [], scan: { state: 'idle', songs: 3, skipped: {} } } });
  if (!alone) store.likes.add(HERE);
  setRoute(LIKED);
  env.take();
}
const list = () => { const html = viewLiked(LIKED); return { html, ctx: ctxs.get('liked') }; };
const rowOf = (html, id) => new RegExp('<tr[^>]*data-song="' + id + '"[^>]*>[\\s\\S]*?</tr>').exec(html)[0];
const labels = (id, opts) => songMenuItems(id, opts).map(item => item.label).filter(Boolean);

test('a Mac keeps a saved Apple Music like in the list, greyed, with one line that says why', () => {
  onMac(() => {
    start();
    const { html } = list(), row = rowOf(html, APPLE);
    assert.equal(MAC_APPLE_SONG_NOTE, NOTE);
    assert.match(row, /^<tr tabindex="-1"[^>]* data-unavailable="true" class="off"/, 'Enter and a double click skip a row marked so');
    assert.match(row, /<button class="rowplay"[^>]* disabled>/);
    assert.equal(html.split(shownNote).length, 2, 'once, on its own row');
    assert.ok(row.includes(shownNote));
    assert.match(row, /data-act="like" data-id="appleLike:42"[^>]* aria-pressed="true"/);
    assert.doesNotMatch(rowOf(html, HERE), /data-unavailable|\boff\b| disabled/);
    assert.match(html, /<div class="meta">2 songs/);
    assert.doesNotMatch(html, /Settings|Connect|Sign in/);
  });
});

test('nothing on a Mac starts the Apple Music song or another one in its place', () => {
  onMac(() => {
    start();
    const { ctx } = list(), at = ctx.ids.indexOf(APPLE);
    assert.deepEqual(ctx.ids, [APPLE, HERE], 'the song from the folder comes after it');
    for (const [name, act] of Object.entries({
      'its row': () => A.playSong(APPLE, ctx, at), 'on its own': () => A.playSong(APPLE), 'picked in the list': () => A.playList(ctx.ids, at, ctx.src, false, true)
    })) assert.deepEqual(doing(act), { sent: [], said: NOTE }, name);
    for (const [name, act] of Object.entries({
      next: () => A.queueNext([APPLE]), queue: () => A.addToQueue([APPLE]), drop: () => A.queueAt([APPLE], 0, null),
      'menu next': () => runSongPick(APPLE, 'next'), 'menu queue': () => runSongPick(APPLE, 'queue')
    })) assert.deepEqual(doing(act), { sent: [], said: '' }, name);
    assert.deepEqual(labels(APPLE), ['Unlike song', 'Don\'t recommend', 'Song info', 'Share']);
    assert.deepEqual(eligible({ kind: 'queue' }, [APPLE, HERE]), [HERE]);
    assert.equal(tipFor({ kind: 'queue' }, [APPLE]), 'Nothing here can play');
  });
});

test('Play all and Shuffle on a Mac take the other songs, and are gone where there are none', () => {
  const buttons = /data-act="(?:playCtx|shuffleCtx)"/;
  onMac(() => {
    start();
    const { html, ctx } = list();
    assert.match(html, buttons);
    for (const shuffle of [false, true]) {
      const { sent, said } = doing(() => A.playList(ctx.ids, 0, ctx.src, shuffle));
      assert.deepEqual(sent.filter(([op]) => op === 'startList'), [['startList', [{ local: HERE }]]]);
      assert.equal(said, '');
    }
    start({ alone: true });
    const alone = list();
    assert.doesNotMatch(alone.html, buttons);
    assert.doesNotMatch(alone.html, /class="acts"/, 'and no empty place is left');
    assert.ok(alone.html.includes(shownNote));
    // A filter typed over the list can leave only such songs under the buttons.
    for (const shuffle of [false, true]) assert.deepEqual(doing(() => A.playList(alone.ctx.ids, 0, alone.ctx.src, shuffle)), { sent: [], said: NOTE });
  });
});

test('only the heart takes the like away on a Mac', () => {
  onMac(() => {
    start();
    const { ctx } = list();
    for (const act of [() => A.playList(ctx.ids, 0, ctx.src), () => A.playSong(APPLE, ctx, 0), () => A.playSong(APPLE), () => viewHome(), () => list()]) act();
    onBridge({ op: 'library', payload: localLibrary([{ id: 'al.one', size: 3 }]) });
    assert.equal(store.appleLikes['42'].title, 'From Apple');
    toggleLike(APPLE);
    assert.equal(store.appleLikes['42'], undefined);
    assert.ok(!list().html.includes('From Apple'));
  });
});

test('a recently played Apple Music song says the same line on a Mac, and Windows still names Settings', () => {
  const press = () => {
    start();
    // As state.js brings back a song played on an earlier day.
    song(APPLE).kept = true;
    store.recent = [APPLE];
    assert.match(viewHome(), /data-act="playSong" data-id="appleLike:42"/);
    const out = doing(() => A.playSong(APPLE));
    store.recent = [];
    return out;
  };
  assert.deepEqual(onMac(press), { sent: [], said: NOTE });
  assert.deepEqual(press(), { sent: [], said: 'Sign in to Apple Music in Settings to play this song.' });
});

test('Windows with Apple Music off keeps the row, the buttons, the menu, the commands and the drop', () => {
  // Also in an app there that has no Apple Music at all.
  for (const search of [undefined, null]) {
    if (search === null) window.banana.appleSearch = null;
    try { windowsKeeps(); } finally { delete window.banana.appleSearch; }
  }
});
function windowsKeeps() {
  start();
  const { html, ctx } = list(), row = rowOf(html, APPLE), both = [{ catalog: '42' }, { local: HERE }];
  assert.match(row, /^<tr tabindex="0"/);
  assert.doesNotMatch(row, /data-unavailable|\boff\b| disabled|class="ar note"/);
  assert.deepEqual(labels(APPLE), ['Play next', 'Add to queue', 'Unlike song', 'Don\'t recommend', 'Song info', 'Share']);
  assert.deepEqual(eligible({ kind: 'queue' }, [APPLE, HERE]), [APPLE, HERE]);
  assert.deepEqual(doing(() => A.playList(ctx.ids, 0, ctx.src)).sent, [['startList', both]]);
  assert.deepEqual(doing(() => A.playSong(APPLE, ctx, 0)).sent, [['startList', both]]);
  assert.deepEqual(doing(() => A.playSong(APPLE)).sent, [['playNow', { catalog: '42' }]]);
  assert.deepEqual(doing(() => A.queueNext([APPLE])).sent, [['playNext', { catalog: '42' }]]);
  assert.deepEqual(doing(() => A.addToQueue([APPLE])).sent, [['addToEnd', { catalog: '42' }]]);
  start({ alone: true });
  assert.match(list().html, /<div class="acts"><button class="btn primary" data-act="playCtx"/);
}
