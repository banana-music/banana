'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const { createController } = require('../web/controller');
const P = require('../lib/protocol');

function setup(overrides = {}, extraDeps = {}) {
  const sent = [];
  const calls = [];
  const listeners = {};
  const music = {
    isAuthorized: false,
    playbackState: 0,
    volume: 1,
    nowPlayingItemIndex: -1,
    nowPlayingItem: null,
    queue: { items: [] },
    currentPlaybackTime: 0,
    currentPlaybackDuration: 0,
    addEventListener(name, fn) {
      (listeners[name] = listeners[name] || []).push(fn);
    },
    async authorize() {
      calls.push(['authorize']);
      this.isAuthorized = true;
      return 'SECRET-USER-TOKEN-MUST-NOT-APPEAR';
    },
    async unauthorize() {
      calls.push(['unauthorize']);
      this.isAuthorized = false;
    },
    async setQueue(o) {
      calls.push(['setQueue', o]);
      this.queue = { items: o.songs.map((id) => ({ id, attributes: { name: 'N' + id, artistName: 'Ar', durationInMillis: 1000 } })) };
      this.nowPlayingItemIndex = o.startWith || 0;
      this.nowPlayingItem = this.queue.items[this.nowPlayingItemIndex];
    },
    async play() { calls.push(['play']); },
    async pause() { calls.push(['pause']); },
    async skipToNextItem() { calls.push(['next']); },
    async skipToPreviousItem() { calls.push(['previous']); },
    async seekToTime(s) { calls.push(['seek', s]); this.currentPlaybackTime = s; },
    api: {
      async music(path, params) {
        calls.push(['api', path, params]);
        if (path.includes('fail')) throw Object.assign(new Error('forbidden'), { status: 403 });
        return { data: { data: [{ id: '1' }] } };
      },
    },
    ...overrides,
  };
  const MK = {
    version: '3.0.0',
    async configure(o) {
      calls.push(['configure', o.app]);
      if (o.developerToken === 'bad') throw new Error('Invalid token.');
      return music;
    },
    getInstance: () => music,
  };
  let clock = 0;
  const ctl = createController({ getMusicKit: () => MK, send: (op, payload, replyTo) => sent.push({ op, payload, replyTo }), now: () => clock, ...extraDeps });
  const fire = (name, arg) => (listeners[name] || []).forEach((fn) => fn(arg));
  return { ctl, sent, calls, music, fire, tick: (ms) => { clock += ms; }, MK };
}
const TOKEN = ['aaaaaaaaaaaaaaaa1', 'bbbbbbbbbbbbbbbb2', 'cccccccccccccccc3'].join('.');
const configure = (ctl) => ctl.handleCommand({ id: 1, op: 'configure', payload: { developerToken: TOKEN, appName: 'Banana', appBuild: '9' } });

test('every outbound event is valid for the host protocol', async () => {
  const t = setup();
  await configure(t.ctl);
  await t.ctl.handleCommand({ id: 2, op: 'setQueue', payload: { ids: ['1', '2'], startIndex: 1 } });
  t.music.playbackState = 2;
  t.fire('playbackStateDidChange');
  t.music.currentPlaybackTime = 3;
  t.tick(500);
  t.fire('playbackTimeDidChange');
  await t.ctl.handleCommand({ id: 3, op: 'getState', payload: {} });
  await t.ctl.handleCommand({ id: 4, op: 'apiRequest', payload: { path: '/v1/me/library/songs' } });
  t.ctl.reportViolation('script-src-elem', 'https://evil.example/x.js');
  assert.ok(t.sent.length > 8);
  for (const e of t.sent) assert.equal(P.encodeEvent(e.op, e.payload, e.replyTo).ok, true, JSON.stringify(e));
});

test('configure passes the token to MusicKit once and echoes nothing', async () => {
  const t = setup();
  await configure(t.ctl);
  assert.deepEqual(t.calls[0], ['configure', { name: 'Banana', build: '9' }]);
  assert.equal(JSON.stringify(t.sent).includes(TOKEN), false);
  assert.deepEqual(t.sent[0], { op: 'authStatus', payload: { configured: true, state: 'signedOut' }, replyTo: undefined });
  await configure(t.ctl);
  assert.equal(t.sent.at(-1).payload.code, 'already-configured');
  assert.equal(t.sent.at(-1).replyTo, 1);
  assert.equal(JSON.stringify(t.sent).includes(TOKEN), false);
});

test('configure failure is reported without crashing and without the token', async () => {
  const t = setup();
  await t.ctl.handleCommand({ id: 5, op: 'configure', payload: { developerToken: 'bad', appName: 'B', appBuild: '1' } });
  assert.deepEqual(t.sent[0].payload.code, 'configure-failed');
  assert.equal(t.sent[0].replyTo, 5);
  await t.ctl.handleCommand({ id: 6, op: 'play', payload: {} });
  assert.equal(t.sent.at(-1).payload.code, 'not-configured');
});

test('MusicKit missing is a clean error', async () => {
  const sent = [];
  const ctl = createController({ getMusicKit: () => undefined, send: (op, payload, replyTo) => sent.push({ op, payload, replyTo }) });
  await ctl.handleCommand({ id: 1, op: 'configure', payload: { developerToken: TOKEN, appName: 'B', appBuild: '1' } });
  assert.equal(sent[0].payload.code, 'musickit-unavailable');
});

test('authorize reports states and never exposes the music user token', async () => {
  const t = setup();
  await configure(t.ctl);
  t.sent.length = 0;
  await t.ctl.handleCommand({ id: 2, op: 'authorize', payload: {} });
  assert.deepEqual(t.sent.map((e) => e.payload.state), ['authorizing', 'signedIn']);
  assert.equal(JSON.stringify(t.sent).includes('SECRET-USER-TOKEN'), false);
  await t.ctl.handleCommand({ id: 3, op: 'signOut', payload: {} });
  assert.equal(t.sent.at(-1).payload.state, 'signedOut');
});

