// The Up next scrollbar thumb shows while the pointer is over the list, focus is inside it, or a pointer is held
// down in it (dragging the thumb). scrollbars.js sets .scroll-on for those three states because Chromium does not
// repaint the scrollbar thumb when only :hover or :focus-within changes; player.css draws it from the class.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { initScrollbars } from '../../ui/js/ui/scrollbars.js';

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
const UI = join(ROOT, 'ui');

function makeDoc() {
  const listeners = new Map();
  return {
    activeElement: null,
    defaultView: null,
    addEventListener(type, fn) {
      if (!listeners.has(type)) listeners.set(type, []);
      listeners.get(type).push(fn);
    },
    fire(type, event) { for (const fn of listeners.get(type) || []) fn(event); }
  };
}
function makeList(selector = '.uplist') {
  const classes = new Set();
  const list = {
    kids: [],
    classes,
    classList: { toggle(name, on) { if (on) classes.add(name); else classes.delete(name); } },
    contains(node) { return node === list || list.kids.includes(node); },
    closest(sel) { return sel === selector ? list : null; }
  };
  return list;
}
const childOf = list => ({ closest: sel => sel === '.uplist' ? list : null });
const outside = { closest: () => null };

test('the list shows its scrollbar while hovered and hides it again when the pointer leaves', () => {
  const doc = makeDoc(), list = makeList(), row = childOf(list);
  initScrollbars(doc);
  doc.fire('pointerover', { target: row });
  assert.ok(list.classes.has('scroll-on'));
  // Moving between rows inside the list keeps it shown.
  doc.fire('pointerout', { target: row, relatedTarget: childOf(list) });
  doc.fire('pointerover', { target: childOf(list) });
  assert.ok(list.classes.has('scroll-on'));
  // Crossing into the scrollbar itself is still the same list.
  doc.fire('pointerout', { target: childOf(list), relatedTarget: list });
  assert.ok(list.classes.has('scroll-on'));
  doc.fire('pointerout', { target: list, relatedTarget: outside });
  assert.equal(list.classes.has('scroll-on'), false);
});

test('keyboard focus inside the list shows the scrollbar until focus leaves it', async () => {
  const doc = makeDoc(), list = makeList(), button = childOf(list);
  list.kids.push(button);
  initScrollbars(doc);
  doc.activeElement = button;
  doc.fire('focusin', { target: button });
  assert.ok(list.classes.has('scroll-on'));
  // Focusout fires before the new focus lands: the list stays on while activeElement is still inside.
  doc.fire('focusout', { target: button });
  await Promise.resolve();
  assert.ok(list.classes.has('scroll-on'));
  doc.activeElement = outside;
  doc.fire('focusout', { target: button });
  await Promise.resolve();
  assert.equal(list.classes.has('scroll-on'), false);
});

test('a held pointer keeps the scrollbar visible while the thumb is dragged outside the list', () => {
  const doc = makeDoc(), list = makeList();
  initScrollbars(doc);
  doc.fire('pointerover', { target: childOf(list) });
  doc.fire('pointerdown', { target: list });
  doc.fire('pointerout', { target: list, relatedTarget: outside });
  assert.ok(list.classes.has('scroll-on'), 'still visible while the button is held down');
  doc.fire('pointerup', { target: list });
  assert.equal(list.classes.has('scroll-on'), false, 'hidden again once the drag ends outside the list');
});

test('moving between the panel and the full-screen queue shows only the hovered list', () => {
  const doc = makeDoc(), np = makeList(), fs = makeList();
  initScrollbars(doc);
  doc.fire('pointerover', { target: childOf(np) });
  doc.fire('pointerover', { target: childOf(fs) });
  assert.equal(np.classes.has('scroll-on'), false);
  assert.ok(fs.classes.has('scroll-on'));
  doc.fire('pointerout', { target: childOf(fs), relatedTarget: outside });
  assert.equal(fs.classes.has('scroll-on'), false);
});

test('the genre picker uses the shared scrollbar hover behavior', () => {
  const doc = makeDoc(), list = makeList('.plgenreoptions');
  initScrollbars(doc);
  assert.equal(list.classes.has('scroll-on'), false);
  doc.fire('pointerover', { target: list });
  assert.ok(list.classes.has('scroll-on'));
  doc.fire('pointerout', { target: list, relatedTarget: outside });
  assert.equal(list.classes.has('scroll-on'), false);
});

test('the page preloads the scrollbar script and starts it beside the other page wiring', () => {
  const html = readFileSync(join(UI, 'index.html'), 'utf8');
  const main = readFileSync(join(UI, 'js/main.js'), 'utf8');
  assert.match(html, /<link rel="modulepreload" href="\/js\/ui\/scrollbars\.js">/);
  assert.match(main, /import \{initScrollbars\} from '\.\/ui\/scrollbars\.js';/);
  assert.match(main, /initHover\(\);\ninitScrollbars\(\);/);
});

test('the player column of Full screen gets the same thin bar, shown while the pointer is over it', () => {
  const doc = makeDoc();
  initScrollbars(doc);
  const column = makeList('.fs-main');
  doc.fire('pointerover', { target: column });
  assert.ok(column.classes.has('scroll-on'));
  doc.fire('pointerout', { target: column, relatedTarget: outside });
  assert.ok(!column.classes.has('scroll-on'));
  const css = readFileSync(join(UI, 'styles', 'nowplaying-views.css'), 'utf8');
  assert.match(css, /\.fs-main::-webkit-scrollbar\{width:4px\}/);
  assert.match(css, /\.fs-main::-webkit-scrollbar-button\{display:none\}/, 'no arrows');
  assert.match(css, /\.fs-main::-webkit-scrollbar-thumb\{background:transparent;border-radius:4px\}/, 'hidden until wanted');
  assert.match(css, /\.fs-main\.scroll-on::-webkit-scrollbar-thumb/);
});
