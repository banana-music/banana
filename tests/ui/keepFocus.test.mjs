import test from 'node:test';
import assert from 'node:assert/strict';
import { installEnv } from './env.mjs';

installEnv();
const { keepFocus } = await import('../../ui/js/ui/focus.js');

const button = (attrs, extra = {}) => ({ tagName: 'BUTTON', focused: 0, getAttribute: n => attrs[n] ?? null, focus() { this.focused += 1; document.activeElement = this; }, ...extra });
// A surface whose redraw swaps in new buttons; querySelector matches the selectors the test lists.
function surface(before) {
  const root = { found: {}, contains: el => el === before, querySelector: s => root.found[s] || null };
  document.activeElement = before;
  return root;
}
const redraw = () => { document.activeElement.isConnected = false; document.activeElement = document.body; };

test('a redrawn control gets focus back', () => {
  const root = surface(button({ 'data-act': 'go', 'data-route': 'home' }));
  const next = root.found['button[data-act="go"][data-route="home"]'] = button({});
  keepFocus(root, redraw);
  assert.equal(next.focused, 1);
});

test('a control renamed by the next song is found by what it does, and a gone one falls back', () => {
  const root = surface(button({ 'data-act': 'like', 'data-id': 'one' }));
  const heart = root.found['button[data-act="like"]'] = button({});
  keepFocus(root, redraw, '#playBtn');
  assert.equal(heart.focused, 1);

  const gone = surface(button({ 'data-act': 'skipCur' }));
  const play = gone.found['#playBtn'] = button({});
  keepFocus(gone, redraw, '#playBtn');
  assert.equal(play.focused, 1);
});

test('focus outside the surface is left alone', () => {
  const root = surface(button({ 'data-act': 'go' }));
  const elsewhere = document.activeElement = button({});
  const next = root.found['button[data-act="go"]'] = button({});
  keepFocus(root, () => {});
  assert.equal(next.focused, 0);
  assert.equal(document.activeElement, elsewhere);
});
