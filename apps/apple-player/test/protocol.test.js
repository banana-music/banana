'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const P = require('../lib/protocol');
const { RateLimiter } = require('../lib/ratelimit');

const TOKEN = ['aaaaaaaaaaaaaaaa1', 'bbbbbbbbbbbbbbbb2', 'cccccccccccccccc3'].join('.');
const cmd = (op, payload, extra = {}) => JSON.stringify({ v: 1, id: 7, op, payload, ...extra });

test('every START-HERE command parses with a valid payload', () => {
  const valid = {
    configure: { developerToken: TOKEN, appName: 'Banana', appBuild: '1.2.3' },
    authorize: {}, signOut: {}, play: {}, pause: {}, next: {}, previous: {}, getState: {}, retryCdm: {},
    setQueue: { ids: ['1440857781', 'i.AbC123'], startIndex: 1 },
    prepareNext: { id: '1440857781' },
    seek: { s: 12.5 },
    volume: { level: 0.4 },
    output: { seq: 1, device: { name: 'Speakers', nth: 0, of: 1 } },
    equalizer: { bands: [6, 5, 4, 2.5, 1, 0, 0, 0, -6, -12] },
    quality: { highest: true },
    apiRequest: { path: '/v1/catalog/us/search', params: { term: 'abba', limit: 5, types: 'songs', 'extend[songs]': 'x', explicit: true } },
    browseRequest: { shape: 'librarySongs', limit: 25, offset: 0, language: 'en-US' },
    songLyrics: { storefront: 'br', id: '1440857781' },
    stationTracks: { id: 'ra.q-MD4-a_1' },
    favoriteAdd: { type: 'songs', id: '1440857781' },
    favoriteRemove: { type: 'songs', id: '1440857781' },
    playlistAdd: { id: 'p.abc123', songs: ['1440857781', '1440857782'] },
    playlistCreate: { name: 'Road trip', songs: [] },
    playlistRemoveSong: { id: 'p.abc123', song: 'i.AbC123' },
    playlistRename: { id: 'p.abc123', name: 'Road trip', description: 'Two\nlines', isPublic: false },
    playlistDelete: { id: 'p.abc123' },
    playlistReorder: { id: 'p.abc123', entries: ['i.AbC123', 'i.v'], videos: [1] },
    libraryAdd: { type: 'albums', ids: ['1440857780'] },
  };
  assert.deepEqual([...P.COMMAND_OPS].sort(), Object.keys(valid).sort());
  for (const [op, payload] of Object.entries(valid)) {
    const r = P.parseCommand(cmd(op, payload));
    assert.equal(r.ok, true, op);
    assert.equal(r.op, op);
    assert.equal(r.id, 7);
  }
});

test('configure applies defaults and keeps only known fields', () => {
  const r = P.parseCommand(cmd('configure', { developerToken: TOKEN }));
  assert.deepEqual(r.payload, { developerToken: TOKEN, appName: 'Banana', appBuild: '0' });
  // The host may have no token of its own: the web player's is used then.
  assert.deepEqual(P.parseCommand(cmd('configure', {})).payload, { appName: 'Banana', appBuild: '0' });
});

test('envelope is strict: unknown keys, wrong version, bad id, unknown op', () => {
  assert.equal(P.parseCommand('nope').code, 'bad-json');
  assert.equal(P.parseCommand('[]').code, 'bad-envelope');
  assert.equal(P.parseCommand(cmd('play', {}, { extra: 1 })).code, 'bad-envelope');
  assert.equal(P.parseCommand(JSON.stringify({ v: 2, id: 1, op: 'play', payload: {} })).code, 'bad-version');
  assert.equal(P.parseCommand(JSON.stringify({ v: 1, id: -1, op: 'play', payload: {} })).code, 'bad-envelope');
  assert.equal(P.parseCommand(JSON.stringify({ v: 1, id: 1.5, op: 'play', payload: {} })).code, 'bad-envelope');
  assert.equal(P.parseCommand(JSON.stringify({ v: 1, id: 2 ** 32, op: 'play', payload: {} })).code, 'bad-envelope');
  const unknown = P.parseCommand(cmd('openExternal', {}));
  assert.deepEqual([unknown.ok, unknown.code, unknown.id], [false, 'unknown-op', 7]);
  assert.equal(P.parseCommand(cmd('constructor', {})).code, 'unknown-op');
  assert.equal(P.parseCommand(cmd('__proto__', {})).code, 'unknown-op');
});

