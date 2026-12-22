import test from 'node:test';
import assert from 'node:assert/strict';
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