test('the final authStatus of an authorize names the command it answers', async () => {
  // So the host can tell a late answer to an attempt it already ended from the answer to the attempt under way.
  const ok = setup();
  await configure(ok.ctl);
  ok.sent.length = 0;
  await ok.ctl.handleCommand({ id: 7, op: 'authorize', payload: {} });
  assert.deepEqual(ok.sent.map((e) => [e.payload.state, e.replyTo]), [['authorizing', undefined], ['signedIn', 7]]);
  const failed = setup({ async authorize() { throw new Error('user closed the popup'); } });
  await configure(failed.ctl);
  failed.sent.length = 0;
  await failed.ctl.handleCommand({ id: 8, op: 'authorize', payload: {} });
  assert.deepEqual(failed.sent.map((e) => [e.payload.state || e.payload.code, e.replyTo]), [['authorizing', undefined], ['failed', 8], ['auth-failed', 8]]);
});

test('a second authorize while one is open joins it instead of opening another window', async () => {
  // Sol and Security (55a294c): after the host's deadline the card offers Sign in again while MusicKit's window may still be
  // open. The new authorize waits for that window, and each command gets its own final answer.
  let settle;
  const t = setup({
    authorize() {
      t.calls.push(['authorize']);
      return new Promise((resolve, reject) => { settle = { resolve, reject }; });
    },
  });
  await configure(t.ctl);
  t.sent.length = 0;
  const first = t.ctl.handleCommand({ id: 7, op: 'authorize', payload: {} });
  t.tick(6 * 60 * 1000);
  const second = t.ctl.handleCommand({ id: 8, op: 'authorize', payload: {} });
  await new Promise((r) => setImmediate(r));
  assert.equal(t.calls.filter((c) => c[0] === 'authorize').length, 1, 'one window');
  t.music.isAuthorized = true;
  settle.resolve('SECRET-USER-TOKEN-MUST-NOT-APPEAR');
  await Promise.all([first, second]);
  const finals = t.sent.filter((e) => e.op === 'authStatus' && e.replyTo !== undefined).map((e) => [e.payload.state, e.replyTo]);
  assert.deepEqual(finals.sort((a, b) => a[1] - b[1]), [['signedIn', 7], ['signedIn', 8]]);
  // Settled: the next authorize asks MusicKit again.
  const third = t.ctl.handleCommand({ id: 9, op: 'authorize', payload: {} });
  await new Promise((r) => setImmediate(r));
  assert.equal(t.calls.filter((c) => c[0] === 'authorize').length, 2);
  settle.reject(new Error('closed'));
  await third;
  assert.deepEqual(t.sent.filter((e) => e.replyTo === 9).map((e) => e.payload.state || e.payload.code), ['failed', 'auth-failed']);
});

test('an authorize that never settles is given up after a bound, so sign in is not blocked for good', async () => {
  const t = setup({
    authorize() {
      t.calls.push(['authorize']);
      return new Promise(() => {});
    },
  });
  await configure(t.ctl);
  t.ctl.handleCommand({ id: 7, op: 'authorize', payload: {} });
  t.tick(10 * 60 * 1000 - 1);
  t.ctl.handleCommand({ id: 8, op: 'authorize', payload: {} });
  await new Promise((r) => setImmediate(r));
  assert.equal(t.calls.filter((c) => c[0] === 'authorize').length, 1);
  t.tick(1);
  t.ctl.handleCommand({ id: 9, op: 'authorize', payload: {} });
  await new Promise((r) => setImmediate(r));
  assert.equal(t.calls.filter((c) => c[0] === 'authorize').length, 2);
});

test('authorize failure becomes authStatus failed plus an error', async () => {
  const t = setup({ async authorize() { throw new Error('user closed the popup'); } });
  await configure(t.ctl);
  t.sent.length = 0;
  await t.ctl.handleCommand({ id: 2, op: 'authorize', payload: {} });
  assert.deepEqual(t.sent.map((e) => e.payload.state || e.payload.code), ['authorizing', 'failed', 'auth-failed']);
});

test('transport commands map onto MusicKit', async () => {
  const t = setup();
  await configure(t.ctl);
  await t.ctl.handleCommand({ id: 2, op: 'setQueue', payload: { ids: ['10', '20', '30'], startIndex: 2 } });
  assert.deepEqual(t.calls.find((c) => c[0] === 'setQueue')[1], { songs: ['10', '20', '30'], startWith: 2, startPlaying: false });
  for (const op of ['play', 'pause', 'next', 'previous']) await t.ctl.handleCommand({ id: 3, op, payload: {} });
  await t.ctl.handleCommand({ id: 4, op: 'seek', payload: { s: 42 } });
  await t.ctl.handleCommand({ id: 5, op: 'volume', payload: { level: 0.25 } });
  assert.deepEqual(t.calls.slice(2).map((c) => c[0]), ['play', 'pause', 'next', 'previous', 'seek']);
  assert.equal(t.music.volume, 0.25);
  const np = t.sent.filter((e) => e.op === 'nowPlaying').at(-1).payload;
  assert.deepEqual([np.id, np.title], ['30', 'N30']);
});

test('MusicKit events become state, nowPlaying, queue, time and error events', async () => {
  const t = setup();
  await configure(t.ctl);
  t.sent.length = 0;
  t.music.playbackState = 3;
  t.fire('playbackStateDidChange');
  assert.equal(t.sent.at(-1).payload.playback, 'paused');
  t.music.playbackState = 99;
  t.fire('playbackStateDidChange');
  assert.equal(t.sent.at(-1).payload.playback, 'idle');
  t.music.nowPlayingItem = { id: '7', attributes: { name: 'Song', artistName: 'Art', albumName: 'Alb', durationInMillis: 2000, artwork: { url: 'https://is1-ssl.mzstatic.com/x/{w}x{h}bb.{f}' } } };
  t.music.nowPlayingItemIndex = 0;
  t.music.queue = { items: [t.music.nowPlayingItem] };
  t.fire('nowPlayingItemDidChange');
  const np = t.sent.find((e) => e.op === 'nowPlaying').payload;
  assert.equal(np.artworkUrl, 'https://is1-ssl.mzstatic.com/x/300x300bb.jpg');
  assert.equal(t.sent.some((e) => e.op === 'queue'), true);
  t.music.nowPlayingItem = null;
  t.fire('nowPlayingItemDidChange');
  assert.deepEqual(t.sent.filter((e) => e.op === 'nowPlaying').at(-1).payload, { id: null });
  t.fire('mediaPlaybackError', new Error('decode failed'));
  assert.equal(t.sent.at(-1).payload.code, 'playback-failed');
});

