import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  env, Lib, loadLibrary, store, KEY, APPLE_SAVED_KEY, save, flushSave, DEMO, libLogic, browse,
  browseAct, SIDEBAR, router, setRoute, back, renderView, renderPlaylists, view, sentLog, browses,
  lastId, GEN, status, bstate, ref, songRow, card, shelf, page, failed, tok, el, tableOf, connectApple,
  openLibrary, openHome, sideHtml, appleRowIds
} from './fixture.mjs';

test('Save playlist in a playlist More menu adds a persistent sidebar row that opens the playlist and can be removed', () => {
 const before = store.appleSaved;
 const savedBefore = sessionStorage.getItem(APPLE_SAVED_KEY);
 store.appleSaved = [];
 try {
  connectApple();
  setRoute({ name: 'home' });
  env.take(); sentLog.length = 0;
  renderView({ keepFocus: true });
  const recId = lastId('recommendations'), recentId = lastId('recent');
  page(recentId, 'recent', []);
  page(recId, 'recommendations', [shelf('g1', 'Top picks', [card('playlist', 'p1', 'Rock: hits de 2025', 'Apple Music: rock', { trackCount: 25, catalogId: 'pl.rock' })])]);
  renderPlaylists();
  assert.equal(sideHtml().includes('Rock: hits de 2025'), false, 'not in the sidebar before saving');
  const moreFor = title => el(new RegExp('data-act="appleMore" data-ai="(a\\d+)"[^>]*aria-label="More options for ' + title + '"').exec(view())[1]);
  env.take();
  browseAct('appleMore', moreFor('Rock: hits de 2025'));
  let menu = env.el('#menu').innerHTML;
  assert.match(menu, /data-mi="queue"[^>]*>.*Add to queue/);
  assert.match(menu, /data-mi="save"[^>]*>.*Save playlist/);
  assert.doesNotMatch(menu, /Remove from sidebar/);
  env.el('#menu')._onPick('save');
  let side = sideHtml();
  assert.match(side, /data-act="appleSidebarOpen" data-id="appleSaved:1" data-fk="pl:appleSaved:1"[^>]*>.*<span class="t ellipsis db">Rock: hits de 2025<\/span>.*<span class="cnt"><span class="sr">Apple Music, 25 songs<\/span><span aria-hidden="true">25 songs<\/span>/, 'saved row looks like an Apple playlist row with Apple\'s own count and provider mark');
  assert.match(side, /data-id="pl\.golden-hour"/, 'it sits alongside the local playlists');
  assert.ok(appleRowIds(side).includes('appleSaved:1'));
  assert.equal(SIDEBAR.apple.saved.length, 1);
  assert.deepEqual(browse.appleSavedRecords().map(r => [r.id, r.title, r.genre, r.trackCount, r.catalog, r.catalogId]), [['appleSaved:1', 'Rock: hits de 2025', 'Rock', 25, true, 'pl.rock']], 'the stable catalog id is kept as metadata');
  assert.equal('ref' in browse.appleSavedRecords()[0], false, 'no host reference is kept in the saved record');
  save(); flushSave();
  const persisted = JSON.parse(sessionStorage.getItem(APPLE_SAVED_KEY) || '[]');
  assert.deepEqual(persisted.map(r => [r.id, r.title, r.genre, r.catalogId]), [['appleSaved:1', 'Rock: hits de 2025', 'Rock', 'pl.rock']], 'the saved metadata and catalog id are written to this session');
  assert.equal('ref' in persisted[0], false, 'and no host reference is persisted');
  assert.equal((localStorage.getItem(KEY) || '').includes('appleSaved'), false, 'saved playlists never enter the shared localStorage state');
  assert.deepEqual(libLogic.cleanSavedApplePlaylists(persisted)[0], browse.appleSavedRecords()[0], 'and reads back as the same metadata record');
  // The saved row opens its playlist page through the reference this run issued and its live card confirms.
  env.take();
  browseAct('appleSidebarOpen', { dataset: { id: 'appleSaved:1' } });
  assert.equal(router.route.name, 'appleList');
  assert.equal(router.route.view, 'playlistTracks');
  assert.match(sideHtml(), /data-id="appleSaved:1"[^>]*aria-current="page"/);
  assert.deepEqual(browses(), [{ view: 'playlistTracks', detail: ref('playlist', 'p1'), refresh: false }]);
  page(lastId('playlistTracks'), 'playlistTracks', [songRow(1, { pos: 0, key: 'rk-saved-1' })], { detail: ref('playlist', 'p1') });
  assert.match(view(), /<h1>Rock: hits de 2025<\/h1><div class="chips"><span class="chip">1 song shown<\/span><span class="chip">Rock<\/span><span class="chip">Apple Music<\/span><\/div>/);
  // The open playlist's More menu now offers removal.
  env.take();
  browseAct('appleMore', moreFor('Rock: hits de 2025'));
  menu = env.el('#menu').innerHTML;
  assert.match(menu, /data-mi="unsave"[^>]*>.*Remove from sidebar/);
  assert.doesNotMatch(menu, /Save playlist/);
  env.el('#menu')._onPick('unsave');
  assert.equal(store.appleSaved.length, 0);
  assert.equal(sideHtml().includes('appleSaved:1'), false, 'the row leaves the sidebar');
  save(); flushSave();
  assert.deepEqual(JSON.parse(sessionStorage.getItem(APPLE_SAVED_KEY) || '[]'), [], 'the removal is saved too');
 } finally {
  store.appleSaved = before;
  save(); flushSave();
  if (savedBefore !== null) sessionStorage.setItem(APPLE_SAVED_KEY, savedBefore); else save(); flushSave();
  browse.syncAppleSidebar();
 }
});

