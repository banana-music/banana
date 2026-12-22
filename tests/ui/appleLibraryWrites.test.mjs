// Changes in the listener's Apple Music library: what a click sends, what each answer says, and what is never sent. The
// host here is a fake that keeps the page's messages; nothing talks to Apple.
import { after, test, mock } from 'node:test';
import assert from 'node:assert/strict';
import {
  env, AB, Lib, browses, card, connectApple, lastId, onBridge, page, ref, sentLog, song, songRow, status, wire
} from './appleLibrary/fixture.mjs';

const { REREAD_MS, WRITES, WRITE_SONGS, WRITE_TIMEOUT_MS, addToApplePlaylist, appleWritable, applePlaylistItems, createApplePlaylist, editableApplePlaylists, appleFavoriteItem, favoriteOnApple, followOnApple, unfavoriteOnApple, openNewApplePlaylist, resetWrites, saveAppleAlbum, saveToAppleLibrary, setFollow } = await import('../../ui/js/appleLibraryWrites.js');
const { appleTrackId } = await import('../../ui/js/apple.js');
const { store } = await import('../../ui/js/state.js');
const { songMenuItems, runSongPick } = await import('../../ui/js/actions.js');

const toastEl = env.el('#toast'), menu = env.el('#menu');
const text = () => toastEl.innerHTML;
let sent = [], nextId = 9000;
const answer = (result, request = nextId) => onBridge({ op: 'appleLibraryWrite', payload: { request, result } });
const apple = n => appleTrackId({ identity: { catalog: String(n) }, title: 'Song ' + n, artist: 'Band', album: 'Album', durationMs: 180000 });
const LISTS = () => [
 { ...card('playlist', 'm1', 'Mine', null, { ns: 'library', trackCount: 5 }), canAdd: true },
 card('playlist', 's1', 'Shared', null, { ns: 'library', trackCount: 5 }),
 { ...card('playlist', 'c1', 'Catalog', null), canAdd: true }
];
function setup() {
 resetWrites();
 connectApple();
 page(lastId('libraryPlaylists'), 'libraryPlaylists', LISTS());
 sent = []; toastEl.innerHTML = ''; toastEl._undo = undefined;
 window.banana.appleLibraryWrite = payload => { sent.push(payload); return ++nextId; };
}
const mine = () => editableApplePlaylists()[0];
// A change still waiting would keep the process open until its timeout.
after(resetWrites);

test('only a library playlist Apple calls editable is offered', () => {
 setup();
 assert.deepEqual(editableApplePlaylists().map(c => c.title), ['Mine']);
 assert.deepEqual(applePlaylistItems().items.map(i => i.label), ['Mine', 'New Apple Music playlist']);
 status('signedOut');
 assert.deepEqual(editableApplePlaylists(), []);
});

test('songs go to the playlist once, in order, and the count follows Apple\'s yes', () => {
 setup();
 assert.equal(addToApplePlaylist(mine(), [apple(9002), apple(9001)]), true);
 assert.deepEqual(sent, [{ action: 'addToPlaylist', playlist: ref('playlist', 'm1', 'library'), songs: ['9002', '9001'] }]);
 assert.match(text(), /Adding 2 songs to Mine/);
 assert.equal(mine().trackCount, 5, 'not before Apple answers');
 answer('added');
 assert.match(text(), /Added 2 songs to Mine on Apple Music/);
 assert.equal(mine().trackCount, 7);
 answer('refused');
 assert.match(text(), /Added 2 songs/, 'a second answer changes nothing');
 assert.equal(sent.length, 1);
 assert.equal(WRITES.size, 0);
});