test('payloads reject unknown fields and wrong types, and keep the id for the error reply', () => {
  for (const [op, payload] of [
    ['play', { x: 1 }],
    ['play', null],
    ['play', []],
    ['seek', { s: -1 }],
    ['seek', { s: 90000 }],
    ['seek', { s: '5' }],
    ['seek', { s: Infinity }],
    ['volume', { level: 1.01 }],
    ['output', { seq: 1 }],
    ['output', { seq: 1, device: { name: '', nth: 0, of: 1 } }],
    ['output', { seq: 1, device: { name: 'Speakers', nth: 1, of: 1 } }],
    ['output', { seq: 1, device: { name: 'Speakers', nth: 0, of: 1, id: 'x' } }],
    ['volume', { level: 0.5, extra: true }],
    ['setQueue', { ids: [] }],
    ['setQueue', { ids: ['ok'], startIndex: 1 }],
    ['setQueue', { ids: ['bad id'] }],
    ['setQueue', { ids: ['a/b'] }],
    ['setQueue', { ids: 'abc' }],
    ['prepareNext', {}],
    ['prepareNext', { id: 'a/b' }],
    ['prepareNext', { id: 7 }],
    ['configure', { developerToken: 'not-a-jwt' }],
    ['configure', { developerToken: TOKEN, musicUserToken: 'x' }],
    ['configure', { developerToken: TOKEN, appName: '<script>' }],
  ]) {
    const r = P.parseCommand(cmd(op, payload));
    assert.deepEqual([op, r.ok, r.code, r.id], [op, false, 'bad-payload', 7]);
  }
});

test('setQueue caps the id count', () => {
  const ids = Array.from({ length: P.MAX_IDS }, (_, i) => String(i + 1));
  assert.equal(P.parseCommand(cmd('setQueue', { ids })).ok, true);
  assert.equal(P.parseCommand(cmd('setQueue', { ids: [...ids, '9999'] })).ok, false);
});

test('apiRequest is GET-style catalog and library reads only', () => {
  const ok = (path, params) => P.parseCommand(cmd('apiRequest', params ? { path, params } : { path })).ok;
  assert.equal(ok('/v1/catalog/us/songs/1440857781'), true);
  assert.equal(ok('/v1/me/library/songs'), true);
  assert.equal(ok('/v1/me/recent/played'), true);
  for (const bad of [
    '/v1/catalog/usa/songs', '/v2/catalog/us/songs', '/v1/other', '/v1/me/../catalog/us/x', '//v1/me/x', '/v1/me/x?token=1',
    '/v1/me/x#a', 'https://evil.example/v1/me/x', '/v1/me/x y', '/v1/me/', 'v1/me/x', '/v1/catalog/us/%2e%2e/x',
  ]) {
    assert.equal(ok(bad), false, bad);
  }
  assert.equal(ok('/v1/me/x', { a: { nested: 1 } }), false);
  assert.equal(ok('/v1/me/x', { a: [1] }), false);
  assert.equal(ok('/v1/me/x', { a: null }), false);
  assert.equal(ok('/v1/me/x', { 'bad key!': 1 }), false);
  assert.equal(ok('/v1/me/x', { a: 'x\u0000y' }), false);
  assert.equal(ok('/v1/me/x', { a: 'x'.repeat(257) }), false);
  assert.equal(ok('/v1/me/x', Object.fromEntries(Array.from({ length: 17 }, (_, i) => ['k' + i, 1]))), false);
});

test('the playlist edits take only their own checked fields', () => {
  const ok = (op, payload) => P.parseCommand(cmd(op, payload)).ok;
  assert.equal(ok('playlistRename', { id: 'p.a', name: 'A' }), true);
  for (const id of ['', '.', '..', 'p.a/tracks', 'p.a?x=1', 'a'.repeat(129), 7, null]) {
    assert.equal(ok('playlistDelete', { id }), false, String(id));
    assert.equal(ok('playlistRename', { id, name: 'A' }), false, String(id));
    assert.equal(ok('playlistRemoveSong', { id, song: 'i.1' }), false, String(id));
    assert.equal(ok('playlistRemoveSong', { id: 'p.a', song: id }), false, String(id));
  }
  for (const more of [{ name: ' A' }, { name: '' }, { name: 'a\nb' }, { description: 5 }, { description: 'a\u0000' }, { description: 'a'.repeat(4001) }, { isPublic: 'true' }, { method: 'DELETE' }]) {
    assert.equal(ok('playlistRename', { id: 'p.a', name: 'A', ...more }), false, JSON.stringify(more).slice(0, 60));
  }
  assert.equal(ok('playlistDelete', { id: 'p.a', name: 'A' }), false);
  assert.equal(ok('playlistRemoveSong', { id: 'p.a', song: 'i.1,i.2' }), false);
  assert.equal(ok('playlistRemoveSong', { id: 'p.a', song: 'i.1', mode: 'first' }), false);
});

