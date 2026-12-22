import test from 'node:test';
import assert from 'node:assert/strict';
import {countTagMatches, tagMatches} from '../../ui/js/logic/searchDiscovery.js';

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
