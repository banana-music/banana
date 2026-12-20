import assert from 'node:assert/strict';
import test from 'node:test';
import worker, { App } from './worker.mjs';

function fixture(t, upstream) {
  const values = new Map();
  const storage = {
    get: async key => values.get(key),
    put: async (key, value) => values.set(key, value),
    delete: async key => values.delete(key),
    transaction: async callback => callback(storage),
  };
  let gate = Promise.resolve();
  const state = { storage, blockConcurrencyWhile: work => {
    const result = gate.then(work);
    gate = result.catch(() => {});
    return result;
  } };
  const env = { SOUNDCLOUD_CLIENT_ID: 'mock-id', SOUNDCLOUD_CLIENT_SECRET: 'mock-secret',
    PER_IP: { limit: async () => ({ success: true }) } };
  const app = new App(state, env);
  env.APP = { idFromName: name => name, get: () => app };
  t.mock.method(globalThis, 'fetch', upstream);
  const call = (path, options) => worker.fetch(new Request('https://worker.example/v1' + path, options), env);
  return { env, call, storage };
}

function tokens(n = 1) {
  return Response.json({ access_token: 'access-' + n, refresh_token: 'refresh-' + n, expires_in: 3600 });
}

const track = {
  urn: 'soundcloud:tracks:10', title: 'Demo song', duration: 10000,
  user: { username: 'Demo artist' }, permalink_url: 'https://soundcloud.com/demo/song',
  stream_url: 'https://example.test/stream',
};

test('unconfigured broker reports link-only mode without a network request', async t => {
  const { call, env } = fixture(t, () => assert.fail('unexpected fetch'));
  delete env.SOUNDCLOUD_CLIENT_SECRET;
  assert.deepEqual(await (await call('/status')).json(), { available: false });
  assert.equal((await call('/search?q=hello')).status, 503);
});

test('public reads share a token across concurrent calls and refresh it once', async t => {
  let grants = 0;
  const { call, storage } = fixture(t, async (url, options) => {
    if (String(url) === 'https://secure.soundcloud.com/oauth/token') {
      if (++grants === 1) {
        assert.equal(options.body.get('grant_type'), 'client_credentials');
        assert.equal(options.headers.Authorization, 'Basic ' + btoa('mock-id:mock-secret'));
        assert.equal(options.body.has('client_secret'), false);
      } else {
        assert.equal(options.body.get('grant_type'), 'refresh_token');
        assert.equal(options.body.get('refresh_token'), 'refresh-1');
      }
      return tokens(grants);
    }
    assert.equal(url.origin, 'https://api.soundcloud.com');
    assert.equal(url.searchParams.get('q'), 'Example');
    assert.equal(options.headers.Authorization, 'OAuth access-' + grants);
    return Response.json([track], { headers: { 'X-Ratelimit-Remaining': '9' } });
  });
  const search = () => call('/search?q=Example', { headers: { Authorization: 'Bearer ignored' } });
  const [result] = await Promise.all([search(), search()]);
  assert.equal(grants, 1);
  assert.equal(result.headers.get('X-Ratelimit-Remaining'), '9');
  assert.deepEqual(await result.json(), { items: [{
    urn: track.urn, permalink: track.permalink_url, title: track.title,
    uploader: track.user.username, durationMs: track.duration,
  }], more: false });
  await storage.put('token', { ...await storage.get('token'), expiresAt: 0 });
  await Promise.all([search(), search()]);
  assert.equal(grants, 2);
});

test('rejects unexpected URLs and blocks authorization on unexpected redirects', async t => {
  let calls = 0;
  const { call } = fixture(t, async (url, options) => {
    calls++;
    if (calls === 1) return tokens();
    assert.equal(options.redirect, 'manual');
    return Response.redirect('https://example.test/tracks/' + track.urn);
  });
  for (const path of ['/resolve?url=https://example.test/demo/song',
    '/tracks/soundcloud:playlists:10', '/tracks/soundcloud:tracks:10/streams']) {
    assert.equal((await call(path)).status, 400);
  }
  assert.equal(calls, 0);
  assert.equal((await call('/resolve?url=https://soundcloud.com/demo/song')).status, 502);
  assert.equal(calls, 2);
});

test('resolves an official playlist redirect and drops uncredited tracks', async t => {
  const { call } = fixture(t, async url => {
    if (String(url).startsWith('https://secure.soundcloud.com')) return tokens();
    if (url.pathname === '/resolve') {
      return Response.redirect('https://api.soundcloud.com/playlists/soundcloud%3Aplaylists%3A2?secret_token=discard');
    }
    assert.equal(url.search, '');
    return Response.json({ ...track, urn: 'soundcloud:playlists:2',
      permalink_url: 'https://soundcloud.com/demo/sets/demo',
      tracks: [track, { ...track, user: null }] });
  });
  const result = await call('/resolve?url=https://soundcloud.com/demo/sets/demo');
  assert.equal(result.status, 200);
  assert.equal((await result.json()).tracks.items.length, 1);
});

test('OAuth exchange fixes the redirect URI and returns only user tokens', async t => {
  const verifier = 'v'.repeat(43);
  const { call } = fixture(t, async (url, options) => {
    assert.equal(url, 'https://secure.soundcloud.com/oauth/token');
    assert.equal(options.body.get('grant_type'), 'authorization_code');
    assert.equal(options.body.get('redirect_uri'), 'banana://soundcloud/callback');
    assert.equal(options.body.get('code_verifier'), verifier);
    return tokens();
  });
  const exchange = body => call('/oauth/exchange', { method: 'POST', body: JSON.stringify(body) });
  assert.equal((await exchange({ code: 'good', verifier: 'short' })).status, 400);
  const response = await exchange({ code: 'good', verifier, redirectUri: 'https://example.test' });
  assert.equal(response.headers.get('Cache-Control'), 'no-store');
  assert.deepEqual(await response.json(), await tokens().json());
});

test('account reads require a user token and never return upstream errors verbatim', async t => {
  const { call } = fixture(t, async (url, options) => {
    assert.equal(url.pathname, '/me/likes/tracks');
    assert.equal(options.headers.Authorization, 'OAuth user-token');
    return new Response('private upstream error', { status: 429, headers: { 'Retry-After': '15' } });
  });
  assert.equal((await call('/me/likes/tracks')).status, 401);
  const response = await call('/me/likes/tracks', { headers: { Authorization: 'Bearer user-token' } });
  assert.equal(response.status, 429);
  assert.equal(response.headers.get('Retry-After'), '15');
  assert.deepEqual(await response.json(), { error: 'rateLimited' });
});

test('rate limits are applied before upstream reads', async t => {
  const { call, env, storage } = fixture(t, () => assert.fail('unexpected fetch'));
  env.PER_IP = { limit: async () => ({ success: false }) };
  assert.equal((await call('/me', { headers: { Authorization: 'Bearer user-token' } })).status, 429);
  env.PER_IP = { limit: async () => ({ success: true }) };
  await storage.put('reads', Array(40).fill(Date.now()));
  assert.equal((await call('/me', { headers: { Authorization: 'Bearer user-token' } })).status, 429);
});
