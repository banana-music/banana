import assert from 'node:assert/strict';
import { generateKeyPairSync, verify } from 'node:crypto';
import test from 'node:test';
import { check } from '../scripts/check.mjs';
import worker from '../src/index.js';
import { clientKey, handle, REUSE_S, TOKEN_TTL_S } from '../src/token.js';

const NOW = 1_800_000_000;
const APPLE_MAX_S = 15_777_000;

// A throwaway key pair, made fresh for each run. No real Apple key is ever used here.
function keys(keyId = 'TESTKEY001') {
  const { privateKey, publicKey } = generateKeyPairSync('ec', { namedCurve: 'P-256' });
  const pem = privateKey.export({ type: 'pkcs8', format: 'pem' });
  return { publicKey, pem, secrets: { APPLE_TEAM_ID: 'TESTTEAM01', APPLE_KEY_ID: keyId, APPLE_PRIVATE_KEY: pem } };
}
const limiter = (limit = Infinity) => {
  const seen = new Map();
  return { limit: async ({ key }) => ({ success: (seen.set(key, (seen.get(key) ?? 0) + 1), seen.get(key) <= limit) }) };
};
const env = (extra = {}) => ({ ...keys().secrets, PER_CLIENT: limiter(), ...extra });
const get = (e, at = NOW, { path = '/v1/token', method = 'GET', ip = '203.0.113.7' } = {}) =>
  handle(new Request(`https://tokens.test${path}`, { method, headers: { 'cf-connecting-ip': ip } }), e, at * 1000);
const status = async (e) => (await get(e, NOW, { path: '/v1/status' })).text();
const decode = (part) => JSON.parse(Buffer.from(part, 'base64url'));
const goodSignature = (token, publicKey) => {
  const [head, claims, signature] = token.split('.');
  return verify('sha256', Buffer.from(`${head}.${claims}`), { key: publicKey, dsaEncoding: 'ieee-p1363' }, Buffer.from(signature, 'base64url'));
};

test('returns only a token and its expiry, signed with ES256 and verifiable', async () => {
  const pair = keys();
  const response = await get(env(pair.secrets));
  assert.equal(response.status, 200);
  assert.equal(response.headers.get('cache-control'), 'no-store');
  assert.equal(response.headers.get('access-control-allow-origin'), null);
  const body = await response.json();
  assert.deepEqual(Object.keys(body), ['token', 'expiresAt']);
  const [head, claims] = body.token.split('.');
  assert.deepEqual(decode(head), { alg: 'ES256', kid: 'TESTKEY001' });
  assert.deepEqual(decode(claims), { iss: 'TESTTEAM01', iat: NOW, exp: NOW + TOKEN_TTL_S });
  assert.equal(body.expiresAt, NOW + TOKEN_TTL_S);
  assert.ok(TOKEN_TTL_S <= APPLE_MAX_S);
  assert.ok(goodSignature(body.token, pair.publicKey));
});

test('takes the key however it was pasted, and spaces around the IDs', async () => {
  const pair = keys();
  const body = pair.pem.split('\n').slice(1, -2).join('');
  const pasted = {
    'with Windows line breaks': pair.pem.replaceAll('\n', '\r\n'),
    'with the line breaks lost': pair.pem.replaceAll('\n', ''),
    'with spaces for line breaks': pair.pem.replaceAll('\n', ' '),
    'with written \\n': pair.pem.replaceAll('\n', '\\n'),
    'in quotes': `"${pair.pem.replaceAll('\n', '\\n')}"`,
    'without the first and last line': body,
  };
  for (const [how, APPLE_PRIVATE_KEY] of Object.entries(pasted)) {
    const response = await get(env({ APPLE_TEAM_ID: ' TESTTEAM01 ', APPLE_KEY_ID: 'TESTKEY001\n', APPLE_PRIVATE_KEY }));
    assert.equal(response.status, 200, how);
    assert.ok(goodSignature((await response.json()).token, pair.publicKey), how);
  }
});

