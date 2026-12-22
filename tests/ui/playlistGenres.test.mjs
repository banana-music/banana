import test from 'node:test';
import assert from 'node:assert/strict';
import {cleanPlaylistGenres, filterPlaylistGenres, playlistGenreOptions} from '../../ui/js/logic/playlistGenres.js';

test('playlist genres count each song once and keep more common song genres first', () => {
 const options = playlistGenreOptions([['Samba'], ['Électronique', 'electronique'], ['electronique', 'Music'], null], ['MUSIC', 'Sâmba', 'Celtic']);
 const suggested = filterPlaylistGenres(options, '');
 assert.deepEqual(suggested.slice(0, 3), ['Électronique', 'Samba', 'Pop']);
 assert.equal(suggested.includes('Celtic'), false);
 assert.deepEqual(filterPlaylistGenres(options, 'samBa'), ['Samba']);
 assert.deepEqual(filterPlaylistGenres(options, 'electr'), ['Électronique', 'Electronic']);
 assert.deepEqual(filterPlaylistGenres(options, 'celtic'), ['Celtic']);
 assert.deepEqual(filterPlaylistGenres(options, 'bluegrass'), ['Bluegrass']);
 assert.deepEqual(filterPlaylistGenres(options, 'music'), []);
});

test('editing a saved genre can find it even when the loaded songs and feed have changed', () => {
 const options = playlistGenreOptions([], [], 'Celtic');
 assert.ok(filterPlaylistGenres(options, '').includes('Celtic'));
 assert.ok(filterPlaylistGenres(options, 'cel').includes('Celtic'));
});

test('saved genres are indexed by playlist identity and discard invalid records', () => {
 const records = [['local:one', ' Rock '], ['local:two', 'Samba'], ['local:one', ' Alternative '], ['name', 'Funk'], ['local:unknown', 'Music'], ['local:missing', 3]];
 assert.deepEqual([...cleanPlaylistGenres(JSON.parse(JSON.stringify(records)))], [['local:two', 'Samba'], ['local:one', 'Alternative']]);
});

test('only opaque Apple keys survive and the newest 512 labels are kept', () => {
 const opaque = 'apple:' + 'abc12345'.repeat(8);
 const records = Array.from({length: 512}, (_, index) => ['local:' + index, 'Rock']);
 records.push(['apple:p.raw', 'Jazz'], [opaque, 'Samba']);
 const result = cleanPlaylistGenres(records);
 assert.equal(result.has('apple:p.raw'), false);
 assert.equal(result.has('local:0'), false);
 assert.equal(result.get(opaque), 'Samba');
});
