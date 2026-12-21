'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const W = require('../lib/webtoken');
const A = require('../lib/allowlist');
const P = require('../lib/protocol');

const NOW = 1_800_000_000_000;
const DAY = 86400;
// Made up tokens, built here so that no token shaped text is in the source tree.
const enc = (value) => Buffer.from(JSON.stringify(value)).toString('base64url');
const jwt = (claims = {}, header = {}, sign = 's') => [
  enc({ typ: 'JWT', alg: 'ES256', kid: 'TESTKEY', ...header }),
  enc({ iss: W.ISSUER, iat: NOW / 1000, exp: NOW / 1000 + 50 * DAY, root_https_origin: ['apple.com'], ...claims }),
  sign.repeat(86),
].join('.');
const WEB = jwt();
const STORED = jwt({ iss: 'OWNTEAM' }, {}, 'o');
const SCRIPT = '/assets/index~AbC123.js';
const PAGE = `<html><script type="module" crossorigin src="${SCRIPT}"></script></html>`;
const bundle = (...tokens) => `const a="x";${tokens.map((t, i) => `const t${i}="${t}";`).join('')}`;

/** A fake Apple: \`page\` and \`script\` are texts, errors or statuses, \`refuses\` lists the tokens its test answers with 401. */
function apple({ page = PAGE, script = bundle(WEB), refuses = [], checkStatus } = {}) {
  const log = [];
  const site = { page, script, refuses, checkStatus, log };
  const answer = (value) => {
    if (value instanceof Error) throw value;
    return typeof value === 'number' ? new Response(null, { status: value }) : new Response(value);
  };
  site.fetch = async (url, options = {}) => {
    log.push(url);
    assert.equal(A.decideTokenRequest({ url, fromPage: false }).allow, true, 'the token session lets it through: ' + url);
    assert.ok(options.signal instanceof AbortSignal, 'every request has a time limit');
    if (url === W.PAGE_URL) return answer(site.page);
    if (url === W.CHECK_URL) {
      assert.equal(options.headers.origin, 'https://music.apple.com');
      const token = options.headers.authorization.replace('Bearer ', '');
      return new Response(null, { status: site.checkStatus || (site.refuses.includes(token) ? 401 : 200) });
    }
    return answer(site.script);
  };
  site.count = (url) => log.filter((u) => u === url).length;
  return site;
}
const clocked = (site, extra = {}) => {
  const clock = { ms: NOW };
  return { clock, keeper: new W.TokenKeeper({ fetch: site.fetch, now: () => clock.ms, ...extra }) };
};
const CONFIGURE = { developerToken: STORED, appName: 'Banana', appBuild: '1' };

test('finds the scripts of the page: only its own /assets/ scripts, in order, a bounded number', () => {
  const html = `${PAGE}<script src="${SCRIPT}"></script><script src="/includes/x.js"></script><script src='/assets/b-2.js'></script>
    <script src="https://evil.example/assets/x.js"></script><script src="//evil.example/assets/y.js"></script><script src="/assets/../x.js"></script>`;
  assert.deepEqual(W.scriptUrls(html), ['https://music.apple.com' + SCRIPT, 'https://music.apple.com/assets/b-2.js']);
  const many = Array.from({ length: 50 }, (_, i) => `<script src="/assets/s${i}.js"></script>`).join('');
  assert.equal(W.scriptUrls(many).length, 6);
  assert.deepEqual(W.scriptUrls(''), []);
});