test('a new playlist order is a whole, bounded list', () => {
  const ok = (more) => P.parseCommand(cmd('playlistReorder', { id: 'p.a', entries: ['i.1', 'i.2', 'i.3'], videos: [], ...more })).ok;
  assert.equal(ok({}), true);
  assert.equal(ok({ videos: [0, 2] }), true);
  assert.equal(ok({ entries: Array(500).fill('i.123456789012345678') }), true);
  for (const bad of [
    { id: '..' }, { id: 'p.a/tracks' }, { entries: [] }, { entries: ['i.1'] }, { entries: 'i.1' }, { entries: ['i.1', '../x'] }, { entries: ['i.1', 7] },
    { entries: Array(501).fill('i.1') }, { videos: [3] }, { videos: [-1] }, { videos: [1, 1] }, { videos: [2, 0] }, { videos: ['1'] }, { videos: [0.5] }, { videos: null }, { mode: 'all' },
  ]) assert.equal(ok(bad), false, JSON.stringify(bad).slice(0, 60));
});

test('stationTracks takes one station id and nothing else', () => {
  const line = (payload) => P.parseCommand(JSON.stringify({ v: 1, id: 3, op: 'stationTracks', payload }));
  assert.deepEqual(line({ id: 'ra.u-12ab' }).payload, { id: 'ra.u-12ab' });
  for (const bad of [{}, { id: '' }, { id: 'pl.123' }, { id: 'xra.1' }, { id: 'ra.../me' }, { id: 'ra.1/x' }, { id: 'ra.1?limit=9' }, { id: 7 }, { id: 'ra.' + 'a'.repeat(126) }, { id: 'ra.1', limit: 50 }]) {
    assert.equal(line(bad).code, 'bad-payload', JSON.stringify(bad));
  }
});

test('songLyrics takes one country and one song id and nothing else', () => {
  const line = (payload) => P.parseCommand(JSON.stringify({ v: 1, id: 3, op: 'songLyrics', payload }));
  assert.equal(line({ storefront: 'br', id: '1' }).ok, true);
  for (const bad of [
    {}, { id: '1' }, { storefront: 'br' }, { storefront: 'BR', id: '1' }, { storefront: 'bra', id: '1' }, { storefront: '..', id: '1' },
    { storefront: 'br', id: '' }, { storefront: 'br', id: '../1' }, { storefront: 'br', id: '1/x' }, { storefront: 'br', id: '1?l=pt' },
    { storefront: 'br', id: 1 }, { storefront: 'br', id: '1'.repeat(65) }, { storefront: 'br', id: '1', path: '/v1/me' },
  ]) assert.equal(line(bad).ok, false, JSON.stringify(bad));
});

for (const op of ['favoriteAdd', 'favoriteRemove']) test(op + ' takes one catalog id of a listed type and nothing else', () => {
  const ok = (payload) => P.parseCommand(cmd(op, payload)).ok;
  assert.equal(ok({ type: 'songs', id: '1440857781' }), true);
  assert.deepEqual(P.FAVORITE_TYPES, ['songs', 'albums', 'playlists', 'artists']);
  for (const type of P.FAVORITE_TYPES) assert.equal(ok({ type, id: 'pl.u-1' }), true, type);
  for (const payload of [
    {}, { type: 'songs' }, { id: '1' }, { type: 'stations', id: '1' }, { type: 'library-songs', id: '1' }, { type: 'toString', id: '1' },
    { type: ['songs'], id: '1' }, { type: 'songs', id: 1 }, { type: 'songs', id: ['1'] }, { type: 'songs', id: '' },
    { type: 'songs', id: '1,2' }, { type: 'songs', id: '..' }, { type: 'songs', id: '../1' }, { type: 'songs', id: '1&ids[albums]=2' },
    { type: 'songs', id: 'a'.repeat(65) }, { type: 'songs', id: '1', method: 'DELETE' }, { type: 'songs', id: '1', path: '/v1/me/library' },
    { type: 'songs', id: '1', body: {} }, null, [],
  ]) assert.equal(ok(payload), false, JSON.stringify(payload));
});

test('the library writes take checked ids, a bounded list and a plain name', () => {
  const ok = (op, payload) => P.parseCommand(cmd(op, payload)).ok;
  const ids = (n) => Array.from({ length: n }, (_, i) => String(1440857000 + i));
  assert.equal(ok('playlistAdd', { id: 'p.a', songs: ids(P.MAX_WRITE_ITEMS) }), true);
  assert.equal(ok('playlistAdd', { id: 'p.a', songs: ids(P.MAX_WRITE_ITEMS).map((id) => id.padEnd(64, '0')) }), true, 'the longest list fits one line');
  assert.equal(ok('playlistCreate', { name: 'é'.repeat(P.MAX_PLAYLIST_NAME), songs: ids(P.MAX_WRITE_ITEMS) }), true);
  for (const id of ['', '..', 'p/a', 'p.a/tracks', 'p.a?x=1', 'a'.repeat(129), 1, null]) assert.equal(ok('playlistAdd', { id, songs: ['1'] }), false, String(id));
  for (const songs of [[], ids(P.MAX_WRITE_ITEMS + 1), ['1,2'], ['../1'], [1], ['1'.repeat(65)], '1', { 0: '1' }]) assert.equal(ok('playlistAdd', { id: 'p.a', songs }), false, JSON.stringify(songs).slice(0, 40));
  for (const name of ['', ' ', ' a', 'a ', 'a\nb', 'a\u0000', 'a\u0085', 'a'.repeat(P.MAX_PLAYLIST_NAME + 1), 5, null]) assert.equal(ok('playlistCreate', { name, songs: [] }), false, JSON.stringify(name));
  assert.deepEqual(P.LIBRARY_TYPES, ['songs', 'albums']);
  for (const type of ['playlists', 'artists', 'toString', ['songs']]) assert.equal(ok('libraryAdd', { type, ids: ['1'] }), false);
  for (const list of [[], ids(P.MAX_WRITE_ITEMS + 1), ['1&ids[albums]=2']]) assert.equal(ok('libraryAdd', { type: 'songs', ids: list }), false);
});

