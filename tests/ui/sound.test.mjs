// The equalizer and loudness normalization in the page: what the controls show, what they send, and when they are locked.
// The host owns the real state; these tests drive the page with the settings messages a host sends.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { installEnv } from './env.mjs';

const env = installEnv();
const { onBridge, hasOp } = await import('../../ui/js/host.js');
const { Lib, S, H } = await import('../../ui/js/state.js');
const settings = await import('../../ui/js/views/settings.js');
const { sectionHtml, lockOf, valueOf, settingControl, setSetting, bandInput, bandEnd, eqDragging, soundSetting } = settings;
const sound = await import('../../ui/js/logic/sound.js');
const { cleanSettings, LATER_NOTE } = await import('../../ui/js/logic/settingsModel.js');
const { esc } = await import('../../ui/js/ui/dom.js');
const { dropChoices } = await import('../../ui/js/views/settingsKit.js');

const FLAT = new Array(10).fill(0);
const BANDS = [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];
const ROCK = [9, 7, 5, 2, -1, -2, 1, 5, 7, 8];
const hostSound = (extra = {}) => ({
  available: true, lock: null, eqOn: false, preset: 'flat', steps: FLAT.slice(), custom: FLAT.slice(), normalization: 'off', crossfade: false, crossfadeSecs: 6,
  loudness: { source: 'idle', albumFallback: false }, bands: BANDS.slice(), ...extra
});
const send = (extra = {}) => onBridge({ op: 'settings', payload: { mode: 'local', keepInTray: true, mediaKeys: true, volume: 50, muted: false, folders: [], scan: { state: 'idle', songs: 0, skipped: {} }, sound: hostSound(extra) } });
const html = () => sectionHtml('audio') + sectionHtml('playback');
const control = (text, key) => [...text.matchAll(new RegExp('<(?:button|select|input)\\b[^>]*data-set="' + key + '"[^>]*>', 'g'))].map(m => m[0]);
const slider = (i, value = 0) => ({ dataset: { set: 'eqBands', band: String(i) }, value: String(value), disabled: false, setAttribute() {} });
const button = (set, extra = {}) => ({ dataset: { set, ...extra }, disabled: false, getAttribute: () => 'switch', setAttribute() {}, closest: () => null });
const sent = () => env.take().filter(([op]) => op === 'setSound').map(([, payload]) => payload);
const asSong = (id, extra) => { Lib.songs.set(id, { id, title: 'Song', artistName: 'x', albumName: 'y', durationMs: 1000, ...extra }); S.cur = { song: id, key: 'k' + id }; };
const clearSong = () => { S.cur = null; };

test('the host sound state is read strictly and anything else is dropped', () => {
  assert.equal(sound.cleanSound(null), null);
  assert.equal(sound.cleanSound({}), null);
  assert.equal(sound.cleanSound({ ...hostSound(), preset: 'surround' }), null);
  assert.equal(sound.cleanSound({ ...hostSound(), normalization: 'loud' }), null);
  assert.equal(sound.cleanSound({ ...hostSound(), steps: [0, 0, 0] }), null);
  assert.equal(sound.cleanSound({ ...hostSound(), bands: [1, 2, 3] }), null);
  assert.equal(sound.cleanSound({ ...hostSound(), available: 'yes' }), null);
  const odd = sound.cleanSound({ ...hostSound(), steps: [99, -99, 0.5, 'x', 3, 0, 0, 0, 0, 0], lock: 'bluetooth', loudness: { source: 'psychic', albumFallback: 1 } });
  assert.deepEqual(odd.steps, [24, -24, 0, 0, 3, 0, 0, 0, 0, 0], 'out of range or non numbers become safe values');
  assert.equal(odd.lock, null);
  assert.deepEqual(odd.loudness, { source: 'idle', albumFallback: false });
  assert.equal(cleanSettings({ mode: 'local', keepInTray: true, mediaKeys: true, volume: 5, muted: false }).sound, null, 'an older host sends none');
});

test('gains and bands are printed the way a person reads them', () => {
  assert.deepEqual([0, 1, -1, 7, -24, 24, 100].map(sound.gainText), ['0', '+0.5', '-0.5', '+3.5', '-12', '+12', '+12']);
  assert.equal(sound.gainWords(7), '+3.5 decibels');
  assert.deepEqual(BANDS.map(sound.bandLabel), ['31', '62', '125', '250', '500', '1k', '2k', '4k', '8k', '16k']);
  assert.equal(sound.bandWords(1000), '1 kilohertz');
  assert.equal(sound.bandWords(125), '125 hertz');
});