test('takes only the Apple Music token of the web player out of the bundle', () => {
  const nowS = NOW / 1000;
  assert.deepEqual(W.findToken(bundle(jwt({ iss: 'OTHER' }), WEB), nowS), { token: WEB, expiresAt: nowS + 50 * DAY });
  for (const [why, token] of [
    ['another issuer', jwt({ iss: 'OTHER' })],
    ['another algorithm', jwt({}, { alg: 'HS256' })],
    ['no key id', jwt({}, { kid: '' })],
    ['expired', jwt({ exp: nowS - 1 })],
    ['about to expire', jwt({ exp: nowS + W.MIN_REMAINING_S - 1 })],
    ['no real expiry', jwt({ exp: nowS + 5000 * DAY })],
    ['expiry is not a number', jwt({ exp: 'soon' })],
    ['not JSON', 'eyJ' + 'a'.repeat(30) + '.eyJ' + 'b'.repeat(30) + '.' + 'c'.repeat(40)],
  ]) {
    assert.equal(W.findToken(bundle(token), nowS), null, why);
  }
});

test('configure gets the web token, and the host learns the source and expiry but never the token', async () => {
  const site = apple();
  const { keeper } = clocked(site);
  const r = await keeper.prepare(CONFIGURE);
  assert.deepEqual(r.payload, { ...CONFIGURE, developerToken: WEB });
  assert.deepEqual(r.info, { source: 'web', expiresInS: 50 * DAY });
  const line = P.encodeEvent('token', r.info);
  assert.ok(line.ok && !line.line.includes('eyJ'));
  assert.equal(P.encodeEvent('token', { ...r.info, developerToken: WEB }).ok, false);
});

test('works without a stored token, and says so when there is no token at all', async () => {
  const { developerToken: _, ...bare } = CONFIGURE;
  assert.equal((await clocked(apple()).keeper.prepare(bare)).payload.developerToken, WEB);
  assert.equal(await clocked(apple({ page: 503 })).keeper.prepare(bare), null);
});

test('falls back to the stored token whatever goes wrong with the web one', async () => {
  const offline = () => Object.assign(new TypeError('offline'), {});
  for (const [why, options] of [
    ['the page is unreachable', { page: offline() }],
    ['the page answers an error', { page: 403 }],
    ['the page has no scripts', { page: '<html></html>' }],
    ['the script is gone', { script: 404 }],
    ['the bundle has no token', { script: 'const a=1;' }],
    ['the bundle has only another token', { script: bundle(jwt({ iss: 'OTHER' })) }],
    ['Apple refuses the web token', { refuses: [WEB] }],
  ]) {
    const site = apple(options);
    const r = await clocked(site).keeper.prepare(CONFIGURE);
    assert.deepEqual([r.payload.developerToken === STORED, r.info], [true, { source: 'stored' }], why);
    assert.equal(site.count(W.PAGE_URL), 2, 'read once more, then no further: ' + why);
  }
});

test('a page that never answers does not hold the configure past its time', async () => {
  const site = apple();
  const never = () => new Promise(() => {});
  const { keeper } = clocked({ ...site, fetch: never }, { budgetMs: 30 });
  assert.equal((await keeper.prepare(CONFIGURE)).info.source, 'stored');
});

test('an oversized page or script is dropped', async () => {
  const site = apple({ page: 'x'.repeat(13 * 1024 * 1024) + PAGE });
  assert.equal((await clocked(site).keeper.prepare(CONFIGURE)).info.source, 'stored');
});

test('no clear answer about the token is not a refusal', async () => {
  const site = apple({ checkStatus: 503 });
  assert.equal((await clocked(site).keeper.prepare(CONFIGURE)).info.source, 'web');
  assert.equal(site.count(W.PAGE_URL), 1);
});

test('a refused web token is read again, and a new one is used', async () => {
  const next = jwt({}, {}, 'n');
  const site = apple({ refuses: [WEB] });
  const { keeper } = clocked(site);
  const inner = site.fetch;
  keeper.fetch = (url, options) => {
    if (url === W.PAGE_URL && site.count(W.PAGE_URL) === 1) site.script = bundle(next);
    return inner(url, options);
  };
  assert.equal((await keeper.prepare(CONFIGURE)).payload.developerToken, next);
});