test('no read command takes a method, a body or fetch options', () => {
  for (const extra of [{ method: 'POST' }, { body: '{}' }, { fetchOptions: { method: 'POST' } }, { options: {} }]) {
    assert.equal(P.parseCommand(cmd('apiRequest', { path: '/v1/me/favorites', ...extra })).ok, false);
    assert.equal(P.parseCommand(cmd('browseRequest', { shape: 'librarySongs', ...extra })).ok, false);
  }
});

test('browseRequest accepts exactly the closed Home and Library shapes with endpoint limits and defaults', () => {
  const cases = [
    [{ shape: 'recommendations' }, { shape: 'recommendations', limit: 2, offset: 0 }],
    [{ shape: 'recommendationContents', id: 'rec.group1' }, { shape: 'recommendationContents', id: 'rec.group1', limit: 10, offset: 0 }],
    [{ shape: 'recentPlayed' }, { shape: 'recentPlayed', limit: 10, offset: 0 }],
    [{ shape: 'recentTracks' }, { shape: 'recentTracks', limit: 10, offset: 0 }],
    [{ shape: 'heavyRotation' }, { shape: 'heavyRotation', limit: 8, offset: 0 }],
    [{ shape: 'recentlyAdded' }, { shape: 'recentlyAdded', limit: 25, offset: 0 }],
    [{ shape: 'librarySongs' }, { shape: 'librarySongs', limit: 25, offset: 0 }],
    [{ shape: 'libraryAlbums' }, { shape: 'libraryAlbums', limit: 25, offset: 0 }],
    [{ shape: 'libraryArtists', language: 'pt-BR' }, { shape: 'libraryArtists', limit: 25, offset: 0, language: 'pt-BR' }],
    [{ shape: 'libraryPlaylists' }, { shape: 'libraryPlaylists', limit: 25, offset: 0 }],
    [{ shape: 'libraryPlaylistTracks', id: 'p.123' }, { shape: 'libraryPlaylistTracks', id: 'p.123', limit: 25, offset: 0 }],
    [{ shape: 'libraryAlbumTracks', id: 'l.abc' }, { shape: 'libraryAlbumTracks', id: 'l.abc', limit: 25, offset: 0 }],
    [{ shape: 'libraryArtistAlbums', id: 'r.xyz' }, { shape: 'libraryArtistAlbums', id: 'r.xyz', limit: 25, offset: 0 }],
    [{ shape: 'catalogAlbumTracks', storefront: 'us', id: '1440857781' }, { shape: 'catalogAlbumTracks', storefront: 'us', id: '1440857781', limit: 25, offset: 0 }],
    [{ shape: 'catalogArtistAlbums', storefront: 'us', id: '1440857781' }, { shape: 'catalogArtistAlbums', storefront: 'us', id: '1440857781', limit: 25, offset: 0 }],
    [{ shape: 'catalogPlaylistTracks', storefront: 'gb', id: 'pl.u-123.abc' }, { shape: 'catalogPlaylistTracks', storefront: 'gb', id: 'pl.u-123.abc', limit: 25, offset: 0 }],
    [{ shape: 'genres', storefront: 'us' }, { shape: 'genres', storefront: 'us', limit: 20, offset: 0 }],
    [{ shape: 'favoriteTracks' }, { shape: 'favoriteTracks', limit: 25, offset: 0 }],
    [{ shape: 'charts', storefront: 'us' }, { shape: 'charts', storefront: 'us', limit: 10, offset: 0 }],
    [
      { shape: 'charts', storefront: 'us', genre: '14', limit: 200, offset: 1000000000, language: 'pt-BR' },
      { shape: 'charts', storefront: 'us', genre: '14', limit: 200, offset: 1000000000, language: 'pt-BR' },
    ],
    [
      { shape: 'recommendationContents', id: 'a' + 'b'.repeat(127), limit: 1, offset: 1, language: 'zh-Hans-CN' },
      { shape: 'recommendationContents', id: 'a' + 'b'.repeat(127), limit: 1, offset: 1, language: 'zh-Hans-CN' },
    ],
  ];
  assert.deepEqual([...P.BROWSE_SHAPES].sort(), [...new Set(cases.map(([p]) => p.shape))].sort());
  for (const [payload, expected] of cases) {
    const r = P.parseCommand(cmd('browseRequest', payload));
    assert.equal(r.ok, true, JSON.stringify(payload));
    assert.equal(r.op, 'browseRequest');
    assert.deepEqual(r.payload, expected);
  }
});

