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
  for (const payload of [{ type: 'albums', id: '1' }, { type: 'songs', id: '1,2' }, { type: 'songs', id: '1', method: 'DELETE' }, { type: 'songs' }, [], null]) {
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