test('each answer says what happened, and an unclear one never offers to add again', () => {
 for (const [result, words] of [['refused', /did not accept the change to Mine. Nothing was added/], ['appleBusy', /busy, so nothing was changed/], ['appleUnavailable', /isn't connected|isn&#39;t connected/], ['notListed', /out of date/], ['unconfirmed', /Look at Mine before you add again/], ['atEnd', /did not confirm the change, but Mine ends with this song/], ['strange', /did not confirm/]]) {
  setup();
  addToApplePlaylist(mine(), [apple(9001)]);
  answer(result);
  assert.match(text(), words, result);
  assert.doesNotMatch(text(), /<button/, result);
  assert.equal(mine().trackCount, 5, result);
  assert.equal(sent.length, 1);
 }
});

test('no answer at all ends as not confirmed, and a late one is dropped', () => {
 setup();
 mock.timers.enable({ apis: ['setTimeout'] });
 try {
  addToApplePlaylist(mine(), [apple(9001)]);
  mock.timers.tick(WRITE_TIMEOUT_MS);
  assert.match(text(), /did not confirm/);
  answer('added');
  assert.match(text(), /did not confirm/);
  assert.equal(sent.length, 1);
 } finally { mock.timers.reset(); }
});

test('a lost connection keeps the change until the host says what became of it', () => {
 for (const [result, words] of [['unconfirmed', /Look at Mine before you add again/], ['appleUnavailable', /nothing was changed/]]) {
  setup();
  addToApplePlaylist(mine(), [apple(9001)]);
  status('recovering');
  assert.equal(WRITES.size, 1);
  answer(result);
  assert.match(text(), words);
  assert.equal(WRITES.size, 0);
  assert.equal(sent.length, 1);
 }
});

test('an open playlist is read again a moment after the change', () => {
 setup();
 mock.timers.enable({ apis: ['setTimeout'] });
 try {
  const entry = { key: 'playlistTracks:library.playlist.m1', view: 'playlistTracks', detail: ref('playlist', 'm1', 'library'), state: 'done', items: [], songs: new Set(), after: [], reqId: null, more: 'idle', follow: 0 };
  AB.cols.set(entry.key, entry);
  sentLog.length = 0;
  addToApplePlaylist(mine(), [apple(9001)]);
  answer('added');
  assert.equal(browses().length, 0);
  mock.timers.tick(REREAD_MS);
  assert.equal(entry.state, 'loading');
  AB.cols.delete(entry.key);
 } finally { mock.timers.reset(); }
});

test('saving can be tried again, because Apple keeps one copy', () => {
 setup();
 assert.equal(saveToAppleLibrary([apple(9001)]), true);
 assert.deepEqual(sent, [{ action: 'saveSongs', songs: ['9001'] }]);
 answer('unconfirmed');
 assert.match(text(), /Try again/);
 toastEl._undo();
 assert.equal(sent.length, 2);
 answer('added');
 assert.match(text(), /Saved 1 song to your Apple Music library/);
 saveAppleAlbum(ref('album', 'al1', 'catalog'), 'Blue');
 assert.deepEqual(sent.at(-1), { action: 'saveAlbum', album: ref('album', 'al1', 'catalog') });
 answer('refused');
 assert.match(text(), /Nothing was saved/);
});

test('a save is not offered again once the account it was meant for is gone', () => {
 setup();
 saveToAppleLibrary([apple(9001)]);
 status('signedOut');
 answer('unconfirmed');
 assert.match(text(), /did not confirm/);
 assert.doesNotMatch(text(), /Try again/);
 setup();
 saveToAppleLibrary([apple(9001)]);
 answer('unconfirmed');
 const again = toastEl._undo;
 status('signedOut');
 connectApple();
 again();
 assert.equal(sent.length, 1, 'a click on the old message sends nothing to the new account');
});

test('an old Try again sends nothing even before the next account is known', () => {
 setup();
 AB.gen = null;
 favoriteOnApple(ref('album', 'al9', 'catalog'), 'Blue');
 answer('unconfirmed');
 const again = toastEl._undo;
 status('signedOut');
 status('connected');
 AB.gen = null;
 again();
 assert.equal(sent.length, 1);
 assert.match(text(), /Nothing was sent/);
});

test('a catalog album or playlist becomes a favorite by its reference, once', () => {
 setup();
 for (const kind of ['album', 'playlist']) {
  const item = ref(kind, kind + '1', 'catalog');
  assert.equal(favoriteOnApple(item, 'Blue <1>'), true);
  assert.deepEqual(sent.at(-1), { action: 'favorite', item });
  answer('added');
  assert.match(text(), /Added Blue &lt;1&gt; to your Apple Music favorites/);
 }
 favoriteOnApple(ref('album', 'al1', 'catalog'), 'Blue');
 answer('refused');
 assert.match(text(), /did not accept Blue as a favorite/);
 assert.doesNotMatch(text(), /<button|Banana/);
 assert.equal(sent.length, 3);
 favoriteOnApple(ref('album', 'al1', 'catalog'), 'Blue');
 answer('unconfirmed');
 toastEl._undo();
 assert.equal(sent.length, 5, 'Try again is a click of its own');
 assert.equal(favoriteOnApple('9001', 'Blue'), false);
});

test('only an album or playlist Apple Music took from here can be taken back, in the same account', () => {
 setup();
 const item = ref('album', 'al7', 'catalog');
 assert.equal(appleFavoriteItem(item).id, 'appleFav');
 assert.equal(unfavoriteOnApple(item, 'Blue'), false, 'Banana does not know it as a favorite');
 favoriteOnApple(item, 'Blue');
 answer('unconfirmed');
 assert.equal(appleFavoriteItem(item).id, 'appleFav', 'nobody knows');
 favoriteOnApple(item, 'Blue');
 answer('added');
 assert.equal(appleFavoriteItem(item).label, 'Remove from Apple Music favorites');
 assert.equal(appleFavoriteItem(ref('playlist', 'al7', 'catalog')).id, 'appleFav');
 unfavoriteOnApple(item, 'Blue');
 assert.deepEqual(sent.at(-1), { action: 'unfavorite', item });
 answer('refused');
 assert.match(text(), /did not accept the change, so your favorites there stay as they are/);
 assert.equal(appleFavoriteItem(item).id, 'appleUnfav');
 unfavoriteOnApple(item, 'Blue');
 answer('removed');
 assert.match(text(), /Removed Blue from your Apple Music favorites.*Undo/);
 assert.equal(appleFavoriteItem(item).id, 'appleFav');
 toastEl._undo();
 assert.deepEqual(sent.at(-1), { action: 'favorite', item });
 answer('added');
 assert.equal(appleFavoriteItem(item).id, 'appleUnfav');
 unfavoriteOnApple(item, 'Blue');
 answer('removed');
 const old = toastEl._undo, count = sent.length;
 favoriteOnApple(item, 'Blue');
 answer('added');
 status('signedOut');
 connectApple();
 assert.equal(appleFavoriteItem(item).id, 'appleFav', 'the next account starts empty');
 old();
 assert.equal(sent.length, count + 1);
 assert.match(text(), /Nothing was sent/);
});

test('following an Apple artist asks Apple Music once, and so does unfollowing', () => {
 setup();
 store.follows.add('apple.artist.5765');
 assert.equal(followOnApple('apple.artist.5765', 'Mitski', true), true);
 assert.deepEqual(sent, [{ action: 'favoriteArtist', artist: '5765' }]);
 answer('refused');
 assert.match(text(), /did not accept Mitski as a favorite. You still follow Mitski in Banana/);
 followOnApple('apple.artist.5765', 'Mitski', true);
 answer('appleBusy');
 assert.match(text(), /busy.*You still follow Mitski in Banana/);
 setFollow('apple.artist.5765', false);
 followOnApple('apple.artist.5765', 'Mitski', false);
 assert.deepEqual(sent.at(-1), { action: 'unfavoriteArtist', artist: '5765' });
 answer('refused');
 assert.match(text(), /did not accept the change.*You no longer follow Mitski in Banana/);
 assert.equal(store.follows.has('apple.artist.5765'), false);
 followOnApple('apple.artist.5765', 'Mitski', false);
 answer('removed');
 assert.match(text(), /Removed Mitski from your Apple Music favorites. You no longer follow Mitski in Banana.*Undo/);
 toastEl._undo();
 assert.equal(store.follows.has('apple.artist.5765'), true);
 assert.deepEqual(sent.at(-1), { action: 'favoriteArtist', artist: '5765' });
 // Follow and Unfollow before Apple answered: the first answer has nothing to say any more.
 setFollow('apple.artist.5765', false);
 followOnApple('apple.artist.5765', 'Mitski', false);
 const unfollow = nextId;
 toastEl.innerHTML = '';
 answer('refused', unfollow - 1);
 assert.equal(text(), '');
 answer('removed', unfollow);
 const old = toastEl._undo;
 status('signedOut');
 connectApple();
 old();
 assert.equal(store.follows.has('apple.artist.5765'), true, 'Undo still works in Banana');
 assert.equal(sent.length, 6, 'but sends nothing to the next account');
 store.follows.delete('apple.artist.5765');
 toastEl.innerHTML = '';
 for (const key of ['spotify.artist.1', 'artist-1', 'apple.artist.', 'apple.artist.../1', undefined]) assert.equal(followOnApple(key, 'Other', true), false, String(key));
 status('signedOut');
 assert.equal(followOnApple('apple.artist.5765', 'Mitski', true), false);
 assert.equal(followOnApple('apple.artist.5765', 'Mitski', false), false);
 assert.equal(text(), '', 'other artists, and Follow without a connection, stay as quiet as before');
 assert.equal(sent.length, 6);
});

test('a new playlist asks for its name first and sends it clean', () => {
 setup();
 const name = env.el('#applePlName');
 openNewApplePlaylist([apple(9001)]);
 assert.match(env.el('#applePl').innerHTML, /with 1 song/);
 name.value = '   ';
 assert.equal(createApplePlaylist(), false);
 assert.deepEqual(sent, []);
 name.value = '  Früh\u0007<b> ';
 assert.equal(createApplePlaylist(), true);
 assert.deepEqual(sent, [{ action: 'newPlaylist', name: 'Früh <b>', songs: ['9001'] }]);
 answer('added');
 assert.match(text(), /Created Früh &lt;b&gt; on Apple Music with 1 song/);
 openNewApplePlaylist();
 name.value = 'Empty';
 createApplePlaylist();
 assert.deepEqual(sent.at(-1), { action: 'newPlaylist', name: 'Empty', songs: [] });
 answer('unconfirmed');
 assert.match(text(), /Look for Empty before you make it again/);
});

test('uploads, local songs and lists that are too long are never sent', () => {
 setup();
 const upload = appleTrackId({ identity: { libraryUpload: 'i.upload' }, title: 'Upload', artist: 'U', album: null, durationMs: 0 });
 const local = [...Lib.songs.values()].find(s => !s.apple && !s.sc).id;
 assert.equal(appleWritable(upload), false);
 assert.equal(appleWritable(local), false);
 assert.equal(addToApplePlaylist(mine(), [upload, local]), false);
 assert.equal(saveToAppleLibrary(Array.from({ length: WRITE_SONGS + 1 }, (_, i) => apple(30000 + i))), false);
 assert.match(text(), /up to 100/);
 assert.deepEqual(sent, []);
});

test('the song menu offers both only while Apple Music is connected and the host can do it', () => {
 setup();
 const id = apple(9001), ids = () => songMenuItems(id).map(i => i.id).filter(i => i === 'applePl' || i === 'appleSave');
 assert.deepEqual(ids(), ['applePl', 'appleSave']);
 runSongPick(id, 'applePl', { at: { x: 1, y: 1 } });
 assert.match(menu.innerHTML, />Mine</);
 assert.doesNotMatch(menu.innerHTML, />Shared</);
 menu._onPick('apl:0');
 assert.deepEqual(sent.at(-1).songs, ['9001']);
 window.banana.appleLibraryWrite = undefined;
 assert.deepEqual(ids(), []);
 setup();
 status('signedOut');
 assert.deepEqual(ids(), []);
 assert.equal(saveToAppleLibrary([id]), false);
 assert.deepEqual(sent, []);
});

test('a mixed selection has Banana playlists for local songs and Apple Music playlists for Apple songs', async () => {
 setup();
 const selection = await import('../../ui/js/selection.js');
 const batch = await import('../../ui/js/batch.js');
 const { S } = await import('../../ui/js/state.js');
 const local = [...Lib.songs.values()].find(s => !s.apple && !s.sc).id;
 const button = { setAttribute() {}, getBoundingClientRect: () => ({ left: 0, right: 10, top: 0, bottom: 10 }), focus() {} };
 const was = S.up, before = store.playlists.length;
 const choose = up => { S.up = up.map((s, i) => ({ song: s, key: 60 + i })); selection.selectEvery(true); batch.playlistMenu(button); return menu.innerHTML; };
 try {
  let html = choose([local, apple(9001), apple(9002)]);
  assert.match(html, />Banana, 1 song</);
  assert.match(html, />Apple Music, 2 songs</);
  menu._onPick('apl:0');
  assert.deepEqual(sent.map(p => p.songs), [['9001', '9002']], 'the local song stays out');
  html = choose([local]);
  assert.doesNotMatch(html, /Apple Music/);
  assert.match(html, />New playlist</);
  html = choose([apple(9001)]);
  assert.doesNotMatch(html, />New playlist</);
  assert.match(html, />New Apple Music playlist</);
  assert.equal(store.playlists.length, before);
 } finally { selection.clearSel(); S.up = was; }
});

test('only a real yes from the host makes a card editable', () => {
 const items = wire.cleanBrowseItems([
  { ...card('playlist', 'a', 'A', null, { ns: 'library' }), canAdd: true },
  { ...card('playlist', 'b', 'B', null, { ns: 'library' }), canAdd: 'true' },
  { ...card('album', 'c', 'C', null, { ns: 'library' }), canAdd: true }
 ]);
 assert.deepEqual(items.map(i => i.canAdd), [true, undefined, undefined]);
 assert.equal(song(appleTrackId(songRow(1).track)).apple, true);
});
