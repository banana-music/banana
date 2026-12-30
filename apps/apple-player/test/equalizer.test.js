'use strict';
// The equalizer with a fake Web Audio graph: when it touches MusicKit's media element, and what the filters get.
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { createEqualizer, BAND_HZ } = require('../web/equalizer');
const P = require('../lib/protocol');
const { setup, configure } = require('./controller/fixture');

const FLAT = Array(10).fill(0);
const BASS = [6, 5, 4, 2.5, 1, 0, 0, 0, 0, 0];

function graph() {
  const log = { contexts: 0, connected: [], resumed: 0, suspended: 0, contextsSeen: [] };
  let timers = [];
  const wait = () => { const due = timers; timers = []; for (const t of due) t.run(); };
  const param = (value) => ({ value, setTargetAtTime(v) { this.value = v; } });
  const node = (kind, extra) => ({ kind, to: [], connect(n) { this.to.push(n); return n; }, disconnect() { this.to = []; }, ...extra });
  const media = { currentSrc: 'blob:banana-apple://player/1', isConnected: true };
  const page = { media, context: null };
  const context = () => {
    log.contexts += 1;
    page.context = {
      state: 'running', currentTime: 0, destination: node('speakers'), filters: [],
      createGain: () => (page.preamp = node('preamp', { gain: param(1) })),
      createBiquadFilter() {
        const f = node('band', {
          frequency: param(0), Q: param(1), gain: param(0),
          // The gain at the band's own centre and nothing an octave away: enough to see the headroom.
          getFrequencyResponse(at, magnitude) {
            for (let i = 0; i < at.length; i += 1) magnitude[i] = Math.abs(Math.log2(at[i] / this.frequency.value)) < 0.5 ? 10 ** (this.gain.value / 20) : 1;
          },
        });
        this.filters.push(f);
        return f;
      },
      createMediaElementSource(element) {
        if (log.connected.includes(element)) throw new Error('InvalidStateError');
        log.connected.push(element);
        return (page.source = node('source'));
      },
      async resume() { log.resumed += 1; this.state = 'running'; },
      async suspend() { log.suspended += 1; this.state = 'suspended'; },
    };
    return page.context;
  };
  const eq = createEqualizer({ findMedia: () => page.media, createContext: context, onContext: (c) => log.contextsSeen.push(c),
    setTimeout: (run) => { const t = { run }; timers.push(t); return t; }, clearTimeout: (t) => { timers = timers.filter((x) => x !== t); } });
  const bands = () => page.context.filters.slice(0, 10).map((f) => f.gain.value);
  // What the sound of the element passes on its way.
  const path = () => {
    const out = [];
    for (let n = page.source; n; n = n.to[0]) out.push(n.kind === 'band' ? n.frequency.value : n.kind);
    return out;
  };
  return { eq, log, page, bands, path, wait };
}

test('a flat curve never touches the sound', () => {
  const { eq, log } = graph();
  assert.equal(eq.set(FLAT), false);
  assert.equal(eq.follow(), false);
  assert.deepEqual([log.contexts, log.connected.length], [0, 0]);
});

test('the first curve puts the ten bands between the player and the speakers, and lowers the whole by its loudest point', () => {
  const { eq, log, page, bands, path } = graph();
  assert.equal(eq.set(BASS), true);
  assert.deepEqual(log.connected, [page.media]);
  assert.deepEqual(log.contextsSeen, [page.context], 'the output device hears about the context once');
  assert.deepEqual(bands(), BASS);
  assert.deepEqual(path(), ['source', 'preamp', ...BAND_HZ, 'speakers']);
  assert.ok(page.context.filters.slice(0, 10).every((f) => f.type === 'peaking' && f.Q.value === Math.SQRT2));
  assert.ok(Math.abs(page.preamp.gain.value - 10 ** (-6 / 20)) < 0.001, String(page.preamp.gain.value));
});

