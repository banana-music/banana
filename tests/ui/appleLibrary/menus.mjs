import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  env, Lib, store, KEY, save, flushSave, browse, connectedServices, multiService, setRoute, renderView,
  playlistMenuItems, rowMenus, view, sentLog, browses, lastId, ref, songRow, card, shelf, page,
  connectApple, openLibrary, sideHtml, appleRowIds, sideTitles, appleOnly
} from './fixture.mjs';

test('Apple Music alone: each library playlist is a real sidebar row in Apple order with Apple counts, the provider logo and no shortcut', () => {
 appleOnly();
 const html = sideHtml();
 assert.doesNotMatch(html, /plshortcut|appleSidebarPlaylists|Apple Music playlists/, 'one service: no shortcut row');
 assert.equal((html.match(/<svg class="svc-logo sm"/g) || []).length, 9, 'every Apple row carries the tiny grey provider logo even when Apple is the only service');
 assert.doesNotMatch(html, /svc-stack/);
 assert.deepEqual(sideTitles(html), ['Alternate Electronic', 'Eletrônica', 'Músicas favoritas', 'indie', 'JoJo&#39;s Bizarre Adventure: essenciais', 'kpop', 'pagode', 'rock', '2017'], 'never played: Apple\'s own order');
 assert.equal(appleRowIds(html).length, 9);
 assert.match(html, /^<div class="plr" data-mk="r:apple:library\.playlist\.n0" data-id="apple:library\.playlist\.n0"><div class="plr-in" data-mk="i"><button class="plrow" data-act="appleSidebarOpen" data-id="apple:library\.playlist\.n0" data-fk="pl:apple:library\.playlist\.n0" aria-roledescription="playlist, draggable" data-mk="b"><span class="art "><svg viewBox="0 0 100 100"/, 'a placeholder cover until the real one arrives');
 assert.match(html, /Alternate Electronic<\/span><span class="s plsub"><svg class="svc-logo sm"[^]*?<\/svg><span class="cnt"><span class="sr">Apple Music, 9 songs<\/span><span aria-hidden="true">9 songs<\/span><\/span><\/span><\/span><\/button>/, 'Apple\'s own count and the provider mark');
 assert.match(html, /Eletrônica<\/span><span class="s plsub"><svg class="svc-logo sm"[^]*?<span aria-hidden="true">1 song<\/span>/);
 assert.match(html, /kpop<\/span><span class="s plsub"><svg class="svc-logo sm"[^]*?<span class="sr">Apple Music, playlist<\/span><span aria-hidden="true">Playlist<\/span>/, 'no count from Apple: an honest neutral line');
 assert.equal(multiService(), false);
 assert.deepEqual(playlistMenuItems().map(i => i.id || i.heading || i), ['Sort by', 'sort:custom', 'sort:recent', 'sort:name', 'sort:songs'], 'no Show or Group options');
 assert.deepEqual(connectedServices(), ['apple']);
 // Rows are views: never library playlists, never saved.
 assert.equal([...Lib.playlists.keys()].some(k => k.startsWith('apple:')), false);
 save(); flushSave();
 const saved = localStorage.getItem(KEY) || '';
 assert.ok(saved.length > 0, 'the page state was written');
 assert.equal(/apple:library|Alternate Electronic|kpop/.test(saved), false, 'nothing about Apple rows reaches saved state');
});