test('the token is kept in memory: a page that comes back is configured without reading it again', async () => {
  const site = apple();
  const { keeper, clock } = clocked(site);
  await Promise.all([keeper.prefetch(), keeper.prefetch()]);
  await keeper.prepare(CONFIGURE);
  await keeper.prepare(CONFIGURE);
  assert.equal(site.count(W.PAGE_URL), 1);
  // Close to its expiry it is read again.
  clock.ms += 50 * DAY * 1000 - W.MIN_REMAINING_S * 1000 + 1000;
  site.script = bundle(jwt({ exp: clock.ms / 1000 + 60 * DAY }));
  assert.equal((await keeper.prepare(CONFIGURE)).info.expiresInS, 60 * DAY);
  assert.equal(site.count(W.PAGE_URL), 2);
});

test('a 401 or 403 is a refused token only when Apple refuses the token by itself, and is reported once', async () => {
  const site = apple();
  const { keeper, clock } = clocked(site);
  assert.equal(await keeper.onRefusal(), false, 'nothing is configured yet');
  await keeper.prepare(CONFIGURE);
  const before = site.count(W.CHECK_URL);
  assert.equal(await keeper.onRefusal(), false, 'the token is fine: it was about the sign in');
  site.refuses.push(WEB);
  assert.equal(await keeper.onRefusal(), false, 'asked less than a minute ago');
  assert.equal(site.count(W.CHECK_URL), before + 1);
  clock.ms += W.RECHECK_GAP_MS;
  assert.deepEqual(await Promise.all([keeper.onRefusal(), keeper.onRefusal()]), [true, false]);
  clock.ms += W.RECHECK_GAP_MS;
  assert.equal(await keeper.onRefusal(), false, 'the host was told');
});

test('the token session reaches the web player page, its scripts and the token test, and nothing else', () => {
  const ok = (url, fromPage = false) => A.decideTokenRequest({ url, fromPage }).allow;
  for (const url of [W.PAGE_URL, W.CHECK_URL, 'https://music.apple.com/br/browse', 'https://music.apple.com' + SCRIPT]) {
    assert.equal(ok(url), true, url);
    assert.equal(ok(url, true), false, 'never for a page: ' + url);
    assert.equal(ok(url.replace('https:', 'http:')), false, url);
  }
  for (const url of [
    'https://music.apple.com/', 'https://music.apple.com/us/album/1', 'https://music.apple.com/assets/x.css', 'https://music.apple.com/assets/a/b.js',
    'https://api.music.apple.com/v1/me/library/songs', 'https://amp-api.music.apple.com/v1/test', 'https://music.apple.com.evil.example/us/new',
    'https://u:p@music.apple.com/us/new', 'https://music.apple.com:8443/us/new', 'https://example.com/', '', 'nope',
  ]) assert.equal(ok(url), false, url);
  // The other session cannot read the web player's pages, and nothing of the token session is kept on disk.
  assert.equal(A.decideRequest({ url: W.PAGE_URL, resourceType: 'xhr' }).allow, false);
  assert.ok(!A.TOKEN_PARTITION.startsWith('persist:') && A.TOKEN_PARTITION !== A.PARTITION);
});

test('the token code has no way to log, store or report a token', () => {
  const src = fs.readFileSync(path.join(__dirname, '..', 'lib', 'webtoken.js'), 'utf8').replace(/\/\/.*$/gm, '').replace(/\/\*[^]*?\*\//g, '');
  assert.ok(!/console|process\.|stderr|stdout|slog|emit|localStorage/.test(src));
  assert.deepEqual([...src.matchAll(/require\(([^)]+)\)/g)].map((m) => m[1]), ["'./allowlist'"]);
  const main = fs.readFileSync(path.join(__dirname, '..', 'main.js'), 'utf8').replace(/\/\/.*$/gm, '');
  assert.ok(!/(?:slog|emitError|emit)\([^)]*prepared\.payload/.test(main));
});
