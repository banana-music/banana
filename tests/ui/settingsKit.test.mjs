// The parts of the Settings design (docs/settings-rules.md): rows, marks, round buttons, the button that asks once, the
// list that opens, and Playback, Audio quality and Library built from them. All data here is made up.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { installEnv } from './env.mjs';

installEnv();
const kit = await import('../../ui/js/views/settingsKit.js');
const settings = await import('../../ui/js/views/settings.js');
const { onBridge } = await import('../../ui/js/host.js');
const read = p => readFileSync(new URL('../../' + p, import.meta.url), 'utf8');

test('the first press of a button that asks does nothing but ask', () => {
  const html = kit.askHtml('clearRecent', 'Clear recently played', 'Clear', 'trash-2');
  assert.doesNotMatch(html, /data-act=|data-set=/, 'nothing on the page acts on the first press');
  assert.match(html, /data-ask="clearRecent\|\{\}"/);
  assert.match(html, /aria-label="Clear recently played" data-tip/);
  // The question open: the word does it, the x takes it back.
  kit.setAsking('clearRecent', {});
  const asked = kit.askHtml('clearRecent', 'Clear recently played', 'Clear', 'trash-2');
  assert.match(asked, /<span class="kask" role="group" aria-label="Clear recently played"><button type="button" class="go" data-act="clearRecent"[^>]*>Clear<\/button><button type="button" class="no" data-kit="keep" aria-label="Keep it" data-tip>/);
  // Only that button asks: another one with other data stays a round button.
  assert.doesNotMatch(kit.askHtml('removeFolder', 'Remove from Banana', 'Remove', 'folder-minus', { index: 0 }), /kask/);
  kit.setAsking(null);
  assert.doesNotMatch(kit.askHtml('clearRecent', 'Clear recently played', 'Clear', 'trash-2'), /kask/);
  // Esc takes it back and leaves Settings open; a press elsewhere takes it back too.
  const src = read('ui/js/views/settingsKit.js');
  assert.match(src, /if \(asking\) \{ e\.preventDefault\(\); e\.stopPropagation\(\); takeBack\(\); \}/);
  assert.match(src, /addEventListener\('cancel', e => \{ if \(asking\) e\.preventDefault\(\); \}\)/);
  assert.match(src, /addEventListener\('pointerdown', e => \{ if \(asking && !e\.target\.closest\('\.kask'\)\)/);
});

test('every icon button in Playback, Audio quality and Library has a name, and the tooltip says the same words', () => {
  kit.setListOpen('fmt', true);
  const html = ['playback', 'audio', 'library'].map(settings.sectionHtml).join('');
  kit.setListOpen('fmt', false);
  const buttons = [...html.matchAll(/<button\b([^>]*)>([^<]*)/g)];
  assert.ok(buttons.length > 20);
  for (const [tag, attrs, text] of buttons) {
    if (/role="(?:switch|radio)"|data-drop=/.test(attrs) || text.trim()) continue;
    assert.match(attrs, /aria-label="[^"]+"/, tag);
    assert.match(attrs, /data-tip/, tag + ' shows its name on hover and focus');
  }
  // The tooltip reads the label itself, so the two can't differ. Only a service tile says less on hover ("Connected") than
  // its label ("Spotify, connected"), as SPEC 3.6 and 4.1 draw it; no button in these tabs does.
  assert.match(read('ui/js/views/settingsKit.js'), /const text = target\.dataset\.say \|\| target\.getAttribute\('aria-label'\);/);
  assert.doesNotMatch(html, /data-say=/);
  // No text buttons: the only words in buttons are choices.
  for (const [, attrs, text] of buttons) if (text.trim()) assert.match(attrs, /role="radio"/, text);
});

test('marks say how it works, what is sent and what is risky, and the control points to their words', () => {
  const row = kit.row({ k: 'x', lead: 'eye', name: 'Thing', marks: [{ kind: 'info', text: 'How it works.' }, { kind: 'risk', text: 'Risky.' }], control: kit.switchHtml('x', { on: true, desc: true }) });
  assert.match(row, /<button type="button" class="kmark" aria-label="How it works\." data-tip="wide">/);
  assert.match(row, /<button type="button" class="kmark w" aria-label="Risky\." data-tip="wide">/, 'the risk mark is amber');
  assert.match(row, /<span class="sr" id="dsc-x">How it works\. Risky\.<\/span>/);
  assert.match(row, /aria-describedby="dsc-x"/);
  assert.doesNotMatch(row, /<h3>|class="ld"/, 'no heading and no help line under the name');
});

test('every row holds its controls in one group, so a narrow window moves them below the name together', () => {
  const row = kit.row({ k: 'x', name: 'Thing', control: kit.btnHtml('a', 'One', 'eye') + kit.switchHtml('x') });
  assert.match(row, /<\/span><div class="kctl"><span class="ksp"><\/span><button[^]*<\/button><button[^]*<\/button><\/div><\/div>$/);
  assert.match(kit.row({ k: 'x', name: 'Thing' }), /<\/span><span class="ksp"><\/span><\/div>$/, 'no control, no group');
  // No page builds the end of a row by itself: the space is the first thing in the group, or the last in the row.
  onBridge({ op: 'settings', payload: { mode: 'local', keepInTray: true, mediaKeys: true, volume: 50, muted: false, discord: true, folders: ['C:\\Music'], scan: { state: 'idle', songs: 0, skipped: {} }, locked: [] } });
  kit.setListOpen('fmt', true);
  const pages = ['accounts', 'playback', 'audio', 'library', 'appearance', 'shortcuts', 'integrations', 'system'];
  const rows = pages.map(settings.sectionHtml).join('').split(/(?=<div class="(?:krow|igrow|kkeyrow)\b)/).slice(1);
  kit.setListOpen('fmt', false);
  for (const kind of ['krow', 'igrow', 'kkeyrow']) assert.ok(rows.filter(r => r.startsWith('<div class="' + kind)).length >= 8, kind);
  for (const r of rows) assert.match(r, /<div class="kctl"><span class="ksp"><\/span><|<span class="ksp"><\/span>(?:<\/div>|<span class="kkeys")/, r.slice(0, 200));
});

test('the format choices sit in a list that opens, closed each time Settings opens, and the row says what is chosen', () => {
  assert.equal(settings.formatSummary('source', 'source'), 'Match source');
  assert.equal(settings.formatSummary('96000', '24'), '96 kHz, 24-bit');
  assert.equal(settings.formatSummary('source', '32f'), '32-bit float');
  kit.setListOpen('fmt', false);
  assert.doesNotMatch(settings.sectionHtml('audio'), /data-set="sampleRate"/);
  assert.match(settings.sectionHtml('audio'), /data-kit="list" data-list="fmt" aria-expanded="false" aria-label="Show format choices"/);
  kit.setListOpen('fmt', true);
  assert.match(settings.sectionHtml('audio'), /<div class="ksub">[^]*data-set="sampleRate"[^]*data-set="bitDepth"[^]*data-set="resampler"/);
  kit.setListOpen('fmt', false);
  assert.match(read('ui/js/views/settings.js'), /export function openSettings\(\) \{ const d = \$\('#settings'\); if \(d\.open\) return; setListOpen\(FORMAT_LIST, false\);/);
});

test('a check that just finished shows the check, then the button comes back', () => {
  const html = () => kit.btnHtml('rescan', kit.isDone('rescan') ? 'Done' : 'Rescan now', 'refresh-cw', { state: kit.isDone('rescan') ? 'done' : null });
  assert.match(html(), /aria-label="Rescan now"/);
  let redrawn = 0;
  const real = globalThis.setTimeout;
  let fire = null;
  globalThis.setTimeout = (f) => { fire = f; return 1; };
  try { kit.flashDone('rescan', () => { redrawn++; }); } finally { globalThis.setTimeout = real; }
  assert.match(html(), /aria-label="Done"/);
  fire();
  assert.equal(redrawn, 1);
  assert.match(html(), /aria-label="Rescan now"/);
  // Working: the icon turns and the button can't be pressed; with keep, the keyboard keeps its place.
  assert.match(kit.btnHtml('a', 'Checking', 'refresh-cw', { state: 'working' }), /class="kib working"[^>]* disabled><svg class="spin"/);
  assert.match(kit.btnHtml('a', 'Checking', 'refresh-cw', { state: 'working', keep: true }), / aria-disabled="true"/);
});

test('focus the window moves itself shows its ring only after a key', () => {
  const src = read('ui/js/views/settingsKit.js');
  assert.match(src, /export const focusOpts = \(o = \{\}\) => \(\{\.\.\.o, focusVisible: byKeys\}\);/);
  assert.match(src, /addEventListener\('pointerdown', \(\) => \{ byKeys = false; \}, true\)/);
  const page = read('ui/js/views/settings.js');
  assert.match(page, /d\.showModal\(\); focusQuiet\(\$\('#tab-' \+ settingsTab\)\);/);
});

test('a question that is open goes when Settings closes, and its word is off while the button is off', () => {
  kit.setAsking('removeFolder', {index: 0});
  assert.match(kit.askHtml('removeFolder', 'Remove from Banana', 'Remove', 'folder-minus', {index: 0}, {disabled: true}), /data-asked="1" disabled>Remove</);
  assert.match(kit.askHtml('removeFolder', 'Remove from Banana', 'Remove', 'folder-minus', {index: 0}), /data-asked="1">Remove</);
  kit.setAsking(null);
  const src = read('ui/js/views/settings.js');
  assert.match(src, /export function closeSettings\(\) \{ setAsking\(null\);/);
  assert.match(src, /addEventListener\('close', \(\) => \{ setAsking\(null\);/, 'Esc, Ctrl+, and a click outside all close through here');
  assert.match(src, /aria-label="Close settings" data-tip>/);
});

test('a scan that failed shows no check and no Done', () => {
  assert.match(read('ui/js/views/settings.js'), /!scanning && hs\.scan\.state !== 'failed'\) flashDone\('rescan'/);
});

test('Remove knows its folder by the path, and nothing is removed when the list changed under the open question', () => {
  kit.setAsking('removeFolder', {index: 1, path: 'D:\\Music'});
  assert.match(kit.askHtml('removeFolder', 'Remove from Banana', 'Remove', 'folder-minus', {index: 1, path: 'D:\\Music'}), /data-asked="1"/);
  assert.doesNotMatch(kit.askHtml('removeFolder', 'Remove from Banana', 'Remove', 'folder-minus', {index: 1, path: 'E:\\Other'}), /kask/, 'another folder at the same place is not armed');
  kit.setAsking(null);
  const src = read('ui/js/views/settings.js');
  assert.match(src, /askHtml\('removeFolder', 'Remove from Banana', 'Remove', 'folder-minus', \{index: i, path: f\.path\}/);
  assert.match(src, /export function setSettingsTab\(t\) \{ if \(t !== settingsTab\) \{ setAsking\(null\);/, 'a new tab takes the question back');
  assert.match(read('ui/js/main.js'), /case 'removeFolder': \{[^}]*H\.settings\?\.folders\?\.\[i\] === b\.dataset\.path\) send\('removeFolder', \{index: i\}\)/);
});

test('a redraw keeps the keyboard where it was: a choice that is no setting, a mark and a link', () => {
  const src = read('ui/js/views/settings.js');
  assert.match(src, /a\.dataset\.act\) \+ '"\]' \+ \(a\.dataset\.val \? '\[data-val="'/, 'Paused in the Discord preview is not Playing');
  assert.match(src, /a\.getAttribute\('aria-label'\) \? '\[aria-label="'/);
  assert.match(src, /a\.getAttribute\('href'\) \? 'a\[href="'/);
});

test('focus comes back to the new control after a menu choice or a Playing/Paused choice redraws Settings', () => {
  const main = read('ui/js/main.js');
  assert.match(main, /const backSel = settingsOpenerSel\(backTo\);[\s\S]*if \(backTo && !document\.body\.contains\(backTo\) && backSel\) backTo = \$\(backSel\);/);
  assert.match(main, /d\.drop \? '#settings \[data-drop="'/);
  const src = read('ui/js/views/settings.js');
  assert.match(src, /a\.dataset\.act \? '\[data-act="' \+ CSS\.escape\(a\.dataset\.act\) \+ '"\]' \+ \(a\.dataset\.val \? '\[data-val="'/, 'Paused keeps the focus on Paused');
  assert.match(src, /a\.classList\?\.contains\('kmark'\) \? '\.kmark\[aria-label="'/, 'a mark keeps the focus too');
});

test('Disconnect from a menu keeps the focus on its question', () => {
  const main = read('ui/js/main.js');
  assert.match(main, /const pickMovedFocus = \(\) => !!document\.activeElement\?\.closest\('#settings \.sbody \*'\);/);
  assert.match(main, /pick\(mi\.dataset\.mi, e\.isTrusted\); if \(backSel && pickMovedFocus\(\)\) return; if \(backTo/, 'asked before focus goes back to the menu button');
});

/* The real handlers of bindKit on a stand-in dialog: `press` and `key` send an event to an element that matches `on`. */
function kitDialog() {
  const handlers = {}, calls = [];
  kit.bindKit({ addEventListener: (type, f) => { (handlers[type] ||= []).push(f); }, querySelector: () => null, querySelectorAll: () => [], append() {} }, { redraw: () => calls.push('redraw'), choose() {} });
  const target = on => ({ closest: s => s === on ? { dataset: {} } : null });
  const fire = (type, on, more = {}) => {
    const e = { target: target(on), stopped: false, prevented: false, stopPropagation() { e.stopped = true; }, preventDefault() { e.prevented = true; }, ...more };
    for (const f of handlers[type] || []) f(e);
    return e;
  };
  return { calls, press: on => fire('click', on), key: (on, key, repeat) => fire('keydown', on, { key, repeat }) };
}

test('one question gives one action, however often its word is pressed', () => {
  const d = kitDialog();
  kit.setAsking('removeFolder', { index: 0, path: 'D:\\A' });
  assert.equal(d.press('.kask .go').stopped, false, 'the first press goes on to the page, which removes the folder');
  assert.equal(kit.isAsking(), false);
  assert.equal(d.press('.kask .go').stopped, true, 'the word is still drawn, and a second press goes nowhere');
  assert.equal(d.press('.kask .go').stopped, true);
  // An answer that never comes: the x still takes the word away, and a new question counts again.
  assert.equal(d.press('[data-kit="keep"]').stopped, true);
  assert.deepEqual(d.calls, ['redraw']);
  kit.setAsking('removeFolder', { index: 0, path: 'D:\\A' });
  assert.equal(d.press('.kask .go').stopped, false);
  kit.setAsking(null);
});

test('a held Enter or Space asks the question but does not answer it', () => {
  const d = kitDialog();
  for (const key of ['Enter', ' ']) {
    assert.equal(d.key('.kask .go', key, true).prevented, true, JSON.stringify(key) + ' held');
    assert.equal(d.key('.kask .go', key, false).prevented, false, JSON.stringify(key) + ' pressed again');
    assert.equal(d.key('.kask .no', key, true).prevented, false, 'only the word');
  }
});

test('the Last.fm and Live lyrics switches point to their help text', () => {
  const src = read('ui/js/views/integrations.js');
  assert.match(src, /aria-label="Send what I play to Last\.fm" aria-describedby="dsc-lastfm"/);
  assert.match(src, /toggle\('discordLiveLyrics', 'Show lyrics on the card', true\), LYRICS_NOTE, 'discordLiveLyrics'\)/);
  assert.match(src, /'<span class="sr" id="dsc-' \+ esc\(k\) \+ '">' \+ esc\(info\)/);
});

test('long labels wrap even on ordinary Settings buttons', () => {
 const rule = read('ui/styles/settings.css').match(/\.ktip\{([^}]+)}/)[1];
 assert.match(rule, /white-space:normal/);
 assert.match(rule, /overflow-wrap:anywhere/);
});

test('Blackout has a black dot with a rim in both the button and menu', async () => {
 const { appearanceHtml } = await import('../../ui/js/views/settingsPages.js');
 const { store } = await import('../../ui/js/state.js');
 const old = store.settings.themePack;
 try {
  store.settings.themePack = 'banana:blackout';
  const html = appearanceHtml();
  const choices = kit.dropChoices('themePack');
  const icon = choices.find(c => c.v === 'banana:blackout').icon;
  assert.match(icon, /fill="#000" stroke="#909090"/);
  assert.ok(html.includes(icon));
  assert.notEqual(choices[0].icon, icon);
 } finally {
  store.settings.themePack = old;
 }
});
