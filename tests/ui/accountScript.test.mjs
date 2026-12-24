// The account page script (crates/banana-desktop/assets/account/account.js) against stand-in like lists: which changes
// it tells the host, and how it places likes from the website. All data here is synthetic.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';

const source = readFileSync(new URL('../../crates/banana-desktop/assets/account/account.js', import.meta.url), 'utf8');
const LOAD = 'import("/js/state.js"), import("/js/actions.js"),';
assert.ok(source.includes(LOAD), 'the script loads the page modules this way');

function page() {
 const sent = [];
 const intervals = [];
 const store = { likes: new Set(), appleLikes: {}, scLikes: {} };
 const Lib = { data: {}, songs: new Map() };
 const state = {
  store, Lib, APPLE_LIKES_MAX: 3,
  artistName: s => s.artistName || '', albumTitle: s => s.albumName || '',
  nextAppleLikeAt: list => Math.max(0, ...Object.values(list).map(r => r.likedAt)) + 1,
  trimAppleLikes(list = store.appleLikes) {
   const keys = Object.keys(list).sort((a, b) => list[a].likedAt - list[b].likedAt);
   for (const k of keys.slice(0, Math.max(0, keys.length - 3))) delete list[k];
  },
  ensureAppleLikeSongs() {}, ensureScLikeSongs() {}, save() {}
 };
 const actions = { setLiked(id, on) { if (on) store.likes.add(id); else store.likes.delete(id); }, drawHearts() {} };
 const context = {
  __modules: [state, actions],
  document: { readyState: 'complete', querySelector: () => null, addEventListener() {}, documentElement: { dataset: {} }, adoptedStyleSheets: [], activeElement: null },
  CSSStyleSheet: class { replaceSync() {} },
  setInterval: f => { intervals.push(f); return 0; }, setTimeout: () => 0,
  ipc: { postMessage: text => sent.push(JSON.parse(text).payload) },
  Date, Math, Number, String, JSON, Object, Array, Map, Set, Promise, Infinity, RegExp
 };
 context.window = context;
 vm.runInNewContext(source.replace(LOAD, 'Promise.resolve(__modules[0]), Promise.resolve(__modules[1]),'), context);
 const tick = () => new Promise(r => setTimeout(r, 0));
 return {
  sent, store, Lib,
  status: s => context.window.__bananaAccount({ available: true, state: 'signedIn', sync: true, ...s }),
  async watch() { await intervals[0](); await tick(); },
  likes: () => sent.filter(p => p.do === 'likes').flatMap(p => p.changes),
  tick
 };
}

const apple = (n, likedAt) => [String(n), { catalog: String(n), title: 'Song ' + n, artist: 'Band', album: '', durationMs: 200000, likedAt }];

test('a full Apple Music list dropping its oldest like is not an unlike', async () => {
 const p = page();
 p.store.appleLikes = Object.fromEntries([apple(1, 10), apple(2, 20), apple(3, 30)]);
 p.status({});
 await p.watch();
 // Banana likes a fourth song: the list keeps the newest three.
 p.store.appleLikes['4'] = apple(4, 40)[1];
 delete p.store.appleLikes['1'];
 await p.watch();
 assert.deepEqual(p.likes().map(c => [c.ref, c.liked]), [['4', true]]);
});

test('a real unlike still goes, also of the oldest one', async () => {
 const p = page();
 p.store.appleLikes = Object.fromEntries([apple(1, 10), apple(2, 20), apple(3, 30)]);
 p.status({});
 await p.watch();
 delete p.store.appleLikes['1'];
 await p.watch();
 assert.deepEqual(p.likes().map(c => [c.ref, c.liked]), [['1', false]]);
});

test('every site like handed over is answered, also one with no place on this PC', async () => {
 const p = page();
 p.Lib.songs.set('l.1', { id: 'l.1', title: 'Here', artistName: 'Band', durationMs: 100000, identity: { local: 'l.1' } });
 p.status({ likesIn: [
  { songId: 'aaaaaaaaaa', liked: true, song: { title: 'Here', artist: 'Band', lengthMs: 101000, source: 'pc' } },
  { songId: 'bbbbbbbbbb', liked: true, song: { title: 'Not on this PC', artist: 'Band', source: 'pc' } }
 ] });
 await p.tick(); await p.tick();
 assert.ok(p.store.likes.has('l.1'));
 assert.deepEqual(p.sent.filter(m => m.do === 'applied').flatMap(m => m.ids), ['aaaaaaaaaa', 'bbbbbbbbbb']);
});

test('an unlike on the site of a SoundCloud like made in Banana finds that song by its key, not by its title', async () => {
 const p = page();
 const link = 'https://soundcloud.com/band/here';
 p.store.scLikes[link] = { title: 'Here', artist: 'Band', durationMs: 100000, likedAt: 5 };
 p.Lib.songs.set('l.1', { id: 'l.1', title: 'Here', artistName: 'Band', durationMs: 100000, identity: { local: 'l.1' } });
 p.store.likes.add('l.1');
 p.status({ likesIn: [{ songId: 'cccccccccc', liked: false, key: 'soundcloud:' + link, song: { title: 'Here', artist: 'Band', source: 'pc' } }] });
 await p.tick(); await p.tick();
 assert.equal(p.store.scLikes[link], undefined);
 assert.ok(p.store.likes.has('l.1'), 'the PC song with the same title keeps its like');
});