test('Apple playlist context menus share Play, Shuffle, Add to queue, Open and catalog Save/Remove', () => {
 const before = store.appleSaved;
 store.appleSaved = [];
 try {
  connectApple();
  setRoute({ name: 'home' });
  env.take(); sentLog.length = 0;
  renderView({ keepFocus: true });
  const recId = lastId('recommendations'), recentId = lastId('recent');
  page(recentId, 'recent', []);
  page(recId, 'recommendations', [shelf('g1', 'Top picks', [card('playlist', 'p1', 'Rock: hits de 2025', 'Apple Music: rock', { trackCount: 25, catalogId: 'pl.rock' })])]);
  const html = view();
  const token = /data-act="appleOpen" data-ai="(a\d+)"[^>]*aria-label="Open Rock: hits de 2025"/.exec(html)[1];
  const btn = { dataset: { ai: token } };
  const cardEl = {
   classList: { contains: () => false },
   closest(sel) { return sel === '.card.acard, .card.aplcard' ? cardEl : null; },
   querySelector(sel) { return sel.includes('appleOpen') ? btn : null; }
  };
  const target = browse.appleContextTarget(cardEl);
  assert.equal(target.kind, 'playlist');
  assert.equal(target.from, 'card');
  env.el('#menu').offsetWidth = 208; env.el('#menu').offsetHeight = 220;
  assert.equal(browse.openApplePlaylistContextMenu(target, { x: 120, y: 160 }), true);
  let menu = env.el('#menu').innerHTML;
  for (const label of ['Play', 'Shuffle', 'Add to queue', 'Open', 'Save playlist']) assert.ok(menu.includes('>' + label + '<'), label);
  assert.doesNotMatch(menu, /Remove from sidebar/);
  env.el('#menu')._onPick('save');
  assert.equal(store.appleSaved.length, 1);
  assert.equal(store.appleSaved[0].catalogId, 'pl.rock');
  assert.equal('ref' in store.appleSaved[0], false, 'the menu saves metadata only');
  // The detail header menu shares the same actions and omits Open because that playlist is already on screen.
  const moreBtn = { dataset: { ai: browse.reg({ collection: ref('playlist', 'p1'), title: 'Rock: hits de 2025', sub: 'Apple Music: rock', genre: 'Rock', trackCount: null }) } };
  const headEl = {
   closest(sel) { return sel === '.colhead' ? headEl : null; },
   querySelector(sel) { return sel === '[data-act="appleMore"]' ? moreBtn : null; }
  };
  const headTarget = browse.appleContextTarget(headEl);
  assert.equal(headTarget.from, 'collection');
  assert.equal(browse.openApplePlaylistContextMenu(headTarget, { x: 120, y: 160 }), true);
  const headMenu = env.el('#menu').innerHTML;
  for (const label of ['Play', 'Shuffle', 'Add to queue', 'Remove from sidebar']) assert.ok(headMenu.includes('>' + label + '<'), label);
  assert.doesNotMatch(headMenu, /data-mi="open"|>Open</);
  // The saved sidebar row offers playback, Open and Remove from sidebar.
  const savedRow = {
   dataset: { id: 'appleSaved:1' }, classList: { contains: () => false },
   closest(sel) { return sel === '.plrow[data-act="appleSidebarOpen"]' ? savedRow : null; }
  };
  const savedTarget = browse.appleContextTarget(savedRow);
  assert.equal(savedTarget.from, 'saved');
  assert.equal(browse.openApplePlaylistContextMenu(savedTarget, { x: 120, y: 160 }), true);
  menu = env.el('#menu').innerHTML;
  assert.match(menu, /data-mi="play"/);
  assert.match(menu, /data-mi="shuffle"/);
  assert.match(menu, /data-mi="queue"/);
  assert.match(menu, /data-mi="open"/);
  assert.match(menu, /data-mi="unsave"[^>]*>.*Remove from sidebar/);
  // Saving again on the card shows Remove; picking it clears the saved row.
  browse.openApplePlaylistContextMenu(target, { x: 120, y: 160 });
  assert.match(env.el('#menu').innerHTML, /data-mi="unsave"[^>]*>.*Remove from sidebar/);
  env.el('#menu')._onPick('unsave');
  assert.equal(store.appleSaved.length, 0);
  // Play on the card loads its tracks through the existing Apple collection path.
  env.take();
  browse.openApplePlaylistContextMenu(target, { x: 120, y: 160 });
  env.el('#menu')._onPick('play');
  assert.deepEqual(browses().slice(-1), [{ view: 'playlistTracks', detail: ref('playlist', 'p1'), refresh: false }]);
 } finally {
  store.appleSaved = before;
  save(); flushSave();
  browse.syncAppleSidebar();
 }
});

test('Apple library playlist context menus never offer Save or Remove, and Apple song rows share the song menu', () => {
 connectApple();
 openLibrary('playlists', 'apple');
 page(lastId('libraryPlaylists'), 'libraryPlaylists', [card('playlist', 'pLib', 'My own Apple list', 'Curated by me', { ns: 'library', trackCount: 4 })]);
 const html = view();
 const token = /data-act="appleOpen" data-ai="(a\d+)"[^>]*aria-label="Open My own Apple list"/.exec(html)[1];
 const btn = { dataset: { ai: token } };
 const cardEl = {
  classList: { contains: () => false },
  closest(sel) { return sel === '.card.acard, .card.aplcard' ? cardEl : null; },
  querySelector(sel) { return sel.includes('appleOpen') ? btn : null; }
 };
 const target = browse.appleContextTarget(cardEl);
 assert.equal(target.kind, 'playlist');
 assert.equal(browse.openApplePlaylistContextMenu(target, { x: 80, y: 120 }), true);
 const menu = env.el('#menu').innerHTML;
 for (const label of ['Play', 'Shuffle', 'Add to queue', 'Open']) assert.ok(menu.includes('>' + label + '<'), label);
 assert.doesNotMatch(menu, /Save playlist|Remove from sidebar|data-mi="save"|data-mi="unsave"/);
 // An Apple library song row opens the shared song menu; Like is Banana-owned on this PC.
 openLibrary('songs', 'apple');
 page(lastId('librarySongs'), 'librarySongs', [songRow(7, { pos: 0, key: 'as-1', title: 'Apple row song' })]);
 const rowHtml = /<tr tabindex="0" data-song="([^"]+)"[^>]*>/.exec(view())[1];
 const row = {
  dataset: { song: rowHtml }, classList: { contains: () => false },
  closest(sel) { return sel === '[data-song]' ? row : null; }
 };
 const keys = store.appleLikes ? Object.keys(store.appleLikes) : [];
 try {
  env.take();
  assert.equal(rowMenus.openContextMenuFor(row, { x: 100, y: 140 }), true);
  const items = env.el('#menu').innerHTML;
  for (const label of ['Play now', 'Play next', 'Add to queue', 'Like song']) assert.ok(items.includes('>' + label + '<'), label);
  assert.doesNotMatch(items, /Go to album|Go to artist|Add to library/);
  env.el('#menu')._onPick('like');
  assert.equal(store.appleLikes['c7'].title, 'Apple row song');
 } finally {
  for (const k of Object.keys(store.appleLikes)) if (!keys.includes(k)) delete store.appleLikes[k];
 }
});
