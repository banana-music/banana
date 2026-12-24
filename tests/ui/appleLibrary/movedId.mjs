import { test } from 'node:test';
import assert from 'node:assert/strict';
import { env, onBridge, view, renderView, songRow, page, lastId, tableOf, connectApple, openLibrary } from './fixture.mjs';

const { S, curSong, isCurrentSong, inPlayer } = await import('../../../ui/js/state.js');
const { nowHtml } = await import('../../../ui/js/player/bar.js');

// ---------- a song Apple moved to another id while it played ----------

/* The host's snapshot with the current entry `catalog`, and the id it was queued with when Apple moved it since. */
const playing = (catalog, movedFrom) => onBridge({ op: 'snapshot', payload: {
 state: 'open', rev: 1, picks: [], lane: [], playing: true, positionMs: 0, shuffle: false, repeat: 'off', canNext: false, hasHistory: false,
 current: { entry: { id: 901, track: { identity: { catalog }, title: 'Song 1', artist: 'Artist 1', album: 'Album 1', durationMs: 200000 } }, availability: { state: 'confirmed' }, ...(movedFrom ? { movedFrom } : {}) }
} });
const rowsOf = () => [...tableOf(view()).matchAll(/<tr [^>]*>.*?<\/tr>/g)].map(m => m[0]);
const likeKey = html => (/data-act="like" data-id="[^"]+" data-like-key="([^"]+)" aria-pressed="(\w+)"/.exec(html) || []).slice(1).join(' ');

test('a library row Apple moved to a new id still shows as playing, and its heart is the play bar heart', () => {
 connectApple();
 openLibrary('songs', 'apple');
 page(lastId('librarySongs'), 'librarySongs', [songRow(1, { pos: 0, key: 'm1' }), songRow(2, { pos: 1, key: 'm2' })]);
 env.take();
 playing('c1new', { catalog: 'c1' });
 const row = /data-song="([^"]+)"/.exec(rowsOf()[0])[1];
 assert.ok(isCurrentSong(row), 'the row song counts as the current song');
 assert.ok(inPlayer(row));
 assert.equal(S.cur.was, row);
 renderView({ keepFocus: true });
 let rows = rowsOf();
 assert.match(rows[0], /^<tr [^>]*class="playing"/, 'the row listed under the old id has the playing mark');
 assert.doesNotMatch(rows[1], /class="playing"/, 'the other row does not');
 assert.equal(likeKey(rows[0]), 'apple:c1 false');
 assert.equal(likeKey(nowHtml(curSong())), likeKey(rows[0]), 'the play bar heart is the heart of the row');
 assert.deepEqual(env.take().filter(c => /^apple/i.test(c[0])), [], 'no Apple request for the old id');

 // The opposite cases: a snapshot without the old id, and one naming an id the page never listed.
 playing('c1new');
 assert.equal(S.cur.was, null);
 assert.equal(isCurrentSong(row), false);
 renderView({ keepFocus: true });
 rows = rowsOf();
 assert.doesNotMatch(rows[0], /class="playing"/, 'without the old id no row plays');
 assert.notEqual(likeKey(nowHtml(curSong())), 'apple:c1 false', 'the play bar heart is the new song again');
 playing('c1new', { catalog: 'never-listed' });
 assert.equal(S.cur.was, null, 'an old id the page does not know is ignored');
 playing('c1new', 'c1');
 assert.equal(S.cur.was, null, 'a movedFrom that is not an identity is ignored');
});
