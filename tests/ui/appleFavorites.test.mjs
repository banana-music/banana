// Likes of Apple songs that also go to Apple Music: what a click sends, how a refusal takes the like back, and what is
// never sent. The host here is a fake that keeps the page's messages; nothing talks to Apple.
import { test, mock } from 'node:test';
import assert from 'node:assert/strict';
import { installEnv } from './env.mjs';

const env = installEnv();
const { onBridge } = await import('../../ui/js/host.js');
const { KEY, Lib, flushSave, song, store } = await import('../../ui/js/state.js');
const { appleTrackId } = await import('../../ui/js/apple.js');
const { toggleLike, setLiked } = await import('../../ui/js/actions.js');
const { FAV, FAVORITE_GAP_MS, FAVORITE_TIMEOUT_MS, FAVORITES_WAITING, likesGoToApple, resetFavorites, sendLikes } = await import('../../ui/js/appleFavorites.js');
const { streamedLikeLabel } = await import('../../ui/js/views/shared.js');
const { WIRE, cleanFavorite } = await import('../../ui/js/logic/appleWire.js');

const toastEl = env.el('#toast');
let sent = [], nextId = 40;
const status = state => onBridge({ op: 'appleStatus', payload: { state } });
const answer = (result, request = nextId) => onBridge({ op: 'appleFavorite', payload: { request, result } });
const apple = n => appleTrackId({ identity: { catalog: String(n) }, title: 'Song ' + n, artist: 'Band', album: 'Album', durationMs: 180000 });
const liked = n => !!store.appleLikes[String(n)];
const saved = () => { flushSave(); return JSON.parse(localStorage.getItem(KEY)).appleLikes; };
const setup = (state = 'connected') => {
 resetFavorites();
 for (const k of Object.keys(store.appleLikes)) delete store.appleLikes[k];
 sent = [];
 toastEl.innerHTML = '';
 toastEl._undo = undefined;
 window.banana.appleFavorite = payload => { sent.push(payload); return ++nextId; };
 status(state);
};
const text = () => toastEl.innerHTML;

test('a click on the heart shows the like at once and asks Apple Music for that song once', () => {
 setup();
 const id = apple(9001);
 toggleLike(id);
 assert.equal(liked(9001), true, 'the like does not wait for Apple');
 assert.deepEqual(sent, [{ song: '9001' }]);
 assert.match(text(), /Asking Apple Music too/);
 answer('added');
 assert.equal(liked(9001), true);
 assert.match(text(), /your Apple Music favorites/);
 answer('refused');
 assert.equal(liked(9001), true, 'a second answer to the same message changes nothing');
 assert.equal(sent.length, 1);
});

test('a refusal takes the like back, also from the saved data, and offers to keep it in Banana', () => {
 for (const [result, words] of [['refused', /did not accept/], ['appleBusy', /busy/]]) {
  setup();
  toggleLike(apple(9001));
  answer(result);
  assert.equal(liked(9001), false, result);
  assert.equal(saved()['9001'], undefined);
  assert.match(text(), words);
  assert.match(text(), /Keep in Banana/);
  toastEl._undo();
  assert.equal(liked(9001), true);
  assert.equal(sent.length, 1, 'keeping it in Banana sends nothing');
 }
});

test('an answer that never comes keeps the like, says so and sends again only when asked to', () => {
 mock.timers.enable({ apis: ['setTimeout'] });
 try {
  setup();
  toggleLike(apple(9001));
  mock.timers.tick(FAVORITE_TIMEOUT_MS);
  assert.equal(liked(9001), true);
  assert.match(text(), /did not confirm/);
  assert.equal(sent.length, 1);
  answer('refused');
  assert.equal(liked(9001), true, 'a late answer has nobody waiting for it');
  toastEl._undo();
  assert.equal(sent.length, 2);
  answer('unconfirmed');
  assert.equal(liked(9001), true);
 } finally { mock.timers.reset(); }
});

test('without a connection, or without the host message, a like stays on this PC as before', () => {
 setup('signedOut');
 toggleLike(apple(9001));
 assert.equal(liked(9001), true);
 assert.match(text(), /on this PC/);
 setup();
 window.banana.appleFavorite = undefined;
 toggleLike(apple(9002));
 assert.equal(liked(9002), true);
 assert.match(text(), /on this PC/);
 assert.deepEqual(sent, []);
});

