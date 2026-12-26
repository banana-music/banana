// A guest's Add to queue in a Mash: the names as the host takes them, and what the message says. All songs here are made up.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { installEnv } from './env.mjs';

installEnv();
let hear = null;
window.addEventListener = (type, f) => { if (type === 'banana-mash-added') hear = f; };
const { A } = await import('../../ui/js/host.js');
const { mashAddText, mashSong, mashText } = await import('../../ui/js/host/commands.js');
const { Lib } = await import('../../ui/js/state.js');
const chars = t => Array.from(t).length;
const put = (id, song) => { Lib.songs.set(id, { id, artistName: 'Band', albumName: '', ...song }); return id; };

test('a long name is cut to what the host takes, between two letters', () => {
  assert.equal(mashText('Tone'), 'Tone');
  assert.equal(mashText(undefined), '');
  assert.equal(chars(mashText('x'.repeat(200))), 200, 'exactly the limit stays whole');
  assert.equal(chars(mashText('x'.repeat(201))), 200);
  assert.equal(mashText('\u4e2d'.repeat(500)), '\u4e2d'.repeat(200), 'the limit counts characters, not bytes');
  // One astral character is two units in a JavaScript text: never half of it.
  assert.equal(mashText('\u{1F34C}'.repeat(300)), '\u{1F34C}'.repeat(200));
  // A family is seven characters and one letter: it stays whole or goes whole.
  const family = '\u{1F468}\u200D\u{1F469}\u200D\u{1F467}\u200D\u{1F466}';
  assert.equal(mashText('x'.repeat(197) + family + 'y'), 'x'.repeat(197));
  assert.equal(mashText('x'.repeat(193) + family + 'y'), 'x'.repeat(193) + family);
  // An accent of its own stays with its letter.
  assert.equal(mashText('x'.repeat(199) + 'e\u0301'), 'x'.repeat(199));
  // One endless letter is still cut, so there is a name left.
  assert.equal(chars(mashText('e' + '\u0301'.repeat(400))), 200);
});

test('characters the host refuses never leave', () => {
  assert.equal(mashText(' To\u0000ne\n '), 'Tone');
  assert.equal(mashText('To\ud83dne'), 'Tone', 'half of a pair is no character');
  assert.ok(JSON.stringify(mashText('a\ud83d')).length === 3);
});

test('a song with long names goes out with its id untouched, inside one message', () => {
  const id = 'spotify:track:4cOdK2wGLETKBW3PvgPWqT';
  put('long', { title: '\u{1F34C}'.repeat(400), artistName: '"'.repeat(400), albumName: '\\'.repeat(400), durationMs: 200000, identity: { spotify: id } });
  const s = mashSong('long');
  assert.deepEqual([chars(s.title), chars(s.artist)], [200, 200]);
  assert.ok(s.album === undefined || chars(s.album) === 200);
  assert.deepEqual(s.service, { source: 'spotify', id });
  const frame = JSON.stringify({ v: 1, id: 0x7fffffff, sender: 'ui', op: 'listenTogether', payload: { do: 'add', song: { ...s, album: '\\'.repeat(200) }, left: 999999 } });
  assert.ok(Buffer.byteLength(frame) <= 4096, 'MAX_FRAME in wire.rs: ' + Buffer.byteLength(frame));
});

test('a song from this PC says to its own Banana which one it is, and one that nobody can share has neither id', () => {
  const local = 'l.' + 'a'.repeat(32);
  assert.equal(mashSong(put('pc', { title: 'Tone', identity: { local } })).local, local);
  assert.equal('local' in mashSong(put('up', { title: 'Upload', identity: { library: 'i.abc' } })), false);
  assert.equal(mashSong(put('none', { title: '\u0000 ' })), null);
  const odd = mashSong(put('odd', { title: 'Odd', identity: { spotify: 'spotify:local:Band::Odd:200' } }));
  assert.equal('service' in odd || 'local' in odd, false, 'a file in a Spotify playlist');
  assert.equal(mashSong(put('day', { title: 'Day', durationMs: 25 * 3600 * 1000 })).durationMs, undefined, 'a length past a day is left out');
});

test('the message says how many songs went in', () => {
  const say = (of, taken, why) => mashAddText({ of, taken, why });
  assert.equal(say(1, 1), "Added to the host's queue");
  assert.equal(say(5, 5), "Added 5 songs to the host's queue");
  assert.equal(say(14, 10, 'tooMany'), 'Added 10 of 14 songs. Try the rest in a minute');
  assert.equal(say(3, 2, 'notFound'), "Added 2 of 3 songs. The host can't play the rest");
  assert.equal(say(3, 1, 'hostOnly'), 'Added 1 of 3 songs. Only the host adds songs now');
  assert.equal(say(14, 8), 'Added 8 of 14 songs', 'two reasons: none is named for all');
  assert.equal(say(1, 0, 'tooMany'), 'You added a lot of songs. Try again in a minute');
  assert.equal(say(4, 0, 'tooMany'), 'You added a lot of songs. Try again in a minute');
  assert.equal(say(1, 0, 'notFound'), "The host can't play this song");
  assert.equal(say(4, 0, 'notFound'), "The host can't play these songs");
  assert.equal(say(1, 0, 'untitled'), "This song has no title of its own, so it isn't shared");
  assert.equal(say(3, 0, 'untitled'), "These songs have no title of their own, so they aren't shared");
  assert.equal(say(3, 2, 'untitled'), 'Added 2 of 3 songs. The rest have no title of their own');
  assert.equal(say(1, 0, 'unshared'), "This song can't be shared");
  assert.equal(say(2, 0, 'unshared'), "These songs can't be shared");
  assert.equal(say(2, 1, 'unshared'), "Added 1 of 2 songs. The rest can't be shared");
  assert.equal(say(4, 0, 'hostOnly'), 'Only the host adds songs now');
  assert.equal(say(4, 0), "The host didn't take these songs");
  // The pop-up's answer reaches it; anything else is let go.
  assert.equal(typeof hear, 'function');
  for (const detail of [null, {}, { of: 0, taken: 0 }, { n: 1, ok: true }]) hear({ detail });
  hear({ detail: { n: 1, of: 2, taken: 2 } });
});

test('a build without the Mash keeps its own Add to queue', () => {
  assert.equal(window.__bananaMash, undefined);
  put('own', { title: 'Own' });
  assert.doesNotThrow(() => A.addToQueue(['own']));
});