test('Library playlists never offer Save and stored library records are refused', () => {
 const before = store.appleSaved;
 store.appleSaved = [];
 try {
  connectApple();
  openLibrary('playlists', 'apple');
  page(lastId('libraryPlaylists'), 'libraryPlaylists', [
   card('playlist', 'own1', 'My own list', 'Curated by me', { ns: 'library', trackCount: 4 })
  ]);
  browseAct('appleMore', el(/data-act="appleMore" data-ai="(a\d+)"/.exec(view())[1]));
  const menu = env.el('#menu').innerHTML;
  assert.match(menu, /Add to queue/);
  assert.doesNotMatch(menu, /Save playlist|Remove from sidebar|data-mi="save"|data-mi="unsave"/);
  assert.deepEqual(libLogic.cleanSavedApplePlaylists([{ id: 'appleSaved:1', ref: ref('playlist', 'own1', 'library'), title: 'My own list' }]), []);
  assert.equal(browse.saveApplePlaylist({ ref: ref('playlist', 'own1', 'library'), title: 'My own list' }), null);
 } finally {
  store.appleSaved = before;
  save(); flushSave();
  browse.syncAppleSidebar();
 }
});

test('a saved playlist uses its exact current-run reference over duplicate metadata and is not hidden by a same-named library row', () => {
 const before = store.appleSaved;
 store.appleSaved = [];
 try {
  connectApple();
  // The sidebar read is the first entry created after the account state, so its card comes before Home's card in the live list.
  page(lastId('libraryPlaylists'), 'libraryPlaylists', [
   card('playlist', 'other-same', 'Rock: hits de 2025', 'Apple Music: rock', { trackCount: 20 })
  ]);
  setRoute({ name: 'home' });
  env.take(); sentLog.length = 0;
  renderView({ keepFocus: true });
  const recId = lastId('recommendations'), recentId = lastId('recent');
  page(recentId, 'recent', []);
  page(recId, 'recommendations', [shelf('g1', 'Top picks', [card('playlist', 'p1', 'Rock: hits de 2025', 'Apple Music: rock', { trackCount: 25 })])]);
  renderPlaylists();
  browseAct('appleMore', el(/data-act="appleMore" data-ai="(a\d+)"[^>]*aria-label="More options for Rock: hits de 2025"/.exec(view())[1]));
  env.el('#menu')._onPick('save');
  assert.match(sideHtml(), /data-id="appleSaved:1"[^>]*>.*<span class="t ellipsis db">Rock: hits de 2025<\/span>/, 'the saved row stays even though a same-named library card exists');
  env.take();
  browseAct('appleSidebarOpen', { dataset: { id: 'appleSaved:1' } });
  assert.deepEqual(browses(), [{ view: 'playlistTracks', detail: ref('playlist', 'p1'), refresh: false }], 'the exact reference wins over the earlier duplicate metadata card');
 } finally {
  store.appleSaved = before;
  save(); flushSave();
  browse.syncAppleSidebar();
 }
});

