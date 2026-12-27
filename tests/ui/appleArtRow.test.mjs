// The Apple Music artist art switch on Settings > Integrations: there only when the host has the feature, off until the
// listener says yes, and the host's to change. All data here is made up.
import test from 'node:test';
import assert from 'node:assert/strict';
import {installEnv} from './env.mjs';

const env = installEnv();
const {onBridge} = await import('../../ui/js/host.js');
const {sectionHtml, settingControl} = await import('../../ui/js/views/settings.js');
const {APPLE_ART} = await import('../../ui/js/views/integrations.js');

const settings = extra => onBridge({op: 'settings', payload: {mode: 'local', keepInTray: true, mediaKeys: true, volume: 50, muted: false,
 folders: [], scan: {state: 'idle', songs: 0, skipped: {}}, locked: [], ...extra}});
const row = () => (/<div class="krow"><span class="ktile applemusic">[\s\S]*?<\/button><\/div><\/div>/.exec(sectionHtml('integrations')) || [''])[0];
const press = () => settingControl({dataset: {set: 'appleArtistLook'}, disabled: false, getAttribute: () => 'switch', setAttribute() {}});

test('a host without the feature shows no row', () => {
 settings({});
 assert.equal(row(), '');
 settings({appleArtistLook: 'yes'});
 assert.equal(row(), '', 'only null, true or false count');
});

test('not asked yet reads off; a press says yes to the host, which answers', () => {
 settings({appleArtistLook: null});
 assert.match(row(), />Apple Music artist art<\/span><button type="button" class="kmark" aria-label="Asks Apple about the Spotify and SoundCloud artists you open\."/);
 assert.match(row(), /role="switch" data-set="appleArtistLook" aria-checked="false" aria-label="Show artist art from Apple Music" aria-describedby="dsc-appleArtistLook"/);
 env.take();
 press();
 assert.deepEqual(env.take().filter(([op]) => op === 'setSetting'), [['setSetting', {key: 'appleArtistLook', value: true}]]);
 // The page shows the host's word, not its own guess.
 assert.match(row(), /aria-checked="false"/);
 settings({appleArtistLook: true});
 assert.match(row(), /aria-checked="true"/);
 press();
 assert.deepEqual(env.take().filter(([op]) => op === 'setSetting'), [['setSetting', {key: 'appleArtistLook', value: false}]]);
});

test('the question is one sentence that names Apple and the artists you open', () => {
 assert.equal(APPLE_ART.question.split(/[.?!]\s/).length, 1);
 assert.match(APPLE_ART.question, /Apple Music.*artists you open\?$/);
 assert.deepEqual([APPLE_ART.yes, APPLE_ART.no], ['Yes', 'No']);
});
