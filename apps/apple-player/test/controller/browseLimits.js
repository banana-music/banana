'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const P = require('../../lib/protocol');
const { setup, configure } = require('./fixture');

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