test('browseRequest refuses raw paths, URLs, arbitrary or extra fields and missing ids', () => {
  const bad = [
    null, [], 'x', {}, { shape: 'madeUp' }, { shape: 'toString' }, { shape: '__proto__' },
    { shape: '/v1/me/library/songs' }, { path: '/v1/me/library/songs' },
    { shape: 'librarySongs', path: '/v1/me/library/songs' },
    { shape: 'librarySongs', url: 'https://api.music.apple.com/v1/me/library/songs' },
    { shape: 'librarySongs', params: { limit: 25 } },
    { shape: 'librarySongs', types: 'songs' },
    { shape: 'recommendations', id: 'rec.x' },
    { shape: 'recommendationContents' },
    { shape: 'libraryPlaylistTracks' },
    { shape: 'libraryAlbumTracks' },
    { shape: 'libraryArtistAlbums' },
    { shape: 'favorites' },
    { shape: 'libraryAlbums', id: 'l.1' },
    { shape: 'libraryArtists', storefront: 'us' },
    { shape: 'catalogAlbumTracks', storefront: 'us' },
    { shape: 'catalogPlaylistTracks', id: 'pl.1' },
    { shape: 'genres' },
    { shape: 'charts' },
    { shape: 'genres', storefront: 'us', genre: '14' },
    { shape: 'recentPlayed', types: 'albums' },
    { shape: 'recentTracks', ids: '1' },
    { shape: 'charts', storefront: 'us', chart: 'most-played' },
    { shape: 'charts', storefront: 'us', types: 'songs' },
    { shape: 'librarySongs', header: 'Authorization' },
  ];
  for (const payload of bad) {
    const r = P.parseCommand(cmd('browseRequest', payload));
    assert.deepEqual([r.ok, r.code, r.id], [false, 'bad-payload', 7], JSON.stringify(payload));
  }
});

test('browseRequest validates ids, storefronts, language tags, limits and offsets per shape', () => {
  const ok = (payload) => P.parseCommand(cmd('browseRequest', payload)).ok;
  for (const id of ['', ' ', '.', '..', 'a..b', 'a/b', 'a?b', 'a b', 'a#b', 'a'.repeat(129), 'i.ok\n', 'é']) {
    for (const shape of ['recommendationContents', 'libraryPlaylistTracks', 'libraryAlbumTracks', 'libraryArtistAlbums', 'catalogArtistAlbums', 'catalogAlbumTracks', 'catalogPlaylistTracks']) {
      const p = { shape, id };
      if (shape.startsWith('catalog')) p.storefront = 'us';
      assert.equal(ok(p), false, `${shape} ${JSON.stringify(id)}`);
    }
  }
  for (const id of ['.', '..', 'a/b', 'a..b', 'a'.repeat(129), 7]) {
    assert.equal(ok({ shape: 'charts', storefront: 'us', genre: id }), false, String(id));
  }
  for (const storefront of ['US', 'usa', 'u', 'u1', 'us/..', '', 7]) {
    for (const shape of ['catalogArtistAlbums', 'catalogAlbumTracks', 'catalogPlaylistTracks', 'genres', 'charts']) {
      assert.equal(ok({ shape, storefront, id: 'x' }), false, `${shape} ${JSON.stringify(storefront)}`);
    }
  }
  for (const tag of ['EN', 'e', 'en_US', 'en-', 'pt-BR-', 'a'.repeat(36), 'pt BR', 'en-US!', 'en--US', 7]) {
    assert.equal(ok({ shape: 'librarySongs', language: tag }), false, String(tag));
  }
  for (const tag of ['en', 'pt-BR', 'zh-Hans-CN']) assert.equal(ok({ shape: 'librarySongs', language: tag }), true, tag);
  const limits = {
    recommendations: 2, recommendationContents: 10, recentPlayed: 10, recentTracks: 30, heavyRotation: 8, recentlyAdded: 25,
    librarySongs: 25, libraryAlbums: 25, libraryArtists: 25, libraryPlaylists: 25, libraryPlaylistTracks: 100,
    libraryAlbumTracks: 100, libraryArtistAlbums: 100, catalogArtistAlbums: 100, catalogAlbumTracks: 100,
    catalogPlaylistTracks: 100, favoriteTracks: 100, genres: 20, charts: 200,
  };
  const required = {
    recommendationContents: { id: 'rec.1' }, libraryPlaylistTracks: { id: 'p.1' }, libraryAlbumTracks: { id: 'l.1' },
    libraryArtistAlbums: { id: 'r.1' },
    catalogArtistAlbums: { storefront: 'us', id: 'a1' },
    catalogAlbumTracks: { storefront: 'us', id: 'a1' }, catalogPlaylistTracks: { storefront: 'us', id: 'pl.1' },
    genres: { storefront: 'us' }, charts: { storefront: 'us' },
  };
  for (const [shape, max] of Object.entries(limits)) {
    const base = { shape, ...(required[shape] || {}) };
    assert.equal(ok({ ...base, limit: max }), true, `${shape} max ${max}`);
    for (const limit of [0, max + 1, -1, 1.5, '5', null]) {
      assert.equal(ok({ ...base, limit }), false, `${shape} limit ${limit}`);
    }
    for (const offset of [-1, 1000000001, 1.5, '0', null]) {
      assert.equal(ok({ ...base, offset }), false, `${shape} offset ${offset}`);
    }
    assert.equal(ok({ ...base, offset: 0 }), true);
    assert.equal(ok({ ...base, offset: 1000000000 }), true);
  }
});

