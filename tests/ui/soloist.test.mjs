// The Soloist setup guide, its part of Settings > Accounts and the warning before it is turned off.
import test from 'node:test';
import assert from 'node:assert/strict';
import {installEnv, onMac} from './env.mjs';

const env = installEnv();
const {onBridge} = await import('../../ui/js/host.js');
const s = await import('../../ui/js/soloist.js');
const {store} = await import('../../ui/js/state.js');

const fresh = view => ({state: 'notSetUp', useSoloist: true, program: false, keySaved: false, paired: false, refused: true, needsSetup: false, ...view});
const say = view => onBridge({op: 'soloist', payload: fresh(view)});
const press = (act, trusted = true) => s.soloistAction(act, trusted);
const body = () => env.el('#soloistBody').innerHTML;
const sent = () => env.take().filter(([op]) => /oloist/.test(op));
function reset() {
 s.resetSoloist();
 s.setSpotifyInstalled(true);
 env.el('#soloist').close();
 env.el('#soloistOff').close();
 env.el('#solKey').value = '';
 delete store.settings.soloistPageOpened;
 env.take();
}
// The button with this action, as it was drawn.
const button = (html, act) => html.match(new RegExp('<button[^>]*data-act="' + act + '"[^>]*>'))?.[0] || '';
const yellow = html => [...html.matchAll(/<button[^>]*class="btn primary[^"]*"[^>]*data-act="(\w+)"[^>]*>/g)].filter(m => !m[0].includes(' disabled')).map(m => m[1]);

test('a refused account that is not set up gets the guide, with the reason in bold words', () => {
 reset();
 say({needsSetup: true});
 assert.equal(env.el('#soloist').open, true);
 const html = body();
 assert.match(html, /Spotify won't play here yet/);
 for (const words of ['some accounts', 'yours isn\'t one of them', 'You didn\'t do anything wrong.', 'Soloist', 'can fix this', 'once', 'x86_64 Windows']) {
  assert.ok(html.includes('<b>' + words + '</b>'), words);
 }
 assert.match(html, /soloist_release_windows_x86_64\.zip/);
 assert.match(html, /aria-label="Step 1 of 4"/);
 assert.equal((html.match(/<span class="on">/g) || []).length, 1);
 assert.equal(env.el('#soloistSay').textContent, 'Step 1 of 4: Get Soloist');
});

test('step 1 unlocks Choose the zip after Spotify\'s page was opened, with one yellow button at a time', () => {
 reset();
 say({needsSetup: true});
 assert.match(button(body(), 'solPick'), / disabled/);
 assert.match(button(body(), 'solNext'), / disabled/);
 assert.deepEqual(yellow(body()), ['solOpenDownload']);
 press('solOpenDownload');
 assert.deepEqual(sent(), [['openSoloistPage', {page: 'download'}]]);
 assert.equal(store.settings.soloistPageOpened, true);
 assert.doesNotMatch(button(body(), 'solPick'), / disabled/);
 assert.deepEqual(yellow(body()), ['solPick']);
 press('solPick');
 assert.deepEqual(sent(), [['soloistPick', undefined]]);
 say({program: true});
 assert.deepEqual(yellow(body()), ['solNext']);
});

test('a wrong file gets a plain answer on step 1', () => {
 reset();
 store.settings.soloistPageOpened = true;
 say({needsSetup: true});
 say({problem: 'notSoloist'});
 assert.match(body(), /role="alert">That file <b>isn't Soloist for Windows<\/b>/);
 say({problem: 'notSpotify'});
 assert.match(body(), /<b>isn't signed by Spotify<\/b>/);
});

test('the key is sent once, only from the user\'s own press, and its box is emptied', () => {
 reset();
 say({program: true});
 s.openGuide(3);
 env.take();
 const box = env.el('#solKey');
 box.value = '  made-up-key  ';
 assert.equal(press('solSaveKey', false), true);
 assert.deepEqual(sent(), []);
 press('solSaveKey');
 assert.deepEqual(sent(), [['soloistKey', {key: 'made-up-key'}]]);
 assert.equal(box.value, '');
 assert.doesNotMatch(body(), /made-up-key/);
 assert.doesNotMatch(JSON.stringify([store, s.SOLOIST]), /made-up-key/);
});

test('Next waits for each step, and reaching step 4 starts the pairing', () => {
 reset();
 say({program: true});
 s.openGuide(3);
 env.take();
 press('solNext');
 assert.equal(s.SOLOIST.step, 3);
 say({program: true, keySaved: true, state: 'notPaired'});
 press('solNext');
 assert.equal(s.SOLOIST.step, 4);
 assert.deepEqual(sent(), [['soloistPair', undefined]]);
 say({program: true, keySaved: true, state: 'pairing'});
 assert.match(body(), /Waiting for you to pick <b>Banana<\/b>/);
 assert.deepEqual(yellow(body()), []);
 say({program: true, keySaved: true, state: 'notPaired', problem: 'pairFailed'});
 assert.match(body(), /Pairing didn't work/);
 assert.match(body(), />Back to step 3</);
 assert.deepEqual(yellow(body()), ['solPair']);
 say({program: true, keySaved: true, paired: true, state: 'ready'});
 assert.match(body(), /You're done\./);
 assert.deepEqual(yellow(body()), ['solNext']);
 press('solNext');
 assert.equal(env.el('#soloist').open, false);
 assert.deepEqual(sent(), [['soloistGuideClosed', undefined]]);
});

test('Not now closes the guide and tells the host', () => {
 reset();
 say({needsSetup: true});
 env.take();
 press('solClose');
 assert.equal(env.el('#soloist').open, false);
 assert.deepEqual(sent(), [['soloistGuideClosed', undefined]]);
});

test('turning Soloist off asks first and waits five seconds, turning it on does not ask', () => {
 reset();
 say({program: true, keySaved: true, paired: true, state: 'ready'});
 env.take();
 press('solToggle');
 assert.equal(env.el('#soloistOff').open, true);
 assert.match(env.el('#soloistOff').innerHTML, /<b>less than a year old<\/b>/);
 assert.match(env.el('#soloistOff').innerHTML, /id="solOffYes" data-act="solOffYes" disabled>Turn off \(5\)</);
 press('solOffYes');
 assert.deepEqual(sent(), []);
 for (let i = 0; i < s.OFF_WAIT_SECONDS; i++) s.countDown();
 assert.equal(env.el('#solOffYes').textContent, 'Turn off');
 press('solOffYes');
 assert.deepEqual(sent(), [['setUseSoloist', {on: false}]]);
 assert.equal(env.el('#soloistOff').open, false);

 say({useSoloist: false});
 env.take();
 press('solToggle');
 assert.equal(env.el('#soloistOff').open, false);
 assert.deepEqual(sent(), [['setUseSoloist', {on: true}]]);
});

test('Cancel in the warning works at once and changes nothing', () => {
 reset();
 say({});
 env.take();
 press('solToggle');
 press('solOffKeep');
 assert.equal(env.el('#soloistOff').open, false);
 assert.deepEqual(sent(), []);
});

const part = () => s.soloistPart();
const named = html => /aria-label="([^"]*)"/.exec(html)[1];
// What Soloist's menu holds, read from the menu the button opens.
const menuNow = (what = 'id') => {
 const btn = {getAttribute: () => null, setAttribute() {}, focus() {}, getBoundingClientRect: () => ({left: 0, right: 0, top: 0, bottom: 0})};
 const menu = env.el('#menu'), real = document.querySelector;
 menu._items = null;
 globalThis.innerWidth = 1000; globalThis.innerHeight = 800;
 document.querySelector = sel => sel === '#settings [data-act="solMenu"]' ? btn : real.call(document, sel);
 try { press('solMenu'); } finally { document.querySelector = real; }
 return (menu._items || []).map(i => i[what]);
};
const SET = {program: true, keySaved: true, paired: true};

test('the Spotify row holds one Soloist button: set up, on, off, and its menu', () => {
 reset();
 assert.equal(part(), null, 'nothing before the host says where Soloist stands');
 say({refused: false});
 assert.equal(part().line, '');
 assert.equal(part().asks, false);
 assert.match(part().button, /class="kib dash" data-act="solSetup"/);
 assert.equal(named(part().button), 'Set up Soloist, Spotify&#39;s own player. Only needed if Spotify won&#39;t play your songs.');
 assert.doesNotMatch(part().button, /kdot/);
 say({refused: true});
 assert.equal(named(part().button), 'Set up Soloist, Spotify&#39;s own player. Spotify refused to play a song here.');
 assert.match(part().button, /class="kdot"/);
 press('solSetup');
 assert.equal(env.el('#soloist').open, true, 'a press opens the guide');
 press('solClose');
 env.take();
 say({...SET, state: 'ready', daysLeft: 62});
 assert.equal(part().line, '', 'nothing to say while it works');
 assert.equal(named(part().button), 'Soloist is on');
 assert.match(part().button, /class="kib" data-act="solMenu"[^>]*aria-haspopup="menu"/);
 assert.match(part().button, /class="kbdg"/);
 assert.deepEqual(menuNow(), ['solToggle', 'solPairAgain', 'solRemove']);
 say({...SET, state: 'ready', useSoloist: false});
 assert.equal(named(part().button), 'Soloist is off');
 assert.doesNotMatch(part().button, /kbdg/);
});

test('Remove Soloist asks in the row first; Keep sends nothing', () => {
 reset();
 say({...SET, state: 'ready', daysLeft: 62});
 press('solRemove', false);
 assert.equal(part().asks, false, 'a click made by a script does nothing');
 press('solRemove');
 assert.equal(part().asks, true);
 assert.match(part().line, /Remove Soloist, your key and the pairing from this PC\?/);
 assert.deepEqual([...part().button.matchAll(/data-act="(\w+)" aria-label="(\w+)"/g)].map(m => [m[1], m[2]]), [['solKeep', 'Keep'], ['solRemoveYes', 'Remove']]);
 assert.doesNotMatch(part().button, /kib yes/, 'neither is yellow');
 press('solKeep');
 assert.equal(part().asks, false);
 assert.deepEqual(sent(), []);
 press('solRemove');
 press('solRemoveYes');
 assert.deepEqual(sent(), [['soloistRemove', undefined]]);
});

test('an old Soloist or one that can not be reached says so in the row, with a dot and the way out in the menu', () => {
 reset();
 say({...SET, state: 'ready', daysLeft: 3});
 assert.match(part().line, /Soloist stops working in 3 days\. Update it\./);
 assert.match(part().button, /class="kdot"/);
 say({...SET, state: 'expired', daysLeft: -1});
 assert.match(part().line, /too old and has stopped working/);
 assert.deepEqual(menuNow(), ['solToggle', 'solOpenDownload', 'solPick', 'solPairAgain', 'solRemove']);
 say({...SET, state: 'noWebSocket'});
 assert.match(part().line, /couldn(?:'|&#39;)t connect to it/);
 assert.ok(menuNow().includes('solRetry'));
});

test('a message the page does not understand is ignored', () => {
 reset();
 assert.equal(s.cleanSoloist({state: 'nonsense'}), null);
 assert.equal(s.cleanSoloist(null), null);
 assert.equal(s.cleanSoloist({state: 'ready', problem: '<b>'}).problem, null);
});

test('a Remove that did not work says so and keeps Remove in the menu', () => {
 reset();
 say({program: true, keySaved: true, paired: true, state: 'stopped', problem: 'removeFailed'});
 assert.match(part().line, /<b>couldn't remove Soloist<\/b>, so your key may still be on this PC/);
 assert.match(part().button, /class="kdot"/);
 assert.ok(menuNow().includes('solRemove'));
});

test('without the Spotify add-on nothing of Soloist shows, and an uninstall closes what is open', () => {
 reset();
 const list = state => onBridge({op: 'addons', payload: {addons: [{id: 'spotify-librespot', source: 'spotify', official: true, state}]}});
 list('available');
 say({needsSetup: true, program: true, keySaved: true});
 assert.equal(env.el('#soloist').open, false);
 assert.equal(part(), null);
 env.take();
 list('on');
 assert.equal(env.el('#soloist').open, true);
 assert.match(part().button, /data-act="solMenu"|data-act="solSetup"/, 'installed is enough, signed in or not');
 list('installing');
 assert.equal(env.el('#soloist').open, true);
 say({program: true, keySaved: true, state: 'pairing'});
 press('solToggle');
 env.take();
 list('available');
 assert.equal(env.el('#soloist').open, false);
 assert.equal(env.el('#soloistOff').open, false);
 assert.equal(part(), null);
 assert.deepEqual(sent(), [['soloistCancel', undefined]]);
});

test('a removal that failed with the add-on gone keeps a Remove button', () => {
 reset();
 s.setSpotifyInstalled(false);
 say({program: true, keySaved: true, paired: true, state: 'stopped', problem: 'removeFailed'});
 assert.match(part().line, /<b>couldn't remove Soloist<\/b>/);
 assert.match(part().button, /^<button[^>]*data-act="solRemoveYes" aria-label="Remove"/);
 assert.doesNotMatch(part().button, /solMenu|solSetup/);
 env.take();
 press('solRemoveYes');
 assert.deepEqual(sent(), [['soloistRemove', undefined]]);
 say({});
 assert.equal(part(), null);
});

test('a guide that opened by itself goes when a song plays after all, but not during a pairing', () => {
 reset();
 say({needsSetup: true});
 env.take();
 say({refused: false});
 assert.equal(env.el('#soloist').open, false);
 assert.deepEqual(sent(), []);
 say({needsSetup: true, program: true, keySaved: true, state: 'pairing'});
 say({refused: false, program: true, keySaved: true, state: 'pairing'});
 assert.equal(env.el('#soloist').open, true);
});

/* A Mac has its own download from Spotify, its own keys, and asks before an app may look around the local network. */
const steps = () => [1, 2, 3, 4].map(step => { s.openGuide(step); return body(); });
const WINDOWS = /Windows|\bPC\b|\.zip|\bzip\b|Ctrl/;

test('on a Mac the guide names the Mac download and says that macOS may ask about the local network', () => {
 reset();
 onMac(() => {
  say({needsSetup: true});
  const [one, two, three, four] = steps();
  for (const [name, html] of Object.entries({one, two, three, four})) assert.doesNotMatch(html, WINDOWS, name);
  assert.match(one, /<b>Apple Silicon Mac<\/b>/);
  assert.match(one, /<p class="solfile">soloist_release_osx_arm64\.tar\.gz<\/p>/);
  assert.match(one, /<b>Safari unpacked it<\/b>, pick the file ending in <b>\.tar<\/b>, or <b>soloist<\/b> inside the new folder/);
  assert.match(one, />Choose the file<\/button>/);
  assert.match(three, /<b>Command\+V<\/b>/);
  // Before the pairing starts, which is when macOS asks.
  assert.match(three, /<b>Mac may ask<\/b>.*<b>local network<\/b>\. Press <b>Allow<\/b>/);
  assert.match(four, /this <b>Mac<\/b>/);
  assert.match(four, /<b>local network<\/b>, press <b>Allow<\/b>/);
 });
});

test('on a Mac the errors and the Settings row are about the Mac', () => {
 reset();
 onMac(() => {
  store.settings.soloistPageOpened = true;
  say({});
  s.openGuide(1);
  say({problem: 'notSoloist'});
  assert.match(body(), /That file <b>isn't Soloist for Mac<\/b>\. You need <b>soloist_release_osx_arm64\.tar\.gz<\/b>, from the row <b>Apple Silicon Mac<\/b>/);
  say({program: true, keySaved: true, problem: 'pairFailed'});
  s.openGuide(4);
  assert.match(body(), /<b>Pairing didn't work\.<\/b>.*<b>Banana never showed up<\/b>.*<b>Privacy &amp; Security<\/b>, <b>Local Network<\/b>/);
  // The program is checked each time it opens. A slow check says nothing about the file, the key or the pairing.
  const slow = /role="alert">Your Mac <b>took too long to check<\/b> who made Soloist, so Banana didn't open it\. <b>Try again<\/b>/;
  for (const step of [1, 3, 4]) {
   s.openGuide(step);
   say({program: true, keySaved: true, problem: 'checkSlow'});
   assert.match(body(), slow, `step ${step}`);
   assert.doesNotMatch(body(), /isn't signed|key is probably wrong/);
  }
  assert.deepEqual(menuNow(), ['solSetup', 'solRemove']);
  say({...SET, state: 'stopped', problem: 'checkSlow'});
  assert.match(part().line, /took too long to check/);
  assert.ok(menuNow().includes('solRetry'));
  say({program: true, problem: 'removeFailed'});
  assert.match(part().line, /your key may still be on this Mac/);
  say({...SET, state: 'stopped', daysLeft: 3});
  assert.ok(menuNow('label').includes('Choose the new file'));
  press('solRemove');
  assert.match(part().line, /the pairing from this Mac\?/);
  assert.doesNotMatch(part().line + part().button + menuNow('label'), WINDOWS);
  press('solKeep');
  s.setSpotifyInstalled(false);
  say({problem: 'removeFailed'});
  assert.match(part().line, /your key may still be on this Mac/);
 });
});

test('on Windows the guide and its errors stay as they were', () => {
 reset();
 say({...SET, state: 'stopped', daysLeft: 3});
 assert.ok(menuNow('label').includes('Choose the new zip'));
 say({});
 say({needsSetup: true});
 const [one, , three, four] = steps();
 assert.match(one, /<b>x86_64 Windows<\/b>.*soloist_release_windows_x86_64\.zip.*>Choose the zip<\/button>/);
 assert.doesNotMatch(one, /Safari|\.tar/);
 assert.match(three, /<b>Ctrl\+V<\/b>/);
 assert.match(four, /this <b>PC<\/b>/);
 assert.doesNotMatch(three + four, /local network|Mac/);
 say({program: true, keySaved: true, problem: 'pairFailed'});
 s.openGuide(4);
 assert.doesNotMatch(body(), /Local Network|Banana never showed up/);
});
