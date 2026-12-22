'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const { setup, configure } = require('./fixture');

const FAVORITE = { id: 9, op: 'favoriteAdd', payload: { type: 'songs', id: '1440857781' } };

// A signed in player whose Apple API is `answer`. Every call it gets is kept with its options.
async function writer(answer) {
  const api = [];
  const t = setup({
    isAuthorized: true,
    api: {
      async music(...args) {
        api.push(args);
        return answer();
      },
    },
  });
  await configure(t.ctl);
  t.sent.length = 0;
  return { ...t, api };
}

test('favoriteAdd is one POST for one song, and Apple\'s body stays in the helper', async () => {
  const t = await writer(() => ({ data: { secret: 'body' } }));
  await t.ctl.handleCommand(FAVORITE);
  assert.deepEqual(t.api, [['/v1/me/favorites', { 'ids[songs]': '1440857781' }, { fetchOptions: { method: 'POST' } }]]);
  assert.deepEqual(t.sent, [{ op: 'apiResult', payload: { ok: true, data: {} }, replyTo: 9 }]);
  // The real answer is a 202 without a body.
  const empty = await writer(() => ({ data: undefined }));
  await empty.ctl.handleCommand(FAVORITE);
  assert.deepEqual(empty.sent[0].payload, { ok: true, data: {} });
});

const POST = { method: 'POST' };
const track = (id) => ({ id, type: 'songs' });

test('each library write is one POST that the helper builds itself', async () => {
  for (const [op, payload, path, params, body] of [
    ['playlistAdd', { id: 'p.abc123', songs: ['2', '1', '2'] }, '/v1/me/library/playlists/p.abc123/tracks', {}, { data: [track('2'), track('1'), track('2')] }],
    ['playlistCreate', { name: 'Früh "wach" & müde', songs: ['7'] }, '/v1/me/library/playlists', {}, { attributes: { name: 'Früh "wach" & müde' }, relationships: { tracks: { data: [track('7')] } } }],
    ['playlistCreate', { name: 'Empty', songs: [] }, '/v1/me/library/playlists', {}, { attributes: { name: 'Empty' } }],
    ['favoriteAdd', { type: 'albums', id: '9' }, '/v1/me/favorites', { 'ids[albums]': '9' }, null],
    ['favoriteAdd', { type: 'playlists', id: 'pl.u-1' }, '/v1/me/favorites', { 'ids[playlists]': 'pl.u-1' }, null],
    ['favoriteAdd', { type: 'artists', id: '5765' }, '/v1/me/favorites', { 'ids[artists]': '5765' }, null],
    ['libraryAdd', { type: 'songs', ids: ['1', '2'] }, '/v1/me/library', { 'ids[songs]': '1,2' }, null],
    ['libraryAdd', { type: 'albums', ids: ['9'] }, '/v1/me/library', { 'ids[albums]': '9' }, null],
  ]) {
    const t = await writer(() => ({ data: { data: [{ id: 'p.new', attributes: { name: 'private' } }] } }));
    await t.ctl.handleCommand({ id: 9, op, payload });
    assert.equal(t.api.length, 1, op);
    const [sentPath, sentParams, options] = t.api[0];
    assert.equal(sentPath, path);
    assert.deepEqual(sentParams, params);
    assert.deepEqual(Object.keys(options), ['fetchOptions']);
    const { body: sentBody, ...rest } = options.fetchOptions;
    assert.deepEqual(rest, POST);
    assert.deepEqual(sentBody === undefined ? null : JSON.parse(sentBody), body);
    assert.deepEqual(t.sent, [{ op: 'apiResult', payload: { ok: true, data: {} }, replyTo: 9 }], 'Apple\'s body stays in the helper');
  }
});

