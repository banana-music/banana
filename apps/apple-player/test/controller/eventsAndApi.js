'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const P = require('../../lib/protocol');
const { setup, configure, refused } = require('./fixture');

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

test("time events carry the playing element's time to the millisecond while it agrees with MusicKit's second", async () => {
  const media = { currentTime: 0 };
  const t = setup({}, { findTimeMedia: () => media });
  await configure(t.ctl);
  const times = () => t.sent.filter((e) => e.op === 'time').map((e) => e.payload.s);
  t.sent.length = 0;
  t.tick(1000);
  t.music.currentPlaybackTime = 41;
  media.currentTime = 41.637;
  t.fire('playbackTimeDidChange');
  // An element that still has another song's time, or none, leaves MusicKit's second.
  t.tick(1000);
  t.music.currentPlaybackTime = 42;
  media.currentTime = 3.2;
  t.fire('playbackTimeDidChange');
  t.tick(1000);
  t.music.currentPlaybackTime = 43;
  media.currentTime = NaN;
  t.fire('playbackTimeDidChange');
  assert.deepEqual(times(), [41.637, 42, 43]);
});

test('a song that MusicKit ran into by itself has its time to the millisecond too', async () => {
  const media = { currentTime: 0 };
  const t = setup({}, { findTimeMedia: () => media });
  await configure(t.ctl);
  const buffer = { currentTimestampOffset: 0 };
  t.music._mediaItemPlayback = { _currentPlayer: { _buffer: buffer } };
  const at = (whole, element) => {
    t.sent.length = 0;
    t.tick(1000);
    t.music.currentPlaybackTime = whole;
    media.currentTime = element;
    t.fire('playbackTimeDidChange');
    return t.sent.filter((e) => e.op === 'time').map((e) => e.payload.s);
  };
  assert.deepEqual(at(207, 207.25), [207.25]);
  // The element counts on: the second song began at 207.5.
  buffer.currentTimestampOffset = 207.5;
  assert.deepEqual(at(0, 207.75), [0.25]);
  assert.deepEqual(at(2, 209), [1.5]);
  // MusicKit rounds, so it can name the song a moment before it begins.
  assert.deepEqual(at(0, 207.375), [0]);
  // A buffer that MusicKit let go of or changed leaves its whole second.
  for (const [second, other] of [[3, {}], [4, { currentTimestampOffset: '207.5' }], [5, { currentTimestampOffset: NaN }]]) {
    t.music._mediaItemPlayback._currentPlayer._buffer = other;
    assert.deepEqual(at(second, 207.5 + second), [second]);
  }
  for (const [second, playback] of [[6, { _currentPlayer: {} }], [7, {}], [8, undefined]]) {
    t.music._mediaItemPlayback = playback;
    assert.deepEqual(at(second, 207.5 + second), [second]);
  }
});

test('without an element the time is MusicKit\'s', async () => {
  const t = setup({}, { findTimeMedia: () => null });
  await configure(t.ctl);
  t.sent.length = 0;
  t.tick(1000);
  t.music.currentPlaybackTime = 7;
  t.fire('playbackTimeDidChange');
  assert.deepEqual(t.sent.filter((e) => e.op === 'time').map((e) => e.payload.s), [7]);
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

test('a search that Apple refuses with the lyric line is read again without it', async () => {
  const asked = [];
  const t = setup({ api: { async music(path, params) {
    asked.push(params);
    if (params.with) throw refused(400);
    return { data: { results: {} } };
  } } });
  await configure(t.ctl);
  const search = async (id) => {
    await t.ctl.handleCommand({ id, op: 'apiRequest', payload: { path: '/v1/catalog/us/search', params: { term: 'abc', with: 'lyricHighlights,lyrics' } } });
    return t.sent.at(-1);
  };
  assert.deepEqual(await search(5), { op: 'apiResult', payload: { ok: true, data: { results: {} } }, replyTo: 5 });
  assert.deepEqual(asked, [{ term: 'abc', with: 'lyricHighlights,lyrics' }, { term: 'abc' }]);
  asked.length = 0;
  await search(6);
  assert.deepEqual(asked, [{ term: 'abc' }], 'once refused, it is not asked for again');
});

test('a search too large with the lyric line is read again without it, and the next one asks for it again', async () => {
  const asked = [];
  const t = setup({ api: { async music(path, params) {
    asked.push(params);
    return { data: { blob: params.with ? 'x'.repeat(400000) : 'ok' } };
  } } });
  await configure(t.ctl);
  const params = { term: 'abc', with: 'lyricHighlights,lyrics' };
  for (const id of [7, 8]) {
    asked.length = 0;
    await t.ctl.handleCommand({ id, op: 'apiRequest', payload: { path: '/v1/catalog/us/search', params } });
    assert.deepEqual(t.sent.at(-1), { op: 'apiResult', payload: { ok: true, data: { blob: 'ok' } }, replyTo: id });
    assert.deepEqual(asked, [params, { term: 'abc' }]);
  }
});

test('only editorial reads of the catalog go to the web player API host, and MusicKit still sends them', async () => {
  const urls = [];
  const t = setup({ api: { async music(...args) { urls.push(args); return { data: { data: [] } }; } } });
  await configure(t.ctl);
  const read = async (path, params) => {
    await t.ctl.handleCommand({ id: 30, op: 'apiRequest', payload: { path, params } });
    return urls.at(-1);
  };
  const artist = '/v1/catalog/br/artists/159260351';
  for (const extend of ['editorialArtwork', 'editorialVideo', 'artistBio,editorialArtwork']) {
    const params = { views: 'latest-release', extend };
    assert.deepEqual(await read(artist, params), [artist, params, { url: 'https://amp-api.music.apple.com' + artist }]);
  }
  for (const [path, params] of [
    [artist, { views: 'latest-release' }], [artist, { extend: 'artistBio' }], [artist, { extend: true }], [artist, { extend: 'x-editorialArtwork' }],
    ['/v1/me/library/artists', { extend: 'editorialArtwork' }], ['/v1/catalog/br/search', { term: 'editorialArtwork' }],
  ]) assert.deepEqual(await read(path, params), [path, params]);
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

test('CSP reports discard opaque and malformed URI contents', () => {
  const t = setup();
  for (const [uri, label] of [['data:text/plain,private', 'data'], ['blob:https://example.org/private', 'blob'],
    ['/private', 'unknown'], ['https://example.org:1234/private', 'example.org']]) {
    t.ctl.reportViolation('media-src private', uri);
    assert.equal(t.sent.at(-1).payload.message, 'media-src ' + label);
  }
});

test('playback errors carry only known labels', async () => {
  const t = setup();
  await t.ctl.handleCommand({ id: 1, op: 'configure', payload: { developerToken: 'test' } });
  for (const [name, message, label] of [['NotAllowedError', 'private', 'NotAllowedError'],
    ['private', 'private', 'unknown'], ['Error', 'offline private', 'network']]) {
    t.fire('mediaPlaybackError', { name, message });
    assert.equal(t.sent.at(-1).payload.message, label);
  }
});
