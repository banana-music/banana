// The quality of songs that stream, in Settings under Audio quality: High quality streaming, and each service's own choices and limits
// under Advanced quality. All data here is made up.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { installEnv } from './env.mjs';

const env = installEnv();
const { onBridge } = await import('../../ui/js/host.js');
const { setListOpen } = await import('../../ui/js/views/settingsKit.js');
const settings = await import('../../ui/js/views/settings.js');
const { cleanStreamQuality } = await import('../../ui/js/logic/settingsModel.js');
const { SOLOIST } = await import('../../ui/js/soloist.js');
const { AP } = await import('../../ui/js/apple.js');

const sent = [];
globalThis.window.banana = new Proxy({ ops: ['setSetting', 'installAddon', 'soloistPick'] }, {
  get: (o, k) => k in o ? o[k] : typeof k === 'string' ? payload => { sent.push([k, payload]); } : undefined
});
const host = (streamQuality, more = {}) => onBridge({ op: 'settings', payload: { mode: 'local', keepInTray: true, mediaKeys: true, volume: 50, muted: false, folders: [], scan: { state: 'idle', songs: 0, skipped: {} }, locked: [], ...(streamQuality ? { streamQuality } : {}), ...more } });
const addons = list => onBridge({ op: 'addons', payload: { addons: list, canCheckUpdates: false, checkingUpdates: false } });
const addon = (source, more = {}) => ({ id: source, name: source, version: '1.0.0', kind: 'provider', source, capabilities: ['search', 'play'], disclaimer: '', official: true, enabled: true, state: 'on', ...more });
const HIGHEST = { highest: true, spotify: '96', apple: '64' };
const page = () => { setListOpen(settings.STREAM_LIST, true); try { return settings.sectionHtml('audio'); } finally { setListOpen(settings.STREAM_LIST, false); } };
const radios = (html, key) => [...html.matchAll(new RegExp('<button[^>]*data-set="' + key + '"[^>]*>', 'g'))].map(m => ({ v: /data-val="([^"]*)"/.exec(m[0])[1], on: /aria-checked="true"/.test(m[0]), off: / disabled/.test(m[0]) }));

test('only whole and known choices are read', () => {
  assert.deepEqual(cleanStreamQuality({ ...HIGHEST, extra: 1 }), HIGHEST);
  for (const bad of [null, {}, { ...HIGHEST, spotify: 320 }, { ...HIGHEST, apple: '128' }, { highest: true }, { automatic: true, spotify: '96', apple: '64' }]) assert.equal(cleanStreamQuality(bad), null);
});

test('no card without a service it is for, and none from a host that does not know the choice', () => {
  host(HIGHEST);
  addons([addon('spotify', { state: 'available' })]);
  assert.doesNotMatch(page(), /streamHighest/);
  addons([addon('spotify', { quality: true })]);
  assert.match(page(), /id="lbl-streamHighest">High quality streaming</);
  assert.doesNotMatch(page(), /streamSoundcloud/, 'its add-on is not installed');
  onBridge({ op: 'settings', payload: { mode: 'local', keepInTray: true, mediaKeys: true, volume: 50, muted: false, folders: [], scan: { state: 'idle', songs: 0, skipped: {} }, locked: [] } });
  assert.doesNotMatch(page(), /streamHighest/);
});

test('High quality streaming shows the highest and waits; off, each service has its own choice', () => {
  addons([addon('spotify', { quality: true }), addon('soundcloud')]);
  host(HIGHEST);
  assert.deepEqual(radios(page(), 'streamSpotify'), [{ v: '96', on: false, off: true }, { v: '160', on: false, off: true }, { v: '320', on: true, off: true }]);
  assert.match(page(), /Best available/);
  sent.length = 0;
  settings.setSetting('streamSpotify', '160');
  assert.deepEqual(sent, [], 'locked while High quality streaming is on');
  settings.setSetting('streamHighest', false);
  assert.deepEqual(sent, [['setSetting', { key: 'streamQuality', value: { highest: false } }]]);

  host({ ...HIGHEST, highest: false });
  assert.deepEqual(radios(page(), 'streamSpotify'), [{ v: '96', on: true, off: false }, { v: '160', on: false, off: false }, { v: '320', on: false, off: false }]);
  assert.match(page(), /class="kval">Spotify 96</);
  sent.length = 0;
  settings.setSetting('streamSpotify', '320');
  settings.setSetting('streamSpotify', '1411');
  assert.deepEqual(sent, [['setSetting', { key: 'streamQuality', value: { spotify: '320' } }]]);
  assert.match(page(), /SoundCloud decides/);
  assert.doesNotMatch(page(), /data-set="streamSoundcloud"/, 'nothing to choose there');
});

test('a Spotify add-on from before the choice says that it plays 160', () => {
  host({ ...HIGHEST, highest: false });
  addons([addon('spotify', { quality: false })]);
  assert.deepEqual(radios(page(), 'streamSpotify').filter(r => r.on || !r.off), [{ v: '160', on: true, off: true }]);
  assert.ok(page().includes(settings.STREAM_OLD_ADDON_NOTE));
  assert.doesNotMatch(page(), /320 kbps is the most/, 'not what this one can play');
  // Nobody asks it for its highest quality either.
  host(HIGHEST);
  assert.deepEqual(radios(page(), 'streamSpotify').filter(r => r.on || !r.off), [{ v: '160', on: true, off: true }]);
  assert.doesNotMatch(page(), /Best available|Asks each service|320 kbps is the most/);
  assert.match(page(), /class="kval">Spotify 160</);
  assert.match(page(), /The Spotify add-on needs an update before/);
  host({ ...HIGHEST, highest: false });
  // One that is off has not said: the choice is kept for when it runs.
  addons([addon('spotify', { state: 'off', enabled: false })]);
  assert.ok(radios(page(), 'streamSpotify').every(r => !r.off));
});

test('with Soloist the row says what Soloist plays and offers no choice', () => {
  addons([addon('spotify', { quality: true })]);
  host(HIGHEST);
  const ready = { state: 'ready', useSoloist: true, program: true, keySaved: true, paired: true };
  onBridge({ op: 'soloist', payload: ready });
  assert.equal(SOLOIST.installed, true);
  assert.match(page(), /Soloist decides/);
  assert.doesNotMatch(page(), /data-set="streamSpotify"/);
  onBridge({ op: 'soloist', payload: { ...ready, quality: { tier: 'lossless', bits: 24 } } });
  assert.match(page(), /class="kval">Lossless, 24-bit</);
  onBridge({ op: 'soloist', payload: { ...ready, quality: { tier: '<b>', bits: 24 } } });
  assert.match(page(), /Soloist decides/);
  onBridge({ op: 'soloist', payload: { ...ready, useSoloist: false } });
  assert.match(page(), /data-set="streamSpotify"/, 'the add-on plays again');
});

test('while Soloist can not start, the add-on plays and its choice is there', () => {
  addons([addon('spotify', { quality: true })]);
  host({ ...HIGHEST, highest: false });
  const setUp = { useSoloist: true, program: true, keySaved: true, paired: true };
  for (const view of [{ state: 'ready' }, { state: 'starting' }, { state: 'stopped' }]) {
    onBridge({ op: 'soloist', payload: { ...setUp, ...view } });
    assert.match(page(), /play through Soloist/, JSON.stringify(view));
  }
  for (const view of [{ state: 'expired' }, { state: 'noWebSocket' }, { state: 'stopped', problem: 'startFailed' }, { state: 'stopped', problem: 'ended' }]) {
    onBridge({ op: 'soloist', payload: { ...setUp, ...view } });
    assert.doesNotMatch(page(), /play through Soloist|Soloist decides/, JSON.stringify(view));
    assert.deepEqual(radios(page(), 'streamSpotify').filter(r => r.on), [{ v: '96', on: true, off: false }], JSON.stringify(view));
  }
});

test('while Soloist plays, High quality streaming says that nobody asks Spotify for its highest quality', () => {
  const plays = { state: 'ready', useSoloist: true, program: true, keySaved: true, paired: true };
  const note = () => /id="lbl-streamHighest".*?aria-label="([^"]*)"/s.exec(page())[1];
  host(HIGHEST);
  onBridge({ op: 'soloist', payload: plays });
  addons([addon('spotify', { quality: true })]);
  assert.equal(note(), 'Soloist chooses the quality by itself. When the Spotify add-on plays, this asks for its highest quality and uses more data.');
  addons([addon('spotify', { quality: false })]);
  assert.equal(note(), 'Soloist chooses the quality by itself. The Spotify add-on needs an update before this counts for it.');
  assert.doesNotMatch(page(), /This one plays 160/, 'Soloist plays, not the old add-on');
  onBridge({ op: 'appleStatus', payload: { state: 'connected' } });
  for (const quality of [true, false]) {
    addons([addon('spotify', { quality })]);
    assert.equal(note(), 'Asks Apple Music for its highest quality, from the next song or the one after, and uses more data. Soloist chooses by itself.');
  }
  onBridge({ op: 'soloist', payload: { ...plays, state: 'expired' } });
  assert.equal(note(), 'Asks Apple Music for its highest quality, from the next song or the one after, and uses more data. The Spotify add-on needs an update first.');
  AP.status = null;
});