test('the playlist edits are one request each, built from checked fields, and a rename keeps the rest', async () => {
  const list = '/v1/me/library/playlists/p.a';
  for (const [op, payload, method, path, params, body] of [
    ['playlistRemoveSong', { id: 'p.a', song: 'i.1' }, 'DELETE', list + '/tracks', { 'ids[library-songs]': 'i.1', mode: 'all' }, null],
    ['playlistDelete', { id: 'p.a' }, 'DELETE', list, {}, null],
    ['playlistReorder', { id: 'p.a', entries: ['i.2', 'i.v', 'i.1'], videos: [1] }, 'PUT', list + '/tracks', {}, { data: [{ id: 'i.2', type: 'library-songs' }, { id: 'i.v', type: 'library-music-videos' }, { id: 'i.1', type: 'library-songs' }] }],
    ['playlistRename', { id: 'p.a', name: 'New', description: 'Two\nlines', isPublic: true }, 'PATCH', list, { with: 'shared' }, { attributes: { name: 'New', description: 'Two\nlines', isPublic: true } }],
    ['playlistRename', { id: 'p.a', name: 'New', isPublic: false }, 'PATCH', list, {}, { attributes: { name: 'New', isPublic: false } }],
    ['playlistRename', { id: 'p.a', name: 'New' }, 'PATCH', list, {}, { attributes: { name: 'New' } }],
  ]) {
    const t = await writer(() => ({ data: undefined }));
    await t.ctl.handleCommand({ id: 9, op, payload });
    assert.equal(t.api.length, 1, op);
    const [sentPath, sentParams, { fetchOptions }] = t.api[0];
    assert.deepEqual([sentPath, sentParams, fetchOptions.method], [path, params, method]);
    assert.deepEqual(fetchOptions.body === undefined ? null : JSON.parse(fetchOptions.body), body);
    assert.deepEqual(t.sent, [{ op: 'apiResult', payload: { ok: true, data: {} }, replyTo: 9 }]);
    for (const bad of [{ ...payload, id: '..' }, { ...payload, id: '' }, { ...payload, method: 'POST' }, {}, null]) {
      const no = await writer(() => ({}));
      await no.ctl.handleCommand({ id: 9, op, payload: bad });
      assert.equal(no.sent.at(-1).payload.code, 'bad-payload');
      assert.equal(no.api.length, 0);
    }
    const failing = await writer(() => { throw new TypeError('Failed to fetch'); });
    await failing.ctl.handleCommand({ id: 9, op, payload });
    assert.equal(failing.api.length, 1, 'never sent again');
  }
});

test('a new order that is not whole or not clean is never sent', async () => {
  const good = { id: 'p.a', entries: ['i.1', 'i.2'], videos: [] };
  for (const bad of [{ entries: [] }, { entries: ['i.1'] }, { entries: ['i.1', '..'] }, { entries: Array(501).fill('i.1') }, { videos: [2] }, { videos: [1, 0] }, { videos: 'x' }]) {
    const t = await writer(() => ({}));
    await t.ctl.handleCommand({ id: 9, op: 'playlistReorder', payload: { ...good, ...bad } });
    assert.equal(t.sent.at(-1).payload.code, 'bad-payload');
    assert.equal(t.api.length, 0);
  }
});

test('favoriteRemove takes out one item at a time, and never sent again', async () => {
  for (const [type, id] of [['songs', '1440857781'], ['albums', '9'], ['playlists', 'pl.u-1'], ['artists', '5765']]) {
    const t = await writer(() => ({ data: undefined }));
    await t.ctl.handleCommand({ id: 9, op: 'favoriteRemove', payload: { type, id } });
    assert.deepEqual(t.api, [['/v1/me/favorites', { ['ids[' + type + ']']: id }, { fetchOptions: { method: 'DELETE' } }]]);
    assert.deepEqual(t.sent, [{ op: 'apiResult', payload: { ok: true, data: {} }, replyTo: 9 }]);
  }
  const failing = await writer(() => { throw Object.assign(new Error('x'), { data: { status: 403 } }); });
  await failing.ctl.handleCommand({ id: 9, op: 'favoriteRemove', payload: { type: 'songs', id: '1' } });
  assert.equal(failing.api.length, 1);
  assert.equal(failing.sent[0].payload.status, 403);
  const t = await writer(() => ({}));
  for (const payload of [{ type: 'songs' }, { type: 'songs', id: '1,2' }, { type: 'stations', id: '1' }, { type: 'songs', id: ['1'] }, { type: 'songs', id: '1', method: 'POST' }, null]) {
    await t.ctl.handleCommand({ id: 9, op: 'favoriteRemove', payload });
    assert.equal(t.sent.at(-1).payload.code, 'bad-payload', JSON.stringify(payload));
  }
  t.music.isAuthorized = false;
  await t.ctl.handleCommand({ id: 9, op: 'favoriteRemove', payload: { type: 'songs', id: '1' } });
  assert.equal(t.sent.at(-1).payload.status, 401);
  assert.equal(t.api.length, 0);
});

