'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const { createController } = require('../../web/controller');
const P = require('../../lib/protocol');
const { setup, configure, TOKEN, refused } = require('./fixture');

test('every outbound event is valid for the host protocol', async () => {
  const t = setup();
  await configure(t.ctl);
  await t.ctl.handleCommand({ id: 2, op: 'setQueue', payload: { ids: ['1', '2'], startIndex: 1 } });
  t.music.playbackState = 2;
  t.fire('playbackStateDidChange');
  t.music.currentPlaybackTime = 3;
  t.tick(500);
  t.fire('playbackTimeDidChange');
  await t.ctl.handleCommand({ id: 3, op: 'getState', payload: {} });
  await t.ctl.handleCommand({ id: 4, op: 'apiRequest', payload: { path: '/v1/me/library/songs' } });
  t.ctl.reportViolation('script-src-elem', 'https://evil.example/x.js');
  assert.ok(t.sent.length > 8);
  for (const e of t.sent) assert.equal(P.encodeEvent(e.op, e.payload, e.replyTo).ok, true, JSON.stringify(e));
});

test('configure passes the token to MusicKit once and echoes nothing', async () => {
  const t = setup();
  await configure(t.ctl);
  assert.deepEqual(t.calls[0], ['configure', { name: 'Banana', build: '9' }]);
  assert.equal(JSON.stringify(t.sent).includes(TOKEN), false);
  assert.deepEqual(t.sent[0], { op: 'authStatus', payload: { configured: true, state: 'signedOut' }, replyTo: undefined });
  await configure(t.ctl);
  assert.equal(t.sent.at(-1).payload.code, 'already-configured');
  assert.equal(t.sent.at(-1).replyTo, 1);
  assert.equal(JSON.stringify(t.sent).includes(TOKEN), false);
});

test('configure failure is reported without crashing and without the token', async () => {
  const t = setup();
  await t.ctl.handleCommand({ id: 5, op: 'configure', payload: { developerToken: 'bad', appName: 'B', appBuild: '1' } });
  assert.deepEqual(t.sent[0].payload.code, 'configure-failed');
  assert.equal(t.sent[0].replyTo, 5);
  await t.ctl.handleCommand({ id: 6, op: 'play', payload: {} });
  assert.equal(t.sent.at(-1).payload.code, 'not-configured');
});

test('MusicKit missing is a clean error', async () => {
  const sent = [];
  const ctl = createController({ getMusicKit: () => undefined, send: (op, payload, replyTo) => sent.push({ op, payload, replyTo }) });
  await ctl.handleCommand({ id: 1, op: 'configure', payload: { developerToken: TOKEN, appName: 'B', appBuild: '1' } });
  assert.equal(sent[0].payload.code, 'musickit-unavailable');
});

test('authorize reports states and never exposes the music user token', async () => {
  const t = setup();
  await configure(t.ctl);
  t.sent.length = 0;
  await t.ctl.handleCommand({ id: 2, op: 'authorize', payload: {} });
  assert.deepEqual(t.sent.map((e) => e.payload.state), ['authorizing', 'signedIn']);
  assert.equal(JSON.stringify(t.sent).includes('SECRET-USER-TOKEN'), false);
  await t.ctl.handleCommand({ id: 3, op: 'signOut', payload: {} });
  assert.equal(t.sent.at(-1).payload.state, 'signedOut');
});

test('a sign out answers its command, signed in when the script refuses', async () => {
  const ok = setup();
  await configure(ok.ctl);
  ok.sent.length = 0;
  await ok.ctl.handleCommand({ id: 5, op: 'signOut', payload: {} });
  assert.deepEqual([ok.sent.at(-1).payload.state, ok.sent.at(-1).replyTo], ['signedOut', 5]);
  const refused = setup({ async unauthorize() { throw new Error('refused'); } });
  await configure(refused.ctl);
  await refused.ctl.handleCommand({ id: 5, op: 'authorize', payload: {} });
  refused.sent.length = 0;
  await refused.ctl.handleCommand({ id: 6, op: 'signOut', payload: {} });
  assert.deepEqual(refused.sent.map((e) => [e.op, e.payload.code || e.payload.state, e.replyTo]), [['error', 'auth-failed', 6], ['authStatus', 'signedIn', 6]]);
});

