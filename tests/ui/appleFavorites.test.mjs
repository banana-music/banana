// Likes of Apple songs that also go to Apple Music: what a click sends, how a refusal takes the like back, and what is
// never sent. The host here is a fake that keeps the page's messages; nothing talks to Apple.
import { afterEach, test, mock } from 'node:test';
import assert from 'node:assert/strict';
import { installEnv } from './env.mjs';

const env = installEnv();
const { onBridge } = await import('../../ui/js/host.js');
const { KEY, Lib, flushSave, song, store } = await import('../../ui/js/state.js');
const { appleTrackId } = await import('../../ui/js/apple.js');
const { toggleLike, setLiked } = await import('../../ui/js/actions.js');
const { FAV, FAVORITE_GAP_MS, FAVORITE_TIMEOUT_MS, FAVORITES_WAITING, likesGoToApple, likeAgain, resetFavorites, sendLikes, sendUnlikes, unlikesGoToApple } = await import('../../ui/js/appleFavorites.js');
const { REREAD_MS } = await import('../../ui/js/appleLibraryWrites.js');
const { AB, ensureCol } = await import('../../ui/js/appleBrowse.js');
const { BROWSE_VIEWS } = await import('../../ui/js/logic/appleWire.js');
const { setRoute } = await import('../../ui/js/router.js');
const { streamedLikeLabel } = await import('../../ui/js/views/shared.js');
const { WIRE, cleanFavorite } = await import('../../ui/js/logic/appleWire.js');

const toastEl = env.el('#toast');
let sent = [], nextId = 40;
const status = state => onBridge({ op: 'appleStatus', payload: { state } });
const answer = (result, request = nextId) => onBridge({ op: 'appleFavorite', payload: { request, result } });
const answerUnlike = (result, request = nextId) => onBridge({ op: 'appleLibraryWrite', payload: { request, result } });
const gone = n => ({ action: 'unfavoriteSong', song: String(n) });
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
 window.banana.appleLibraryWrite = window.banana.appleFavorite;
 status(state);
};
const text = () => toastEl.innerHTML;
// The pause before the next song must not run on into a test with a clock of its own.
afterEach(resetFavorites);
// A clock of its own instead of node's: there, clearing a handle left from an earlier test can cancel a timer of this one.
const withTimers = run => {
 const { setTimeout: set, clearTimeout: clear } = globalThis, due = new Map();
 let now = 0, id = 1e9;
 globalThis.setTimeout = (call, ms = 0) => { due.set(++id, { call, at: now + ms }); return id; };
 globalThis.clearTimeout = handle => { if (!due.delete(handle)) clear(handle); };
 const tick = ms => {
  const end = now + ms;
  for (;;) {
   const [handle, timer] = [...due].filter(([, t]) => t.at <= end).sort((a, b) => a[1].at - b[1].at)[0] || [];
   if (!timer) break;
   due.delete(handle); now = timer.at; timer.call();
  }
  now = end;
 };
 try { run(tick); } finally { resetFavorites(); Object.assign(globalThis, { setTimeout: set, clearTimeout: clear }); }
};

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

