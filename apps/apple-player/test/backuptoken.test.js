'use strict';
// The backup token server, against a fake Apple and a fake server with throwaway keys made for each run.
const test = require('node:test');
const assert = require('node:assert/strict');
const { generateKeyPairSync, sign } = require('node:crypto');
const W = require('../lib/webtoken');
const A = require('../lib/allowlist');
const { setup } = require('./controller/fixture');

const NOW = 1_800_000_000_000;
const NOW_S = NOW / 1000;
const SERVER = 'https://tokens.example.test';
const SERVER_URL = SERVER + W.TOKEN_PATH;
const KEY = generateKeyPairSync('ec', { namedCurve: 'P-256' }).privateKey;
const enc = (value) => Buffer.from(JSON.stringify(value)).toString('base64url');
const es256 = (claims) => {
  const input = `${enc({ alg: 'ES256', kid: 'TESTKEY001' })}.${enc(claims)}`;
  return `${input}.${sign('sha256', Buffer.from(input), { key: KEY, dsaEncoding: 'ieee-p1363' }).toString('base64url')}`;
};
const serverToken = (claims = {}) => es256({ iss: 'TESTTEAM01', iat: NOW_S, exp: NOW_S + 12 * 3600, ...claims });
const WEB = es256({ iss: W.ISSUER, iat: NOW_S, exp: NOW_S + 50 * 86400 });
const STORED = es256({ iss: 'OWNTEAM001', iat: NOW_S, exp: NOW_S + 30 * 86400 });
const BACKUP = serverToken();
const CONFIGURE = { developerToken: STORED, appName: 'Banana', appBuild: '1' };

/** `web` is 'ok', 'missing', 'refused' or 'slow'; `answer` makes the server's reply. */
function world({ web = 'ok', answer, refuses = [] } = {}) {
  const site = { web, log: [], checks: [] };
  site.answer = answer || (() => new Response(JSON.stringify({ token: BACKUP, expiresAt: NOW_S + 12 * 3600 })));
  site.fetch = async (url, options) => {
    site.log.push(url);
    assert.equal(A.decideTokenRequest({ url, fromPage: false, server: SERVER }).allow, true, url);
    if (url === SERVER_URL) {
      assert.equal(options.redirect, 'error');
      return site.answer();
    }
    if (url === W.CHECK_URL) {
      const token = options.headers.authorization.replace('Bearer ', '');
      site.checks.push({ token, origin: options.headers.origin, referer: options.headers.referer });
      const bad = refuses.includes(token) || (token === WEB && site.web === 'refused');
      return new Response(null, { status: bad ? 401 : 200 });
    }
    if (site.web === 'slow') return new Promise(() => {});
    if (site.web === 'late') await new Promise((resolve) => setTimeout(resolve, 60));
    if (site.web === 'missing') return new Response(null, { status: 500 });
    return new Response(url === W.PAGE_URL ? '<script src="/assets/a.js"></script>' : `const t="${WEB}"`);
  };
  site.asked = () => site.log.filter((u) => u === SERVER_URL).length;
  return site;
}
function keeper(site, extra = {}) {
  const clock = { ms: NOW };
  return { clock, tokens: new W.TokenKeeper({ fetch: site.fetch, now: () => clock.ms, server: SERVER, budgetMs: 400, askServerMs: 40, ...extra }) };
}
const used = (prepared) => [prepared.info.source, prepared.payload.developerToken, prepared.payload.editorial];

test('a build without a server never contacts one and keeps the stored token as the fallback', async () => {
  const site = world({ web: 'missing' });
  const tokens = new W.TokenKeeper({ fetch: site.fetch, now: () => NOW });
  assert.deepEqual(used(await tokens.prepare(CONFIGURE)), ['stored', STORED, undefined]);
  assert.equal(site.asked(), 0);
  assert.equal(tokens.budgetMs, 12000);
});

test('the web token stays first, and the server is not asked while it works', async () => {
  const site = world();
  const { tokens } = keeper(site);
  assert.deepEqual(used(await tokens.prepare(CONFIGURE)), ['web', WEB, undefined]);
  assert.equal(site.asked(), 0);
});