test('losing the connection keeps the likes in Banana and drops what was waiting', () => {
 setup();
 const ids = [9001, 9002, 9003].map(apple);
 for (const id of ids) setLiked(id, true);
 assert.equal(sendLikes(ids), 3);
 answer('appleUnavailable');
 assert.equal(FAV.waiting.length, 0);
 assert.deepEqual([9001, 9002, 9003].map(liked), [true, true, true]);
 assert.match(text(), /3 songs are liked in Banana only/);
 assert.equal(sent.length, 1);
});

test('an unlike sends nothing and says that Apple Music keeps its favorite', () => {
 setup();
 const id = apple(9001);
 toggleLike(id);
 answer('added');
 toggleLike(id);
 assert.equal(liked(9001), false);
 assert.match(text(), /Apple Music keeps its own favorite/);
 assert.equal(sent.length, 1);
});

test('a like that was changed while Apple answered is left as the listener made it', () => {
 setup();
 const id = apple(9001);
 toggleLike(id);
 toggleLike(id);
 answer('refused');
 assert.equal(liked(9001), false);
 assert.doesNotMatch(text(), /did not accept/, 'there is no like left to take back');
 setup();
 toggleLike(id);
 toggleLike(id);
 toggleLike(id);
 answer('refused');
 assert.equal(liked(9001), true, 'the newer like waits for its own answer');
});

test('songs of one click go one after another, and one message sums them up', () => {
 mock.timers.enable({ apis: ['setTimeout'] });
 try {
  setup();
  const ids = [9001, 9002, 9003].map(apple);
  for (const id of ids) setLiked(id, true);
  assert.equal(sendLikes(ids), 3);
  assert.equal(sent.length, 1, 'the second song waits for the first answer');
  answer('added');
  assert.equal(sent.length, 1, 'and for a short pause');
  mock.timers.tick(FAVORITE_GAP_MS);
  answer('refused');
  mock.timers.tick(FAVORITE_GAP_MS);
  assert.equal(text(), '', 'no message before the last song');
  answer('added');
  assert.deepEqual(sent.map(p => p.song), ['9001', '9002', '9003']);
  assert.deepEqual([9001, 9002, 9003].map(liked), [true, false, true]);
  assert.match(text(), /1 song could not be liked/);
 } finally { mock.timers.reset(); }
});

test('a rate limit stops the rest of the songs instead of asking for each', () => {
 setup();
 const ids = [9001, 9002, 9003].map(apple);
 for (const id of ids) setLiked(id, true);
 sendLikes(ids);
 answer('appleBusy');
 assert.equal(sent.length, 1);
 assert.deepEqual([9001, 9002, 9003].map(liked), [false, false, false]);
 toastEl._undo();
 assert.deepEqual([9001, 9002, 9003].map(liked), [true, true, true]);
 assert.equal(sent.length, 1);
});

test('a song without an answer stops the ones behind it', () => {
 setup();
 const ids = [9001, 9002, 9003].map(apple);
 for (const id of ids) setLiked(id, true);
 sendLikes(ids);
 answer('unconfirmed');
 assert.equal(sent.length, 1);
 assert.equal(FAV.waiting.length, 0);
 assert.deepEqual([9001, 9002, 9003].map(liked), [true, true, true]);
 assert.match(text(), /did not confirm 1 song, and 2 songs were not sent/);
 toastEl._undo();
 for (const song of ['9001', '9002', '9003'].slice(1)) {
  assert.equal(FAV.waiting.some(job => job.catalog === song), true, 'Try again takes the ones that were not sent too');
 }
});

test('likes waiting when the connection goes never reach the next sign-in', () => {
 mock.timers.enable({ apis: ['setTimeout'] });
 try {
  for (const lost of ['signedOut', 'recovering']) for (const answered of [false, true]) {
   setup();
   const ids = [9001, 9002, 9003].map(apple);
   for (const id of ids) setLiked(id, true);
   sendLikes(ids);
   // Also in the short pause between two songs, when none is with Apple.
   if (answered) answer('added');
   status(lost);
   status('connected');
   mock.timers.tick(FAVORITE_TIMEOUT_MS * 2);
   assert.deepEqual(sent, [{ song: '9001' }], lost + answered);
   assert.equal(FAV.sent, null);
   assert.deepEqual([9001, 9002, 9003].map(liked), [true, true, true]);
  }
 } finally { mock.timers.reset(); }
});

