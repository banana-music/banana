'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const { setup, configure } = require('./fixture');

const HOST = 'https://amp-api.music.apple.com';
const PATH = '/v1/catalog/br/songs/1440857781/';
const COMMAND = { id: 9, op: 'songLyrics', payload: { storefront: 'br', id: '1440857781' } };
const text = (ttml) => ({ data: { data: [{ id: 'private', type: 'lyrics', attributes: { ttml, playParams: { id: 'private' } } }] } });
const refuse = (status) => () => { throw Object.assign(new Error('no'), { data: { status } }); };

// A player whose Apple API gives `answers`, one after the other.
async function reader(answers, overrides = {}, deps = {}) {
  const api = [];
  const t = setup({
    isAuthorized: true,
    api: { async music(...args) { api.push(args); return answers.shift()(); } },
    ...overrides,
  }, deps);
  await configure(t.ctl);
  t.sent.length = 0;
  await t.ctl.handleCommand(COMMAND);
  return { sent: t.sent, api };
}
const only = (data) => [{ op: 'apiResult', payload: { ok: true, data }, replyTo: 9 }];

test('songLyrics reads the word times first and passes on only the lyrics text', async () => {
  const t = await reader([() => text('<tt>made up</tt>')]);
  assert.deepEqual(t.api, [[PATH + 'syllable-lyrics', {}, { url: HOST + PATH + 'syllable-lyrics' }]]);
  assert.deepEqual(t.sent, only({ ttml: '<tt>made up</tt>' }));
});

test('songLyrics asks for the line times when there are no word times, or too many of them', async () => {
  for (const first of [refuse(404), () => ({ data: { data: [] } }), () => text(''), () => text(7), () => undefined, () => text('x'.repeat(4000))]) {
    const t = await reader([first, () => text('<tt>lines</tt>')], {}, { maxEventBytes: 2000 });
    assert.deepEqual(t.api.map((c) => c[0]), [PATH + 'syllable-lyrics', PATH + 'lyrics']);
    assert.deepEqual(t.sent, only({ ttml: '<tt>lines</tt>' }));
  }
});

test('a song without lyrics is no failure, and a refusal ends it at once', async () => {
  assert.deepEqual((await reader([refuse(404), refuse(404)])).sent, only({ ttml: null }));
  for (const status of [401, 403, 429, 500]) {
    const t = await reader([refuse(status)]);
    assert.equal(t.api.length, 1);
    assert.deepEqual(t.sent, [{ op: 'apiResult', payload: { ok: false, code: 'api-failed', status }, replyTo: 9 }]);
  }
  const offline = await reader([() => { throw new Error('offline'); }]);
  assert.deepEqual(offline.sent, [{ op: 'apiResult', payload: { ok: false, code: 'api-failed' }, replyTo: 9 }]);
});

test('songLyrics sends nothing without a sign in', async () => {
  const t = await reader([], { isAuthorized: false });
  assert.equal(t.api.length, 0);
  assert.deepEqual(t.sent, [{ op: 'apiResult', payload: { ok: false, code: 'api-failed', status: 401 }, replyTo: 9 }]);
});