test('command size cap', () => {
  const big = cmd('setQueue', { ids: ['a'] }) + ' '.repeat(P.MAX_COMMAND_BYTES);
  assert.equal(P.parseCommand(big).code, 'too-large');
  assert.equal(P.parseCommand('x'.repeat(P.MAX_COMMAND_BYTES + 1)).code, 'too-large');
  assert.equal(P.parseCommand(cmd('configure', { developerToken: 'a'.repeat(5000) })).code, 'bad-payload');
});

test('every START-HERE event encodes, and unknown ops do not', () => {
  const samples = {
    ready: { cdm: 'ready', helperVersion: '0.1.0', electron: '45.5.0', musickit: 'loaded', cdmVersion: '4.10.3112.0', musickitVersion: '3.2646.0' },
    authStatus: { configured: true, state: 'signedIn' },
    token: { source: 'web', expiresInS: 4567000 },
    signInWindow: { state: 'open' },
    state: { playback: 'playing', volume: 0.5, index: 2 },
    nowPlaying: { id: '1', title: 'T', artist: 'A', album: 'B', durationMs: 1000, artworkUrl: 'https://is1-ssl.mzstatic.com/image/x/300x300.jpg' },
    time: { s: 1.5, durationS: 200 },
    queue: { index: 0, items: [{ id: '1', title: 'T', artist: 'A', durationMs: 1000 }] },
    error: { code: 'playback-failed', message: 'nope' },
    apiResult: { ok: true, data: { data: [{ id: '1' }] } },
    outputStatus: { seq: 1, ok: true },
  };
  assert.deepEqual([...P.EVENT_OPS].sort(), Object.keys(samples).sort());
  for (const [op, payload] of Object.entries(samples)) {
    const r = P.encodeEvent(op, payload, op === 'apiResult' ? 9 : undefined);
    assert.equal(r.ok, true, op);
    const parsed = JSON.parse(r.line);
    assert.equal(parsed.v, 1);
    assert.equal(parsed.op, op);
    assert.equal(parsed.replyTo, op === 'apiResult' ? 9 : undefined);
  }
  assert.equal(P.encodeEvent('musicUserToken', {}).ok, false);
  assert.equal(P.encodeEvent('toString', {}).ok, false);
  assert.equal(P.encodeEvent('nowPlaying', { id: null }).ok, true);
});

test('events reject extra fields, so a token field cannot ride along', () => {
  assert.equal(P.encodeEvent('authStatus', { configured: true, state: 'signedIn', musicUserToken: 'x' }).ok, false);
  assert.equal(P.encodeEvent('state', { playback: 'playing', volume: 1, index: 0, developerToken: 'x' }).ok, false);
  assert.equal(P.encodeEvent('nowPlaying', { id: null, extra: 1 }).ok, false);
  assert.equal(P.encodeEvent('state', { playback: 'dancing', volume: 1, index: 0 }).ok, false);
  assert.equal(P.encodeEvent('state', { playback: 'playing', volume: 2, index: 0 }).ok, false);
  assert.equal(P.encodeEvent('time', { s: NaN }).ok, false);
  assert.equal(P.encodeEvent('error', { code: 'made-up', message: 'x' }).ok, false);
});