test('without its settings, or with half or wrong ones, it is not set up, never hands out a token and repeats no value', async () => {
  const pair = keys();
  const M = 'SECRETMARKER';
  const webToken = `eyJhbGciOiJFUzI1NiJ9.${Buffer.from(`{"iss":"AMPWebPlay","x":"${M}"}`).toString('base64url')}.c2ln`;
  const none = { APPLE_TEAM_ID: undefined, APPLE_KEY_ID: undefined, APPLE_PRIVATE_KEY: undefined };
  const rsa = generateKeyPairSync('rsa', { modulusLength: 2048 }).privateKey.export({ type: 'pkcs8', format: 'pem' });
  const cases = [
    [none, /APPLE_TEAM_ID: missing\nAPPLE_KEY_ID: missing\nAPPLE_PRIVATE_KEY: missing\n/],
    [{ ...none, APPLE_TEAM_ID: '  ' }, /APPLE_TEAM_ID: missing/],
    [{ APPLE_PRIVATE_KEY: undefined }, /APPLE_TEAM_ID: ok\nAPPLE_KEY_ID: ok\nAPPLE_PRIVATE_KEY: missing\n/],
    [{ APPLE_TEAM_ID: M }, /APPLE_TEAM_ID: must be 10 capital letters and digits/],
    [{ APPLE_KEY_ID: 'TESTTEAM01' }, /APPLE_KEY_ID: the same as APPLE_TEAM_ID/],
    [{ APPLE_PRIVATE_KEY: webToken }, /APPLE_PRIVATE_KEY: this is a token, not a key/],
    [{ APPLE_PRIVATE_KEY: `Bearer ${webToken}` }, /APPLE_PRIVATE_KEY: this is a token, not a key/],
    [{ APPLE_KEY_ID: webToken }, /APPLE_KEY_ID: this is a token, not an ID/],
    [{ APPLE_PRIVATE_KEY: M }, /APPLE_PRIVATE_KEY: not a key/],
    [{ APPLE_PRIVATE_KEY: pair.pem.slice(0, 120) }, /APPLE_PRIVATE_KEY: not a key/],
    [{ APPLE_PRIVATE_KEY: rsa }, /APPLE_PRIVATE_KEY: not a key/],
    [{ ORIGINS: 'not an origin' }, /ORIGINS: must be origins/],
    [{ ORIGINS: ['https://music.example.com'] }, /ORIGINS: must be origins/],
  ];
  for (const [extra, expected] of cases) {
    const response = await get(env({ ...pair.secrets, ...extra }));
    assert.equal(response.status, 503);
    assert.equal(response.headers.get('retry-after'), '3600');
    const body = await response.json();
    assert.deepEqual(Object.keys(body), ['error', 'message']);
    assert.equal(body.error, 'not_set_up');
    const text = await status(env({ ...pair.secrets, ...extra }));
    assert.match(text, expected);
    assert.match(text, /\nNot ready\. /);
    for (const value of [M, 'eyJ', 'TESTTEAM01', 'TESTKEY001', pair.pem.split('\n')[1]]) assert.ok(!(text + body.message).includes(value), 'a value is repeated');
  }
});

test('the status page says ready, and that it is switched off, without a value or a token', async () => {
  const e = env();
  assert.equal(await status(e), 'APPLE_TEAM_ID: ok\nAPPLE_KEY_ID: ok\nAPPLE_PRIVATE_KEY: ok\n\nReady. This page cannot tell whether Apple accepts the key.\n');
  e.DISABLED = 'true';
  assert.match(await status(e), /switched off\n\nNot ready/);
  assert.equal((await get(env({ PER_CLIENT: limiter(0) }), NOW, { path: '/v1/status' })).status, 429, 'it counts for the limit too');
});

test('adds the origin claim only when ORIGINS is set', async () => {
  const body = await (await get(env({ ORIGINS: 'banana-apple://player, https://music.example.com' }))).json();
  assert.deepEqual(decode(body.token.split('.')[1]).origin, ['banana-apple://player', 'https://music.example.com']);
});

test('reuses a token for an hour, then signs a new one', async () => {
  const e = env();
  const first = await (await get(e)).json();
  assert.deepEqual(await (await get(e, NOW + REUSE_S - 1)).json(), first);
  const next = await (await get(e, NOW + REUSE_S)).json();
  assert.notEqual(next.token, first.token);
  assert.ok(first.expiresAt - (NOW + REUSE_S - 1) >= 11 * 3600);
});

test('a changed or removed key is used at once, in spite of the kept token', async () => {
  const e = env();
  assert.equal((await get(e)).status, 200);
  const other = keys('TESTKEY002');
  Object.assign(e, other.secrets);
  const rotated = await (await get(e, NOW + 1)).json();
  assert.equal(decode(rotated.token.split('.')[0]).kid, 'TESTKEY002');
  assert.ok(goodSignature(rotated.token, other.publicKey));
  delete e.APPLE_PRIVATE_KEY;
  assert.equal((await get(e, NOW + 2)).status, 503);
});

