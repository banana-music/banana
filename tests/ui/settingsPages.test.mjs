// Settings > System: the version row through an update, and Clear cache while its scan runs.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { installEnv } from './env.mjs';

const env = installEnv();
const { onBridge } = await import('../../ui/js/host.js');
const { clearArtCache } = await import('../../ui/js/artCache.js');
const { updateAction } = await import('../../ui/js/updates.js');
const { sectionHtml } = await import('../../ui/js/views/settings.js');

const settings = extra => onBridge({ op: 'settings', payload: { mode: 'local', keepInTray: true, mediaKeys: true, autoUpdate: true, volume: 50, muted: false, folders: [], scan: { state: 'idle', songs: 0, skipped: {} }, locked: [], ...extra } });
const scan = state => settings({ scan: { state, songs: 0, skipped: {} } });
const rowOf = k => new RegExp('<div class="krow[^"]*">(?:(?!<div class="krow)[^])*id="lbl-' + k + '"[^]*?(?=<div class="krow|</section>)').exec(sectionHtml('system'))[0];
const version = () => rowOf('version');
const update = payload => { onBridge({ op: 'updateStatus', payload }); return version(); };
const acts = html => [...html.matchAll(/data-act="(\w+)"[^>]*? aria-label="([^"]+)"/g)].map(m => [m[1], m[2]]);
const CHECK = ['checkForUpdate', 'Check now'];

test('up to date is a mark; a newer Banana gets a second line and Update before Check now', () => {
 settings();
 let html = update({ state: 'current' });
 assert.match(html, /class="kmark" aria-label="Banana is up to date\."/);
 assert.doesNotMatch(html, /class="ksm"/);
 assert.deepEqual(acts(html), [CHECK]);
 html = update({ state: 'available', version: '9.9.9' });
 assert.match(html, /<span class="ksm" role="status">Banana 9\.9\.9 is out\.<\/span>/);
 assert.doesNotMatch(html, /up to date/);
 assert.deepEqual(acts(html), [['installUpdate', 'Update'], CHECK]);
 assert.equal((html.match(/class="kdot"/g) || []).length, 1, 'the dot is on Update');
});

test('the second line follows the update, and a failed one offers the release page instead', () => {
 let html = update({ state: 'downloading', version: '9.9.9', percent: 42 });
 assert.match(html, /<span class="ksm">Downloading Banana 9\.9\.9… 42%</);
 assert.deepEqual(acts(html), [['installUpdate', 'Downloading 42%'], CHECK]);
 env.take();
 assert.equal(updateAction('installUpdate'), true);
 assert.deepEqual(env.take(), [], 'a second press asks nothing');
 html = update({ state: 'installing', version: '9.9.9' });
 assert.match(html, /Installing Banana 9\.9\.9\. Banana starts again by itself\./);
 html = update({ state: 'updateFailed', version: '9.9.9', reason: 'disk' });
 assert.match(html, /role="status">Couldn&#39;t update\. Not enough room on the disk\.</);
 assert.deepEqual(acts(html), [['openReleasePage', 'Open release page'], CHECK]);
 for (const state of ['current', 'available', 'downloading', 'installing', 'updateFailed', 'checking']) assert.ok(acts(update({ state, version: '9.9.9' })).length <= 2, state);
});

test('Check now turns while it asks, then says what came of it for a moment', t => {
 t.mock.timers.enable({ apis: ['setTimeout'] });
 const dialog = env.el('#settings'), find = dialog.querySelector;
 dialog.open = true; dialog.querySelector = () => ({ scrollTop: 0 });
 try {
  let html = update({ state: 'checking' });
  assert.match(html, /class="kib working" data-act="checkForUpdate" aria-label="Checking" data-tip aria-disabled="true"/);
  env.take();
  updateAction('checkForUpdate');
  assert.deepEqual(env.take(), []);
  html = update({ state: 'current' });
  assert.deepEqual(acts(html), [['checkForUpdate', 'Up to date']]);
  t.mock.timers.tick(1600);
  assert.deepEqual(acts(version()), [CHECK]);
 } finally { dialog.open = false; dialog.querySelector = find; }
});

test('Clear cache turns while its scan runs and then shows Done; another scan only locks it', t => {
 t.mock.timers.enable({ apis: ['setTimeout'] });
 const cache = () => rowOf('cache');
 scan('scanning');
 assert.match(cache(), /aria-label="Clear cache" data-tip disabled/);
 scan('idle');
 env.take();
 assert.equal(clearArtCache(), true, 'one press is enough');
 assert.deepEqual(env.take(), [['clearArtCache', undefined]]);
 scan('scanning');
 assert.match(cache(), /class="kib working"[^>]*aria-disabled="true"/);
 assert.equal(clearArtCache(), false);
 scan('idle');
 assert.match(cache(), /aria-label="Done"/);
 t.mock.timers.tick(1600);
 assert.match(cache(), /aria-label="Clear cache"/);
});