test('time events are throttled', async () => {
  const t = setup();
  await configure(t.ctl);
  t.sent.length = 0;
  t.tick(300);
  for (let i = 0; i < 20; i++) {
    t.music.currentPlaybackTime = i * 0.05;
    t.tick(10);
    t.fire('playbackTimeDidChange');
  }
  assert.equal(t.sent.filter((e) => e.op === 'time').length, 1);
  t.tick(1000);
  t.music.currentPlaybackTime = 5;
  t.fire('playbackTimeDidChange');
  assert.equal(t.sent.filter((e) => e.op === 'time').length, 2);
});

test('apiRequest returns data or a bounded failure, always tied to the command id', async () => {
  const t = setup();
  await configure(t.ctl);
  t.sent.length = 0;
  await t.ctl.handleCommand({ id: 8, op: 'apiRequest', payload: { path: '/v1/me/library/songs', params: { limit: 5 } } });
  assert.deepEqual(t.sent[0], { op: 'apiResult', payload: { ok: true, data: { data: [{ id: '1' }] } }, replyTo: 8 });
  assert.deepEqual(t.calls.at(-1), ['api', '/v1/me/library/songs', { limit: 5 }]);
  await t.ctl.handleCommand({ id: 9, op: 'apiRequest', payload: { path: '/v1/me/fail' } });
  assert.deepEqual(t.sent[1], { op: 'apiResult', payload: { ok: false, code: 'api-failed', status: 403 }, replyTo: 9 });
});

test('an apiRequest answer the host would refuse for its size is a small refusal that carries the command id', async () => {
  // 100000 euro signs are 100000 characters (under the preload's character check) but 300000 UTF-8 bytes (over the host's limit).
  const answers = { huge: 'x'.repeat(400000), multibyte: '\u20ac'.repeat(100000), fine: 'ab '.repeat(70000), cyclic: null };
  answers.cyclic = {};
  answers.cyclic.self = answers.cyclic;
  const t = setup({
    api: {
      async music(path) {
        return { data: { data: [{ id: '1', blob: answers[path.split('/').pop()] }] } };
      },
    },
  });
  await configure(t.ctl);
  t.sent.length = 0;
  let id = 20;
  for (const name of ['huge', 'multibyte', 'cyclic']) {
    id += 1;
    await t.ctl.handleCommand({ id, op: 'apiRequest', payload: { path: `/v1/me/${name}` } });
    const last = t.sent.at(-1);
    assert.equal(last.op, 'error', name);
    assert.deepEqual([last.payload.code, last.replyTo], ['response-too-large', id], name);
    assert.ok(P.encodeEvent(last.op, last.payload, last.replyTo).ok, name);
    assert.ok(Buffer.byteLength(JSON.stringify(last)) < 400, 'the refusal is small');
  }
  // A large answer that fits is sent as it is, and the host accepts the line.
  await t.ctl.handleCommand({ id: 99, op: 'apiRequest', payload: { path: '/v1/me/fine' } });
  const fine = t.sent.at(-1);
  assert.deepEqual([fine.op, fine.replyTo], ['apiResult', 99]);
  assert.equal(P.encodeEvent(fine.op, fine.payload, fine.replyTo).ok, true);
});

test('the size check sits at the edge of its limit, which the host accepts', async () => {
  const limit = 250 * 1024;
  const base = Buffer.byteLength(JSON.stringify({ op: 'apiResult', payload: { ok: true, data: { pad: '' } }, replyTo: 7 }));
  for (const [delta, expected] of [[-1, 'apiResult'], [0, 'apiResult'], [1, 'error']]) {
    const pad = 'ab '.repeat(limit).slice(0, limit - base + delta);
    const t = setup({ api: { async music() { return { data: { pad } }; } } });
    await configure(t.ctl);
    t.sent.length = 0;
    await t.ctl.handleCommand({ id: 7, op: 'apiRequest', payload: { path: '/v1/me/x' } });
    const e = t.sent.at(-1);
    assert.equal(e.op, expected, String(delta));
    assert.equal(e.replyTo, 7);
    assert.equal(P.encodeEvent(e.op, e.payload, e.replyTo).ok, true, String(delta));
  }
});

test('CSP violations report the directive and host only', async () => {
  const t = setup();
  t.ctl.reportViolation('connect-src', 'https://evil.example/path?token=abc');
  assert.equal(t.sent[0].payload.message, 'connect-src evil.example');
  t.ctl.reportViolation('script-src', 'inline');
  assert.equal(t.sent[1].payload.message, 'script-src inline');
});

// ---------- player command ordering ----------