test('a curve that only cuts is not lowered, and flat again leads the sound past the filters', () => {
  const { eq, log, page, bands, path, wait } = graph();
  eq.set([-6, 0, 0, 0, 0, 0, 0, 0, 0, -12]);
  assert.equal(page.preamp.gain.value, 1);
  assert.equal(eq.set(FLAT), true, 'the element stays connected, the browser has no way back');
  assert.deepEqual([bands(), page.preamp.gain.value], [FLAT, 1]);
  assert.equal(path().length, 13, 'the glide to flat is still heard');
  wait();
  assert.deepEqual(path(), ['source', 'speakers']);
  eq.set(BASS);
  assert.equal(path().length, 13);
  eq.set(FLAT);
  eq.set(BASS);
  wait();
  assert.equal(path().length, 13, 'turned on again before the glide was over');
  assert.equal(log.connected.length, 1, 'connected once in its life');
});

test('a curve set before any song waits for the first one, and a new element is connected too', () => {
  const { eq, log, page, wait } = graph();
  const first = page.media;
  page.media = null;
  assert.equal(eq.set(BASS), false);
  page.media = first;
  assert.equal(eq.follow(), true);
  eq.follow();
  const firstNode = page.source;
  const second = (page.media = { currentSrc: 'blob:2', isConnected: true });
  eq.follow();
  assert.deepEqual(log.connected, [first, second]);
  assert.equal(log.contexts, 1);
  assert.equal(firstNode.to.length, 1, 'an element that is still in the page keeps its way out');
  Object.assign(first, { isConnected: false, paused: true });
  page.media = { currentSrc: 'blob:3', isConnected: true };
  eq.follow();
  assert.equal(firstNode.to.length, 0, 'one that left the page is let go');
  eq.set(FLAT);
  wait();
  page.media = first;
  assert.equal(eq.follow(), true, 'and can still come back, also with a flat curve');
  assert.deepEqual([firstNode.to.map((n) => n.kind), log.connected.length], [['speakers'], 3]);
});

test('a preview from another site is left alone, because the browser would make it silent', () => {
  const { eq, log, page } = graph();
  page.media = { currentSrc: 'https://audio-ssl.itunes.apple.com/preview.m4a' };
  assert.equal(eq.set(BASS), false);
  assert.equal(log.connected.length, 0);
});

test('a song that stands still lets the audio device go, and the next play gets it back first', () => {
  const { eq, log, page, wait } = graph();
  eq.idle();
  eq.wake();
  wait();
  assert.deepEqual([log.suspended, log.resumed], [0, 0], 'nothing to let go before the first curve');
  eq.set(BASS);
  eq.idle();
  eq.follow();
  wait();
  assert.equal(log.suspended, 0, 'the next song came in time');
  eq.idle();
  wait();
  assert.equal(page.context.state, 'suspended');
  eq.wake();
  assert.deepEqual([page.context.state, log.resumed], ['running', 1]);
});

test('no file of the player page can record, save or read the sound', () => {
  for (const name of fs.readdirSync(path.join(__dirname, '..', 'web'))) {
    const text = fs.readFileSync(path.join(__dirname, '..', 'web', name), 'utf8');
    assert.doesNotMatch(text, /MediaRecorder|captureStream|createMediaStreamDestination|createScriptProcessor|audioWorklet|createAnalyser|get(?:Float|Byte)(?:TimeDomain|Frequency)Data|getChannelData|OfflineAudioContext/i, name);
  }
});