test('after a reload a saved catalog playlist binds only by its stable id and never sends a reference this run did not issue', () => {
 const before = store.appleSaved;
 try {
  connectApple();
  // A page reload starts with metadata only: no runtime reference exists until a live card arrives.
  store.appleSaved = libLogic.cleanSavedApplePlaylists([{ id: 'appleSaved:2', catalog: true, catalogId: 'pl.rock', title: 'Rock: hits de 2025', subtitle: 'Apple Music: rock', trackCount: 25, savedAt: 1 }]);
  browse.syncAppleSidebar();
  setRoute({ name: 'home' });
  env.take(); sentLog.length = 0;
  renderView({ keepFocus: true });
  assert.match(sideHtml(), /data-id="appleSaved:2"[^>]*>.*<span class="t ellipsis db">Rock: hits de 2025<\/span>/);
  env.take();
  browseAct('appleSidebarOpen', { dataset: { id: 'appleSaved:2' } });
  assert.deepEqual(browses(), [], 'no old host reference is sent before a live card supplies one');
  assert.equal(router.route.name, 'home', 'the page does not open an unverified reference');
  assert.match(env.el('#toast').innerHTML, /This Apple Music item is no longer available\./);
  const recId = lastId('recommendations'), recentId = lastId('recent');
  page(recentId, 'recent', []);
  // A same-named playlist with another catalog id comes first; only the card with pl.rock binds.
  page(recId, 'recommendations', [shelf('g1', 'Top picks', [
   card('playlist', 'impostor', 'Rock: hits de 2025', 'Apple Music: rock', { trackCount: 20, catalogId: 'pl.other' }),
   card('playlist', 'fresh', 'Rock: hits de 2025', 'Apple Music: rock', { trackCount: 31, catalogId: 'pl.rock' })
  ])]);
  assert.match(sideHtml(), /data-id="appleSaved:2"[^>]*>.*<span class="cnt"><span class="sr">Apple Music, 31 songs<\/span><span aria-hidden="true">31 songs<\/span>/);
  env.take();
  browseAct('appleSidebarOpen', { dataset: { id: 'appleSaved:2' } });
  assert.deepEqual(browses(), [{ view: 'playlistTracks', detail: ref('playlist', 'fresh'), refresh: false }], 'the matching stable catalog id supplies the live reference');
 } finally {
  store.appleSaved = before;
  save(); flushSave();
  browse.syncAppleSidebar();
 }
});

