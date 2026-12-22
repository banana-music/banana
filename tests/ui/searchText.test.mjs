import {test} from 'node:test';
import assert from 'node:assert/strict';
import {TEXT_CACHE_MAX, plain, plainWords} from '../../ui/js/logic/searchText.js';

test('search text drops case, accents and punctuation, the same on the first and every later call', () => {
 for (let i = 0; i < 2; i++) {
  assert.equal(plain('  Café-Señorita (Zoë)! '), 'cafe senorita zoe');
  assert.deepEqual(plainWords('  Café-Señorita (Zoë)! '), ['cafe', 'senorita', 'zoe']);
 }
 assert.equal(plain(null), 'null');
 assert.ok(Object.isFrozen(plainWords('one two')));
});

test('search text stays right after the kept texts are dropped to save memory', () => {
 for (let i = 0; i <= TEXT_CACHE_MAX; i++) plain('Song ' + i);
 assert.equal(plain('Été 1'), 'ete 1');
 assert.equal(plain('Song 0'), 'song 0');
});