test('the controller takes a curve before configure, looks again when a song starts, and says once that it failed', async () => {
  const calls = [];
  let broken = false;
  const equalizer = { set: (b) => { calls.push(b); }, follow: () => { calls.push('follow'); if (broken) throw new TypeError('no'); }, wake: () => calls.push('wake'), idle: () => calls.push('idle') };
  const t = setup({}, { equalizer });
  await t.ctl.handleCommand({ id: 1, op: 'equalizer', payload: { bands: BASS } });
  assert.deepEqual(calls, [BASS]);
  await configure(t.ctl);
  t.music.playbackState = 1;
  t.fire('playbackStateDidChange');
  assert.equal(calls.length, 1, 'only a song that plays');
  t.music.playbackState = 2;
  t.fire('playbackStateDidChange');
  assert.equal(calls.at(-1), 'follow');
  for (const [state, expected] of [[3, 'idle'], [6, null], [8, null], [10, 'idle']]) {
    const before = calls.length;
    t.music.playbackState = state;
    t.fire('playbackStateDidChange');
    assert.deepEqual(calls.slice(before), expected ? [expected] : [], 'state ' + state);
  }
  const music = t.calls.length;
  await t.ctl.handleCommand({ id: 2, op: 'setQueue', payload: { ids: ['1'] } });
  t.music.play = async () => { calls.push('music.play'); };
  await t.ctl.handleCommand({ id: 3, op: 'play', payload: {} });
  assert.ok(t.calls.length > music);
  assert.deepEqual(calls.slice(-2), ['wake', 'music.play'], 'a sleeping context would hold the song back');
  t.music.playbackState = 2;
  broken = true;
  t.fire('playbackStateDidChange');
  t.fire('playbackStateDidChange');
  const errors = t.sent.filter((e) => e.op === 'error');
  assert.deepEqual(errors.map((e) => e.payload), [{ code: 'equalizer-failed', message: 'TypeError' }]);
  assert.equal(P.encodeEvent('error', errors[0].payload).ok, true);
  assert.equal(t.sent.filter((e) => e.op === 'state').at(-1).payload.playback, 'playing', 'the song is still reported');
});

test('the equalizer command takes exactly ten gains within 12 dB', () => {
  const parse = (bands, more) => P.parseCommand(JSON.stringify({ v: 1, id: 1, op: 'equalizer', payload: { bands, ...more } }));
  assert.equal(parse(BASS).ok, true);
  for (const bad of [BASS.slice(1), [...BASS, 0], BASS.map(String), [12.5, ...FLAT.slice(1)], [null, ...FLAT.slice(1)], 'flat']) assert.equal(parse(bad).ok, false, JSON.stringify(bad));
  assert.equal(parse(BASS, { extra: 1 }).ok, false);
});

/* A MusicKit that chose `own` from the connection when it was configured, and every bitrate it was given since. */
function withBitrate(own) {
  const t = setup({});
  const given = [];
  let bitrate = own;
  Object.defineProperty(t.music, 'bitrate', { get: () => bitrate, set: (kbps) => { given.push(kbps); bitrate = kbps; } });
  let id = 0;
  return { t, given, quality: (highest) => t.ctl.handleCommand({ id: ++id, op: 'quality', payload: { highest } }) };
}

test('the highest quality is asked of MusicKit once there is one, and its own choice comes back afterwards', async () => {
  for (const own of [64, 256]) {
    const { t, given, quality } = withBitrate(own);
    await quality(true);
    assert.deepEqual(given, [], 'not configured yet');
    await configure(t.ctl);
    assert.deepEqual(given, [256]);
    await quality(true);
    assert.deepEqual(given, [256], 'the same again');
    await quality(false);
    assert.deepEqual(given, [256, own]);
    await quality(false);
    await quality(true);
    await quality(false);
    assert.deepEqual(given, [256, own, 256, own], 'its own choice is not forgotten');
  }
});

test('MusicKit keeps its own choice untouched until the highest quality is asked for', async () => {
  const { t, given, quality } = withBitrate(64);
  await quality(false);
  await configure(t.ctl);
  await quality(false);
  assert.deepEqual(given, []);
  // On and off again before there is a MusicKit is the same as never.
  const early = withBitrate(64);
  await early.quality(true);
  await early.quality(false);
  await configure(early.t.ctl);
  assert.deepEqual(early.given, []);
});

test('the quality command takes only a yes or a no', () => {
  const parse = (payload) => P.parseCommand(JSON.stringify({ v: 1, id: 1, op: 'quality', payload }));
  for (const highest of [true, false]) assert.equal(parse({ highest }).ok, true);
  for (const bad of [{}, { highest: null }, { highest: 1 }, { highest: 'true' }, { kbps: 256 }, { highest: true, kbps: 256 }]) assert.equal(parse(bad).ok, false, JSON.stringify(bad));
});
