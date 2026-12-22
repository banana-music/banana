// Track artists on local songs: guest credits stay the album artist, compilation performers stand alone. Made-up names.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { installEnv } from './env.mjs';

installEnv();
const { loadLibrary, song } = await import('../../ui/js/state.js');
const { guestCredit } = await import('../../ui/js/logic/artistCredits.js');
const { localMix } = await import('../../ui/js/logic/mix.js');
const { artistLinkHtml } = await import('../../ui/js/ui/links.js');
const { artistPage } = await import('../../ui/js/views/search.js');
const { search } = await import('../../ui/js/logic/searchRanking.js');

const local = (id, artistId, performer) => ({ id, title: 'Song ' + id, artistId, performer, albumId: 'al', durationMs: 1000, identity: { local: id } });

test('a guest credit is the album artist plus others, not just a shared start', () => {
  for (const line of ['Mira Vale feat. Ono', 'mira vale & Ono', 'Mira Vale, Ono', 'Mira Vale (with Ono)', 'Mira Vale x Ono']) assert.ok(guestCredit(line, 'Mira Vale'), line);
  for (const line of ['Mira Valentine', 'Mira Vale Band', 'Ono feat. Mira Vale', '']) assert.ok(!guestCredit(line, 'Mira Vale'), line);
});

test('radio counts a compilation performer, guest songs and own albums as one artist', () => {
  const artists = new Map([['a', { name: 'Mira Vale' }], ['va', { name: 'Various Artists' }], ['b', { name: 'Ono' }]]);
  const songs = [local('seed', 'a'), local('guest', 'a', 'Mira Vale feat. Ono'), local('comp', 'va', 'mira vale'), local('compguest', 'va', 'Mira Vale ft. Ono'),
    local('other', 'va', 'Kade'), local('b1', 'b')];
  const mira = ['guest', 'comp', 'compguest'];
  const out = localMix('seed', { songs, albums: [], artists, rng: () => 0.5 });
  assert.deepEqual(new Set(out.slice(1, 4)), new Set(mira));
  assert.equal(localMix('seed', { songs, albums: [], artists, perArtist: 2, rng: () => 0.5 }).filter(id => mira.includes(id)).length, 1);
});

test('a guest song keeps its artist link and artist page; a compilation performer has neither', () => {
  loadLibrary({ artists: [{ id: 'a', name: 'Mira Vale' }, { id: 'va', name: 'Various Artists' }], albums: [], playlists: [],
    songs: [local('g', 'a', 'Mira Vale feat. Ono'), local('c', 'va', 'Kade')] });
  assert.equal(artistLinkHtml(song('g')), '<button class="textlink" data-act="go" data-route="artist" data-id="a">Mira Vale</button> feat. Ono');
  assert.deepEqual(artistPage('local', song('g')), { name: 'Mira Vale', route: 'artist', id: 'a', parts: [{ text: 'Mira Vale', id: 'a' }, { text: ' feat. Ono', id: null }] });
  assert.equal(artistLinkHtml(song('c')), 'Kade');
  assert.equal(artistPage('local', song('c')), null);
});

test('a song is still found by its album artist', () => {
  const songs = [{ id: 'c', title: 'Dawn', artist: 'Kade', albumArtist: 'Various Artists', album: 'Sampler', src: 'local', pop: 0, len: 10 }];
  const catalog = { songs, artists: [], albums: [], playlists: [] };
  for (const q of ['various artists', 'artist:"Various Artists"', 'kade']) assert.equal(search(catalog, q, 'all').songs.length, 1, q);
  const plain = { songs: [{ id: 'd', title: 'Dawn', artist: 'Kade', album: 'Sampler', src: 'local', pop: 0, len: 10 }], artists: [], albums: [], playlists: [] };
  for (const q of ['fine', 'define']) assert.equal(search(plain, q, 'all').songs.length, 0, q);
});
