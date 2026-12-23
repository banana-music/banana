'use strict';
const { createController } = require('../../web/controller');

// A read Apple refused, as MusicKit's own responseError makes it: a reason, and the response in `data`. It has no `status`.
const REASONS = { 400: 'REQUEST_ERROR', 401: 'UNAUTHORIZED_ERROR', 403: 'ACCESS_DENIED', 404: 'NOT_FOUND', 429: 'QUOTA_EXCEEDED', 500: 'SERVER_ERROR' };
function refused(status) {
  const reason = REASONS[status] || 'NETWORK_ERROR';
  return Object.assign(new Error(String(status)), { name: reason, reason, isMKError: true, data: { ok: false, status } });
}

function setup(overrides = {}, extraDeps = {}) {
  const sent = [];
  const calls = [];
  const listeners = {};
  const music = {
    isAuthorized: false,
    playbackState: 0,
    volume: 1,
    nowPlayingItemIndex: -1,
    nowPlayingItem: null,
    queue: { items: [] },
    currentPlaybackTime: 0,
    currentPlaybackDuration: 0,
    addEventListener(name, fn) {
      (listeners[name] = listeners[name] || []).push(fn);
    },
    async authorize() {
      calls.push(['authorize']);
      this.isAuthorized = true;
      return 'SECRET-USER-TOKEN-MUST-NOT-APPEAR';
    },
    async unauthorize() {
      calls.push(['unauthorize']);
      this.isAuthorized = false;
    },
    async setQueue(o) {
      calls.push(['setQueue', o]);
      this.queue = { items: o.songs.map((id) => ({ id, attributes: { name: 'N' + id, artistName: 'Ar', durationInMillis: 1000 } })) };
      this.nowPlayingItemIndex = o.startWith || 0;
      this.nowPlayingItem = this.queue.items[this.nowPlayingItemIndex];
    },
    async play() { calls.push(['play']); },
    async pause() { calls.push(['pause']); },
    async skipToNextItem() { calls.push(['next']); },
    async skipToPreviousItem() { calls.push(['previous']); },
    async seekToTime(s) { calls.push(['seek', s]); this.currentPlaybackTime = s; },
    api: {
      async music(path, params) {
        calls.push(['api', path, params]);
        if (path.includes('fail')) throw refused(403);
        return { data: { data: [{ id: '1' }] } };
      },
    },
    ...overrides,
  };
  const MK = {
    version: '3.0.0',
    async configure(o) {
      calls.push(['configure', o.app]);
      if (o.developerToken === 'bad') throw new Error('Invalid token.');
      return music;
    },
    getInstance: () => music,
  };
  let clock = 0;
  const ctl = createController({ getMusicKit: () => MK, send: (op, payload, replyTo) => sent.push({ op, payload, replyTo }), now: () => clock, ...extraDeps });
  const fire = (name, arg) => (listeners[name] || []).forEach((fn) => fn(arg));
  return { ctl, sent, calls, music, fire, tick: (ms) => { clock += ms; }, MK };
}
const TOKEN = ['aaaaaaaaaaaaaaaa1', 'bbbbbbbbbbbbbbbb2', 'cccccccccccccccc3'].join('.');
const configure = (ctl) => ctl.handleCommand({ id: 1, op: 'configure', payload: { developerToken: TOKEN, appName: 'Banana', appBuild: '9' } });

function deferred() {
  let resolve;
  let reject;
  const promise = new Promise((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}
const flush = () => new Promise((r) => setImmediate(r));

function slowSeek(extra = {}) {
  const log = [];
  const gate = deferred();
  const t = setup({
    async seekToTime(s) {
      log.push('seek:start');
      await gate.promise;
      this.currentPlaybackTime = s;
      log.push('seek:end');
    },
    async play() { log.push('play:start'); },
    async pause() { log.push('pause:start'); },
    async skipToNextItem() { log.push('next:start'); },
    ...extra,
  });
  return { t, log, gate };
}

module.exports = { refused, setup, configure, TOKEN, deferred, flush, slowSeek };