test('the preset list is the one the host has, in order, ending with Custom', () => {
  assert.deepEqual(sound.EQ_PRESETS.map(p => p[0]), ['flat', 'rock', 'pop', 'jazz', 'classical', 'bassBoost', 'trebleBoost', 'vocal', 'custom']);
  assert.deepEqual(sound.EQ_PRESETS.map(p => p[1]), ['Flat', 'Rock', 'Pop', 'Jazz', 'Classical', 'Bass boost', 'Treble boost', 'Vocal', 'Custom']);
  assert.deepEqual(sound.NORMALIZATION.map(p => p[0]), ['off', 'track', 'album']);
});

test('what the page says about the loudness of the song playing, and when it says nothing', () => {
  const s = (normalization, source, albumFallback = false) => ({ normalization, loudness: { source, albumFallback } });
  assert.equal(sound.loudnessLine(null), '');
  assert.equal(sound.loudnessLine(s('off', 'tags')), '', 'nothing to say while it is off');
  assert.equal(sound.loudnessLine(s('track', 'idle')), '');
  assert.equal(sound.loudnessLine(s('track', 'tags')), 'Using ReplayGain tags.');
  assert.equal(sound.loudnessLine(s('track', 'tags', true)), 'Using ReplayGain tags.', 'a missing album value only matters in album mode');
  assert.equal(sound.loudnessLine(s('album', 'tags', true)), 'Using ReplayGain tags. No album tag, using track value.');
  assert.equal(sound.loudnessLine(s('track', 'soundCheck')), 'Using Sound Check tag.');
  assert.equal(sound.loudnessLine(s('track', 'measured')), 'Measured by Banana.');
  assert.match(sound.loudnessLine(s('track', 'measuring')), /playing at normal level/);
  assert.match(sound.loudnessLine(s('track', 'unavailable')), /Could not measure; playing at normal level/);
});

test('a change becomes the message the host expects, and nothing else is sent', () => {
  assert.deepEqual(sound.soundMessage('eq', true), { eqOn: true });
  assert.deepEqual(sound.soundMessage('eq', false), { eqOn: false });
  assert.equal(sound.soundMessage('eq', 'on'), null);
  assert.deepEqual(sound.soundMessage('eqPreset', 'rock'), { preset: 'rock', eqOn: true });
  assert.deepEqual(sound.soundMessage('eqPreset', 'flat'), { preset: 'flat' }, 'Flat does not switch the equalizer on');
  assert.equal(sound.soundMessage('eqPreset', 'surround'), null);
  assert.deepEqual(sound.soundMessage('normalization', 'album'), { normalization: 'album' });
  assert.equal(sound.soundMessage('normalization', 'loud'), null);
  assert.deepEqual(sound.soundMessage('eqBands', [1, 2, 3, 4, 5, 6, 7, 8, 9, 10]), { preset: 'custom', custom: [1, 2, 3, 4, 5, 6, 7, 8, 9, 10], eqOn: true });
  assert.deepEqual(sound.soundMessage('eqBands', [100, -100, 0, 0, 0, 0, 0, 0, 0, 0]).custom, [24, -24, 0, 0, 0, 0, 0, 0, 0, 0]);
  assert.equal(sound.soundMessage('eqBands', [1, 2]), null);
  assert.equal(sound.soundMessage('gapless', true), null);
});

test('with a host that plays the audio the controls are live and show what the host saved', () => {
  send({ eqOn: true, preset: 'rock', steps: ROCK, normalization: 'track' });
  assert.ok(hasOp('setSound'));
  const text = html();
  for (const key of ['eq', 'eqPreset', 'eqBands', 'normalization']) {
    assert.equal(lockOf(key), null, key + ' is not locked');
    for (const c of control(text, key)) assert.doesNotMatch(c, / disabled|data-locked/, key + ' is adjustable');
  }
  assert.match(control(text, 'eq')[0], /aria-checked="true"/);
  assert.equal(valueOf('eqPreset'), 'rock');
  // The preset is Banana's own dropdown: the button shows the chosen one, its menu all nine.
  assert.match(text, /data-drop="eqPreset" data-value="rock"[^>]*><span class="kddv"[^>]*>Rock</);
  assert.doesNotMatch(text.match(/<button[^>]*data-drop="eqPreset"[^>]*>/)[0], / disabled/);
  assert.equal(dropChoices('eqPreset').length, 9);
  const bands = control(text, 'eqBands');
  assert.equal(bands.length, 10);
  ROCK.forEach((v, i) => assert.match(bands[i], new RegExp('value="' + v + '"')));
  assert.match(bands[0], /min="-24"/);
  assert.match(bands[0], /max="24"/);
  assert.match(bands[0], /aria-label="31 hertz"/);
  assert.match(bands[5], /aria-label="1 kilohertz"/);
  assert.match(bands[0], /aria-valuetext="\+4.5 decibels"/);
  assert.match(text, /<output id="eqo-0" for="eqb-0">\+4.5<\/output>/);
  assert.match(text, /<label class="hz" for="eqb-9">16k<\/label>/);
  const norm = control(text, 'normalization');
  assert.equal(norm.filter(c => c.includes('aria-checked="true"')).length, 1);
  assert.match(norm.find(c => c.includes('data-val="track"')), /aria-checked="true"/);
});

