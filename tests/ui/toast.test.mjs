import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { installEnv } from './env.mjs';

const env = installEnv();
const observers = [];
globalThis.MutationObserver = class { constructor(run) { this.run = run; observers.push(this); } observe() {} };
const { toast, watchDialogs } = await import('../../ui/js/ui/toast.js');

const box = () => ({ appendChild(child) { child.parentNode = this; }, contains: () => false });
const page = document.body = box();
const settings = box();
let open = [];
document.querySelectorAll = s => s === 'dialog[open]' ? open : s === 'dialog' ? [settings] : [];
watchDialogs();
const node = env.el('#toast');
const changed = () => observers[0].run();

test('a message moves into the dialog on top, and back to the page with its Undo when the dialog closes', () => {
  let undone = 0;
  toast('Removed', () => { undone += 1; });
  assert.equal(node.parentNode, page);
  open = [settings]; changed();
  assert.equal(node.parentNode, settings);
  open = []; changed();
  assert.equal(node.parentNode, page);
  assert.match(node.innerHTML, /data-act="toastUndo"/);
  node._undo();
  assert.equal(undone, 1);
});

test('a message raised while a dialog is open shows inside it', () => {
  open = [settings];
  toast("Couldn't save settings.");
  assert.equal(node.parentNode, settings);
});

// macOS 15 can have a web view without anchor(). It takes a declaration that also has var() in it for a good one, drops its value
// only when it draws, and the toast ends up below the window.
test('a web view without anchor() never sees the rules that place the toast and the update card with it', () => {
  const styles = new URL('../../ui/styles/', import.meta.url);
  let guarded = 0;
  for (const file of readdirSync(styles).filter(name => name.endsWith('.css'))) {
    const css = readFileSync(new URL(file, styles), 'utf8').replace(/\/\*[^]*?\*\//g, ''), around = [];
    for (const [, text, brace] of css.matchAll(/([^{}]*)([{}])/g)) {
      if (brace === '{') { around.push(text.trim()); continue; }
      const rule = around.join(' '); around.pop();
      // The mini player has a place for it without anchor() too, below.
      if (!/\banchor\(/.test(text) || rule.startsWith('html.mini-mode ')) continue;
      assert.match(rule, /^@supports \(bottom:anchor\(top\)\) /, file + ': ' + rule);
      guarded += 1;
    }
  }
  assert.equal(guarded, 3, 'the toast on the card, both on the selection bar, and the toast there in a narrow window');
  // What is left there: the places every web view knows.
  assert.match(readFileSync(new URL('artist.css', styles), 'utf8'), /\n\.toast\{position:fixed;[^}]*;bottom:calc\(var\(--bar\) \+ 20px\);/);
  const mini = readFileSync(new URL('nowplaying-views.css', styles), 'utf8');
  assert.match(mini, /\n@supports \(font:-apple-system-body\)\{@supports not \(bottom:anchor\(top\)\)\{html\.mini-mode #toast\{top:calc\(50% - 7px\);left:14px;right:14px;height:26px\}\}\}/);
  const selection = readFileSync(new URL('selection.css', styles), 'utf8');
  for (const above of ['toast', 'updnote']) assert.ok(selection.includes('\n.app:has(>.selbar:not([hidden])) ~ .' + above + '{bottom:calc(var(--bar) + 78px)}'), above);
});
