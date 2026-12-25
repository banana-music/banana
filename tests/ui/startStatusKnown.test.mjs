// The other start of startStatus.test.mjs, in a page of its own: the status came with the settings, so nothing is asked again.
import test from 'node:test';
import assert from 'node:assert/strict';
import {installEnv} from './env.mjs';

const env = installEnv({retried: true});
const {PULL_GAP_MS, onBridge} = await import('../../ui/js/host.js');

test('settings that bring the Apple status and the answer about a newer Banana are not asked for again', t => {
 t.mock.timers.enable({apis: ['setTimeout']});
 env.take();
 onBridge({op: 'settings', payload: {mode: 'local', keepInTray: true, mediaKeys: true, volume: 50, muted: false, folders: [], scan: {state: 'idle', songs: 0, skipped: {}}}});
 onBridge({op: 'appleStatus', payload: {state: 'starting'}});
 onBridge({op: 'updateStatus', payload: {state: 'checking', dismissed: false}});
 t.mock.timers.tick(PULL_GAP_MS * 4);
 assert.equal(env.take().filter(([op]) => op === 'requestSettings').length, 0);
});