test('nowPlaying cleans text and only passes on https mzstatic artwork, dropping just the picture', () => {
  const base = { id: 'x1', title: 'a\u0000b\nc', artist: 'A', album: 'B', durationMs: 5, artworkUrl: null };
  const r = JSON.parse(P.encodeEvent('nowPlaying', base).line);
  assert.equal(r.payload.title, 'a b c');
  const longTitle = 'word '.repeat(80);
  assert.equal(JSON.parse(P.encodeEvent('nowPlaying', { ...base, title: longTitle }).line).payload.title.length, 300);
  for (const url of [
    'http://a.mzstatic.com/x.jpg', 'https://evil.example/x.jpg', 'https://mzstatic.com.evil.example/x.jpg',
    'https://user:pw@a.mzstatic.com/x.jpg', 'https://a.mzstatic.com:444/x.jpg', 'javascript:alert(1)', 'data:image/png;base64,AAAA',
    `https://a.mzstatic.com/${'x/'.repeat(260)}a.jpg`, `https://evil.example/${'A'.repeat(250)}.jpg`, 'not an address', 5,
  ]) {
    const sent = P.encodeEvent('nowPlaying', { ...base, artworkUrl: url });
    assert.equal(sent.ok, true, String(url));
    assert.equal(JSON.parse(sent.line).payload.artworkUrl, null, String(url));
  }
  assert.equal(P.encodeEvent('nowPlaying', { ...base, artworkUrl: 'https://is1-ssl.mzstatic.com/a/b.jpg' }).ok, true);
});

test('credential-shaped content never leaves the helper', () => {
  const filteredJwt = P.encodeEvent('apiResult', { ok: true, data: { note: TOKEN.replace('aaaaaaaaaaaaaaaa1', 'eyJhbGciOiJFUzI1NiJ9') } }, 4);
  assert.deepEqual([filteredJwt.ok, filteredJwt.code], [false, 'response-filtered']);
  const filteredBlob = P.encodeEvent('apiResult', { ok: true, data: { blob: 'A'.repeat(250) } }, 4);
  assert.deepEqual([filteredBlob.ok, filteredBlob.code], [false, 'response-filtered']);
  // Other events keep the generic code, and a malformed apiResult is still bad-event: the host can tell the three apart.
  assert.equal(P.encodeEvent('nowPlaying', { id: 'a', title: 'x'.repeat(10) + 'A'.repeat(250), artist: 'a', album: 'b', durationMs: 1, artworkUrl: null }).code, 'bad-event');
  assert.equal(P.encodeEvent('apiResult', { ok: 'yes' }).code, 'bad-event');
  assert.ok(P.ERROR_CODES.includes('response-filtered'));
  assert.ok(P.ERROR_CODES.includes('busy'));
  const e = JSON.parse(P.encodeEvent('error', { code: 'playback-failed', message: `failed with ${'eyJhbGciOiJFUzI1NiJ9'}.eyJpc3MiOiJ4In0.${'S'.repeat(40)} end` }).line);
  assert.equal(e.payload.message.includes('eyJ'), false);
  assert.match(e.payload.message, /\[redacted\]/);
  assert.equal(P.scrub('x'.repeat(130)), '[redacted]');
  assert.equal(P.looksSecret('plain text'), false);
  // A long picture address on Apple's image host is not a secret; the same run anywhere else, or a token in it, still is.
  const path = 'image/thumb/' + 'a1b2/'.repeat(50) + 'cropped.png/{w}x{h}bb.jpg';
  assert.equal(P.encodeEvent('apiResult', { ok: true, data: { url: 'https://is1-ssl.mzstatic.com/' + path } }, 4).ok, true);
  assert.equal(P.looksSecret('https://example.com/' + path), true);
  assert.equal(P.looksSecret('https://is1-ssl.mzstatic.com/eyJhbGciOiJFUzI1NiJ9.eyJpc3MiOiJ4In0.sig'), true);
});

test('one item the credential filter refuses does not take the rest of its list with it', () => {
  const album = (id, extra = {}) => ({ id, type: 'library-albums', attributes: { name: id, ...extra } });
  const bad = album('l.bad', { artwork: { url: 'https://example.com/' + 'A'.repeat(250) } });
  const data = { data: [album('l.one'), bad, album('l.two')], next: '/v1/me/library/albums?offset=25', meta: { total: 40 } };
  const out = P.encodeEvent('apiResult', { ok: true, data }, 4);
  assert.equal(out.ok, true);
  assert.equal(out.withheld, 1);
  assert.equal(P.looksSecret(out.line), false);
  const sent = JSON.parse(out.line).payload.data;
  assert.deepEqual(sent.data.map((a) => a.id), ['l.one', 'l.two']);
  assert.deepEqual([sent.next, sent.meta.total], [data.next, 40]);
  // Nothing left, or something outside the items, still refuses the whole answer.
  const song = (id, extra = {}) => ({ id, type: 'library-songs', attributes: { name: id, ...extra } });
  const badSong = song('i.bad', { url: 'https://example.com/' + 'A'.repeat(250) });
  for (const whole of [{ data: [bad] }, { data: [album('l.one')], note: 'A'.repeat(250) }, { data: [song('i.one'), badSong] }]) {
    assert.equal(P.encodeEvent('apiResult', { ok: true, data: whole }, 4).code, 'response-filtered');
  }
});