test('a library write needs a sign-in and a valid payload, and is sent once', async () => {
  const good = { playlistAdd: { id: 'p.a', songs: ['1'] }, playlistCreate: { name: 'Mine', songs: [] }, libraryAdd: { type: 'songs', ids: ['1'] } };
  for (const [op, payload] of Object.entries(good)) {
    const out = await writer(() => ({}));
    out.music.isAuthorized = false;
    await out.ctl.handleCommand({ id: 9, op, payload });
    assert.deepEqual(out.sent[0].payload, { ok: false, code: 'api-failed', status: 401 });
    assert.equal(out.api.length, 0);
    const failing = await writer(() => { throw new TypeError('Failed to fetch'); });
    await failing.ctl.handleCommand({ id: 9, op, payload });
    assert.equal(failing.api.length, 1);
    assert.deepEqual(failing.sent[0].payload, { ok: false, code: 'api-failed' });
    for (const bad of [{ ...payload, method: 'DELETE' }, { ...payload, path: '/v1/me' }, {}, [], null]) {
      const t = await writer(() => ({}));
      await t.ctl.handleCommand({ id: 9, op, payload: bad });
      assert.equal(t.sent.at(-1).payload.code, 'bad-payload', op + JSON.stringify(bad));
      assert.equal(t.api.length, 0);
    }
  }
});

test('a refused write carries its status wherever MusicKit put it, and is never sent again', async () => {
  for (const [error, status] of [
    [Object.assign(new Error('x'), { data: { status: 400 } }), 400],
    [Object.assign(new Error('x'), { data: { status: 403 } }), 403],
    [Object.assign(new Error('x'), { status: 429 }), 429],
  ]) {
    const t = await writer(() => { throw error; });
    await t.ctl.handleCommand(FAVORITE);
    assert.equal(t.api.length, 1);
    assert.deepEqual(t.sent, [{ op: 'apiResult', payload: { ok: false, code: 'api-failed', status }, replyTo: 9 }]);
  }
});

test('a write that failed on the way says so without a status', async () => {
  for (const error of [new TypeError('Failed to fetch'), Object.assign(new Error('x'), { data: { status: 'nonsense' } }), undefined]) {
    const t = await writer(() => { throw error; });
    await t.ctl.handleCommand(FAVORITE);
    assert.equal(t.api.length, 1);
    assert.deepEqual(t.sent[0].payload, { ok: false, code: 'api-failed' });
  }
});

test('nothing is written while nobody is signed in, or for a payload the parser would refuse', async () => {
  const out = await writer(() => ({}));
  out.music.isAuthorized = false;
  await out.ctl.handleCommand(FAVORITE);
  assert.deepEqual(out.sent[0].payload, { ok: false, code: 'api-failed', status: 401 });
  assert.equal(out.api.length, 0);
  const t = await writer(() => ({}));
  for (const payload of [{ type: 'stations', id: '1' }, { type: 'songs', id: '1,2' }, { type: 'songs', id: '1', method: 'DELETE' }, { type: 'songs' }, [], null]) {
    await t.ctl.handleCommand({ id: 9, op: 'favoriteAdd', payload });
    assert.equal(t.sent.at(-1).payload.code, 'bad-payload', JSON.stringify(payload));
  }
  assert.equal(t.api.length, 0);
});

test('a read can never become a write', async () => {
  const t = await writer(() => ({ data: {} }));
  await t.ctl.handleCommand({ id: 2, op: 'apiRequest', payload: { path: '/v1/me/favorites', params: { 'ids[songs]': '1' } } });
  await t.ctl.handleCommand({ id: 3, op: 'browseRequest', payload: { shape: 'librarySongs' } });
  assert.equal(t.api.length, 2);
  for (const args of t.api) assert.equal(args[2], undefined);
});