test('the off switch wins over a kept token', async () => {
  const e = env();
  assert.equal((await get(e)).status, 200);
  for (const on of ['true', '1', 'yes', true, 1, {}]) {
    e.DISABLED = on;
    const response = await get(e);
    assert.equal(response.status, 503);
    assert.equal((await response.json()).error, 'disabled');
  }
  for (const off of ['false', 'False', '0', '', ' ', false, 0, null]) {
    e.DISABLED = off;
    assert.equal((await get(e)).status, 200);
  }
});

test('limits each address on its own', async () => {
  const e = env({ PER_CLIENT: limiter(2) });
  assert.deepEqual([(await get(e)).status, (await get(e)).status], [200, 200]);
  const limited = await get(e);
  assert.equal(limited.status, 429);
  assert.equal(limited.headers.get('retry-after'), '60');
  assert.equal((await get(e, NOW, { ip: '198.51.100.9' })).status, 200);
});

test('one IPv6 connection counts as one client, however many addresses it uses', async () => {
  assert.equal(clientKey('203.0.113.7'), '203.0.113.7');
  assert.equal(clientKey('::ffff:203.0.113.7'), '203.0.113.7');
  assert.equal(clientKey(null), 'unknown');
  for (const ip of ['2001:db8:1:2::1', '2001:DB8:1:2:a:b:c:d', '2001:0db8:0001:0002::']) assert.equal(clientKey(ip), '2001:db8:1:2::/64');
  assert.equal(clientKey('2001:db8::1'), '2001:db8:0:0::/64');
  const e = env({ PER_CLIENT: limiter(1) });
  assert.equal((await get(e, NOW, { ip: '2001:db8:1:2::1' })).status, 200);
  assert.equal((await get(e, NOW, { ip: '2001:db8:1:2::2' })).status, 429);
  assert.equal((await get(e, NOW, { ip: '2001:db8:1:3::1' })).status, 200);
});

test('refuses when the limiter is missing or broken', async () => {
  for (const PER_CLIENT of [undefined, { limit: async () => { throw new Error('down'); } }]) {
    const response = await get(env({ PER_CLIENT }));
    assert.equal(response.status, 503);
    assert.equal((await response.json()).error, 'no_limiter');
  }
});

test('other paths and methods get clear errors', async () => {
  assert.equal((await get(env(), NOW, { path: '/' })).status, 404);
  const posted = await get(env(), NOW, { method: 'POST' });
  assert.equal(posted.status, 405);
  assert.equal(posted.headers.get('allow'), 'GET');
});

test('writes nothing to the console', async (t) => {
  const spies = ['log', 'info', 'warn', 'error', 'debug', 'trace'].map((name) => t.mock.method(console, name));
  await get(env());
  await status(env());
  await get(env({ APPLE_PRIVATE_KEY: 'broken' }));
  await get(env({ PER_CLIENT: limiter(0) }));
  await worker.fetch(new Request('https://tokens.test/v1/token'), env());
  assert.equal(spies.reduce((total, spy) => total + spy.mock.callCount(), 0), 0);
});

test('the check says what the server and Apple answered and never shows the token', async () => {
  const token = (await (await get(env())).json()).token;
  const run = (server, apple) => check('https://tokens.test', async (url, options) => {
    if (url === 'https://tokens.test/v1/token') return server();
    assert.equal(url, 'https://api.music.apple.com/v1/test');
    assert.equal(options.headers.authorization, `Bearer ${token}`);
    return apple();
  }, NOW);
  const good = () => new Response(JSON.stringify({ token }));
  const answer = (code) => () => new Response(null, { status: code });
  const results = [
    [await run(good, answer(200)), true, /valid for 12 hours\. Apple accepts it\.$/],
    [await run(good, answer(401)), false, /Apple refused it \(401\)/],
    [await run(good, () => { throw new Error('x'); }), false, /Apple did not answer/],
    [await run(() => new Response('{"error":"not_set_up"}', { status: 503 })), false, /no token \(503, not_set_up\)/],
    [await run(() => new Response('{"error":"<b>MARKER"}', { status: 500 })), false, /no token \(500\)/],
    [await run(() => new Response('<html>')), false, /without a token/],
    [await run(() => { throw new Error('x'); }), false, /did not answer/],
  ];
  for (const [{ ok, lines }, expected, said] of results) {
    assert.equal(ok, expected);
    assert.match(lines.join(' '), said);
    assert.ok(!lines.join(' ').includes(token.slice(0, 20)) && !lines.join(' ').includes('MARKER'));
  }
});
