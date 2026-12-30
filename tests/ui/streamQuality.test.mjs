// High quality streaming, in Settings under Audio quality. All data here is made up.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { installEnv, onMac } from './env.mjs';

installEnv();
const { onBridge } = await import('../../ui/js/host.js');
const settings = await import('../../ui/js/views/settings.js');
const { AP } = await import('../../ui/js/apple.js');

const KEY = 'highQualityStreaming';
const sent = [];
globalThis.window.banana = new Proxy({ ops: ['setSetting', 'installAddon', 'soloistPick'] }, {
  get: (o, k) => k in o ? o[k] : typeof k === 'string' ? payload => { sent.push([k, payload]); } : undefined
});
const host = more => onBridge({ op: 'settings', payload: { mode: 'local', keepInTray: true, mediaKeys: true, volume: 50, muted: false, folders: [], scan: { state: 'idle', songs: 0, skipped: {} }, locked: [], ...more } });
const addons = list => onBridge({ op: 'addons', payload: { addons: list, canCheckUpdates: false, checkingUpdates: false } });
const addon = (source, more = {}) => ({ id: source, name: source, version: '1.0.0', kind: 'provider', source, capabilities: ['search', 'play'], disclaimer: '', official: true, enabled: true, state: 'on', ...more });
const apple = status => { AP.status = null; if (status) onBridge({ op: 'appleStatus', payload: status }); };
const PLAYS = { state: 'ready', useSoloist: true, program: true, keySaved: true, paired: true };
const soloist = view => onBridge({ op: 'soloist', payload: view || { state: 'notSetUp' } });
/* The Streaming card alone, and what its info mark says. */
const card = () => /<section class="kcard" aria-label="Streaming">.*?<\/section>/s.exec(settings.sectionHtml('audio'))?.[0] ?? '';
const note = () => /id="lbl-highQualityStreaming".*?aria-label="([^"]*)"/s.exec(card())[1];

test('no card without a service it is for, and none from a host that does not know the switch', () => {
  host({ [KEY]: true });
  apple(null);
  for (const list of [[], [addon('soundcloud')], [addon('spotify', { state: 'available', enabled: false })], [addon('spotify', { state: 'installing', enabled: false })]]) {
    addons(list);
    assert.equal(card(), '', JSON.stringify(list));
  }
  addons([addon('spotify', { quality: true })]);
  assert.match(card(), /id="lbl-highQualityStreaming">High quality streaming</);
  for (const older of [{}, { [KEY]: 'yes' }, { streamQuality: { highest: true, spotify: '96', apple: '64' } }]) {
    host(older);
    assert.equal(card(), '', JSON.stringify(older));
  }
});

