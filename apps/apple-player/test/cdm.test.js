'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const { waitForCdm, versionOf } = require('../lib/cdm');

const ID = 'oimompecagnajdejgnnjijobebaeigek';
const fake = (whenReady, status = { [ID]: { status: 'updated', version: '4.10.3112.0' } }) => ({
  WIDEVINE_CDM_ID: ID,
  whenReady,
  status: () => status,
});

test('ready: reports the CDM version', async () => {
  let asked;
  const c = fake((req) => {
    asked = req;
    return Promise.resolve([{ id: ID }]);
  });
  assert.deepEqual(await waitForCdm({ components: c, timeoutMs: 1000 }), { cdm: 'ready', version: '4.10.3112.0' });
  assert.deepEqual(asked, [ID]);
});

test('rejected install becomes unavailable, not an exception', async () => {
  const c = fake(() => Promise.reject(new Error('offline')));
  assert.deepEqual(await waitForCdm({ components: c, timeoutMs: 1000 }), { cdm: 'unavailable', reason: 'rejected' });
});

test('a synchronous throw is also unavailable', async () => {
  const c = fake(() => {
    throw new Error('boom');
  });
  assert.deepEqual(await waitForCdm({ components: c, timeoutMs: 1000 }), { cdm: 'unavailable', reason: 'rejected' });
});

test('timeout does not hang, and the late result stays observable', async () => {
  let resolveLate;
  const c = fake(() => new Promise((r) => (resolveLate = r)));
  const r = await waitForCdm({ components: c, timeoutMs: 20 });
  assert.deepEqual([r.cdm, r.reason], ['unavailable', 'timeout']);
  resolveLate([]);
  assert.deepEqual(await r.late, { ok: true });
});

test('stock Electron without the components API is unavailable', async () => {
  assert.deepEqual(await waitForCdm({ components: undefined }), { cdm: 'unavailable', reason: 'no-components-api' });
  assert.deepEqual(await waitForCdm({ components: {} }), { cdm: 'unavailable', reason: 'no-components-api' });
});

test('version helper ignores odd values', () => {
  assert.equal(versionOf(fake(null, { [ID]: { version: '4.10.3112.0' } })), '4.10.3112.0');
  assert.equal(versionOf(fake(null, { [ID]: { version: '<b>' } })), undefined);
  assert.equal(versionOf(fake(null, {})), undefined);
  assert.equal(versionOf({ status() { throw new Error('x'); } }), undefined);
});
