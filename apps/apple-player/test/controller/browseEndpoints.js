'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const P = require('../../lib/protocol');
const { setup, configure, TOKEN } = require('./fixture');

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
    [{ shape: 'catalogAlbumTracks', storefront: 'us', id: '1440857781' }, '/v1/catalog/us/albums/1440857781/tracks', { limit: 25, offset: 0, 'meta[albums:tracks]': 'popularity' }],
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