test('apiResult is size capped and rejects non-JSON values', () => {
  const rows = Array.from({ length: 4000 }, (_, i) => ({ id: String(i), name: 'song number ' + i, pad: 'x'.repeat(40) }));
  const r = P.encodeEvent('apiResult', { ok: true, data: rows }, 3);
  assert.deepEqual([r.ok, r.code], [false, 'response-too-large']);
  assert.equal(P.encodeEvent('apiResult', { ok: true, data: { f() {} } }).ok, false);
  assert.equal(P.encodeEvent('apiResult', { ok: true, data: { n: Infinity } }).ok, false);
  let deep = {};
  for (let i = 0; i < 40; i++) deep = { d: deep };
  assert.equal(P.encodeEvent('apiResult', { ok: true, data: deep }).ok, false);
});

test('replyTo must be an unsigned 32 bit integer', () => {
  const ok = { playback: 'idle', volume: 1, index: -1 };
  assert.equal(P.encodeEvent('state', ok, 0).ok, true);
  assert.equal(P.encodeEvent('state', ok, -1).ok, false);
  assert.equal(P.encodeEvent('state', ok, 2 ** 32).ok, false);
  assert.equal(P.encodeEvent('state', ok, '1').ok, false);
});

test('page events: allowed ops only, strict envelope, ready is main-only', () => {
  const ev = (o) => JSON.stringify(o);
  assert.equal(P.parsePageEvent(ev({ op: 'state', payload: {} })).ok, true);
  assert.equal(P.parsePageEvent(ev({ op: 'ready', payload: {} })).ok, false);
  assert.equal(P.parsePageEvent(ev({ op: 'token', payload: { source: 'web' } })).ok, false);
  assert.equal(P.parsePageEvent(ev({ op: 'state', payload: {}, v: 1 })).ok, false);
  assert.equal(P.parsePageEvent(ev({ op: 'state', payload: {}, replyTo: 'x' })).ok, false);
  assert.equal(P.parsePageEvent('{').code, 'bad-json');
  assert.equal(P.parsePageEvent({}).ok, false);
  assert.equal(P.parsePageEvent('x'.repeat(P.MAX_EVENT_BYTES + 1)).code, 'too-large');
  const mk = P.parsePageEvent(ev({ op: 'musickit', payload: { state: 'loaded', version: '3.2646.0' } }));
  assert.deepEqual([mk.ok, mk.payload.state, mk.payload.version], [true, 'loaded', '3.2646.0']);
  assert.equal(P.parsePageEvent(ev({ op: 'musickit', payload: { state: 'loaded', extra: 1 } })).ok, false);
});

test('peekCommandId reads the id from the fixed start of a command line and nothing else', () => {
  const line = (id, rest = '"op":"play","payload":{}}') => `{"v":1,"id":${id},${rest}`;
  assert.equal(P.peekCommandId(line(0)), 0);
  assert.equal(P.peekCommandId(line(41)), 41);
  assert.equal(P.peekCommandId(line(4294967295)), 4294967295);
  // Not a command id: out of range, signed, fractional, padded, reordered, or text smuggled into a payload.
  for (const id of [4294967296, 99999999999, -1, 1.5, '01', '"7"', 'null']) assert.equal(P.peekCommandId(line(id)), undefined, String(id));
  assert.equal(P.peekCommandId('{"id":5,"v":1,"op":"play","payload":{}}'), undefined);
  assert.equal(P.peekCommandId(` ${line(5)}`), undefined);
  assert.equal(P.peekCommandId('{"v":1,"op":"play","id":5,"payload":{}}'), undefined);
  assert.equal(P.peekCommandId(`{"v":1,"op":"play","payload":{"id":5,"op":"x"}}`), undefined);
  assert.equal(P.peekCommandId('x'.repeat(100000)), undefined);
  assert.equal(P.peekCommandId(undefined), undefined);
  assert.equal(P.peekCommandId(7), undefined);
  // Whatever it returns, parseCommand agrees for a well formed line.
  const real = line(1234);
  assert.equal(P.peekCommandId(real), P.parseCommand(real).id);
});

test('rate limiter: burst, then refill', () => {
  const rl = new RateLimiter({ burst: 3, perSecond: 2 });
  assert.equal(rl.take(0), true);
  assert.equal(rl.take(0), true);
  assert.equal(rl.take(0), true);
  assert.equal(rl.take(0), false);
  assert.equal(rl.take(400), false);
  assert.equal(rl.take(600), true);
});

test('signInWindow carries one of two words, and the page cannot send it', () => {
  for (const state of ['open', 'closed']) assert.equal(P.encodeEvent('signInWindow', { state }).ok, true);
  for (const bad of [{}, { state: 'other' }, { state: 'open', url: 'https://idmsa.apple.com/' }]) assert.equal(P.encodeEvent('signInWindow', bad).ok, false);
  assert.equal(P.parsePageEvent(JSON.stringify({ op: 'signInWindow', payload: { state: 'closed' } })).ok, false);
});