test('every band of every preset the host names fits the sliders', () => {
  send({ eqOn: true, preset: 'custom', steps: [24, -24, 12, -12, 1, -1, 0, 5, -5, 24], custom: [24, -24, 12, -12, 1, -1, 0, 5, -5, 24] });
  const bands = control(html(), 'eqBands');
  assert.match(bands[1], /value="-24"/);
  assert.match(bands[9], /value="24"/);
});

test('the normalization row says where the loudness of the song playing comes from', () => {
  send({ normalization: 'album', loudness: { source: 'tags', albumFallback: true } });
  assert.ok(sectionHtml('playback').includes(esc('Using ReplayGain tags. No album tag, using track value.')));
  send({ normalization: 'track', loudness: { source: 'measured', albumFallback: true } });
  assert.ok(sectionHtml('playback').includes('Measured by Banana.'));
  assert.ok(!sectionHtml('playback').includes('No album tag'));
  send({ normalization: 'off', loudness: { source: 'tags', albumFallback: false } });
  assert.ok(!sectionHtml('playback').includes('ReplayGain tags.'), 'nothing is claimed while normalization is off');
  assert.ok(sectionHtml('playback').includes('Track evens out every song;'));
});

test('the controls send one message each and the page keeps no copy of the choice', () => {
  send({});
  env.take();
  settingControl(button('eq'));
  assert.deepEqual(sent(), [{ eqOn: true }]);
  setSetting('eqPreset', 'jazz');
  assert.deepEqual(sent(), [{ preset: 'jazz', eqOn: true }]);
  setSetting('eqPreset', 'flat');
  assert.deepEqual(sent(), [{ preset: 'flat' }]);
  settingControl(button('normalization', { val: 'album' }));
  assert.deepEqual(sent(), [{ normalization: 'album' }]);
  // The window is unchanged until the host answers.
  assert.equal(valueOf('normalization'), 'off');
  assert.equal(valueOf('eq'), false);
  // A bad value is not sent.
  setSetting('eqPreset', 'surround');
  setSetting('normalization', 'loud');
  assert.deepEqual(sent(), []);
  // The switch turns the equalizer off when it is on.
  send({ eqOn: true, preset: 'rock', steps: ROCK });
  env.take();
  settingControl(button('eq'));
  assert.deepEqual(sent(), [{ eqOn: false }]);
});

test('a band slider sends the whole curve, at most one message at a time, and flushes the last value when let go', () => {
  send({ eqOn: true, preset: 'rock', steps: ROCK });
  env.take();
  assert.equal(eqDragging(), false);
  bandInput(slider(3, 10));
  assert.equal(eqDragging(), true);
  assert.deepEqual(sent(), [{ preset: 'custom', eqOn: true, custom: [9, 7, 5, 10, -1, -2, 1, 5, 7, 8] }], 'the first move is sent at once, from the host curve');
  // Further moves inside the gap are held back and only the last one is sent when the slider is let go.
  bandInput(slider(3, 11));
  bandInput(slider(3, 12));
  bandInput(slider(5, -6));
  assert.deepEqual(sent(), []);
  bandEnd();
  assert.deepEqual(sent(), [{ preset: 'custom', eqOn: true, custom: [9, 7, 5, 12, -1, -6, 1, 5, 7, 8] }]);
  assert.equal(eqDragging(), false);
  bandEnd();
  assert.deepEqual(sent(), [], 'letting go twice sends nothing more');
});

