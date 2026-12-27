// The Apple status at start-up. What the desktop sent before the page's first request is gone, and settings that it sends on
// its own carry no Apple status, so the page has to notice that the status is missing.
import test from 'node:test';
import assert from 'node:assert/strict';
import {installEnv} from './env.mjs';

const env = installEnv({retried: true});
const {PULL_GAP_MS, onBridge} = await import('../../ui/js/host.js');
const {appleConnected} = await import('../../ui/js/apple.js');

const settings = () => onBridge({op: 'settings', payload: {mode: 'local', keepInTray: true, mediaKeys: true, volume: 50, muted: false, folders: [], scan: {state: 'idle', songs: 0, skipped: {}}}});
const asked = () => env.take().filter(([op]) => op === 'requestSettings').length;

test('first settings without an Apple status are asked for once more, and only once', t => {
 t.mock.timers.enable({apis: ['setTimeout']});
 env.take();
 settings();
 assert.equal(asked(), 0, 'the answer to the page\'s own request brings the status right behind the settings');
 t.mock.timers.tick(PULL_GAP_MS);
 assert.equal(asked(), 1);
 settings();
 onBridge({op: 'appleStatus', payload: {state: 'connected'}});
 assert.equal(appleConnected(), true);
 settings();
 t.mock.timers.tick(PULL_GAP_MS * 4);
 assert.equal(asked(), 0);
});
