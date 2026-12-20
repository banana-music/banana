'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const P = require('../../lib/protocol');
const { setup, configure } = require('./fixture');

/* MusicKit v3's explicit content flag as its bundle implements it: Apple's sign-in answer is saved as itre ('1' or '0');
   without one the getter guesses from the storefront (on for br and 13 others); the inner storekit flag holds the live
   value, and Cider sets that _restrictedEnabled field to false. The public restrictedEnabled setter overrides and locks it.
   setQueue removes explicit songs while the flag is on, as prepareQueue does. */
const GUESS_ON = ['br', 'ch', 'gt', 'hu', 'id', 'in', 'it', 'kr', 'la', 'lt', 'my', 'ru', 'sg', 'tr'];
function restrictedMusicKit({ storefront = 'br', answer, savedAnswer = answer, restored = false, serverRefuses = false } = {}) {
  const store = { itre: savedAnswer === undefined ? null : savedAnswer };
  let cached;
  let overridden = false;
  let nextAnswer = answer;
  let userToken = null;
  const queued = [];
  const t = setup({
    async authorize() {
      this.isAuthorized = true;
      // Apple's popup answer is saved as itre; MusicKit applies it unless the flag was overridden from outside.
      const restricted = nextAnswer === undefined ? undefined : nextAnswer === '1';
      if (!overridden) {
        if (restricted !== undefined) store.itre = restricted ? '1' : '0';
        cached = restricted;
      }
      userToken = 'SECRET-USER-TOKEN-MUST-NOT-APPEAR';
      return userToken;
    },
    async unauthorize() {
      this.isAuthorized = false;
      store.itre = null;
      cached = undefined;
      userToken = null;
    },
    async setQueue(o) {
      const restrictedQueue = t.music.restrictedEnabled === true;
      const songs = restrictedQueue ? o.songs.filter((id) => !id.startsWith('explicit')) : o.songs;
      queued.push(songs);
      if (!songs.length || (serverRefuses && o.songs.some((id) => id.startsWith('explicit')))) {
        throw Object.assign(new Error('Content restricted'), { errorCode: 'CONTENT_RESTRICTED' });
      }
      this.queue = { items: songs.map((id) => ({ id, attributes: { name: id } })) };
    },
  });
  const storekit = {
    get restrictedEnabled() {
      if (userToken && typeof cached !== 'boolean') {
        if (store.itre) cached = store.itre !== '0';
        else if (storefront) cached = GUESS_ON.includes(storefront) || undefined;
      }
      return cached;
    },
    set restrictedEnabled(v) {
      if (overridden) return;
      if (userToken && v !== undefined) store.itre = v ? '1' : '0';
      cached = v;
    },
    overrideRestrictEnabled(v) {
      overridden = false;
      this.restrictedEnabled = v;
      overridden = true;
    },
    get _restrictedEnabled() { return cached; },
    set _restrictedEnabled(v) { cached = v; },
  };
  t.music.services = { apiManager: { store: { storekit } } };
  Object.defineProperty(t.music, 'restrictedEnabled', {
    configurable: true,
    get() { return storekit.restrictedEnabled; },
    set(v) { storekit.overrideRestrictEnabled(v); },
  });
  if (restored) {
    t.music.isAuthorized = true;
    userToken = 'SECRET-USER-TOKEN-MUST-NOT-APPEAR';
  }
  const resetRestrictions = (itre = '1') => { cached = undefined; overridden = false; store.itre = itre; };
  return { ...t, store, queued, storekit, answerNext: (a) => { nextAnswer = a; }, resetRestrictions };
}
const signIn = async (t, id = 20) => {
  await t.ctl.handleCommand({ id, op: 'authorize', payload: {} });
};
const loadExplicit = async (t, id) => {
  t.sent.length = 0;
  await t.ctl.handleCommand({ id, op: 'setQueue', payload: { ids: ['explicit-runaway'] } });
  return t.sent.find((e) => e.replyTo === id && e.op === 'error');
};

test('configure and authorization force MusicKit\'s restriction flag off like Cider', async () => {
  const t = restrictedMusicKit({ storefront: 'br', answer: '1', savedAnswer: '1' });
  await configure(t.ctl);
  assert.equal(t.storekit._restrictedEnabled, false, 'configure clears the storekit flag');
  assert.equal(t.music.restrictedEnabled, false);
  assert.equal(t.store.itre, '1', 'configure leaves the saved answer untouched');
  await signIn(t);
  assert.equal(t.storekit._restrictedEnabled, false, 'authorization clears the restricted answer MusicKit applied');
  assert.equal(t.music.restrictedEnabled, false);
  assert.equal(t.store.itre, '1', 'the saved answer is not rewritten');
  assert.equal(await loadExplicit(t, 21), undefined);
  assert.deepEqual(t.queued.at(-1), ['explicit-runaway'], 'MusicKit kept the explicit song in the queue');
  // The sign-in is still never touched: no event carries the user token.
  assert.equal(JSON.stringify(t.sent).includes('SECRET'), false);
});