test('a band slider keeps every value inside the range and ignores a band that does not exist', () => {
  send({});
  env.take();
  bandInput(slider(0, 999));
  bandEnd();
  assert.deepEqual(sent(), [{ preset: 'custom', eqOn: true, custom: [24, 0, 0, 0, 0, 0, 0, 0, 0, 0] }]);
  bandInput(slider(10, 5));
  bandInput(slider(-1, 5));
  bandInput(slider('x', 5));
  bandEnd();
  assert.deepEqual(sent(), []);
});

test('an open window is not redrawn under a held band and follows the host once it is let go', () => {
  send({});
  settings.setSettingsTab('audio');
  const dialog = env.el('#settings');
  dialog.querySelector = sel => sel === '.sbody' ? { scrollTop: 0 } : null;
  dialog.open = true;
  dialog.innerHTML = 'stale';
  bandInput(slider(2, 4));
  send({ eqOn: true, preset: 'custom', steps: [0, 0, 4, 0, 0, 0, 0, 0, 0, 0] });
  assert.equal(dialog.innerHTML, 'stale', 'held: not redrawn');
  bandEnd();
  send({ eqOn: true, preset: 'custom', steps: [0, 0, 4, 0, 0, 0, 0, 0, 0, 0] });
  assert.notEqual(dialog.innerHTML, 'stale', 'let go: redrawn from the host');
  assert.match(dialog.innerHTML, /value="4"/);
  dialog.open = false;
  env.take();
});

test('a band dragged away and back, then let go with no change event, still ends the hold and sends the curve it ended on', () => {
  send({ eqOn: true, preset: 'rock', steps: ROCK });
  settings.setSettingsTab('audio');
  const dialog = env.el('#settings');
  dialog.querySelector = sel => sel === '.sbody' ? { scrollTop: 0 } : null;
  dialog.open = true;
  env.take();
  bandInput(slider(3, 10));
  bandInput(slider(3, ROCK[3]));
  // The browser fires no change event for a value that ends where it started, so only the pointer release calls bandEnd.
  dialog.innerHTML = 'stale';
  send({ eqOn: true, preset: 'custom', steps: ROCK });
  assert.equal(dialog.innerHTML, 'stale', 'held: not redrawn');
  assert.equal(eqDragging(), true);
  bandEnd();
  assert.equal(eqDragging(), false);
  assert.deepEqual(sent().at(-1), { preset: 'custom', eqOn: true, custom: ROCK });
  send({ eqOn: true, preset: 'custom', steps: ROCK });
  assert.notEqual(dialog.innerHTML, 'stale', 'later host updates are drawn again');
  dialog.open = false;
  env.take();
});

test('settings keeps the slider through host replies and unrelated refreshes until release', () => {
  send({crossfade: true});
  settings.setSettingsTab('playback');
  const dialog = env.el('#settings');
  dialog.querySelector = sel => sel === '.sbody' ? {scrollTop: 0} : null;
  dialog.open = true;
  dialog.innerHTML = 'held';
  settings.holdRange(7);
  send({crossfade: true, crossfadeSecs: 9});
  settings.refreshSettings();
  settings.releaseRange(8);
  assert.equal(dialog.innerHTML, 'held');
  settings.releaseRange(7);
  assert.match(dialog.innerHTML, /9 s<\/output>/);
  dialog.open = false;
  env.take();
});

test('a window held back while a band was moved is redrawn when it is let go, also with nothing left to send', () => {
  send({});
  settings.setSettingsTab('audio');
  const dialog = env.el('#settings');
  dialog.querySelector = sel => sel === '.sbody' ? { scrollTop: 0 } : null;
  dialog.open = true;
  bandInput(slider(2, 4));
  env.take();
  // The answer to the first move comes back while the band is still held, and the window waits.
  dialog.innerHTML = 'stale';
  send({ eqOn: true, preset: 'custom', steps: [0, 0, 4, 0, 0, 0, 0, 0, 0, 0] });
  assert.equal(dialog.innerHTML, 'stale');
  // Nothing more was moved, so bandEnd sends nothing and the held answer is drawn.
  bandEnd();
  assert.deepEqual(sent(), []);
  assert.notEqual(dialog.innerHTML, 'stale');
  assert.match(dialog.innerHTML, /value="4"/);
  dialog.open = false;
  env.take();
});

