// The Soloist setup guide, its part of Settings > Accounts and the warning before it is turned off.
import test from 'node:test';
import assert from 'node:assert/strict';
import {installEnv} from './env.mjs';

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

test('the Settings row shows the state, the days left and what can be done', () => {
 reset();
 assert.equal(s.soloistRowHtml(), '');
 say({refused: false});
 assert.match(s.soloistRowHtml(), /Not set up\. Only needed/);
 assert.match(s.soloistRowHtml(), /role="switch" data-act="solToggle" aria-checked="true" aria-labelledby="solRowTitle"/);
 say({program: true, keySaved: true, paired: true, state: 'ready', daysLeft: 62});
 let row = s.soloistRowHtml();
 assert.match(row, />Ready\.</);
 assert.match(row, /62 days left/);
 assert.match(row, /data-act="solPairAgain"/);
 assert.doesNotMatch(row, /data-act="solPick"/);
 press('solRemove');
 assert.match(s.soloistRowHtml(), /Remove Soloist, your key and the pairing from this PC\?/);
 press('solRemoveYes');
 assert.deepEqual(sent(), [['soloistRemove', undefined]]);
 say({program: true, keySaved: true, paired: true, state: 'expired', daysLeft: -1});
 row = s.soloistRowHtml();
 assert.match(row, /too old and has stopped working/);
 assert.match(row, /data-act="solPick"/);
});

test('a message the page does not understand is ignored', () => {
 reset();
 assert.equal(s.cleanSoloist({state: 'nonsense'}), null);
 assert.equal(s.cleanSoloist(null), null);
 assert.equal(s.cleanSoloist({state: 'ready', problem: '<b>'}).problem, null);
});

test('a Remove that did not work says so and keeps the Remove button', () => {
 reset();
 say({program: true, keySaved: true, paired: true, state: 'stopped', problem: 'removeFailed'});
 const row = s.soloistRowHtml();
 assert.match(row, /<b>couldn't remove Soloist<\/b>, so your key may still be on this PC/);
 assert.match(row, /data-act="solRemove"/);
});

test('without the Spotify add-on nothing of Soloist shows, and an uninstall closes what is open', () => {
 reset();
 const list = state => onBridge({op: 'addons', payload: {addons: [{id: 'spotify-librespot', source: 'spotify', official: true, state}]}});
 list('available');
 say({needsSetup: true, program: true, keySaved: true});
 assert.equal(env.el('#soloist').open, false);
 assert.equal(s.soloistRowHtml(), '');
 env.take();
 list('on');
 assert.equal(env.el('#soloist').open, true);
 assert.match(s.soloistRowHtml(), /aria-checked="true"/);
 list('installing');
 assert.equal(env.el('#soloist').open, true);
 say({program: true, keySaved: true, state: 'pairing'});
 press('solToggle');
 env.take();
 list('available');
 assert.equal(env.el('#soloist').open, false);
 assert.equal(env.el('#soloistOff').open, false);
 assert.equal(s.soloistRowHtml(), '');
 assert.deepEqual(sent(), [['soloistCancel', undefined]]);
});

test('a removal that failed with the add-on gone keeps a Remove button', () => {
 reset();
 s.setSpotifyInstalled(false);
 say({program: true, keySaved: true, paired: true, state: 'stopped', problem: 'removeFailed'});
 const row = s.soloistRowHtml();
 assert.match(row, /<b>couldn't remove Soloist<\/b>/);
 assert.doesNotMatch(row, /solToggle/);
 env.take();
 press('solRemoveYes');
 assert.deepEqual(sent(), [['soloistRemove', undefined]]);
 say({});
 assert.equal(s.soloistRowHtml(), '');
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