test('a like or an unlike that Apple took makes Liked songs read the favorites again: at once while open, else when it opens', () => {
 withTimers(tick => {
  setup();
  const asked = [], was = window.banana.appleBrowse;
  window.banana.appleBrowse = payload => { asked.push(payload); return ++nextId; };
  onBridge({ op: 'appleBrowseState', payload: { provider: 'appleMusic', generation: 71, enabled: Object.fromEntries(BROWSE_VIEWS.map(v => [v, v === 'favorites'])) } });
  const list = ensureCol('favorites');
  Object.assign(list, { state: 'done', reqId: null, askedAt: Date.now() });
  AB.pending.clear();
  asked.length = 0;
  try {
   const id = apple(9001);
   toggleLike(id);
   answer('added');
   tick(REREAD_MS);
   assert.equal(list.askedAt, 0, 'the next visit reads them again');
   assert.deepEqual(asked, [], 'nothing is read while another page is open');
   setRoute({ name: 'liked' });
   list.askedAt = Date.now();
   toggleLike(id);
   answerUnlike('refused');
   tick(REREAD_MS);
   assert.deepEqual(asked, [], 'Apple changed nothing');
   toggleLike(id);
   answer('added');
   tick(REREAD_MS);
   assert.deepEqual(asked.map(p => [p.view, p.refresh]), [['favorites', true]]);
  } finally { setRoute({ name: 'home' }); window.banana.appleBrowse = was; }
 });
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

test('an unlike leaves Banana at once, asks Apple Music once, and Undo adds the song again in both', () => {
 withTimers(tick => {
  setup();
  const id = apple(9001);
  toggleLike(id);
  answer('added');
  tick(FAVORITE_GAP_MS);
  toggleLike(id);
  assert.equal(liked(9001), false);
  assert.match(text(), /Removed from Liked songs. Asking Apple Music too/);
  assert.deepEqual(sent, [{ song: '9001' }, gone(9001)]);
  answer('added');
  assert.equal(FAV.sent.on, false, 'an answer to a like is not one to an unlike');
  answerUnlike('removed');
  assert.match(text(), /Removed from Liked songs and your Apple Music favorites.*Undo/);
  toastEl._undo();
  assert.equal(liked(9001), true);
  tick(FAVORITE_GAP_MS);
  assert.deepEqual(sent.slice(2), [{ song: '9001' }]);
  answer('added');
  assert.match(text(), /your Apple Music favorites/);
 });
});

test('whatever Apple answers, the song stays unliked in Banana and the message says what Apple did', () => {
 for (const [result, words, button] of [
  ['refused', /did not accept the change, so your favorites there stay as they are/, 'Undo'], ['appleBusy', /in Banana only. Apple Music is busy/, 'Try again'],
  ['unconfirmed', /did not confirm it/, 'Try again'], ['added', /did not confirm it/, 'Try again'], ['appleUnavailable', /in Banana only. Apple Music isn/, 'Undo'],
  ['notListed', /in Banana only. If it is an Apple Music favorite, remove it there too/, 'Undo']
 ]) {
  setup();
  const id = apple(9001);
  setLiked(id, true);
  toggleLike(id);
  answerUnlike(result);
  assert.equal(liked(9001), false, result);
  assert.equal(saved()['9001'], undefined);
  assert.match(text(), words, result);
  assert.ok(text().includes('>' + button + '<'), result);
  assert.equal(sent.length, 1, 'never sent again by itself');
  toastEl._undo();
  if (button === 'Undo') {
   assert.equal(liked(9001), true);
   assert.equal(sent.length, 1, 'Apple changed nothing, so Undo asks for nothing');
  } else {
   assert.equal(liked(9001), false);
   assert.deepEqual(sent, [gone(9001), gone(9001)]);
  }
 }
});

test('clicks on one heart in a row reach Apple Music in order, and one that was overtaken is not sent', () => {
 withTimers(tick => {
  setup();
  const [first, id] = [9001, 9002].map(apple);
  toggleLike(first);
  toggleLike(id);
  toggleLike(id);
  answer('added');
  tick(FAVORITE_GAP_MS);
  assert.deepEqual(sent, [{ song: '9001' }, gone(9002)], 'the like never left; Apple may still have the song from before');
  answerUnlike('removed');
  tick(FAVORITE_GAP_MS);
  assert.equal(FAV.waiting.length, 0);
  toggleLike(id);
  toggleLike(id);
  toggleLike(id);
  assert.equal(liked(9002), true);
  answer('added');
  tick(FAVORITE_GAP_MS);
  assert.deepEqual(sent.slice(2), [{ song: '9002' }, { song: '9002' }], 'the unlike in between was taken back before it left');
 });
});

test('several unlikes go one after another, one message sums them up, and Undo asks only for what Apple removed', () => {
 withTimers(tick => {
  setup();
  const ids = [9001, 9002, 9003].map(apple);
  for (const id of ids) setLiked(id, true);
  for (const id of ids) setLiked(id, false);
  let drawn = 0;
  sendUnlikes(ids, { after: () => drawn++ });
  answerUnlike('removed');
  tick(FAVORITE_GAP_MS);
  answerUnlike('refused');
  tick(FAVORITE_GAP_MS);
  assert.equal(text(), '');
  answerUnlike('removed');
  assert.deepEqual(sent, [gone(9001), gone(9002), gone(9003)]);
  assert.match(text(), /did not accept the change for 1 song/);
  toastEl._undo();
  assert.equal(drawn, 1);
  assert.deepEqual([9001, 9002, 9003].map(liked), [true, true, true]);
  for (let i = 0; i < 3; i++) { tick(FAVORITE_GAP_MS); answer('added'); }
  assert.deepEqual(sent.slice(3), [{ song: '9001' }, { song: '9003' }]);
 });
});

test('an unlike while Try again of its like is waiting still reaches Apple Music', () => {
 withTimers(tick => {
  setup();
  const [first, id] = [9001, 9002].map(apple);
  toggleLike(id);
  answer('unconfirmed');
  const again = toastEl._undo;
  tick(FAVORITE_GAP_MS);
  toggleLike(first);
  again();
  toggleLike(id);
  answer('added');
  tick(FAVORITE_GAP_MS);
  assert.deepEqual(sent, [{ song: '9002' }, { song: '9001' }, gone(9002)]);
 });
});

// Selects these songs in Up next and clicks Like, which unlikes them when all are liked.
const selection = await import('../../ui/js/selection.js');
const { likeSelected } = await import('../../ui/js/batch.js');
const { S, isLikedSong } = await import('../../ui/js/state.js');
const clickLike = ids => {
 const was = S.up;
 S.up = ids.map((s, i) => ({ song: s, key: 60 + i }));
 try { selection.selectEvery(true); likeSelected(); } finally { selection.clearSel(); S.up = was; }
};
const localSongs = n => Array.from({ length: n }, (_, i) => { const id = 'local-' + i; Lib.songs.set(id, { id, title: 'Local ' + i, artistName: 'Band', albumName: 'Album', durationMs: 180000 }); return id; });

test('Undo of a like of several songs never removes a favorite, because it may be older than the click', () => {
 withTimers(tick => {
  setup();
  const ids = [9001, 9002, 9003].map(apple);
  clickLike(ids);
  answer('added');
  tick(FAVORITE_GAP_MS);
  toastEl._undo();
  assert.deepEqual([9001, 9002, 9003].map(liked), [false, false, false]);
  assert.match(text(), /stay in your favorites there/);
  answer('added');
  tick(FAVORITE_GAP_MS * 4);
  assert.deepEqual(sent, [{ song: '9001' }, { song: '9002' }], 'the third never leaves, and nothing is removed');
  assert.equal(FAV.waiting.length, 0);
 });
});

test('the closing message of a mixed unlike still undoes the whole click', () => {
 for (const [result, words, back] of [['removed', /Removed 5 songs from Liked songs. 2 songs were removed from your Apple Music favorites too/, 2], ['refused', /did not accept the change for 2 songs/, 0], ['unconfirmed', /did not confirm 1 song. 1 song was not sent.*undo and remove them again/, 1], ['appleBusy', /2 songs were not sent to Apple Music, because it is busy/, 0]]) withTimers(tick => {
  setup();
  const locals = localSongs(3), ids = [...locals, ...[9001, 9002].map(apple)];
  assert.equal(locals.length, 3);
  for (const id of ids) setLiked(id, true);
  clickLike(ids);
  assert.equal(ids.some(isLikedSong), false);
  answerUnlike(result);
  tick(FAVORITE_GAP_MS);
  if (FAV.sent) answerUnlike(result);
  assert.match(text(), words, result);
  assert.match(text(), />Undo</, result);
  const before = sent.length;
  toastEl._undo();
  assert.equal(ids.every(isLikedSong), true, result);
  for (let i = 0; i < 3; i++) { tick(FAVORITE_GAP_MS); answer('added'); }
  assert.equal(sent.length - before, back, result + ': Apple is asked only for what it may have removed');
  for (const id of locals) { setLiked(id, false); Lib.songs.delete(id); }
 });
});

test('a refusal does not hide unlikes that were not confirmed, and songs over the limit come back with Undo', () => {
 withTimers(tick => {
  setup();
  const ids = Array.from({ length: FAVORITES_WAITING + 5 }, (_, i) => apple(20000 + i));
  for (const id of ids) setLiked(id, true);
  for (const id of ids) setLiked(id, false);
  sendUnlikes(ids);
  answerUnlike('refused');
  tick(FAVORITE_GAP_MS);
  answerUnlike('unconfirmed');
  assert.match(text(), /Removed 205 songs.*did not accept the change for 1 song. Apple Music did not confirm 1 song. 203 songs were not sent.*Undo/);
  toastEl._undo();
  assert.equal(ids.every(isLikedSong), true);
  tick(FAVORITE_GAP_MS);
  answer('added');
  tick(FAVORITE_GAP_MS * 4);
  assert.deepEqual(sent, [gone(20000), gone(20001), { song: '20001' }]);
 });
});

test('Undo before an unlike was sent leaves the favorite at Apple alone', () => {
 withTimers(tick => {
  setup();
  const ids = [9001, 9002].map(apple);
  for (const id of ids) setLiked(id, true);
  for (const id of ids) setLiked(id, false);
  const group = sendUnlikes(ids);
  likeAgain(ids, group);
  answerUnlike('removed');
  tick(FAVORITE_GAP_MS);
  answer('added');
  tick(FAVORITE_GAP_MS);
  assert.deepEqual(sent, [gone(9001), { song: '9001' }]);
  assert.deepEqual([9001, 9002].map(liked), [true, true]);
 });
});

test('unlikes never reach the next sign-in, and an old Undo or Try again sends nothing there', () => {
 withTimers(tick => {
  for (const lost of ['signedOut', 'recovering']) {
   setup();
   const ids = [9001, 9002].map(apple);
   for (const id of ids) setLiked(id, true);
   for (const id of ids) setLiked(id, false);
   sendUnlikes(ids);
   status(lost);
   assert.match(text(), /did not confirm 1 song/);
   assert.doesNotMatch(text(), /Try again/);
   status('connected');
   tick(FAVORITE_TIMEOUT_MS * 2);
   assert.deepEqual(sent, [gone(9001)], lost);
  }
  for (const [result, back] of [['removed', true], ['unconfirmed', false]]) {
   setup();
   setLiked(apple(9001), true);
   toggleLike(apple(9001));
   answerUnlike(result);
   const old = toastEl._undo;
   status('signedOut');
   status('connected');
   old();
   assert.equal(liked(9001), back);
   assert.equal(sent.length, 1, result);
  }
 });
});

test('nothing but a click takes a favorite back: not setLiked, a refusal, a sign-out, an emptied list or a new connection', () => {
 setup();
 const id = apple(9001);
 toggleLike(id);
 answer('refused');
 assert.equal(liked(9001), false);
 setLiked(id, true);
 setLiked(id, false);
 store.appleLikes['9002'] = { catalog: '9002', title: 'Song', artist: '', album: '', durationMs: 0, likedAt: 1 };
 delete store.appleLikes['9002'];
 status('signedOut');
 status('connected');
 assert.deepEqual(sent, [{ song: '9001' }]);
 assert.equal(FAV.waiting.length, 0);
 assert.equal(sendUnlikes([]), null);
 setLiked(id, true);
 assert.equal(sendUnlikes([id]), null, 'a song that is still liked is never removed');
});

test('without a connection, or without the host message, an unlike stays in Banana as before', () => {
 setup('signedOut');
 setLiked(apple(9001), true);
 toggleLike(apple(9001));
 assert.match(text(), /Removed from Liked songs</);
 setup();
 window.banana.appleLibraryWrite = undefined;
 setLiked(apple(9001), true);
 toggleLike(apple(9001));
 assert.equal(liked(9001), false);
 assert.match(text(), /Removed from Liked songs</);
 assert.deepEqual(sent, []);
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

test('a refused like does not hide that later ones were not confirmed', () => {
 withTimers(tick => {
  setup();
  const ids = [9001, 9002, 9003].map(apple);
  for (const id of ids) setLiked(id, true);
  sendLikes(ids);
  answer('refused');
  tick(FAVORITE_GAP_MS);
  answer('unconfirmed');
  assert.match(text(), /1 song could not be liked.*2 other songs are liked in Banana, but not confirmed by Apple Music.*Keep in Banana/);
 });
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
 assert.equal(streamedLikeLabel(s, true), 'Unlike Song 9001 in Banana and on Apple Music');
 status('signedOut');
 assert.equal(streamedLikeLabel(s, true), 'Unlike Song 9001 in Banana');
 assert.equal(unlikesGoToApple(s), false);
 assert.equal(streamedLikeLabel(s, false), 'Like Song 9001 in Banana');
});

test('answers are checked before they are used', () => {
 assert.equal(WIRE.in.favorite, 'appleFavorite');
 assert.deepEqual(cleanFavorite({ request: 3, result: 'added' }), { request: 3, result: 'added' });
 assert.deepEqual(cleanFavorite({ request: 3, result: '<b>' }), { request: 3, result: 'unconfirmed' });
 for (const bad of [null, [], {}, { request: -1, result: 'added' }, { request: '3', result: 'added' }]) assert.equal(cleanFavorite(bad), null);
});