test('while SoundCloud plays the controls are locked, say why, show the saved choice and send nothing', () => {
  send({ eqOn: true, preset: 'rock', steps: ROCK, normalization: 'album' });
  asSong('sc.1', { sc: { link: 'https://soundcloud.com/a/b' } });
  try {
    const text = html();
    assert.equal(lockOf('normalization'), null, 'it counts for the next song from the PC');
    for (const key of ['eq', 'eqPreset', 'eqBands']) {
      assert.ok(lockOf(key), key + ' is locked');
      for (const c of control(text, key)) { assert.match(c, / disabled/, key + ' is disabled'); assert.match(c, /data-locked="true"/, key + ' is marked locked'); }
    }
    assert.equal(lockOf('eq').note, '');
    assert.ok(!text.includes('Uses the SoundCloud player.'));
    // The saved choice is shown as it is. It is not erased and not presented as applying.
    assert.match(control(text, 'eq')[0], /aria-checked="true"/);
    assert.match(control(text, 'normalization').find(c => c.includes('data-val="album"')), /aria-checked="true"/);
    assert.match(control(text, 'eqBands')[0], /value="9"/);
    // Nothing goes to the host from a locked control.
    env.take();
    settingControl(button('eq'));
    setSetting('eqPreset', 'pop');
    bandInput(slider(1, 3));
    bandEnd();
    assert.equal(soundSetting('eq', false), false);
    assert.deepEqual(sent(), []);
  } finally { clearSong(); }
  assert.equal(lockOf('eq'), null, 'a local song unlocks them again');
});

test('while Apple Music plays the controls are locked with their own sentence', () => {
  send({ normalization: 'track' });
  asSong('a.1', { apple: { id: '1' } });
  try {
    assert.equal(lockOf('eq').note, sound.SOUND_NOTES.apple);
    assert.equal(lockOf('eqPreset').note, '', 'the preset and the bands sit under the switch that says why');
    assert.ok(lockOf('eqPreset') && lockOf('eqBands'));
    assert.ok(html().includes(esc(sound.SOUND_NOTES.apple)));
    env.take();
    settingControl(button('eq'));
    assert.deepEqual(sent(), []);
  } finally { clearSong(); }
});

test('the host lock counts even when the page has not caught up with the song', () => {
  send({ lock: 'apple', eqOn: true });
  assert.equal(lockOf('eq').note, sound.SOUND_NOTES.apple);
  send({ lock: 'soundCloud' });
  assert.equal(lockOf('normalization'), null, 'it counts for the next song from the PC');
  send({ lock: null });
  assert.equal(lockOf('eq'), null);
});

test('the demo plays no sound: the controls are locked with that reason and show nothing applied', () => {
  send({ available: false, eqOn: false });
  assert.equal(lockOf('eq').note, sound.SOUND_NOTES.demo);
  assert.ok(html().includes(esc(sound.SOUND_NOTES.demo)));
  env.take();
  settingControl(button('eq'));
  setSetting('normalization', 'track');
  assert.deepEqual(sent(), []);
  assert.match(control(html(), 'eq')[0], /aria-checked="false"/);
});

test('a host with no sound support keeps the usual note and locked, flat controls', () => {
  onBridge({ op: 'settings', payload: { mode: 'local', keepInTray: true, mediaKeys: true, volume: 50, muted: false, folders: [], scan: { state: 'idle', songs: 0, skipped: {} } } });
  assert.equal(H.settings.sound, null);
  assert.equal(lockOf('eq').note, LATER_NOTE);
  assert.equal(valueOf('eq'), false);
  assert.equal(valueOf('normalization'), 'off');
  assert.deepEqual(valueOf('eqBands'), FLAT);
  assert.equal(control(html(), 'eqBands').length, 0, 'the bands hide while the equalizer is off');
  env.take();
  settingControl(button('eq'));
  assert.deepEqual(sent(), []);
});

test('the sound sentences are plain: no dashes, no emoji and one sentence each', () => {
  for (const text of Object.values(sound.SOUND_NOTES)) {
    assert.doesNotMatch(text, /[\u2012-\u2015\u2212]|[\u{1F300}-\u{1FAFF}]|\u2026/u, text);
    assert.equal(text.split('. ').length, 1 + (text.match(/\. [A-Z]/g) || []).length);
  }
  assert.equal(sound.SOUND_NOTES.apple.match(/\./g).length, 1);
  assert.equal(sound.SOUND_NOTES.soundCloud, '');
  const source = readFileSync(new URL('../../ui/js/logic/sound.js', import.meta.url), 'utf8');
  assert.doesNotMatch(source, /[\u2013\u2014]/);
});