for (const web of ['missing', 'refused', 'slow']) {
  test(`a ${web} web token gets the server's, sent with the real origin`, async () => {
    const site = world({ web });
    const { tokens } = keeper(site);
    const prepared = await tokens.prepare(CONFIGURE);
    assert.deepEqual(used(prepared), ['server', BACKUP, false]);
    assert.equal(prepared.info.expiresInS, 12 * 3600);
    assert.deepEqual(site.checks.at(-1), { token: BACKUP, origin: A.PLAYER_ORIGIN, referer: undefined });
  });
}

const json = (body, init) => () => new Response(JSON.stringify(body), init);
for (const [why, answer] of [
  ['429', json({ error: 'rate_limited' }, { status: 429, headers: { 'retry-after': '60' } })],
  ['503', json({ error: 'disabled' }, { status: 503, headers: { 'retry-after': '3600' } })],
  ['a server without a key', json({ error: 'not_set_up' }, { status: 503, headers: { 'retry-after': '3600' } })],
  ['no answer', () => { throw new TypeError('offline'); }],
  ['something that is not JSON', () => new Response('<html>')],
  ['an oversized answer', json({ token: BACKUP, padding: 'x'.repeat(9000) })],
  ["a token with the web player's issuer", json({ token: serverToken({ iss: W.ISSUER }) })],
  ['a token about to expire', json({ token: serverToken({ exp: NOW_S + W.MIN_REMAINING_S - 1 }) })],
  ['text around the token', json({ token: `x ${BACKUP}` })],
]) {
  test(`${why} from the server falls through to the stored token, and to none without one`, async () => {
    const site = world({ web: 'missing', answer });
    const { tokens } = keeper(site);
    assert.deepEqual(used(await tokens.prepare(CONFIGURE)), ['stored', STORED, undefined]);
    assert.equal(await keeper(site).tokens.prepare({ appName: 'Banana', appBuild: '1' }), null);
  });
}

test('a web token that comes late is still used when the server has nothing to give, and the server is asked once', async () => {
  const site = world({ web: 'late', answer: json({ error: 'not_set_up' }, { status: 503, headers: { 'retry-after': '3600' } }) });
  assert.deepEqual(used(await keeper(site).tokens.prepare(CONFIGURE)), ['web', WEB, undefined]);
  assert.equal(site.asked(), 1);
});

test('a web token that came while the server used up the time is still taken', async () => {
  const site = world({ web: 'late', answer: async () => { await new Promise((r) => setTimeout(r, 400)); return new Response(null, { status: 503 }); } });
  assert.deepEqual(used(await keeper(site, { budgetMs: 50 }).tokens.prepare(CONFIGURE)), ['web', WEB, undefined]);
});

test('a server token that Apple refuses is not used', async () => {
  const site = world({ web: 'missing', refuses: [BACKUP] });
  assert.equal((await keeper(site).tokens.prepare(CONFIGURE)).info.source, 'stored');
});

test('after a 429 the server is left alone for as long as it asks', async () => {
  const site = world({ web: 'missing', answer: json({}, { status: 429, headers: { 'retry-after': '60' } }) });
  const { tokens, clock } = keeper(site);
  await tokens.prepare(CONFIGURE);
  clock.ms += 59_000;
  await tokens.prepare(CONFIGURE);
  assert.equal(site.asked(), 1);
  clock.ms += 1_000;
  await tokens.prepare(CONFIGURE);
  assert.equal(site.asked(), 2);
});

test('a run stays on the server token, and the next run goes back to the web token', async () => {
  const site = world({ web: 'missing' });
  const { tokens } = keeper(site);
  await tokens.prepare(CONFIGURE);
  site.web = 'ok';
  assert.equal((await tokens.prepare(CONFIGURE)).info.source, 'server');
  assert.equal(site.asked(), 1);
  assert.equal((await keeper(site).tokens.prepare(CONFIGURE)).info.source, 'web');
});

test('a refused server token is reported once and dropped', async () => {
  const refuses = [];
  const site = world({ web: 'missing', refuses });
  const { tokens, clock } = keeper(site);
  await tokens.prepare(CONFIGURE);
  refuses.push(BACKUP);
  clock.ms += W.RECHECK_GAP_MS;
  assert.equal(await tokens.onRefusal(), true);
  assert.equal(await tokens.onRefusal(), false);
  assert.equal(tokens.backup, null);
});