test('the final authStatus of an authorize names the command it answers', async () => {
  // So the host can tell a late answer to an attempt it already ended from the answer to the attempt under way.
  const ok = setup();
  await configure(ok.ctl);
  ok.sent.length = 0;
  await ok.ctl.handleCommand({ id: 7, op: 'authorize', payload: {} });
  assert.deepEqual(ok.sent.map((e) => [e.payload.state, e.replyTo]), [['authorizing', undefined], ['signedIn', 7]]);
  const failed = setup({ async authorize() { throw new Error('user closed the popup'); } });
  await configure(failed.ctl);
  failed.sent.length = 0;
  await failed.ctl.handleCommand({ id: 8, op: 'authorize', payload: {} });
  assert.deepEqual(failed.sent.map((e) => [e.payload.state || e.payload.code, e.replyTo]), [['authorizing', undefined], ['failed', 8], ['auth-failed', 8]]);
});

test('a second authorize while one is open joins it instead of opening another window', async () => {
  // After the host's deadline the card offers Sign in again while MusicKit's window may still be
  // open. The new authorize waits for that window, and each command gets its own final answer.
  let settle;
  const t = setup({
    authorize() {
      t.calls.push(['authorize']);
      return new Promise((resolve, reject) => { settle = { resolve, reject }; });
    },
  });
  await configure(t.ctl);
  t.sent.length = 0;
  const first = t.ctl.handleCommand({ id: 7, op: 'authorize', payload: {} });
  t.tick(6 * 60 * 1000);
  const second = t.ctl.handleCommand({ id: 8, op: 'authorize', payload: {} });
  await new Promise((r) => setImmediate(r));
  assert.equal(t.calls.filter((c) => c[0] === 'authorize').length, 1, 'one window');
  t.music.isAuthorized = true;
  settle.resolve('SECRET-USER-TOKEN-MUST-NOT-APPEAR');
  await Promise.all([first, second]);
  const finals = t.sent.filter((e) => e.op === 'authStatus' && e.replyTo !== undefined).map((e) => [e.payload.state, e.replyTo]);
  assert.deepEqual(finals.sort((a, b) => a[1] - b[1]), [['signedIn', 7], ['signedIn', 8]]);
  // Settled: the next authorize asks MusicKit again.
  const third = t.ctl.handleCommand({ id: 9, op: 'authorize', payload: {} });
  await new Promise((r) => setImmediate(r));
  assert.equal(t.calls.filter((c) => c[0] === 'authorize').length, 2);
  settle.reject(new Error('closed'));
  await third;
  assert.deepEqual(t.sent.filter((e) => e.replyTo === 9).map((e) => e.payload.state || e.payload.code), ['failed', 'auth-failed']);
});

test('an authorize that never settles is given up after a bound, so sign in is not blocked for good', async () => {
  const t = setup({
    authorize() {
      t.calls.push(['authorize']);
      return new Promise(() => {});
    },
  });
  await configure(t.ctl);
  t.ctl.handleCommand({ id: 7, op: 'authorize', payload: {} });
  t.tick(10 * 60 * 1000 - 1);
  t.ctl.handleCommand({ id: 8, op: 'authorize', payload: {} });
  await new Promise((r) => setImmediate(r));
  assert.equal(t.calls.filter((c) => c[0] === 'authorize').length, 1);
  t.tick(1);
  t.ctl.handleCommand({ id: 9, op: 'authorize', payload: {} });
  await new Promise((r) => setImmediate(r));
  assert.equal(t.calls.filter((c) => c[0] === 'authorize').length, 2);
});

test('authorize failure becomes authStatus failed plus an error', async () => {
  const t = setup({ async authorize() { throw new Error('user closed the popup'); } });
  await configure(t.ctl);
  t.sent.length = 0;
  await t.ctl.handleCommand({ id: 2, op: 'authorize', payload: {} });
  assert.deepEqual(t.sent.map((e) => e.payload.state || e.payload.code), ['authorizing', 'failed', 'auth-failed']);
});