test('the output device picker and the equalizer share the Audio page and keep their own state', () => {
  const payload = (sound) => ({ mode: 'local', keepInTray: true, mediaKeys: true, volume: 50, muted: false, folders: [], scan: { state: 'idle', songs: 0, skipped: {} }, sound,
    audioOutput: { selected: 'headphones', devices: [{ id: 'speakers', name: 'Speakers', systemDefault: true }, { id: 'headphones', name: 'Headphones' }], path: { sourceRate: 44100, streamRate: 44100, usedSystemFallback: false } } });
  onBridge({ op: 'settings', payload: payload(hostSound({ eqOn: true, preset: 'rock', steps: ROCK.slice() })) });
  let page = sectionHtml('audio');
  assert.match(page, /data-drop="outputDevice" data-value="headphones"/);
  assert.equal(control(page, 'eq').length, 1, 'the equalizer switch is on the same page');
  assert.equal(control(page, 'eqBands').length, 10);
  assert.doesNotMatch(control(page, 'eq')[0], /disabled/);
  // While Apple Music plays the equalizer locks and says why; the device picker stays.
  onBridge({ op: 'settings', payload: payload(hostSound({ lock: 'apple', eqOn: true, preset: 'rock', steps: ROCK.slice() })) });
  page = sectionHtml('audio');
  assert.ok(control(page, 'eq').every(tag => /disabled|data-locked/.test(tag)), 'the equalizer switch is locked');
  assert.match(page, /data-drop="outputDevice"/);
  assert.match(page, new RegExp(esc(sound.SOUND_NOTES.apple).replace(/[.*+?^${}()|[\]\\]/g, '\\$&')));
});

