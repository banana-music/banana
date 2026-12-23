'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const { setup, configure } = require('./fixture');

const COMMAND = { id: 9, op: 'stationTracks', payload: { id: 'ra.u-made-up' } };
const song = (n) => ({ id: String(n), type: 'songs', href: '/v1/catalog/br/songs/' + n, attributes: {
  name: 'Song ' + n, artistName: 'Made up', albumName: 'Album', durationInMillis: 200000, isrc: 'AA0000000001', releaseDate: '2020-01-02',
  playParams: { id: String(n), kind: 'song' }, artwork: { url: 'https://is1-ssl.mzstatic.com/image/thumb/x/{w}x{h}bb.jpg', width: 3000 },
  playAssets: [{ bitRate: 256, url: 'https://audio-ssl.itunes.apple.com/x' }], previews: [{ url: 'https://audio-ssl.itunes.apple.com/p' }], hasLyrics: true } });

async function ask(answer, overrides = {}, command = COMMAND) {
  const api = [];
  const t = setup({ isAuthorized: true, api: { async music(...args) { api.push(args); return answer(); } }, ...overrides });
  await configure(t.ctl);
  t.sent.length = 0;
  await t.ctl.handleCommand(command);
  return { sent: t.sent, api };
}

test('stationTracks asks once for ten songs and passes on only what the host reads', async () => {
  const t = await ask(() => ({ data: { data: Array.from({ length: 12 }, (_, n) => song(n + 1)) } }));
  assert.deepEqual(t.api, [['/v1/me/stations/next-tracks/ra.u-made-up', { limit: 10 }, { fetchOptions: { method: 'POST' } }]]);
  assert.equal(t.sent.length, 1);
  const { op, payload, replyTo } = t.sent[0];
  assert.deepEqual([op, replyTo, payload.ok, payload.data.data.length], ['apiResult', 9, true, 10]);
  assert.deepEqual(payload.data.data[0], { id: '1', type: 'songs', attributes: {
    name: 'Song 1', artistName: 'Made up', albumName: 'Album', durationInMillis: 200000, isrc: 'AA0000000001', releaseDate: '2020-01-02',
    playParams: { id: '1', kind: 'song' }, artwork: { url: 'https://is1-ssl.mzstatic.com/image/thumb/x/{w}x{h}bb.jpg' } } });
});

test('a station with nothing to give is an empty list, and a refusal is told once and not repeated', async () => {
  for (const answer of [() => undefined, () => ({ data: {} }), () => ({ data: { data: [] } })]) {
    assert.deepEqual((await ask(answer)).sent, [{ op: 'apiResult', payload: { ok: true, data: { data: [] } }, replyTo: 9 }]);
  }
  for (const status of [401, 403, 404, 429, 500]) {
    const t = await ask(() => { throw Object.assign(new Error('no'), { data: { status } }); });
    assert.equal(t.api.length, 1);
    assert.deepEqual(t.sent, [{ op: 'apiResult', payload: { ok: false, code: 'api-failed', status }, replyTo: 9 }]);
  }
});

test('stationTracks sends nothing without a sign in or for anything but a station', async () => {
  const out = await ask(() => assert.fail('no request'), { isAuthorized: false });
  assert.equal(out.api.length, 0);
  assert.equal(out.sent[0].payload.status, 401);
  for (const payload of [{ id: 'pl.1' }, { id: 'ra.../me' }, { id: 'ra.1', limit: 3 }, {}]) {
    const t = await ask(() => assert.fail('no request'), {}, { ...COMMAND, payload });
    assert.equal(t.api.length, 0);
    assert.equal(t.sent[0].payload.code, 'bad-payload');
  }
});
