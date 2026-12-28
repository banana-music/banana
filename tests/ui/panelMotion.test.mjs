// The Now playing panel slide: when it moves, when it switches at once, and how it ends. All data here is synthetic.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { installEnv } from './env.mjs';

const env = installEnv();
const { setPanelShown, PANEL_OPEN_MS, PANEL_CLOSE_MS } = await import('../../ui/js/panelMotion.js');
const { NP_NARROW } = await import('../../ui/js/player/nowplaying.js');

// #app with real classes and listeners, and #np with an inert flag.
const appClasses = new Set();
const listeners = [];
const app = env.el('#app');
app.classList = {
 toggle(c, on) { const v = on === undefined ? !appClasses.has(c) : !!on; if (v) appClasses.add(c); else appClasses.delete(c); return v; },
 contains: c => appClasses.has(c), add: c => { appClasses.add(c); }, remove: c => { appClasses.delete(c); }
};
app.addEventListener = (type, f) => { if (type === 'transitionend') listeners.push(f); };
const np = env.el('#np');
np.inert = false;
const end = (propertyName = 'grid-template-columns', target = app) => { for (const f of listeners) f({ target, propertyName }); };
const has = (...names) => names.every(n => appClasses.has(n));

test('the first call, at start, switches at once', () => {
 setPanelShown(false);
 assert.ok(has('no-np', 'np-gone'));
 assert.ok(!has('np-moving'));
 assert.equal(np.inert, true);
});

test('opening moves, and the panel takes part again from the first frame', () => {
 setPanelShown(true);
 assert.ok(has('np-moving'));
 assert.ok(!has('no-np') && !has('np-gone'));
 assert.equal(np.inert, false);
 end('right');
 assert.ok(has('np-moving'), 'another transition does not end it');
 end('grid-template-columns', {});
 assert.ok(has('np-moving'), 'a child\'s transition does not end it');
 end();
 assert.ok(!has('np-moving') && !has('np-gone'));
});

test('closing is inert at once, and display:none comes at the end', () => {
 setPanelShown(false);
 assert.equal(np.inert, true);
 assert.ok(has('np-moving', 'no-np'));
 assert.ok(!has('np-gone'));
 end();
 assert.ok(has('no-np', 'np-gone') && !has('np-moving'));
});

test('a press in the middle turns it around and ends where the last press asked', () => {
 setPanelShown(true);
 setPanelShown(false);
 setPanelShown(true);
 assert.ok(has('np-moving') && !has('no-np'));
 end();
 assert.ok(!has('np-moving') && !has('no-np') && !has('np-gone'));
 assert.equal(np.inert, false);
});

test('reduced motion and the narrow window switch at once', () => {
 env.classes.add('reduce-motion');
 setPanelShown(false);
 assert.ok(has('no-np', 'np-gone') && !has('np-moving'));
 env.classes.delete('reduce-motion');
 env.os.set(NP_NARROW, true);
 setPanelShown(true);
 assert.ok(!has('np-moving') && !has('no-np'));
 env.os.set(NP_NARROW, false);
});

test('focus goes to the arrow when its place closes or is covered, and stays otherwise', () => {
 const arrow = env.el('#npBtn'), was = arrow.focus;
 let focused = 0;
 arrow.focus = () => { focused++; };
 // An element that sits only in the given place, by any of the selectors the module may ask for.
 const inPlace = place => ({ closest: sel => sel.split(',').some(s => s.trim() === place) ? {} : null });
 const move = (place, on, narrow) => {
  env.os.set(NP_NARROW, narrow); document.activeElement = null; setPanelShown(!on);
  focused = 0; document.activeElement = inPlace(place); setPanelShown(on);
  return focused;
 };
 try {
  assert.equal(move('#np', false, false), 1, 'the panel closes in a wide window');
  assert.equal(move('#np', false, true), 1, 'the panel closes in a narrow window');
  assert.equal(move('#topbar .gear', true, true), 1, 'the open panel covers Settings in a narrow window');
  assert.equal(move('#topbar .gear', true, false), 0, 'a wide window covers nothing');
  assert.equal(move('#view', false, false), 0);
  assert.equal(move('#view', true, true), 0);
 } finally { arrow.focus = was; document.activeElement = null; env.os.set(NP_NARROW, false); setPanelShown(true); end(); }
});

test('the CSS times match the module', () => {
 const css = readFileSync(new URL('../../ui/styles/layout.css', import.meta.url), 'utf8');
 assert.match(css, new RegExp(`\\.app\\.np-moving\\{transition:grid-template-columns ${PANEL_OPEN_MS}ms cubic-bezier\\(\\.2,\\.8,\\.2,1\\)\\}`));
 assert.match(css, new RegExp(`\\.app\\.np-moving\\.no-np\\{transition-duration:${PANEL_CLOSE_MS}ms\\}`));
 assert.match(css, /\.app\.np-moving \.np\{width:var\(--np\);min-width:var\(--np\);justify-self:start\}/);
});

test('on the search page the panel does not play its entrance again once the slide brought it in', () => {
 const done = [];
 np.getAnimations = () => [{ animationName: 'findPanel', finish() { done.push('findPanel'); } }, { animationName: 'other', finish() { done.push('other'); } }];
 setPanelShown(false);
 end();
 assert.deepEqual(done, [], 'closing leaves animations alone');
 setPanelShown(true);
 assert.deepEqual(done, [], 'not before the slide ends');
 end();
 assert.deepEqual(done, ['findPanel']);
 delete np.getAnimations;
});
