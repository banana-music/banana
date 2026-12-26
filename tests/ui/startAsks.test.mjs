// What the page asks the desktop for at its start. The desktop keeps the answers until the page has loaded.
import test from 'node:test';
import assert from 'node:assert/strict';
import {installEnv} from './env.mjs';

const env = installEnv({retried: true});
const asked = () => env.take().map(([op]) => op).filter(op => op === 'requestLibrary' || op === 'requestSettings');

test('the library and the settings are asked for at once, and again only when the loaded page has no answer', async t => {
 t.mock.timers.enable({apis: ['setTimeout', 'setInterval']});
 let load = null;
 window.addEventListener = (type, f) => { if (type === 'load') load = f; };
 const query = document.querySelector;
 document.querySelector = selector => selector === '.side' ? null : query(selector);
 Object.assign(globalThis, {ResizeObserver: class { observe() {} }, addEventListener() {}, innerWidth: 1280, innerHeight: 900});
 await import('../../ui/js/main.js');
 const {LIB, SET} = await import('../../ui/js/host.js');
 // The gap between two requests counts real time.
 const longAgo = () => { LIB.at = SET.at = -Infinity; };
 assert.deepEqual(asked(), ['requestLibrary', 'requestSettings']);

 longAgo();
 t.mock.timers.tick(5000);
 assert.deepEqual(asked(), [], 'the answers still wait for the load');
 load();
 t.mock.timers.tick(500);
 assert.deepEqual(asked(), ['requestLibrary', 'requestSettings']);
 SET.got = true; longAgo();
 t.mock.timers.tick(1000);
 assert.deepEqual(asked(), ['requestLibrary'], 'only what is missing');
});