test('a saved restricted answer, a Brazil storefront guess and no answer all play explicit songs after the override', async () => {
  // A sign-in restored at configure with Apple's saved restricted answer itre='1': configure clears the flag before any load.
  const restored = restrictedMusicKit({ storefront: 'br', savedAnswer: '1', restored: true });
  await configure(restored.ctl);
  assert.equal(restored.music.restrictedEnabled, false, 'configure overrides the saved restricted answer');
  assert.equal(restored.store.itre, '1', 'the saved answer is left untouched');
  assert.equal(await loadExplicit(restored, 21), undefined);
  assert.deepEqual(restored.queued.at(-1), ['explicit-runaway']);
  // A fresh sign-in with Apple saying restricted is overridden after authorization.
  const answer = restrictedMusicKit({ storefront: 'br', answer: '1' });
  await configure(answer.ctl);
  await signIn(answer);
  assert.equal(answer.music.restrictedEnabled, false);
  assert.equal(answer.store.itre, '1', 'the saved restricted answer is not rewritten');
  assert.equal(await loadExplicit(answer, 21), undefined);
  assert.deepEqual(answer.queued.at(-1), ['explicit-runaway']);
  // br is one of the storefronts MusicKit guesses on when Apple sent no answer.
  const guess = restrictedMusicKit({ storefront: 'br' });
  await configure(guess.ctl);
  await signIn(guess);
  assert.equal(guess.music.restrictedEnabled, false, 'the storefront guess is forced off too');
  assert.equal(guess.store.itre, null, 'nothing is written to storage for the override');
  assert.equal(await loadExplicit(guess, 21), undefined);
  assert.deepEqual(guess.queued.at(-1), ['explicit-runaway']);
  // A storefront MusicKit does not guess for also loads explicit songs.
  const us = restrictedMusicKit({ storefront: 'us' });
  await configure(us.ctl);
  await signIn(us);
  assert.equal(await loadExplicit(us, 21), undefined);
  assert.deepEqual(us.queued.at(-1), ['explicit-runaway']);
});

test('a sign-out, a new restricted answer, and a reset before setQueue are each forced off again', async () => {
  const t = restrictedMusicKit({ storefront: 'br' });
  await configure(t.ctl);
  await signIn(t);
  assert.equal(await loadExplicit(t, 21), undefined);
  await t.ctl.handleCommand({ id: 22, op: 'signOut', payload: {} });
  t.answerNext('1');
  await signIn(t, 23);
  assert.equal(t.music.restrictedEnabled, false, 'a new restricted answer after sign-out is forced off');
  assert.equal(await loadExplicit(t, 24), undefined);
  assert.deepEqual(t.queued.at(-1), ['explicit-runaway']);
  // A MusicKit reset after authorization can make it read the saved answer again; every setQueue forces the flag off.
  t.resetRestrictions('1');
  assert.equal(t.music.restrictedEnabled, true, 'without the override the saved answer would restrict the queue');
  assert.equal(await loadExplicit(t, 25), undefined, 'setQueue forces the flag off again');
  assert.equal(t.music.restrictedEnabled, false);
  assert.deepEqual(t.queued.at(-1), ['explicit-runaway']);
  assert.equal(t.store.itre, '1', 'still the saved answer, never rewritten');
});

test('a song Apple\'s server refuses still fails as restricted with the flag off', async () => {
  const t = restrictedMusicKit({ storefront: 'br', answer: '1', serverRefuses: true });
  await configure(t.ctl);
  await signIn(t);
  const failed = await loadExplicit(t, 21);
  assert.equal(failed.payload.code, 'playback-failed');
  assert.equal(failed.payload.message, 'CONTENT_RESTRICTED: Content restricted [web restrictions flag off]');
  assert.deepEqual(t.queued.at(-1), ['explicit-runaway'], 'the song reached the queue and Apple refused it');
  assert.equal(t.store.itre, '1', 'the saved answer is not rewritten');
  await t.ctl.handleCommand({ id: 22, op: 'play', payload: {} });
  const refused = t.sent.find((e) => e.replyTo === 22);
  assert.deepEqual([refused.op, refused.payload.code], ['error', 'queue-not-loaded']);
  assert.equal(P.encodeEvent('error', failed.payload, 21).ok, true);
});

test('the public restrictedEnabled flag is forced off when the storekit path is absent', async () => {
  const t = setup();
  let flag = true;
  Object.defineProperty(t.music, 'restrictedEnabled', {
    configurable: true,
    get: () => flag,
    set: (v) => { flag = v; },
  });
  await configure(t.ctl);
  assert.equal(flag, false, 'configure forces the public flag off');
  flag = true;
  t.sent.length = 0;
  await t.ctl.handleCommand({ id: 2, op: 'setQueue', payload: { ids: ['explicit-runaway'] } });
  assert.equal(flag, false, 'setQueue forces the public flag off before loading');
  assert.deepEqual(t.calls.find((c) => c[0] === 'setQueue')[1].songs, ['explicit-runaway']);
});