test('saving two same-named catalog playlists keeps two saved rows and each opens its own playlist', () => {
 const before = store.appleSaved;
 store.appleSaved = [];
 try {
  connectApple();
  setRoute({ name: 'home' });
  env.take(); sentLog.length = 0;
  renderView({ keepFocus: true });
  const recId = lastId('recommendations'), recentId = lastId('recent');
  page(recentId, 'recent', []);
  page(recId, 'recommendations', [shelf('g1', 'Top picks', [
   card('playlist', 'pA', 'Twin mix', 'Apple Music: pop', { trackCount: 10, catalogId: 'pl.a' }),
   card('playlist', 'pB', 'Twin mix', 'Apple Music: pop', { trackCount: 10, catalogId: 'pl.b' })
  ])]);
  renderPlaylists();
  const moreButtons = () => [...view().matchAll(/data-act="appleMore" data-ai="(a\d+)"[^>]*aria-label="More options for Twin mix"/g)].map(m => m[1]);
  assert.equal(moreButtons().length, 2);
  env.take();
  browseAct('appleMore', el(moreButtons()[0]));
  assert.match(env.el('#menu').innerHTML, /data-mi="save"[^>]*>.*Save playlist/);
  env.el('#menu')._onPick('save');
  // Saving A must not make B's menu show Remove or reuse A's record.
  browseAct('appleMore', el(moreButtons()[1]));
  assert.match(env.el('#menu').innerHTML, /data-mi="save"[^>]*>.*Save playlist/, 'B still offers Save after its twin was saved');
  env.el('#menu')._onPick('save');
  assert.equal(store.appleSaved.length, 2, 'two distinct catalog playlists keep two records');
  assert.deepEqual(browse.appleSavedRecords().map(r => [r.id, r.catalogId]), [['appleSaved:1', 'pl.a'], ['appleSaved:2', 'pl.b']]);
  assert.equal(appleRowIds(sideHtml()).filter(id => id.startsWith('appleSaved:')).length, 2, 'both saved rows are in the sidebar');
  env.take();
  browseAct('appleSidebarOpen', { dataset: { id: 'appleSaved:1' } });
  assert.deepEqual(browses().slice(-1), [{ view: 'playlistTracks', detail: ref('playlist', 'pA'), refresh: false }], 'the first saved row opens A');
  back();
  env.take();
  browseAct('appleSidebarOpen', { dataset: { id: 'appleSaved:2' } });
  assert.deepEqual(browses().slice(-1), [{ view: 'playlistTracks', detail: ref('playlist', 'pB'), refresh: false }], 'the second saved row opens B');
 } finally {
  store.appleSaved = before;
  save(); flushSave();
  browse.syncAppleSidebar();
 }
});

test('saving two same-named cards without stable ids still keeps two records bound to their exact references', () => {
 const before = store.appleSaved;
 store.appleSaved = [];
 try {
  connectApple();
  const A = { ref: ref('playlist', 'noIdA'), title: 'Twin no id', subtitle: 'Curated', catalogId: null };
  const B = { ref: ref('playlist', 'noIdB'), title: 'Twin no id', subtitle: 'Curated', catalogId: null };
  assert.ok(browse.saveApplePlaylist(A));
  // The second card is a different live reference; A's bound record must not be reused.
  assert.ok(browse.saveApplePlaylist(B));
  assert.deepEqual(browse.appleSavedRecords().map(r => r.id), ['appleSaved:1', 'appleSaved:2']);
  assert.equal(browse.appleSavedRecords().some(r => 'ref' in r || 'catalogId' in r), false);
  env.take();
  browseAct('appleSidebarOpen', { dataset: { id: 'appleSaved:2' } });
  assert.deepEqual(browses().slice(-1), [{ view: 'playlistTracks', detail: ref('playlist', 'noIdB'), refresh: false }], 'B opens its own reference');
 } finally {
  store.appleSaved = before;
  save(); flushSave();
  browse.syncAppleSidebar();
 }
});