test('the switch shows what the host says and asks it for the other, and there is nothing else to choose', () => {
  addons([addon('spotify', { quality: true }), addon('soundcloud')]);
  apple({ state: 'connected' });
  for (const on of [true, false]) {
    host({ [KEY]: on });
    const html = card();
    assert.match(html, new RegExp('role="switch"[^>]*data-set="' + KEY + '" aria-checked="' + on + '"|data-set="' + KEY + '"[^>]*aria-checked="' + on + '"'));
    assert.equal(html.match(/data-set="/g).length, 1, 'one control');
    assert.doesNotMatch(html, /role="radio"|Advanced quality|data-list/);
    sent.length = 0;
    settings.settingControl({ dataset: { set: KEY }, disabled: false, getAttribute: () => 'switch' });
    assert.deepEqual(sent, [['setSetting', { key: KEY, value: !on }]]);
  }
  apple(null);
});

test('the note names only the services Banana can ask, in one or two sentences, and is the same on and off', () => {
  const spotify = [null, { quality: true }, { quality: false }], wrong = 'an old add-on or Soloist is not asked for 320';
  for (const own of spotify) for (const connected of [true, false]) for (const solo of [true, false]) {
    if (!own && !connected) continue;
    addons(own ? [addon('spotify', own)] : []);
    apple(connected ? { state: 'connected' } : null);
    soloist(solo ? PLAYS : null);
    host({ [KEY]: true });
    const text = note(), where = JSON.stringify({ own, connected, solo }) + ' ' + text;
    host({ [KEY]: false });
    assert.equal(note(), text, where);
    assert.equal(/Apple Music for 256 kbps/.test(text), connected, where);
    assert.equal(/Spotify for 320 kbps/.test(text), !!own?.quality && !solo, where + ' ' + wrong);
    assert.equal(/Spotify|Soloist/.test(text), !!own, where);
    assert.equal(/Soloist/.test(text), !!own && solo, where);
    // Where Banana asks for more it says so, and never as if it were already on.
    assert.equal(/more data/.test(text), connected || !!own?.quality, where);
    assert.equal(/When on, /.test(text), connected || !!own?.quality, where);
    assert.ok(text.split(/\.(?: |$)/).filter(Boolean).length <= 2, where);
    assert.doesNotMatch(card().replace(/<span class="sr"[^>]*>.*?<\/span>/gs, '').replace(/<[^>]*>/g, ' '), /kbps|data/, 'only behind the mark: ' + where);
  }
  soloist(null);
  apple(null);
});

test('the exact words', () => {
  const says = (own, connected, solo) => { addons(own ? [addon('spotify', own)] : []); apple(connected ? { state: 'connected' } : null); soloist(solo ? PLAYS : null); host({ [KEY]: true }); return note(); };
  const takes = { quality: true }, old = { quality: false };
  assert.equal(says(takes, true), 'When on, asks Spotify for 320 kbps and Apple Music for 256 kbps, which can use more data. A change starts with the next song or the one after.');
  assert.equal(says(takes, false), 'When on, asks Spotify for 320 kbps, which can use more data. A change starts with the next song or the one after.');
  assert.equal(says(null, true), 'When on, asks Apple Music for 256 kbps, which can use more data. A change starts with the next song or the one after.');
  assert.equal(says(takes, true, true), 'When on, asks Apple Music for 256 kbps from the next song or the one after, which can use more data. Soloist chooses by itself.');
  assert.equal(says(takes, false, true), 'Soloist chooses the quality by itself. When on, the Spotify add-on is asked for 320 kbps if it plays instead, which can use more data.');
  assert.equal(says(old, true), 'When on, asks Apple Music for 256 kbps from the next song or the one after, which can use more data. The Spotify add-on needs an update first.');
  assert.equal(says(old, false), 'The Spotify add-on needs an update before Banana can ask it for 320 kbps.');
  assert.equal(says(old, false, true), 'Soloist chooses the quality by itself. The Spotify add-on needs an update before this counts for it.');
  soloist(null);
  apple(null);
});

test('while Soloist can not start, the add-on plays and is the one that is asked', () => {
  addons([addon('spotify', { quality: true })]);
  host({ [KEY]: true });
  for (const view of [{ state: 'ready' }, { state: 'starting' }, { state: 'stopped' }]) {
    soloist({ ...PLAYS, ...view });
    assert.match(note(), /^Soloist chooses/, JSON.stringify(view));
  }
  for (const view of [{ state: 'expired' }, { state: 'noWebSocket' }, { state: 'stopped', problem: 'startFailed' }, { state: 'stopped', problem: 'ended' }, { useSoloist: false }]) {
    soloist({ ...PLAYS, ...view });
    assert.match(note(), /^When on, asks Spotify for 320 kbps/, JSON.stringify(view));
  }
  soloist(null);
});

test('the card on the open Audio quality page follows Soloist as it starts and stops to play', () => {
  addons([addon('spotify', { quality: true })]);
  soloist(null);
  host({ [KEY]: true });
  const dialog = document.querySelector('#settings');
  dialog.querySelector = selector => selector === '.sbody' ? { scrollTop: 0 } : null;
  settings.openSettingsAt('audio');
  const shown = () => /id="lbl-highQualityStreaming".*?aria-label="([^"]*)"/s.exec(dialog.innerHTML)?.[1];
  assert.match(shown(), /^When on, asks Spotify for 320 kbps/);
  soloist(PLAYS);
  assert.match(shown(), /^Soloist chooses the quality by itself/);
  soloist(null);
  assert.match(shown(), /^When on, asks Spotify for 320 kbps/);
  settings.closeSettings();
});

test('nothing of Spotify is in the card until its add-on is installed, and then it is, signed in or not', () => {
  apple({ state: 'connected' });
  host({ [KEY]: true });
  for (const list of [[], [addon('spotify', { state: 'available', enabled: false })], [addon('spotify', { state: 'installing', enabled: false })]]) {
    // Soloist was playing for the add-on until now.
    addons([addon('spotify', { quality: true })]);
    soloist(PLAYS);
    assert.match(card(), /Soloist/);
    addons(list);
    assert.match(card(), /Apple Music/, JSON.stringify(list));
    assert.doesNotMatch(card(), /spotify|soloist/i, JSON.stringify(list));
  }
  soloist(null);
  for (const more of [{ quality: true, account: { state: 'signedOut' } }, { quality: true, account: { state: 'signedIn' } }, { state: 'off', enabled: false }, { state: 'failed' }]) {
    addons([addon('spotify', { capabilities: ['search', 'play', 'account'], ...more })]);
    assert.match(note(), /Spotify for 320 kbps/, JSON.stringify(more));
  }
  apple(null);
});

test('Apple Music counts only while its player is installed, signed in or not', () => {
  host({ [KEY]: true });
  for (const missing of [{ state: 'notInstalled' }, { state: 'unavailable', reason: 'helperAltered' }]) {
    apple(missing);
    addons([addon('soundcloud')]);
    assert.equal(card(), '', JSON.stringify(missing));
    addons([addon('spotify', { quality: true })]);
    assert.match(card(), /Spotify/, JSON.stringify(missing));
    assert.doesNotMatch(card(), /apple/i, JSON.stringify(missing));
  }
  addons([]);
  for (const state of ['signedOut', 'connected']) {
    apple({ state });
    assert.match(note(), /Apple Music for 256 kbps/, state);
  }
  apple(null);
});

test('on a Mac the card is for Apple Music alone, also beside a Spotify add-on that was copied in by hand', () => {
  addons([addon('spotify', { quality: true })]);
  apple({ state: 'connected' });
  host({ [KEY]: true });
  assert.match(note(), /^When on, asks Spotify for 320 kbps and Apple Music/);
  onMac(() => assert.match(note(), /^When on, asks Apple Music for 256 kbps, /));
  apple(null);
  onMac(() => assert.equal(card(), ''));
});