test('High quality streaming does not promise the very next song', () => {
  onBridge({ op: 'soloist', payload: { state: 'notSetUp' } });
  addons([addon('spotify', { quality: true })]);
  host(HIGHEST);
  assert.match(page(), /A change starts with the next song or the one after\./);
});

/* The Streaming card alone. */
const streaming = () => /<section class="kcard" aria-label="Streaming">.*?<\/section>/s.exec(page())?.[0] ?? '';
const note = () => /id="lbl-streamHighest".*?aria-label="([^"]*)"/s.exec(page())[1];

test('the name and the row stay short, and the data it uses is behind the info mark wherever Banana asks for the most', () => {
  const plays = { state: 'ready', useSoloist: true, program: true, keySaved: true, paired: true };
  host(HIGHEST);
  try {
    for (const apple of [false, true]) for (const quality of [true, false]) for (const solo of [true, false]) {
      AP.status = null;
      if (apple) onBridge({ op: 'appleStatus', payload: { state: 'connected' } });
      onBridge({ op: 'soloist', payload: solo ? plays : { state: 'notSetUp' } });
      addons([addon('spotify', { quality })]);
      const text = note(), where = JSON.stringify({ apple, quality, solo });
      assert.equal(/more data/.test(text), apple || quality, where + ' ' + text);
      assert.ok(text.split(/\.(?: |$)/).filter(Boolean).length <= 2, 'one or two sentences: ' + text);
      const seen = streaming().replace(/<span class="sr"[^>]*>.*?<\/span>/gs, '').replace(/<[^>]*>/g, ' ');
      assert.doesNotMatch(seen, /data|Asks/, 'only behind the mark: ' + where);
      assert.doesNotMatch(page(), /automatic/i, where);
    }
  } finally { AP.status = null; onBridge({ op: 'soloist', payload: { state: 'notSetUp' } }); }
});