test('a feed refresh showing only a same-named playlist does not rebind saved A', () => {
 const before = store.appleSaved;
 store.appleSaved = [];
 try {
  connectApple();
  setRoute({ name: 'home' });
  env.take(); sentLog.length = 0;
  renderView({ keepFocus: true });
  const recId = lastId('recommendations'), recentId = lastId('recent');
  page(recentId, 'recent', []);
  page(recId, 'recommendations', [shelf('g1', 'Top picks', [card('playlist', 'rA', 'Twin refresh', 'Apple Music: pop', { trackCount: 10, catalogId: 'pl.a' })])]);
  browseAct('appleMore', el(/data-act="appleMore" data-ai="(a\d+)"[^>]*aria-label="More options for Twin refresh"/.exec(view())[1]));
  env.el('#menu')._onPick('save');
  assert.equal(store.appleSaved.length, 1);
  // Refresh the feed: only B, same title/subtitle, another stable id and reference.
  env.take(); sentLog.length = 0;
  page(recId, 'recommendations', [shelf('g1', 'Top picks', [card('playlist', 'rB', 'Twin refresh', 'Apple Music: pop', { trackCount: 11, catalogId: 'pl.b' })])]);
  assert.equal(store.appleSaved.length, 1);
  assert.equal(store.appleSaved[0].catalogId, 'pl.a', 'the saved record keeps A\'s stable id');
  assert.match(sideHtml(), /data-id="appleSaved:1"[^>]*>.*<span class="cnt"><span class="sr">Apple Music, 10 songs<\/span><span aria-hidden="true">10 songs<\/span>/, 'the row keeps A\'s own values and provider mark');
  env.take();
  browseAct('appleSidebarOpen', { dataset: { id: 'appleSaved:1' } });
  assert.deepEqual(browses().slice(-1), [{ view: 'playlistTracks', detail: ref('playlist', 'rA'), refresh: false }], 'A is never rebound to B on refresh');
 } finally {
  store.appleSaved = before;
  save(); flushSave();
  browse.syncAppleSidebar();
 }
});

test('a record without a stable id does not silently rebind after a reload, but an explicit re-save binds it', () => {
 const before = store.appleSaved;
 try {
  connectApple();
  store.appleSaved = libLogic.cleanSavedApplePlaylists([{ id: 'appleSaved:3', catalog: true, title: 'Legacy twin', subtitle: 'Curated', savedAt: 1 }]);
  browse.syncAppleSidebar();
  setRoute({ name: 'home' });
  env.take(); sentLog.length = 0;
  renderView({ keepFocus: true });
  const recId = lastId('recommendations'), recentId = lastId('recent');
  page(recentId, 'recent', []);
  page(recId, 'recommendations', [shelf('g1', 'Top picks', [card('playlist', 'freshTwin', 'Legacy twin', 'Curated', { catalogId: 'pl.fresh' })])]);
  assert.equal(sideHtml().includes('data-id="appleSaved:3"'), true);
  env.take();
  browseAct('appleSidebarOpen', { dataset: { id: 'appleSaved:3' } });
  assert.deepEqual(browses(), [], 'title/subtitle alone does not bind the metadata-only record');
  assert.match(env.el('#toast').innerHTML, /This Apple Music item is no longer available\./);
  // Explicit re-save of the live card reuses that metadata-only record and binds it to the live reference.
  browseAct('appleMore', el(/data-act="appleMore" data-ai="(a\d+)"[^>]*aria-label="More options for Legacy twin"/.exec(view())[1]));
  assert.match(env.el('#menu').innerHTML, /data-mi="save"[^>]*>.*Save playlist/);
  env.el('#menu')._onPick('save');
  assert.equal(store.appleSaved.length, 1, 'the metadata-only record is reused');
  assert.deepEqual(browse.appleSavedRecords().map(r => [r.id, r.catalogId]), [['appleSaved:3', 'pl.fresh']]);
  env.take();
  browseAct('appleSidebarOpen', { dataset: { id: 'appleSaved:3' } });
  assert.deepEqual(browses().slice(-1), [{ view: 'playlistTracks', detail: ref('playlist', 'freshTwin'), refresh: false }]);
 } finally {
  store.appleSaved = before;
  save(); flushSave();
  browse.syncAppleSidebar();
 }
});

