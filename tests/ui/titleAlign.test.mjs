// The big titles are measured again only when something that can move them changes.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { movesTitles } from '../../ui/js/ui/titleAlign.js';

const node = (isTitle, holdsOne) => ({ nodeType: 1, matches: () => isTitle, querySelector: () => (holdsOne ? {} : null), closest: () => (isTitle ? {} : null) });
const change = (target, added = [], removed = []) => ({ target, addedNodes: added, removedNodes: removed });

test('rows added to a long list measure no title', () => {
  // Measuring lays out the whole page, and it ran for every batch of rows while a long list was scrolled.
  assert.equal(movesTitles(change(node(false, false), [node(false, false), { nodeType: 3 }])), false);
});

test('a new page, a typed name and a line that leaves measure the titles again', () => {
  assert.equal(movesTitles(change(node(false, false), [node(false, true)])), true);
  assert.equal(movesTitles(change({ nodeType: 3, parentElement: node(true, false) })), true);
  assert.equal(movesTitles(change(node(false, false), [], [node(true, false)])), true);
});