test('nothing of Spotify is in the card until its add-on is installed, and then all of it, signed in or not', () => {
  onBridge({ op: 'appleStatus', payload: { state: 'connected' } });
  try {
    for (const highest of [true, false]) {
      host({ ...HIGHEST, highest });
      for (const list of [[], [addon('spotify', { state: 'available', enabled: false })], [addon('spotify', { state: 'installing', enabled: false })]]) {
        // Soloist was playing for the add-on until now.
        addons([addon('spotify', { quality: true })]);
        onBridge({ op: 'soloist', payload: { state: 'ready', useSoloist: true, program: true, keySaved: true, paired: true } });
        assert.match(streaming(), /Soloist/);
        addons(list);
        const html = streaming(), where = JSON.stringify([highest, list[0]?.state]);
        assert.match(html, /streamApple/, where);
        assert.doesNotMatch(html, /spotify|soloist/i, where);
        assert.match(html, highest ? /class="kval">Best available</ : /class="kval">Apple Music 64</, where);
      }
      onBridge({ op: 'soloist', payload: { state: 'notSetUp' } });
      for (const more of [{ quality: true, account: { state: 'signedOut' } }, { quality: true, account: { state: 'signedIn' } }, { state: 'off', enabled: false }, { state: 'failed' }]) {
        addons([addon('spotify', { capabilities: ['search', 'play', 'account'], ...more })]);
        assert.equal(radios(streaming(), 'streamSpotify').length, 3, JSON.stringify(more));
        if (!highest) assert.match(streaming(), /class="kval">Spotify 96, Apple Music 64</, JSON.stringify(more));
      }
    }
    // With neither service there is no card at all.
    AP.status = null;
    addons([addon('spotify', { state: 'installing', enabled: false })]);
    assert.equal(streaming(), '');
  } finally { AP.status = null; }
});

test('Apple Music counts only while its player is installed, signed in or not', () => {
  const apple = status => onBridge({ op: 'appleStatus', payload: status });
  host(HIGHEST);
  onBridge({ op: 'soloist', payload: { state: 'notSetUp' } });
  try {
    for (const missing of [{ state: 'notInstalled' }, { state: 'unavailable', reason: 'helperAltered' }]) {
      apple(missing);
      addons([addon('soundcloud')]);
      assert.equal(streaming(), '', JSON.stringify(missing));
      // With the Spotify add-on the card is there, without a word of Apple Music.
      addons([addon('spotify', { quality: true })]);
      assert.match(streaming(), /data-set="streamSpotify"/, JSON.stringify(missing));
      assert.doesNotMatch(streaming(), /apple/i, JSON.stringify(missing));
    }
    addons([]);
    for (const state of ['signedOut', 'connected']) {
      apple({ state });
      assert.equal(radios(streaming(), 'streamApple').length, 2, state);
    }
  } finally { AP.status = null; }
});

test('the mark of each service says why the choice is locked, or what the service can do, never both', () => {
  const mark = key => new RegExp('id="lbl-' + key + '".*?aria-label="([^"]*)"', 's').exec(streaming())[1].replaceAll('&#39;', "'");
  onBridge({ op: 'appleStatus', payload: { state: 'connected' } });
  onBridge({ op: 'soloist', payload: { state: 'notSetUp' } });
  addons([addon('spotify', { quality: true })]);
  try {
    host(HIGHEST);
    for (const key of ['streamSpotify', 'streamApple']) assert.equal(mark(key), 'High quality streaming asks for the highest. Turn it off to choose.', key);
    host({ ...HIGHEST, highest: false });
    assert.equal(mark('streamSpotify'), '320 kbps is the most this add-on can play. Lossless needs Soloist.');
    assert.equal(mark('streamApple'), "256 kbps is the most Apple's web player gives. It has no lossless.");
    addons([addon('spotify', { quality: false })]);
    for (const highest of [true, false]) {
      host({ ...HIGHEST, highest });
      assert.equal(mark('streamSpotify'), settings.STREAM_OLD_ADDON_NOTE);
    }
  } finally { AP.status = null; }
});