test('a stale saved row refreshes its owning feed and retries with the rotated handle of the same catalog playlist', () => {
 const before = store.appleSaved;
 store.appleSaved = [];
 try {
  connectApple();
  setRoute({ name: 'home' });
  env.take(); sentLog.length = 0;
  renderView({ keepFocus: true });
  const recId = lastId('recommendations'), recentId = lastId('recent');
  page(recentId, 'recent', []);
  page(recId, 'recommendations', [shelf('g1', 'Top picks', [card('playlist', 'rSaved', 'Saved feed list', 'Curated', { trackCount: 2, catalogId: 'pl.feed' })])]);
  browse.saveApplePlaylist({ ref: ref('playlist', 'rSaved'), title: 'Saved feed list', subtitle: 'Curated', catalogId: 'pl.feed' });
  assert.equal(store.appleSaved.length, 1);
  env.take(); sentLog.length = 0;
  browseAct('appleSidebarOpen', { dataset: { id: 'appleSaved:1' } });
  const first = lastId('playlistTracks');
  assert.deepEqual(browses().slice(-1), [{ view: 'playlistTracks', detail: ref('playlist', 'rSaved'), refresh: false }]);
  env.take(); sentLog.length = 0;
  failed(first, 'playlistTracks', 'notFound', { detail: ref('playlist', 'rSaved') });
  assert.deepEqual(browses(), [{ view: 'recommendations', refresh: true }], 'the owning recommendations feed is refreshed, not playlistTracks again');
  const refresh = lastId('recommendations');
  env.take(); sentLog.length = 0;
  // The refresh gives the same stable catalog playlist a new opaque handle.
  page(refresh, 'recommendations', [shelf('g1', 'Top picks', [card('playlist', 'rFresh', 'Saved feed list', 'Curated', { trackCount: 2, catalogId: 'pl.feed' })])]);
  assert.deepEqual(browses(), [{ view: 'playlistTracks', detail: ref('playlist', 'rFresh'), refresh: false }], 'recovery opens the new handle, never the dead one');
  assert.equal(router.route.ref.id, 'rFresh');
  page(lastId('playlistTracks'), 'playlistTracks', [songRow(611, { pos: 0, key: 'pr-1' })], { detail: ref('playlist', 'rFresh') });
  assert.match(tableOf(view()), /Song 611/);
 } finally {
  store.appleSaved = before;
  save(); flushSave();
  browse.syncAppleSidebar();
 }
});

test('stale playlist recovery refuses a same-named card with a different or missing stable catalog id', () => {
 openHome([shelf('g1', 'Made for you', [card('playlist', 'oldP', 'Catalog mix', 'Curated', { catalogId: 'pl.one' })])]);
 browseAct('appleOpen', el(tok('appleOpen', 'Open Catalog mix')));
 const first = lastId('playlistTracks');
 assert.deepEqual(browses().slice(-1), [{ view: 'playlistTracks', detail: ref('playlist', 'oldP'), refresh: false }]);
 env.take(); sentLog.length = 0;
 failed(first, 'playlistTracks', 'notFound', { detail: ref('playlist', 'oldP') });
 assert.deepEqual(browses(), [{ view: 'recommendations', refresh: true }]);
 const refresh = lastId('recommendations');
 env.take(); sentLog.length = 0;
 // Same title/subtitle with another stable id and a new handle is not the same playlist.
 page(refresh, 'recommendations', [shelf('g1', 'Made for you', [
  card('playlist', 'otherP', 'Catalog mix', 'Curated', { catalogId: 'pl.two' }),
  card('playlist', 'noIdP', 'Catalog mix', 'Curated')
 ])]);
 assert.deepEqual(browses(), [], 'metadata alone never opens a rotated playlist handle');
 assert.match(view(), /could not be matched after the list changed/);
});


