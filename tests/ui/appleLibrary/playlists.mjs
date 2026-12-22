import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  env, browseAct, router, back, view, browses, lastId, ref, songRow, card, page, tok, el, connectApple,
  openLibrary, GEN, onBridge, store, AB
} from './fixture.mjs';

test('Library Apple Music playlists use plcard tiles with Play and More, open their detail and share the sidebar read', () => {
 connectApple();
 openLibrary('playlists', 'apple');
 const id = lastId('libraryPlaylists');
 page(id, 'libraryPlaylists', [
  card('playlist', 'p1', 'Road Trip', 'Curated by Sam', { ns: 'library', trackCount: 12 }),
  card('playlist', 'p2', 'Quiet Mix', null, { ns: 'library' })
 ]);
 let html = view();
 assert.deepEqual(browses(), [], 'Library reuses the read the sidebar already asked for, never a second one');
 assert.match(html, /<div class="plcards"><div class="card aplcard"><button class="plcard open" data-act="appleOpen" data-ai="a\d+" data-fk="i0:o" aria-label="Open Road Trip">/);
 assert.match(html, /data-act="appleOpen"[^>]*aria-label="Open Road Trip"[^>]*>.*<span class="t ellipsis db">Road Trip<\/span><span class="s ellipsis db">Curated by Sam<\/span>/);
 assert.match(html, /data-act="applePlay" data-ai="a\d+" data-fk="i0:p" aria-label="Play Road Trip"/, 'a separate Play control');
 assert.match(html, /data-act="appleMore" data-ai="a\d+" data-fk="i0:m" aria-haspopup="menu" aria-expanded="false" aria-label="More options for Road Trip"/, 'a More menu');
 assert.match(html, /aria-label="Open Quiet Mix"[^>]*>.*<span class="t ellipsis db">Quiet Mix<\/span><span class="s ellipsis db">Apple Music<\/span>/, 'no curator means Apple Music, never an invented name or count');
 assert.match(html, /<div class="meta">2 playlists loaded<\/div>/);
 // The sidebar lists the same playlists as rows; the Library grid above is unchanged by it.
 assert.doesNotMatch(env.el('#pllist').innerHTML, /plshortcut|Apple Music playlists/);
 // Opening a tile goes to its Apple playlist detail with the typed library reference.
 env.take();
 browseAct('appleOpen', el(tok('appleOpen', 'Open Road Trip')));
 assert.equal(router.route.name, 'appleList');
 assert.equal(router.route.view, 'playlistTracks');
 assert.deepEqual(router.route.ref, ref('playlist', 'p1', 'library'));
 assert.deepEqual(browses(), [{ view: 'playlistTracks', detail: ref('playlist', 'p1', 'library'), refresh: false }]);
});

test('a supplied Apple Music curator line becomes a genre chip, never a raw byline, while real bylines stay', () => {
 connectApple();
 openLibrary('playlists', 'apple');
 page(lastId('libraryPlaylists'), 'libraryPlaylists', [
  card('playlist', 'rocky', 'Rock: hits de 2025', 'Apple Music: rock', { ns: 'library', trackCount: 25 }),
  card('playlist', 'sunday', 'Sunday mix', 'Curated by Sam', { ns: 'library', trackCount: 8 })
 ]);
 let html = view();
 assert.match(html, /data-act="appleOpen"[^>]*aria-label="Open Rock: hits de 2025"[^>]*>.*<span class="t ellipsis db">Rock: hits de 2025<\/span><span class="s ellipsis db">Rock<\/span>/, 'the tile subtitle is the supplied genre label');
 assert.match(html, /data-act="appleOpen"[^>]*aria-label="Open Sunday mix"[^>]*>.*<span class="s ellipsis db">Curated by Sam<\/span>/);
 assert.doesNotMatch(html, /Apple Music: rock/);
 env.take();
 browseAct('appleOpen', el(tok('appleOpen', 'Open Rock: hits de 2025')));
 assert.equal(router.route.genre, 'Rock');
 html = view();
 assert.match(html, /<div class="kind">Playlist<\/div><h1>Rock: hits de 2025<\/h1><div class="chips"><span class="chip">Rock<\/span><span class="chip">Apple Music<\/span><\/div>/, 'loading header carries the genre chip beside the provider');
 assert.doesNotMatch(html, /class="madeby"|Apple Music: rock/);
 const pref = ref('playlist', 'rocky', 'library');
 page(lastId('playlistTracks'), 'playlistTracks', [songRow(1, { pos: 0, key: 'rk1' }), songRow(2, { pos: 1, key: 'rk2' })], { detail: pref });
 html = view();
 assert.match(html, /<h1>Rock: hits de 2025<\/h1><div class="chips"><span class="chip">2 songs shown<\/span><span class="chip">Rock<\/span><span class="chip">Apple Music<\/span><\/div>/);
 assert.doesNotMatch(html, /madeby|Apple Music: rock/);
 back();
 // A real curator byline is kept and no genre chip is invented.
 browseAct('appleOpen', el(tok('appleOpen', 'Open Sunday mix')));
 assert.equal(router.route.genre, undefined);
 html = view();
 assert.match(html, /<div class="kind">Playlist<\/div><h1>Sunday mix<\/h1><div class="madeby">Curated by Sam<\/div><div class="chips"><span class="chip">Apple Music<\/span><\/div>/);
 assert.doesNotMatch(html, /<span class="chip">Curated by Sam<\/span>/);
 back();
});

test('a matching private key restores a genre for a newly opened Apple library playlist', () => {
 connectApple();
 openLibrary('playlists', 'apple');
 page(lastId('libraryPlaylists'), 'libraryPlaylists', [
  card('playlist', 'old', 'Older host', null, {ns: 'library'}),
  card('playlist', 'new', 'New ref', null, {ns: 'library'})
 ]);
 const key = '01234567'.repeat(8);
 store.playlistGenres.set('apple:' + key, 'Samba');
 try {
  browseAct('appleOpen', el(tok('appleOpen', 'Open Older host')));
  const oldId = lastId('playlistTracks');
  onBridge({op: 'applePlaylistGenreKey', payload: {id: oldId, generation: GEN - 1, key}});
  page(oldId, 'playlistTracks', [], {detail: ref('playlist', 'old', 'library')});
  assert.doesNotMatch(view(), /data-act="playlistGenre"/);
  back();

  browseAct('appleOpen', el(tok('appleOpen', 'Open New ref')));
  const id = lastId('playlistTracks');
  onBridge({op: 'applePlaylistGenreKey', payload: {id, generation: GEN, key}});
  const track = {...songRow(1, {pos: 0}), genreNames: [' Samba ', null, 'Latin']};
  page(id, 'playlistTracks', [track], {detail: ref('playlist', 'new', 'library')});
  assert.match(view(), /data-act="playlistGenre"[^>]*>Samba<\/button>/);
  assert.deepEqual([...AB.cols.values()].find(entry => entry.reqId === null && entry.detail?.id === 'new').items[0].genreNames, ['Samba', 'Latin']);
 } finally {
  store.playlistGenres.delete('apple:' + key);
 }
});
