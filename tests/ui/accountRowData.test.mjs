// The data behind Settings > Accounts: button icons and the Soloist button in the Spotify row.
import test from 'node:test';
import assert from 'node:assert/strict';
const {SOLOIST_NAMES, accountButton, soloistButton} = await import('../../ui/js/logic/accountRows.js');

const view = extra => ({state: 'notSetUp', problem: null, useSoloist: true, program: false, keySaved: false, paired: false, refused: false, ...extra});
const ready = {state: 'ready', program: true, keySaved: true, paired: true};
const shown = (v, more = {}) => soloistButton(view(v), {installed: true, ...more});
const acts = b => b.menu.map(i => i.act);

test('without the Spotify add-on there is no Soloist button, whatever is saved', () => {
 assert.equal(soloistButton(view(ready), {installed: false}), null);
 assert.equal(soloistButton(null, {installed: true}), null);
});

test('an installed add-on shows the button, dashed until Soloist is set up, and a press opens the guide', () => {
 const b = shown({});
 assert.deepEqual([b.icon, b.dashed, b.dot, b.press, b.name], ['mic-vocal', true, false, 'guide', SOLOIST_NAMES.setup]);
 const refused = shown({refused: true});
 assert.deepEqual([refused.dashed, refused.dot, refused.press, refused.name], [true, true, 'guide', SOLOIST_NAMES.refused]);
 // All three of the program, the key and the pairing make it set up.
 assert.equal(shown({program: true, keySaved: true, state: 'notPaired'}).dashed, true);
});

test('set up, it has a check or a slash and opens its menu', () => {
 const on = shown(ready);
 assert.deepEqual([on.badge, on.slash, on.dot, on.press, on.name], [true, false, false, 'menu', 'Soloist is on']);
 assert.deepEqual(on.menu.map(i => i.label), ['Use Soloist', 'Pair again', 'Remove Soloist']);
 assert.equal(on.menu[0].checked, true);
 const off = shown({...ready, useSoloist: false});
 assert.deepEqual([off.badge, off.slash, off.name, off.menu[0].checked], [false, true, 'Soloist is off', false]);
});

test('while it pairs or starts the button turns and opens the guide', () => {
 for (const state of ['checking', 'savingKey', 'pairing', 'starting']) {
  const b = shown({state});
  assert.deepEqual([b.icon, b.busy, b.press], ['refresh-cw', true, 'guide'], state);
 }
});

test('an old Soloist or a problem puts a dot on it and the way out in its menu', () => {
 for (const b of [shown({...ready, state: 'expired'}), shown(ready, {soon: true})]) {
  assert.equal(b.dot, true);
  assert.deepEqual(acts(b), ['solToggle', 'solOpenDownload', 'solPick', 'solPairAgain', 'solRemove']);
 }
 for (const v of [{state: 'noWebSocket'}, {state: 'stopped', problem: 'ended'}, {state: 'stopped', problem: 'startFailed'}]) {
  const b = shown({...ready, ...v});
  assert.equal(b.dot, true);
  assert.ok(acts(b).includes('solRetry'));
 }
 const half = shown({program: true, problem: 'keyInvalid'});
 assert.deepEqual([half.dot, half.press, acts(half)], [true, 'menu', ['solSetup', 'solRemove']]);
});

test('every button of a service row has an icon', () => {
 for (const label of ['Cancel', 'Connect', 'Disconnect', 'Install', 'Installing...', 'Keep', 'Open link', 'Reinstall', 'Remove', 'Restart', 'Retry', 'Show window', 'Starting...', 'Turn on', 'Update']) {
  assert.ok(accountButton('x', label).icon, label);
 }
});