test('the page wires the sliders, the let go and the lock for a SoundCloud song', () => {
  const read = p => readFileSync(new URL('../../' + p, import.meta.url), 'utf8');
  assert.match(read('ui/js/main.js'), /input\[type=range\]\[data-band\]'\)\) bandEnd\(\)/);
  assert.match(read('ui/js/main.js'), /\['pointerup', 'pointercancel'\]\) document\.addEventListener\(type, \(\) => bandEnd\(\), true\)/);
  assert.match(read('ui/js/views/settings.js'), /addEventListener\('close', \(\) => \{ (setAsking\(null\); )?bandEnd\(\);/);
  assert.match(read('ui/js/host.js'), /eqDragging\(\)\) holdRefresh\(\); else refreshSettings\(\)/);
  assert.match(read('ui/js/player/nowplaying.js'), /s\.apple \|\| s\.sc/);
  assert.match(read('ui/styles/settings.css'), /input\.eqrange\{writing-mode:vertical-lr/);
});

const range = (value) => ({ dataset: { set: 'crossfadeSec' }, value: String(value), min: '1', max: '12', disabled: false, style: { setProperty() {} } });

test('crossfade is the host\'s choice: off until turned on, one to twelve seconds, sent to the host and shown from its answer', () => {
  send();
  assert.equal(lockOf('crossfade'), null);
  assert.equal(lockOf('crossfadeSec'), null, 'the length is never locked while the host can fade');
  assert.equal(valueOf('crossfade'), false);
  assert.equal(valueOf('crossfadeSec'), 6);
  let text = html();
  assert.match(control(text, 'crossfade')[0], /aria-checked="false"/);
  assert.doesNotMatch(control(text, 'crossfade')[0], / disabled|data-locked/);
  assert.equal(control(text, 'crossfadeSec').length, 0, 'the length shows only while crossfade is on');

  env.take();
  settingControl(button('crossfade'));
  assert.deepEqual(sent(), [{ crossfade: true }]);
  assert.equal(valueOf('crossfade'), false, 'the page waits for the host');
  send({ crossfade: true, crossfadeSecs: 9 });
  assert.equal(valueOf('crossfade'), true);
  assert.equal(valueOf('crossfadeSec'), 9);
  text = html();
  assert.match(control(text, 'crossfade')[0], /aria-checked="true"/);
  assert.doesNotMatch(control(text, 'crossfadeSec')[0], / disabled/);
  assert.match(text, /<output id="xfOut">9 s<\/output>/);

  settings.rangeSetting(range(4));
  assert.deepEqual(sent(), [{ crossfadeSecs: 4 }]);
  settings.rangeSetting(range(13));
  settings.rangeSetting(range(0));
  assert.deepEqual(sent(), [], 'nothing outside one to twelve seconds is sent');
  settingControl(button('crossfade'));
  assert.deepEqual(sent(), [{ crossfade: false }]);
});

test('crossfade stays locked off for a host that does not send it and for the demo, and stays open for streaming songs', () => {
  onBridge({ op: 'settings', payload: { mode: 'local', keepInTray: true, mediaKeys: true, volume: 50, muted: false, folders: [], scan: { state: 'idle', songs: 0, skipped: {} }, sound: (({ crossfade, crossfadeSecs, ...rest }) => rest)(hostSound()) } });
  assert.equal(sound.cleanSound(H.settings.sound).crossfade, null);
  assert.equal(lockOf('crossfade').note, LATER_NOTE);
  assert.equal(lockOf('crossfade').value, false);
  assert.ok(lockOf('crossfadeSec'));
  env.take();
  settingControl(button('crossfade'));
  assert.deepEqual(sent(), []);

  send({ crossfade: true, crossfadeSecs: 6 });
  assert.equal(lockOf('crossfade'), null);
  const rows = ['gapless', 'crossfade', 'crossfadeSec', 'normalization'];
  const said = key => (html().match(new RegExp('id="dsc-' + key + '">([^<]*)<')) || [])[1] || '';
  for (const key of rows) assert.doesNotMatch(said(key), /Only for songs/, key);
  for (const [id, extra] of [['a.9', { apple: { id: '9' } }], ['sc.9', { sc: { link: 'https://soundcloud.com/a/b' } }]]) {
    asSong(id, extra);
    try {
      for (const key of ['gapless', 'normalization']) assert.ok(said(key).includes(esc(sound.NEXT_SONG_NOTE)), key + ' says which songs it is for');
      assert.equal(said('crossfade'), sound.crossfadeText(false), 'the same words for every song');
      assert.equal(said('crossfadeSec'), '');
      assert.equal(lockOf('crossfade'), null);
      assert.ok(lockOf('eq') && lockOf('eqBands'), 'the equalizer stays locked');
      env.take();
      settingControl(button('crossfade'));
      settings.rangeSetting(range(3));
      settingControl(button('normalization', { val: 'album' }));
      assert.deepEqual(sent(), [{ crossfade: false }, { crossfadeSecs: 3 }, { normalization: 'album' }]);
    } finally { clearSong(); }
  }
  // An add-on with a player of its own does not fade.
  send({ lock: 'addon' });
  assert.ok(said('crossfade').endsWith(sound.CROSSFADE_ADDON_NOTE));
  assert.equal(lockOf('crossfade'), null);
  send({ available: false });
  assert.equal(lockOf('crossfade').note, sound.CROSSFADE_NOTES.demo);
  send({});
  assert.match(sound.crossfadeText(true), /Between two Apple Music songs, the first fades out/);
  assert.doesNotMatch(sound.crossfadeText(false), /Apple/);
  for (const text of [...Object.values(sound.CROSSFADE_NOTES), sound.crossfadeText(true), sound.CROSSFADE_ADDON_NOTE]) assert.doesNotMatch(text, /[\u2013\u2014]/);
});

test('with SoundCloud alone, crossfade and its length can be used and the rest stays locked', () => {
  clearSong();
  send({ available: false, fades: true });
  assert.equal(lockOf('crossfade'), null);
  assert.equal(lockOf('crossfadeSec'), null);
  for (const key of ['eq', 'normalization']) assert.equal(lockOf(key).note, sound.SOUND_NOTES.demo, key);
  env.take();
  settingControl(button('crossfade'));
  assert.deepEqual(sent(), [{ crossfade: true }]);
  send({ available: false, fades: true, crossfade: true });
  const text = html();
  assert.match(control(text, 'crossfade')[0], /aria-checked="true"/);
  assert.doesNotMatch(control(text, 'crossfadeSec')[0], / disabled/);
  assert.match(control(text, 'normalization')[0], / disabled|data-locked/);
  send({});
});

test('the host sound state needs a whole crossfade choice or none', () => {
  assert.equal(sound.cleanSound(hostSound()).crossfade, false);
  assert.equal(sound.cleanSound(hostSound({ crossfadeSecs: 12 })).crossfadeSecs, 12);
  for (const bad of [{ crossfadeSecs: 0 }, { crossfadeSecs: 13 }, { crossfadeSecs: 2.5 }, { crossfade: 'yes' }]) {
    const clean = sound.cleanSound(hostSound(bad));
    assert.ok(clean, 'the equalizer still works');
    assert.equal(clean.crossfade, null, JSON.stringify(bad));
    assert.equal(clean.crossfadeSecs, null);
  }
  assert.deepEqual(sound.soundMessage('crossfade', true), { crossfade: true });
  assert.equal(sound.soundMessage('crossfade', 'on'), null);
  assert.deepEqual(sound.soundMessage('crossfadeSec', 7), { crossfadeSecs: 7 });
  assert.equal(sound.soundMessage('crossfadeSec', 7.5), null);
});

const { askAppleEqualizer, answerAppleEqualizer } = await import('../../ui/js/appleEqualizer.js');
const { AP } = await import('../../ui/js/apple.js');

test('an Apple Music song unlocks the equalizer unless the listener said no', () => {
  asSong('a.2', { apple: { id: '2' } });
  try {
    for (const appleEq of ['ask', 'on']) {
      send({ lock: 'apple', appleEq });
      for (const key of ['eq', 'eqPreset', 'eqBands', 'appleEq']) assert.equal(lockOf(key), null, appleEq + ' ' + key);
      assert.equal(valueOf('appleEq'), appleEq === 'on');
    }
    send({ lock: 'apple', appleEq: 'off' });
    assert.equal(lockOf('eq').note, sound.SOUND_NOTES.appleOff);
    assert.ok(lockOf('eqBands'));
    assert.equal(lockOf('appleEq'), null, 'the answer can be changed while the song plays');
    env.take();
    settingControl(button('appleEq'));
    assert.deepEqual(sent(), [{ appleEq: true }]);
    send({ lock: 'soundCloud', appleEq: 'on' });
    S.cur = null;
    assert.equal(lockOf('eq').note, sound.SOUND_NOTES.soundCloud, 'SoundCloud stays out of reach');
  } finally { clearSong(); }
});

test('Settings names the risk where Apple Music is there, and an older host has no such row', () => {
  const had = AP.status;
  try {
    AP.status = { state: 'connected' };
    send({ appleEq: 'ask' });
    assert.ok(html().includes(esc(sound.APPLE_EQ_RISK)));
    assert.equal(control(html(), 'appleEq').length, 1);
    assert.ok(html().includes('Not used for SoundCloud songs.'));
    send({});
    assert.equal(control(html(), 'appleEq').length, 0);
    AP.status = null;
    send({ appleEq: 'ask' });
    assert.equal(control(html(), 'appleEq').length, 0);
  } finally { AP.status = had; }
});

test('the question comes once, for the first Apple Music song the equalizer would change', () => {
  const dialog = env.el('#appleEq');
  let shown = 0;
  dialog.open = false;
  dialog.showModal = () => { shown += 1; dialog.open = true; };
  // Like the page: closing it, also with Escape, tells the same listener.
  dialog.close = () => { dialog.open = false; answerAppleEqualizer('off'); };
  const curve = { appleEq: 'ask', eqOn: true, preset: 'rock', steps: ROCK.slice() };
  const playing = S.playing;
  try {
    S.playing = true;
    send(curve);
    asSong('l.9', {});
    askAppleEqualizer();
    assert.equal(shown, 0, 'not for a song from the PC');
    asSong('a.3', { apple: { id: '3' } });
    send({ ...curve, eqOn: false });
    send({ ...curve, steps: FLAT.slice(), preset: 'flat' });
    send({ ...curve, appleEq: 'on' });
    send({ ...curve, appleEq: 'off' });
    S.playing = false;
    send(curve);
    assert.equal(shown, 0, 'nothing would change, it is answered, or nothing plays');
    S.playing = true;
    send(curve);
    assert.equal(shown, 1);
    assert.ok(dialog.innerHTML.includes(esc(sound.APPLE_EQ_RISK)));
    env.take();
    answerAppleEqualizer('off');
    assert.deepEqual(sent(), [{ appleEq: false }]);
    assert.equal(dialog.open, false);
    answerAppleEqualizer('on');
    assert.deepEqual(sent(), [], 'one notice, one answer');
    // Another PC, another install: a yes is sent as one, and closing the notice without a choice is a no.
    send(curve);
    answerAppleEqualizer('on');
    assert.deepEqual(sent(), [{ appleEq: true }]);
    send(curve);
    dialog.close();
    assert.deepEqual(sent(), [{ appleEq: false }]);
    assert.doesNotMatch(sound.APPLE_EQ_RISK, /account|block|ban/i, 'no claim that nobody can show');
    assert.match(readFileSync(new URL('../../ui/js/main.js', import.meta.url), 'utf8'), /\$\('#appleEq'\)\.addEventListener\('close', \(\) => answerAppleEqualizer\('off'\)\)/);
  } finally { S.playing = playing; clearSong(); }
});