test('a sign-in Apple refuses is dropped before the next one, or MusicKit would hand it back without a window', async () => {
  const signedInAgain = async (over, spoil) => {
    // As in MusicKit: a stored sign-in opens no window, and dropping it fires the event.
    const t = setup({
      isAuthorized: true,
      async authorize() {
        if (!this.isAuthorized) t.calls.push(['window']);
        this.isAuthorized = true;
      },
      async unauthorize() {
        t.calls.push(['unauthorize']);
        this.isAuthorized = false;
        t.fire('authorizationStatusDidChange');
      },
      ...over,
    });
    await configure(t.ctl);
    await spoil(t);
    t.sent.length = 0;
    await t.ctl.handleCommand({ id: 9, op: 'authorize', payload: {} });
    assert.deepEqual(t.sent.map((e) => [e.payload.state, e.replyTo]), [['authorizing', undefined], ['signedIn', 9]], 'never "signed out"');
    return t.calls.map((c) => c[0]).filter((name) => name === 'unauthorize' || name === 'window');
  };
  const read = (shape, extra = {}) => (t) => t.ctl.handleCommand({ id: 5, op: 'browseRequest', payload: { shape, ...extra } });
  const answers = (status) => ({ api: { async music() { throw refused(status); } } });

  for (const status of [401, 403]) {
    assert.deepEqual(await signedInAgain(answers(status), read('libraryAlbums')), ['unauthorize', 'window'], String(status));
  }
  assert.deepEqual(await signedInAgain({}, async (t) => t.fire('mediaPlaybackError', { reason: 'TOKEN_EXPIRED', message: 'expired' })), ['unauthorize', 'window']);
  for (const status of [404, 429, 500]) assert.deepEqual(await signedInAgain(answers(status), read('libraryAlbums')), [], String(status));

  let refusals = 1;
  const passing = { api: { async music() { if (refusals-- > 0) throw refused(403); return { data: { data: [] } }; } } };
  assert.deepEqual(await signedInAgain(passing, async (t) => { await read('libraryAlbums')(t); await read('libraryAlbums')(t); }), [], 'a refusal in passing');
});

test('a refused sign-in that Apple does not let go of still opens the window', async () => {
  const t = setup({
    isAuthorized: true,
    api: { async music() { throw refused(403); } },
    async unauthorize() { this.isAuthorized = false; throw new Error('no answer'); },
  });
  await configure(t.ctl);
  await t.ctl.handleCommand({ id: 5, op: 'browseRequest', payload: { shape: 'libraryAlbums' } });
  await t.ctl.handleCommand({ id: 6, op: 'authorize', payload: {} });
  assert.deepEqual([t.calls.at(-1), t.sent.at(-1).payload.state], [['authorize'], 'signedIn']);
});

test('dropping a refused sign-in does not wait for Apple, and a drop that hangs never lets the old one back in', async () => {
  // As in MusicKit: the sign-in is forgotten only after Apple answers the sign out, unless its own switch leaves that out.
  const hanging = async (storekit) => {
    let answer;
    const t = setup({
      isAuthorized: true,
      ...(storekit && { services: { apiManager: { store: { storekit } } } }),
      api: { async music() { throw refused(403); } },
      async authorize() {
        t.calls.push([this.isAuthorized ? 'old one back' : 'window']);
        this.isAuthorized = true;
      },
      async unauthorize() {
        t.calls.push(['unauthorize']);
        if (!storekit || !storekit._disableLogoutURL) await new Promise((resolve) => { answer = resolve; });
        this.isAuthorized = false;
        t.fire('authorizationStatusDidChange');
      },
    }, { dropTimeoutMs: 20 });
    await configure(t.ctl);
    await t.ctl.handleCommand({ id: 5, op: 'browseRequest', payload: { shape: 'libraryAlbums' } });
    t.calls.length = t.sent.length = 0;
    return { t, answer: () => answer(), names: () => t.calls.map((c) => c[0]), states: () => t.sent.filter((e) => e.op === 'authStatus').map((e) => e.payload.state) };
  };
  const storekit = { _disableLogoutURL: false };
  const quick = await hanging(storekit);
  await quick.t.ctl.handleCommand({ id: 6, op: 'authorize', payload: {} });
  assert.deepEqual(quick.names(), ['unauthorize', 'window']);
  assert.deepEqual(quick.states(), ['authorizing', 'signedIn']);
  assert.equal(storekit._disableLogoutURL, false, 'a real sign out still tells Apple');

  // Without that switch: two attempts end in time, share one drop, and its late end is no sign-out.
  const slow = await hanging(null);
  await slow.t.ctl.handleCommand({ id: 6, op: 'authorize', payload: {} });
  await slow.t.ctl.handleCommand({ id: 7, op: 'authorize', payload: {} });
  assert.deepEqual(slow.names(), ['unauthorize']);
  assert.deepEqual(slow.states(), ['authorizing', 'failed', 'authorizing', 'failed']);
  slow.answer();
  await new Promise((resolve) => setTimeout(resolve, 5));
  assert.equal(slow.states().length, 4);
  await slow.t.ctl.handleCommand({ id: 8, op: 'authorize', payload: {} });
  assert.deepEqual(slow.names(), ['unauthorize', 'window']);
  assert.equal(slow.t.sent.at(-1).payload.state, 'signedIn');
});