test('saved playlists clear on sign-out and on a new account generation, and do not reappear before new cards arrive', () => {
 const before = store.appleSaved;
 store.appleSaved = [];
 try {
  connectApple();
  loadLibrary({ ...DEMO, playlists: [] });
  for (const p of [...Lib.playlists.keys()]) Lib.playlists.delete(p);
  setRoute({ name: 'home' });
  env.take(); sentLog.length = 0;
  renderView({ keepFocus: true });
  const recId = lastId('recommendations'), recentId = lastId('recent');
  page(recentId, 'recent', []);
  page(recId, 'recommendations', [shelf('g1', 'Top picks', [card('playlist', 'acct-a', 'Account A list', 'Apple Music: rock', { trackCount: 12 })])]);
  browseAct('appleMore', el(/data-act="appleMore" data-ai="(a\d+)"[^>]*aria-label="More options for Account A list"/.exec(view())[1]));
  env.el('#menu')._onPick('save');
  save(); flushSave();
  assert.equal(JSON.parse(sessionStorage.getItem(APPLE_SAVED_KEY) || '[]').length, 1);
  assert.match(sideHtml(), /Account A list/);
  // Explicit sign-out clears the saved list at once.
  status('signedOut');
  assert.deepEqual(store.appleSaved, []);
  assert.deepEqual(JSON.parse(sessionStorage.getItem(APPLE_SAVED_KEY) || '[]'), [], 'sign-out clears the saved session list');
  renderPlaylists();
  assert.equal(sideHtml().includes('Account A list'), false, 'the saved row is gone on sign-out');
  // A new account starts empty even before any new cards arrive.
  connectApple();
  renderPlaylists();
  assert.equal(sideHtml().includes('Account A list'), false, 'the previous account saved row does not reappear');
  // Saving under one generation also clears when the account generation changes without an explicit sign-out.
  page(lastId('libraryPlaylists'), 'libraryPlaylists', []);
  setRoute({ name: 'home' });
  env.take(); sentLog.length = 0;
  renderView({ keepFocus: true });
  const r1 = lastId('recommendations'), r2 = lastId('recent');
  page(r2, 'recent', []);
  page(r1, 'recommendations', [shelf('g1', 'Top picks', [card('playlist', 'gen1', 'Generation one list', 'Curated', { trackCount: 3 })])]);
  browseAct('appleMore', el(/data-act="appleMore" data-ai="(a\d+)"[^>]*aria-label="More options for Generation one list"/.exec(view())[1]));
  env.el('#menu')._onPick('save');
  assert.equal(store.appleSaved.length, 1);
  bstate(GEN + 1);
  assert.deepEqual(store.appleSaved, [], 'a new account generation clears the saved list');
  renderPlaylists();
  assert.equal(sideHtml().includes('Generation one list'), false);
 } finally {
  store.appleSaved = before;
  save(); flushSave();
  browse.syncAppleSidebar();
 }
});

test('sign-out removes the saved session key even when localStorage is full', () => {
 const before = store.appleSaved;
 const realSetItem = localStorage.setItem;
 try {
  connectApple();
  store.appleSaved = libLogic.cleanSavedApplePlaylists([{ id: 'appleSaved:1', catalog: true, catalogId: 'pl.rock', title: 'Rock: hits de 2025', subtitle: 'Apple Music: rock', savedAt: 1 }]);
  browse.syncAppleSidebar();
  save(); flushSave();
  assert.match(sessionStorage.getItem(APPLE_SAVED_KEY) || '', /pl\.rock/);
  localStorage.setItem = () => { throw new Error('quota'); };
  status('signedOut');
  assert.deepEqual(store.appleSaved, []);
  assert.equal(sessionStorage.getItem(APPLE_SAVED_KEY), null, 'the session key is removed directly without going through write()');
 } finally {
  localStorage.setItem = realSetItem;
  store.appleSaved = before;
  save(); flushSave();
  browse.syncAppleSidebar();
 }
});
