import test from 'node:test';
import assert from 'node:assert/strict';
import {countTagMatches, tagMatches} from '../../ui/js/logic/searchDiscovery.js';
import {offersPill, pillValues} from '../../ui/js/logic/searchPills.js';

// The pills count all values in one walk over the items. Each count must still be what filtering by that value would leave.
test('pill counts equal what filtering by each value keeps', () => {
 const names = ['Zoë', 'zoe angel', 'Angel', 'Ang', 'A', 'Blue Hour', 'Hour Blue Blue', 'AC/DC', 'Rock', 'Rockabilly', 'Électro Pop', '東京', '!!!', '', '  Blue   Hour '];
 let seed = 1; const pick = list => list[(seed = (seed * 48271) % 2147483647) % list.length];
 const kinds = ['song', 'album'];
 const items = Array.from({length: 400}, () => ({kind: pick(kinds), artist: pick(names), genre: pick(names),
  genres: pick([undefined, [], [pick(names)], [pick(names), pick(names)]]), year: pick(['', 99, 1999, '2001', 2001, 2001.5, 3000, null])}));
 for (const [field, values] of [['artist', names], ['genre', names], ['year', ['99', '1999', '2001', '3000', '2024']]]) {
  assert.deepEqual(countTagMatches(field, values, items),
   values.map(value => items.filter(it => tagMatches(it.kind, it, {field, value})).length), field);
 }
});

// A closed pill only needs to know that there are two values. It must show exactly when its menu would have two.
test('a pill is offered when its menu would list at least two values', () => {
 const of = (field, ...values) => values.map(v => ({kind: 'song', artist: '', genre: '', year: '', [field]: v}));
 for (const [field, ...values] of [['artist'], ['artist', 'Zo\u00eb'], ['artist', 'Zo\u00eb', 'ZOE', ' zoe '], ['artist', 'Zo\u00eb', '!!!', ''], ['artist', 'Zo\u00eb', 'Zo\u00eb Angel'],
  ['genre', 'Rock', 'rock'], ['genre', 'Rock', 'Rockabilly'], ['year', 2001, '2001'], ['year', 2001, 99, 3000, 0, 2001.5, null, 'x'], ['year', 2001, '2002']]) {
  const items = of(field, ...values);
  assert.equal(offersPill(field, items), pillValues(field, items).length >= 2, field + ': ' + values.join(', '));
 }
 assert.equal(offersPill('genre', [{kind: 'album', genre: '', genres: ['Rock', 'Pop']}]), true);
 assert.deepEqual([['year', 2001, 99, 3000], ['year', 2001, 2002]].map(([field, ...values]) => offersPill(field, of(field, ...values))), [false, true]);
});