test('an old message cannot send likes to the account that is connected now', () => {
 setup();
 const ids = [9001, 9002].map(apple);
 for (const id of ids) setLiked(id, true);
 sendLikes(ids);
 status('signedOut');
 assert.match(text(), /did not confirm 1 song, and 1 song was not sent/);
 assert.doesNotMatch(text(), /Try again/);
 setup();
 setLiked(ids[0], true);
 sendLikes([ids[0]]);
 answer('unconfirmed');
 const again = toastEl._undo;
 status('signedOut');
 status('connected');
 again();
 assert.equal(sent.length, 1);
 assert.match(text(), /Nothing was sent/);
});

test('a refusal also takes back the like of a song that has left the page', () => {
 setup();
 const id = apple(9001);
 toggleLike(id);
 const like = store.appleLikes['9001'], was = song(id);
 Lib.songs.delete(id);
 answer('refused');
 assert.equal(liked(9001), false);
 assert.equal(saved()['9001'], undefined);
 toastEl._undo();
 assert.deepEqual(store.appleLikes['9001'], like);
 assert.deepEqual(saved()['9001'], like);
 Lib.songs.set(id, was);
});

test('a click on many songs keeps its own message unless something went wrong', () => {
 setup();
 const id = apple(9001);
 setLiked(id, true);
 sendLikes([id], { quiet: true });
 answer('added');
 assert.equal(text(), '');
 sendLikes([id], { quiet: true });
 answer('refused');
 assert.match(text(), /did not accept/);
});

test('no more than a set number of songs wait', () => {
 setup();
 const ids = Array.from({ length: FAVORITES_WAITING + 20 }, (_, i) => apple(20000 + i));
 for (const id of ids) setLiked(id, true);
 assert.equal(sendLikes(ids), FAVORITES_WAITING);
 answer('appleUnavailable');
 assert.match(text(), /220 songs are liked in Banana only/);
 resetFavorites();
 sendLikes(ids);
 answer('added');
 status('recovering');
 assert.match(text(), /219 songs are liked in Banana only\.</, 'the limit is not blamed for a lost connection');
 setup();
 for (const id of ids) setLiked(id, true);
 const one = Array.from({ length: FAVORITES_WAITING + 1 }, (_, i) => apple(20000 + i));
 sendLikes(one);
 for (const job of FAV.waiting.splice(0)) job.group.left--;
 answer('added');
 assert.match(text(), /1 song is liked in Banana only. Up to 200 likes/);
});

test('nothing but a click sends a like: not setLiked, not a connection, not the saved list', () => {
 setup('signedOut');
 const id = apple(9001);
 setLiked(id, true);
 status('connected');
 setLiked(apple(9002), true);
 onBridge({ op: 'appleStatus', payload: { state: 'recovering' } });
 status('connected');
 assert.deepEqual(sent, []);
 assert.equal(FAV.waiting.length, 0);
});

test('only Apple songs with a catalog id go to Apple Music', () => {
 setup();
 const upload = appleTrackId({ identity: { libraryUpload: 'i.upload' }, title: 'Upload', artist: 'U', album: null, durationMs: 0 });
 assert.equal(likesGoToApple(song(upload)), false);
 assert.equal(likesGoToApple({ apple: false, id: 'x', title: 'Local' }), false);
 assert.equal(likesGoToApple({ sc: { link: 'https://soundcloud.com/a/b' }, title: 'Cloud' }), false);
 assert.equal(sendLikes([upload, 'nothing']), 0);
 assert.deepEqual(sent, []);
});

test('the heart says where a like goes', () => {
 setup();
 const s = song(apple(9001));
 assert.equal(streamedLikeLabel(s, false), 'Like Song 9001 in Banana and on Apple Music');
 assert.equal(streamedLikeLabel(s, true), 'Unlike Song 9001 in Banana');
 status('signedOut');
 assert.equal(streamedLikeLabel(s, false), 'Like Song 9001 in Banana');
});

test('answers are checked before they are used', () => {
 assert.equal(WIRE.in.favorite, 'appleFavorite');
 assert.deepEqual(cleanFavorite({ request: 3, result: 'added' }), { request: 3, result: 'added' });
 assert.deepEqual(cleanFavorite({ request: 3, result: '<b>' }), { request: 3, result: 'unconfirmed' });
 for (const bad of [null, [], {}, { request: -1, result: 'added' }, { request: '3', result: 'added' }]) assert.equal(cleanFavorite(bad), null);
});
