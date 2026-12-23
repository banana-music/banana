'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const P = require('../../lib/protocol');
const { setup, configure, TOKEN, refused } = require('./fixture');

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

const favorites = (music) => setup({ api: { music } });
const askFavorites = async (t, id, extra = {}) => {
  await t.ctl.handleCommand({ id, op: 'browseRequest', payload: { shape: 'favoriteTracks', limit: 25, offset: 0, ...extra } });
  return t.sent.at(-1);
};

test('favoriteTracks finds the playlist tagged favorited, whatever it is called, and reads its songs page by page', async () => {
  const calls = [];
  const t = favorites(async (path, params) => {
    calls.push([path, params]);
    if (path !== '/v1/me/library/playlists') return { data: { data: [{ id: 'i.1' }] } };
    if (params.offset === 0) return { data: { data: [{ id: 'p.other', attributes: { name: 'Favorite Songs' } }], next: '/more' } };
    return { data: { data: [{ id: 'p.fav', attributes: { name: 'Musicas favoritas', tags: ['favorited'] } }] } };
  });
  await configure(t.ctl);
  await t.ctl.handleCommand({ id: 2, op: 'authorize', payload: {} });
  const event = await askFavorites(t, 3);
  assert.deepEqual(event, { op: 'apiResult', payload: { ok: true, data: { data: [{ id: 'i.1' }] } }, replyTo: 3 });
  assert.equal(calls[0][1]['extend[library-playlists]'], 'tags');
  assert.deepEqual(calls.map((c) => c[0]), ['/v1/me/library/playlists', '/v1/me/library/playlists', '/v1/me/library/playlists/p.fav/tracks']);
  calls.length = 0;
  await askFavorites(t, 4, { offset: 25 });
  assert.deepEqual(calls, [['/v1/me/library/playlists/p.fav/tracks', { limit: 25, offset: 25 }]], 'a later page does not look again');
});

test('favoriteTracks says not found without a tagged playlist, and is empty when the playlist has no songs', async () => {
  const none = favorites(async () => ({ data: { data: [{ id: 'p.1', attributes: {} }] } }));
  await configure(none.ctl);
  await none.ctl.handleCommand({ id: 2, op: 'authorize', payload: {} });
  assert.deepEqual((await askFavorites(none, 3)).payload, { ok: false, code: 'api-failed', status: 404 });

  const empty = favorites(async (path) => {
    if (path === '/v1/me/library/playlists') return { data: { data: [{ id: 'p.fav', attributes: { tags: ['favorited'] } }] } };
    throw refused(404);
  });
  await configure(empty.ctl);
  await empty.ctl.handleCommand({ id: 2, op: 'authorize', payload: {} });
  assert.deepEqual((await askFavorites(empty, 3)).payload, { ok: true, data: { data: [] } });
  assert.deepEqual((await askFavorites(empty, 4, { offset: 800 })).payload, { ok: true, data: { data: [] } }, 'a page behind the last song ends the list');
});

test('a read Apple refuses keeps its status, so the page can say why', async () => {
  for (const status of [400, 401, 403, 404, 429, 500]) {
    const t = setup({ api: { async music() { throw refused(status); } } });
    await configure(t.ctl);
    await t.ctl.handleCommand({ id: 5, op: 'browseRequest', payload: { shape: 'libraryAlbums' } });
    assert.deepEqual(t.sent.at(-1), { op: 'apiResult', payload: { ok: false, code: 'api-failed', status }, replyTo: 5 });
  }
  const lost = setup({ api: { async music() { throw new TypeError('Failed to fetch'); } } });
  await configure(lost.ctl);
  await lost.ctl.handleCommand({ id: 6, op: 'browseRequest', payload: { shape: 'libraryAlbums' } });
  assert.deepEqual(lost.sent.at(-1).payload, { ok: false, code: 'api-failed' }, 'a lost connection has none');
});

test('an empty library playlist is an empty page, and a deleted one is not found', async () => {
  const PLAYLIST = '/v1/me/library/playlists/p.mine';
  const read = async (playlist) => {
    const paths = [];
    const t = setup({ api: { async music(path) {
      paths.push(path);
      if (path !== PLAYLIST) throw refused(404);
      return playlist();
    } } });
    await configure(t.ctl);
    await t.ctl.handleCommand({ id: 7, op: 'browseRequest', payload: { shape: 'libraryPlaylistTracks', id: 'p.mine' } });
    assert.deepEqual(paths, [PLAYLIST + '/tracks', PLAYLIST]);
    return t.sent.at(-1).payload;
  };
  assert.deepEqual(await read(() => ({ data: { data: [{ id: 'p.mine' }] } })), { ok: true, data: { data: [] } });
  assert.deepEqual(await read(() => { throw refused(404); }), { ok: false, code: 'api-failed', status: 404 });
  assert.deepEqual(await read(() => { throw refused(429); }), { ok: false, code: 'api-failed', status: 429 }, 'nobody knows, so not "gone"');
  assert.deepEqual(await read(() => { throw new TypeError('Failed to fetch'); }), { ok: false, code: 'api-failed' });
});