function deferred() {
  let resolve;
  let reject;
  const promise = new Promise((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}
const flush = () => new Promise((r) => setImmediate(r));

function slowSeek(extra = {}) {
  const log = [];
  const gate = deferred();
  const t = setup({
    async seekToTime(s) {
      log.push('seek:start');
      await gate.promise;
      this.currentPlaybackTime = s;
      log.push('seek:end');
    },
    async play() { log.push('play:start'); },
    async pause() { log.push('pause:start'); },
    async skipToNextItem() { log.push('next:start'); },
    ...extra,
  });
  return { t, log, gate };
}

test('play starts only after the seek before it has finished', async () => {
  const { t, log, gate } = slowSeek();
  await configure(t.ctl);
  const seek = t.ctl.handleCommand({ id: 2, op: 'seek', payload: { s: 30.5 } });
  const play = t.ctl.handleCommand({ id: 3, op: 'play', payload: {} });
  await flush();
  assert.deepEqual(log, ['seek:start'], 'play waits while the seek is pending');
  gate.resolve();
  await Promise.all([seek, play]);
  assert.deepEqual(log, ['seek:start', 'seek:end', 'play:start']);
});

test('a pause sent during a slow seek lands after it and is not lost', async () => {
  const { t, log, gate } = slowSeek();
  await configure(t.ctl);
  const all = [
    t.ctl.handleCommand({ id: 2, op: 'seek', payload: { s: 10 } }),
    t.ctl.handleCommand({ id: 3, op: 'play', payload: {} }),
    t.ctl.handleCommand({ id: 4, op: 'pause', payload: {} }),
    t.ctl.handleCommand({ id: 5, op: 'next', payload: {} }),
  ];
  await flush();
  gate.resolve();
  await Promise.all(all);
  assert.deepEqual(log, ['seek:start', 'seek:end', 'play:start', 'pause:start', 'next:start']);
});

test('a failing player command is reported and does not wedge the ones behind it', async () => {
  const { t, log } = slowSeek({
    async seekToTime() {
      log.push('seek:start');
      throw new Error('seek failed');
    },
  });
  await configure(t.ctl);
  const seek = t.ctl.handleCommand({ id: 2, op: 'seek', payload: { s: 10 } });
  const play = t.ctl.handleCommand({ id: 3, op: 'play', payload: {} });
  await Promise.all([seek, play]);
  assert.deepEqual(log, ['seek:start', 'play:start']);
  const failure = t.sent.find((e) => e.op === 'error' && e.replyTo === 2);
  assert.equal(failure.payload.code, 'playback-failed');
});

test('a player command that never settles is given up on after the timeout', async () => {
  const log = [];
  const t = setup({
    async seekToTime() { log.push('seek:start'); await new Promise(() => {}); },
    async play() { log.push('play:start'); },
  });
  const ctl = createController({
    getMusicKit: () => t.MK,
    send: (op, payload, replyTo) => t.sent.push({ op, payload, replyTo }),
    commandTimeoutMs: 20,
  });
  await configure(ctl);
  ctl.handleCommand({ id: 2, op: 'seek', payload: { s: 10 } });
  await ctl.handleCommand({ id: 3, op: 'play', payload: {} });
  assert.deepEqual(log, ['seek:start', 'play:start']);
});

test('sign-in and API requests are not queued behind a pending seek', async () => {
  const { t, log, gate } = slowSeek();
  await configure(t.ctl);
  const seek = t.ctl.handleCommand({ id: 2, op: 'seek', payload: { s: 10 } });
  await t.ctl.handleCommand({ id: 3, op: 'authorize', payload: {} });
  await t.ctl.handleCommand({ id: 4, op: 'apiRequest', payload: { path: '/v1/me/library/songs' } });
  assert.ok(t.calls.some((c) => c[0] === 'authorize') && t.calls.some((c) => c[0] === 'api'));
  assert.deepEqual(log, ['seek:start']);
  gate.resolve();
  await seek;
});

test('the timeout of a command starts when its slot begins, not when it was queued', async () => {
  const log = [];
  const playGate = deferred();
  const t = setup({
    async seekToTime() { log.push('seek:start'); await new Promise(() => {}); },
    async play() { log.push('play:start'); await playGate.promise; log.push('play:end'); },
    async pause() { log.push('pause:start'); },
  });
  const ctl = createController({
    getMusicKit: () => t.MK,
    send: (op, payload, replyTo) => t.sent.push({ op, payload, replyTo }),
    commandTimeoutMs: 100,
  });
  await configure(ctl);
  // All three arrive together. The seek hangs and is given up on after 100 ms; play then starts and is still pending.
  ctl.handleCommand({ id: 2, op: 'seek', payload: { s: 10 } });
  ctl.handleCommand({ id: 3, op: 'play', payload: {} });
  const pause = ctl.handleCommand({ id: 4, op: 'pause', payload: {} });
  await new Promise((r) => setTimeout(r, 150));
  // 150 ms after queueing, play has been running for about 50 ms of its own 100 ms: pause must still wait.
  assert.deepEqual(log, ['seek:start', 'play:start']);
  playGate.resolve();
  await pause;
  assert.deepEqual(log, ['seek:start', 'play:start', 'play:end', 'pause:start']);
});

// ---------- closed Home/Library reads ----------

test('browseRequest calls MusicKit with only the closed typed endpoints and no credential reaches the bridge', async () => {
  const apiCalls = [];
  const t = setup({
    api: {
      async music(path, params) {
        apiCalls.push([path, params]);
        return { data: { echo: path } };
      },
    },
  });
  await configure(t.ctl);
  await t.ctl.handleCommand({ id: 2, op: 'authorize', payload: {} });
  t.sent.length = 0;
  const cases = [
    [{ shape: 'recommendations' }, '/v1/me/recommendations', { limit: 2, offset: 0 }],
    [{ shape: 'recommendationContents', id: 'rec.group1', language: 'pt-BR' }, '/v1/me/recommendations/rec.group1/contents', { limit: 10, offset: 0, l: 'pt-BR' }],
    [{ shape: 'recentPlayed' }, '/v1/me/recent/played', { types: 'albums,library-albums,playlists,library-playlists', limit: 10, offset: 0 }],
    [{ shape: 'recentTracks', limit: 30, offset: 25 }, '/v1/me/recent/played/tracks', { types: 'songs,library-songs', limit: 30, offset: 25 }],
    [{ shape: 'heavyRotation' }, '/v1/me/history/heavy-rotation', { limit: 8, offset: 0 }],
    [{ shape: 'recentlyAdded' }, '/v1/me/library/recently-added', { limit: 25, offset: 0 }],
    [{ shape: 'librarySongs' }, '/v1/me/library/songs', { limit: 25, offset: 0 }],
    [{ shape: 'libraryAlbums' }, '/v1/me/library/albums', { limit: 25, offset: 0 }],
    [{ shape: 'libraryArtists' }, '/v1/me/library/artists', { include: 'catalog', limit: 25, offset: 0 }],
    [{ shape: 'libraryPlaylists' }, '/v1/me/library/playlists', { limit: 25, offset: 0 }],
    [{ shape: 'libraryPlaylistTracks', id: 'p.123', limit: 100, offset: 25 }, '/v1/me/library/playlists/p.123/tracks', { limit: 100, offset: 25 }],
    [{ shape: 'libraryAlbumTracks', id: 'l.abc' }, '/v1/me/library/albums/l.abc/tracks', { limit: 25, offset: 0 }],
    [{ shape: 'libraryArtistAlbums', id: 'r.abc', limit: 100, offset: 25 }, '/v1/me/library/artists/r.abc/albums', { limit: 100, offset: 25 }],
    [{ shape: 'catalogAlbumTracks', storefront: 'us', id: '1440857781' }, '/v1/catalog/us/albums/1440857781/tracks', { limit: 25, offset: 0 }],
    [{ shape: 'catalogArtistAlbums', storefront: 'us', id: '1440857781' }, '/v1/catalog/us/artists/1440857781/albums', { limit: 25, offset: 0 }],
    [{ shape: 'catalogPlaylistTracks', storefront: 'gb', id: 'pl.u-123.abc' }, '/v1/catalog/gb/playlists/pl.u-123.abc/tracks', { limit: 25, offset: 0 }],
    [{ shape: 'genres', storefront: 'us' }, '/v1/catalog/us/genres', { limit: 20, offset: 0 }],
    [{ shape: 'charts', storefront: 'us', genre: '14', limit: 200, offset: 50, language: 'en-US' }, '/v1/catalog/us/charts', { types: 'songs', chart: 'most-played', genre: '14', limit: 200, offset: 50, l: 'en-US' }],
  ];
  let id = 10;
  for (const [payload, path, params] of cases) {
    id += 1;
    const parsed = P.parseCommand(JSON.stringify({ v: 1, id, op: 'browseRequest', payload }));
    assert.equal(parsed.ok, true, JSON.stringify(payload));
    await t.ctl.handleCommand({ id, op: parsed.op, payload: parsed.payload });
    assert.deepEqual(apiCalls.at(-1), [path, params], payload.shape);
    const event = t.sent.at(-1);
    assert.deepEqual(event, { op: 'apiResult', payload: { ok: true, data: { echo: path } }, replyTo: id });
    const line = P.encodeEvent(event.op, event.payload, event.replyTo);
    assert.equal(line.ok, true);
    for (const secret of [TOKEN, 'SECRET-USER-TOKEN-MUST-NOT-APPEAR', 'aaaaaaaaaaaaaaaa1', 'Authorization', 'Bearer', 'developerToken']) {
      assert.equal(line.line.includes(secret), false, `${payload.shape}: ${secret}`);
    }
  }
  for (const secret of [TOKEN, 'SECRET-USER-TOKEN-MUST-NOT-APPEAR']) {
    assert.equal(JSON.stringify(t.sent).includes(secret), false);
  }
});

test('a failed setQueue keeps the previous queue stale so a following play never starts it', async () => {
  const calls = [];
  let fail = true;
  const t = setup({
    async setQueue(o) {
      calls.push(['setQueue', o.songs]);
      if (fail) throw new Error('CONTENT_RESTRICTED');
      this.queue = { items: o.songs.map((id) => ({ id })) };
    },
    async play() { calls.push(['play']); },
  });
  await configure(t.ctl);
  t.sent.length = 0;
  await t.ctl.handleCommand({ id: 2, op: 'setQueue', payload: { ids: ['restricted'] } });
  assert.equal(t.sent.at(-1).payload.code, 'playback-failed');
  // The engine's following play command arrives after the failed load: it must not play the old queue.
  await t.ctl.handleCommand({ id: 3, op: 'play', payload: {} });
  assert.deepEqual(calls, [['setQueue', ['restricted']]], 'play was refused and the old queue never started');
  // The refusal is not a page failure: player-load-failed would make the host reload the page and drop Apple Music.
  assert.equal(t.sent.at(-1).payload.code, 'queue-not-loaded');
  assert.equal(t.sent.at(-1).replyTo, 3);
  assert.equal(t.sent.some((e) => e.payload && e.payload.code === 'player-load-failed'), false);
  // A new successful queue clears the stale state and plays normally.
  fail = false;
  await t.ctl.handleCommand({ id: 4, op: 'setQueue', payload: { ids: ['next'] } });
  await t.ctl.handleCommand({ id: 5, op: 'play', payload: {} });
  assert.deepEqual(calls, [['setQueue', ['restricted']], ['setQueue', ['next']], ['play']]);
});

test('a restricted queue reports MusicKit reason and web restrictions flag, and the refused play stays encodable', async () => {
  // MusicKit's own reason code leads the message, and a CONTENT_RESTRICTED reports its web restrictions flag state.
  for (const [flag, note] of [[true, ' [web restrictions flag on]'], [false, ' [web restrictions flag off]'], [undefined, '']]) {
    const t = setup({
      async setQueue() {
        throw Object.assign(new Error('Content restricted'), { errorCode: 'CONTENT_RESTRICTED', reason: 'CONTENT_RESTRICTED' });
      },
    });
    // Read-only flag: keep the forced-off step from changing the state this formatting check observes.
    Object.defineProperty(t.music, 'restrictedEnabled', { configurable: true, get: () => flag });
    await configure(t.ctl);
    t.sent.length = 0;
    await t.ctl.handleCommand({ id: 2, op: 'setQueue', payload: { ids: ['1'] } });
    const failed = t.sent.find((e) => e.replyTo === 2);
    assert.equal(failed.payload.code, 'playback-failed');
    assert.equal(failed.payload.message, 'CONTENT_RESTRICTED: Content restricted' + note, String(flag));
    assert.equal(P.encodeEvent('error', failed.payload, 2).ok, true);
    await t.ctl.handleCommand({ id: 3, op: 'play', payload: {} });
    const refused = t.sent.find((e) => e.replyTo === 3);
    assert.deepEqual([refused.op, refused.payload.code], ['error', 'queue-not-loaded']);
    assert.equal(P.encodeEvent('error', refused.payload, 3).ok, true, 'the helper protocol accepts the new refusal code');
  }
  // A MusicKit event without a reason keeps its plain message; a message already led by its reason is not doubled.
  const t = setup();
  await configure(t.ctl);
  t.sent.length = 0;
  t.fire('mediaPlaybackError', new Error('something odd'));
  t.fire('mediaPlaybackError', Object.assign(new Error('CONTENT_UNAVAILABLE: gone'), { errorCode: 'CONTENT_UNAVAILABLE' }));
  t.fire('mediaPlaybackError', Object.assign(new Error('x'), { errorCode: 'not a code' }));
  assert.deepEqual(t.sent.map((e) => e.payload.message), ['something odd', 'CONTENT_UNAVAILABLE: gone', 'x']);
});

/* MusicKit v3's explicit content flag as its bundle implements it: Apple's sign-in answer is saved as itre ('1' or '0');
   without one the getter guesses from the storefront (on for br and 13 others); the inner storekit flag holds the live
   value, and Cider sets that _restrictedEnabled field to false. The public restrictedEnabled setter overrides and locks it.
   setQueue removes explicit songs while the flag is on, as prepareQueue does. */
const GUESS_ON = ['br', 'ch', 'gt', 'hu', 'id', 'in', 'it', 'kr', 'la', 'lt', 'my', 'ru', 'sg', 'tr'];
function restrictedMusicKit({ storefront = 'br', answer, savedAnswer = answer, restored = false, serverRefuses = false } = {}) {
  const store = { itre: savedAnswer === undefined ? null : savedAnswer };
  let cached;
  let overridden = false;
  let nextAnswer = answer;
  let userToken = null;
  const queued = [];
  const t = setup({
    async authorize() {
      this.isAuthorized = true;
      // Apple's popup answer is saved as itre; MusicKit applies it unless the flag was overridden from outside.
      const restricted = nextAnswer === undefined ? undefined : nextAnswer === '1';
      if (!overridden) {
        if (restricted !== undefined) store.itre = restricted ? '1' : '0';
        cached = restricted;
      }
      userToken = 'SECRET-USER-TOKEN-MUST-NOT-APPEAR';
      return userToken;
    },
    async unauthorize() {
      this.isAuthorized = false;
      store.itre = null;
      cached = undefined;
      userToken = null;
    },
    async setQueue(o) {
      const restrictedQueue = t.music.restrictedEnabled === true;
      const songs = restrictedQueue ? o.songs.filter((id) => !id.startsWith('explicit')) : o.songs;
      queued.push(songs);
      if (!songs.length || (serverRefuses && o.songs.some((id) => id.startsWith('explicit')))) {
        throw Object.assign(new Error('Content restricted'), { errorCode: 'CONTENT_RESTRICTED' });
      }
      this.queue = { items: songs.map((id) => ({ id, attributes: { name: id } })) };
    },
  });
  const storekit = {
    get restrictedEnabled() {
      if (userToken && typeof cached !== 'boolean') {
        if (store.itre) cached = store.itre !== '0';
        else if (storefront) cached = GUESS_ON.includes(storefront) || undefined;
      }
      return cached;
    },
    set restrictedEnabled(v) {
      if (overridden) return;
      if (userToken && v !== undefined) store.itre = v ? '1' : '0';
      cached = v;
    },
    overrideRestrictEnabled(v) {
      overridden = false;
      this.restrictedEnabled = v;
      overridden = true;
    },
    get _restrictedEnabled() { return cached; },
    set _restrictedEnabled(v) { cached = v; },
  };
  t.music.services = { apiManager: { store: { storekit } } };
  Object.defineProperty(t.music, 'restrictedEnabled', {
    configurable: true,
    get() { return storekit.restrictedEnabled; },
    set(v) { storekit.overrideRestrictEnabled(v); },
  });
  if (restored) {
    t.music.isAuthorized = true;
    userToken = 'SECRET-USER-TOKEN-MUST-NOT-APPEAR';
  }
  const resetRestrictions = (itre = '1') => { cached = undefined; overridden = false; store.itre = itre; };
  return { ...t, store, queued, storekit, answerNext: (a) => { nextAnswer = a; }, resetRestrictions };
}
const signIn = async (t, id = 20) => {
  await t.ctl.handleCommand({ id, op: 'authorize', payload: {} });
};
const loadExplicit = async (t, id) => {
  t.sent.length = 0;
  await t.ctl.handleCommand({ id, op: 'setQueue', payload: { ids: ['explicit-runaway'] } });
  return t.sent.find((e) => e.replyTo === id && e.op === 'error');
};

test('configure and authorization force MusicKit\'s restriction flag off like Cider', async () => {
  const t = restrictedMusicKit({ storefront: 'br', answer: '1', savedAnswer: '1' });
  await configure(t.ctl);
  assert.equal(t.storekit._restrictedEnabled, false, 'configure clears the storekit flag');
  assert.equal(t.music.restrictedEnabled, false);
  assert.equal(t.store.itre, '1', 'configure leaves the saved answer untouched');
  await signIn(t);
  assert.equal(t.storekit._restrictedEnabled, false, 'authorization clears the restricted answer MusicKit applied');
  assert.equal(t.music.restrictedEnabled, false);
  assert.equal(t.store.itre, '1', 'the saved answer is not rewritten');
  assert.equal(await loadExplicit(t, 21), undefined);
  assert.deepEqual(t.queued.at(-1), ['explicit-runaway'], 'MusicKit kept the explicit song in the queue');
  // The sign-in is still never touched: no event carries the user token.
  assert.equal(JSON.stringify(t.sent).includes('SECRET'), false);
});

test('a saved restricted answer, a Brazil storefront guess and no answer all play explicit songs after the override', async () => {
  // A sign-in restored at configure with Apple's saved restricted answer itre='1': configure clears the flag before any load.
  const restored = restrictedMusicKit({ storefront: 'br', savedAnswer: '1', restored: true });
  await configure(restored.ctl);
  assert.equal(restored.music.restrictedEnabled, false, 'configure overrides the saved restricted answer');
  assert.equal(restored.store.itre, '1', 'the saved answer is left untouched');
  assert.equal(await loadExplicit(restored, 21), undefined);
  assert.deepEqual(restored.queued.at(-1), ['explicit-runaway']);
  // A fresh sign-in with Apple saying restricted is overridden after authorization.
  const answer = restrictedMusicKit({ storefront: 'br', answer: '1' });
  await configure(answer.ctl);
  await signIn(answer);
  assert.equal(answer.music.restrictedEnabled, false);
  assert.equal(answer.store.itre, '1', 'the saved restricted answer is not rewritten');
  assert.equal(await loadExplicit(answer, 21), undefined);
  assert.deepEqual(answer.queued.at(-1), ['explicit-runaway']);
  // br is one of the storefronts MusicKit guesses on when Apple sent no answer.
  const guess = restrictedMusicKit({ storefront: 'br' });
  await configure(guess.ctl);
  await signIn(guess);
  assert.equal(guess.music.restrictedEnabled, false, 'the storefront guess is forced off too');
  assert.equal(guess.store.itre, null, 'nothing is written to storage for the override');
  assert.equal(await loadExplicit(guess, 21), undefined);
  assert.deepEqual(guess.queued.at(-1), ['explicit-runaway']);
  // A storefront MusicKit does not guess for also loads explicit songs.
  const us = restrictedMusicKit({ storefront: 'us' });
  await configure(us.ctl);
  await signIn(us);
  assert.equal(await loadExplicit(us, 21), undefined);
  assert.deepEqual(us.queued.at(-1), ['explicit-runaway']);
});

test('a sign-out, a new restricted answer, and a reset before setQueue are each forced off again', async () => {
  const t = restrictedMusicKit({ storefront: 'br' });
  await configure(t.ctl);
  await signIn(t);
  assert.equal(await loadExplicit(t, 21), undefined);
  await t.ctl.handleCommand({ id: 22, op: 'signOut', payload: {} });
  t.answerNext('1');
  await signIn(t, 23);
  assert.equal(t.music.restrictedEnabled, false, 'a new restricted answer after sign-out is forced off');
  assert.equal(await loadExplicit(t, 24), undefined);
  assert.deepEqual(t.queued.at(-1), ['explicit-runaway']);
  // A MusicKit reset after authorization can make it read the saved answer again; every setQueue forces the flag off.
  t.resetRestrictions('1');
  assert.equal(t.music.restrictedEnabled, true, 'without the override the saved answer would restrict the queue');
  assert.equal(await loadExplicit(t, 25), undefined, 'setQueue forces the flag off again');
  assert.equal(t.music.restrictedEnabled, false);
  assert.deepEqual(t.queued.at(-1), ['explicit-runaway']);
  assert.equal(t.store.itre, '1', 'still the saved answer, never rewritten');
});

test('a song Apple\'s server refuses still fails as restricted with the flag off', async () => {
  const t = restrictedMusicKit({ storefront: 'br', answer: '1', serverRefuses: true });
  await configure(t.ctl);
  await signIn(t);
  const failed = await loadExplicit(t, 21);
  assert.equal(failed.payload.code, 'playback-failed');
  assert.equal(failed.payload.message, 'CONTENT_RESTRICTED: Content restricted [web restrictions flag off]');
  assert.deepEqual(t.queued.at(-1), ['explicit-runaway'], 'the song reached the queue and Apple refused it');
  assert.equal(t.store.itre, '1', 'the saved answer is not rewritten');
  await t.ctl.handleCommand({ id: 22, op: 'play', payload: {} });
  const refused = t.sent.find((e) => e.replyTo === 22);
  assert.deepEqual([refused.op, refused.payload.code], ['error', 'queue-not-loaded']);
  assert.equal(P.encodeEvent('error', failed.payload, 21).ok, true);
});

test('the public restrictedEnabled flag is forced off when the storekit path is absent', async () => {
  const t = setup();
  let flag = true;
  Object.defineProperty(t.music, 'restrictedEnabled', {
    configurable: true,
    get: () => flag,
    set: (v) => { flag = v; },
  });
  await configure(t.ctl);
  assert.equal(flag, false, 'configure forces the public flag off');
  flag = true;
  t.sent.length = 0;
  await t.ctl.handleCommand({ id: 2, op: 'setQueue', payload: { ids: ['explicit-runaway'] } });
  assert.equal(flag, false, 'setQueue forces the public flag off before loading');
  assert.deepEqual(t.calls.find((c) => c[0] === 'setQueue')[1].songs, ['explicit-runaway']);
});

test('a setQueue still pending when its slot times out keeps play refused until it confirms', async () => {
  const log = [];
  const gate = deferred();
  const t = setup({
    async setQueue(o) {
      log.push(['setQueue:start', o.songs]);
      await gate.promise;
      this.queue = { items: o.songs.map((id) => ({ id })) };
      log.push(['setQueue:end', o.songs]);
    },
    async play() { log.push(['play']); },
  });
  const ctl = createController({
    getMusicKit: () => t.MK,
    send: (op, payload, replyTo) => t.sent.push({ op, payload, replyTo }),
    commandTimeoutMs: 20,
  });
  await configure(ctl);
  t.sent.length = 0;
  // The slot ends after 20 ms while MusicKit's load is still pending. Play must not start the previous queue.
  const slow = ctl.handleCommand({ id: 2, op: 'setQueue', payload: { ids: ['slow'] } });
  await new Promise((r) => setTimeout(r, 35));
  await ctl.handleCommand({ id: 3, op: 'play', payload: {} });
  assert.deepEqual(log, [['setQueue:start', ['slow']]], 'no audio started before the load confirmed');
  assert.equal(t.sent.find((e) => e.replyTo === 3).payload.code, 'queue-not-loaded');
  // The slow load finally succeeds: only now is the guard cleared and play allowed.
  gate.resolve();
  await slow;
  await ctl.handleCommand({ id: 4, op: 'play', payload: {} });
  assert.deepEqual(log, [['setQueue:start', ['slow']], ['setQueue:end', ['slow']], ['play']]);
});

test('a late failure of an older setQueue never closes play for a newer good queue', async () => {
  const log = [];
  const oldGate = deferred();
  const t = setup({
    async setQueue(o) {
      log.push(['setQueue:start', o.songs]);
      if (o.songs[0] === 'OLD') {
        await oldGate.promise;
        throw new Error('late old failure');
      }
      this.queue = { items: o.songs.map((id) => ({ id })) };
      log.push(['setQueue:end', o.songs]);
    },
    async play() { log.push(['play']); },
  });
  const ctl = createController({
    getMusicKit: () => t.MK,
    send: (op, payload, replyTo) => t.sent.push({ op, payload, replyTo }),
    commandTimeoutMs: 20,
  });
  await configure(ctl);
  t.sent.length = 0;
  // The old load holds the first slot past its timeout, then the newer load takes its turn and succeeds.
  const oldLoad = ctl.handleCommand({ id: 2, op: 'setQueue', payload: { ids: ['OLD'] } });
  await new Promise((r) => setTimeout(r, 35));
  await ctl.handleCommand({ id: 3, op: 'setQueue', payload: { ids: ['NEW'] } });
  assert.deepEqual(log, [['setQueue:start', ['OLD']], ['setQueue:start', ['NEW']], ['setQueue:end', ['NEW']]]);
  // The older load rejects late: it reports its own error but must not make the good NEW queue stale.
  oldGate.reject(new Error('late old failure'));
  await oldLoad;
  assert.equal(t.sent.find((e) => e.replyTo === 2).payload.code, 'playback-failed');
  await ctl.handleCommand({ id: 4, op: 'play', payload: {} });
  assert.equal(log.at(-1)[0], 'play');
  assert.deepEqual(log.slice(-2), [['setQueue:end', ['NEW']], ['play']]);
});

test('browseRequest refuses an unexpected shape, raw path, extra field or out-of-limit page inside the helper', async () => {
  const apiCalls = [];
  const t = setup({
    api: {
      async music(path, params) {
        apiCalls.push([path, params]);
        return { data: { data: [] } };
      },
    },
  });
  await configure(t.ctl);
  t.sent.length = 0;
  const bad = [
    null, [], 'x', {}, { shape: '/v1/me/library/songs' }, { shape: 'madeUp' },
    { shape: 'librarySongs', path: '/v1/me/library/songs' }, { shape: 'librarySongs', url: 'https://evil.example/' },
    { shape: 'librarySongs', params: { limit: 25 } }, { shape: 'librarySongs', extra: 1 },
    { shape: 'librarySongs', limit: 26 }, { shape: 'recommendations', limit: 3 }, { shape: 'recentTracks', limit: 31 },
    { shape: 'libraryPlaylistTracks', id: '../x' }, { shape: 'libraryPlaylistTracks', id: 'p.1', offset: -1 },
    { shape: 'libraryArtistAlbums', id: '../x' }, { shape: 'libraryArtistAlbums', id: 'r.1', limit: 101 },
    { shape: 'favorites' },
    { shape: 'libraryAlbums', limit: 26 }, { shape: 'libraryArtists', limit: 26 },
    { shape: 'catalogAlbumTracks', storefront: 'us', id: 'a/b' }, { shape: 'genres', storefront: 'US' },
    { shape: 'charts', storefront: 'us', genre: '../x' }, { shape: 'librarySongs', language: 'en_US' },
  ];
  let id = 30;
  for (const payload of bad) {
    id += 1;
    await t.ctl.handleCommand({ id, op: 'browseRequest', payload });
    const event = t.sent.at(-1);
    assert.deepEqual([event.op, event.payload.code, event.replyTo], ['error', 'bad-payload', id], JSON.stringify(payload));
    assert.equal(P.encodeEvent(event.op, event.payload, event.replyTo).ok, true);
  }
  assert.equal(apiCalls.length, 0);
});

test('a browseRequest answer over the size cap is a small refusal and an API failure is typed', async () => {
  const big = setup({ api: { async music() { return { data: { blob: 'x'.repeat(400000) } }; } } });
  await configure(big.ctl);
  big.sent.length = 0;
  await big.ctl.handleCommand({ id: 20, op: 'browseRequest', payload: { shape: 'recommendations', limit: 2, offset: 0 } });
  const refusal = big.sent.at(-1);
  assert.deepEqual([refusal.op, refusal.payload.code, refusal.replyTo], ['error', 'response-too-large', 20]);
  assert.equal(P.encodeEvent(refusal.op, refusal.payload, refusal.replyTo).ok, true);
  assert.ok(Buffer.byteLength(JSON.stringify(refusal)) < 400);

  const failing = setup({ api: { async music() { throw Object.assign(new Error('forbidden'), { status: 403 }); } } });
  await configure(failing.ctl);
  failing.sent.length = 0;
  await failing.ctl.handleCommand({ id: 21, op: 'browseRequest', payload: { shape: 'librarySongs', limit: 25, offset: 0 } });
  assert.deepEqual(failing.sent.at(-1), { op: 'apiResult', payload: { ok: false, code: 'api-failed', status: 403 }, replyTo: 21 });
  assert.equal(P.encodeEvent('apiResult', failing.sent.at(-1).payload, 21).ok, true);
});

test('a deferred setQueue finishes before one play call is made', async () => {
  const log = [];
  let releaseQueue;
  let releasePlay;
  const t = setup({
    async setQueue(o) {
      log.push(['setQueue:start', o.songs]);
      await new Promise((resolve) => { releaseQueue = resolve; });
      log.push(['setQueue:end', o.songs]);
    },
    async play() {
      log.push(['play:start']);
      await new Promise((resolve) => { releasePlay = resolve; });
      log.push(['play:end']);
    },
  });
  await configure(t.ctl);
  const queue = t.ctl.handleCommand({ id: 2, op: 'setQueue', payload: { ids: ['a1'] } });
  const play = t.ctl.handleCommand({ id: 3, op: 'play', payload: {} });
  await new Promise((resolve) => setImmediate(resolve));
  assert.deepEqual(log, [['setQueue:start', ['a1']]], 'play waits for the deferred queue');
  releaseQueue();
  await queue;
  await new Promise((resolve) => setImmediate(resolve));
  assert.deepEqual(log, [['setQueue:start', ['a1']], ['setQueue:end', ['a1']], ['play:start']]);
  releasePlay();
  await play;
  assert.deepEqual(log.map((entry) => entry[0]), ['setQueue:start', 'setQueue:end', 'play:start', 'play:end']);
  assert.equal(log.filter((entry) => entry[0] === 'setQueue:start').length, 1, 'one queue for the first selection');
  assert.equal(log.filter((entry) => entry[0] === 'play:start').length, 1, 'one play call for the first selection');
});

test('at most 32 player commands wait; the next one is answered busy and not run', async () => {
  const { t, log, gate } = slowSeek();
  await configure(t.ctl);
  const queued = [t.ctl.handleCommand({ id: 100, op: 'seek', payload: { s: 1 } })];
  for (let i = 1; i < 32; i += 1) queued.push(t.ctl.handleCommand({ id: 100 + i, op: 'play', payload: {} }));
  await flush();
  const before = t.sent.length;
  await t.ctl.handleCommand({ id: 999, op: 'pause', payload: {} });
  const busy = t.sent.slice(before);
  assert.deepEqual(busy.map((e) => [e.op, e.payload.code, e.replyTo]), [['error', 'busy', 999]]);
  assert.equal(P.encodeEvent(busy[0].op, busy[0].payload, busy[0].replyTo).ok, true, 'busy is a valid host event');
  // Commands that are not queued are not affected.
  await t.ctl.handleCommand({ id: 1000, op: 'getState', payload: {} });
  gate.resolve();
  await Promise.all(queued);
  assert.equal(log.filter((l) => l === 'play:start').length, 31);
  assert.equal(log.includes('pause:start'), false, 'the refused command never ran');
  // The queue has drained: new commands are accepted again.
  await t.ctl.handleCommand({ id: 1001, op: 'pause', payload: {} });
  assert.equal(log.at(-1), 'pause:start');
});