test("only a bare https origin that is not Apple's counts as a token server", () => {
  assert.equal(A.tokenServer(SERVER), SERVER);
  assert.equal(A.tokenServer(SERVER + '/'), SERVER);
  for (const bad of [undefined, '', 'http://tokens.example.test', SERVER + '/v1', SERVER + '?a=1', 'https://user@tokens.example.test',
    'https://localhost', 'https://127.0.0.1', 'https://api.music.apple.com', 'https://tokens.example.test:8443/x']) {
    assert.equal(A.tokenServer(bad), null, String(bad));
  }
  assert.equal(A.decideTokenRequest({ url: SERVER_URL, fromPage: false }).allow, false, 'no server, no request');
  for (const url of [SERVER + '/', SERVER + '/v1/token?x=1', 'https://other.example.test/v1/token']) {
    assert.equal(A.decideTokenRequest({ url, fromPage: false, server: SERVER }).allow, false, url);
  }
  assert.equal(A.decideTokenRequest({ url: SERVER_URL, fromPage: true, server: SERVER }).allow, false);
});

test("with the server's token the page leaves the editorial extensions out instead of asking the web player's host", async () => {
  const reads = [];
  const t = setup({ api: { async music(...args) { reads.push(args); return { data: { data: [] } }; } } });
  await t.ctl.handleCommand({ id: 1, op: 'configure', payload: { developerToken: BACKUP, appName: 'Banana', appBuild: '1', editorial: false } });
  const artist = '/v1/catalog/br/artists/159260351';
  await t.ctl.handleCommand({ id: 2, op: 'apiRequest', payload: { path: artist, params: { views: 'latest-release', extend: 'editorialArtwork,editorialVideo' } } });
  assert.deepEqual(reads.at(-1), [artist, { views: 'latest-release' }]);
  await t.ctl.handleCommand({ id: 3, op: 'apiRequest', payload: { path: artist, params: { extend: 'artistBio,editorialVideo' } } });
  assert.deepEqual(reads.at(-1), [artist, { extend: 'artistBio' }]);
});

test("with the server's token the favorite songs playlist is looked up on MusicKit's host only", async () => {
  const reads = [];
  const t = setup({ api: { async music(...args) { reads.push(args); return { data: { data: [] } }; } } });
  await t.ctl.handleCommand({ id: 1, op: 'configure', payload: { developerToken: BACKUP, appName: 'Banana', appBuild: '1', editorial: false } });
  await t.ctl.handleCommand({ id: 3, op: 'authorize', payload: {} });
  await t.ctl.handleCommand({ id: 4, op: 'browseRequest', payload: { shape: 'favoriteTracks', limit: 25, offset: 0 } });
  assert.deepEqual(reads.map((args) => [args[0], args.length]), [['/v1/me/library/playlists', 2]]);
});

test("with the server's token no lyrics are asked for, because only the web player's token can read their host", async () => {
  const reads = [];
  const t = setup({ isAuthorized: true, api: { async music(...args) { reads.push(args); return { data: { data: [] } }; } } });
  await t.ctl.handleCommand({ id: 1, op: 'configure', payload: { developerToken: BACKUP, appName: 'Banana', appBuild: '1', editorial: false } });
  await t.ctl.handleCommand({ id: 5, op: 'songLyrics', payload: { storefront: 'br', id: '1440857781' } });
  assert.deepEqual(reads, []);
  assert.deepEqual(t.sent.at(-1), { op: 'apiResult', payload: { ok: true, data: { ttml: null } }, replyTo: 5 });
});

test("main.js keeps the real Origin for the server's token and passes the server only to the token session", () => {
  const main = require('node:fs').readFileSync(require('node:path').join(__dirname, '..', 'main.js'), 'utf8');
  assert.match(main, /tokens\.inUse\.source === 'server'\) return callback\(\{ requestHeaders: details\.requestHeaders \}\);/);
  assert.match(main, /const server = policy\.tokenServer\(given\);/);
  assert.equal((main.match(/token-server'/g) || []).length, 1);
});
