// Artist and album names open their page where one exists, and stay plain text where none does. All host data is synthetic.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { installEnv, localId, localLibrary } from './env.mjs';

installEnv();
globalThis.innerWidth = 1600; globalThis.innerHeight = 1000;
const { onBridge } = await import('../../ui/js/host.js');
const { Lib } = await import('../../ui/js/state.js');
const { songCard, trackTable } = await import('../../ui/js/views/shared.js');
const { viewArtist } = await import('../../ui/js/views/artist.js');
const { headHtml: miniHead } = await import('../../ui/js/player/mini.js');
const { scOwnerHtml } = await import('../../ui/js/ui/links.js');
const { songInfoHtml } = await import('../../ui/js/songInfo.js');

const artistButton = '<button class="textlink" data-act="go" data-route="artist" data-id="ar.one">Artist One</button>';
const load = () => { onBridge({ op: 'library', payload: localLibrary([{ id: 'al.names', size: 2, title: 'Names Album' }]) }); return localId(1); };

test('song cards, the mini player and Song info open a library artist from its name', () => {
 const id = load();
 assert.ok(songCard(id).includes('<span class="s">' + artistButton + '</span>'));
 assert.ok(miniHead(Lib.songs.get(id)).includes('<div class="mini-by ellipsis">' + artistButton + '</div>'));
 const info = songInfoHtml(id);
 assert.ok(info.includes('<dt>Artists</dt><dd>' + artistButton + '</dd>'));
 assert.ok(info.includes('<dt>Album</dt><dd><button class="textlink" data-act="go" data-route="album" data-id="al.names">Names Album</button></dd>'));
});

test('a guest line under an album row opens the album artist', () => {
 const id = load();
 Lib.songs.get(id).performer = 'Artist One feat. Guest';
 const html = trackTable([id], { key: 'album:al.names', ids: [id] }, { covers: false, album: false });
 assert.ok(html.includes('<div class="ar ellipsis">' + artistButton + ' feat. Guest</div>'));
});

test('an artist page song row holds its album link beside the Play button, not inside it', () => {
 load();
 const html = viewArtist('ar.one');
 assert.match(html, /<div class="bigrow linked" data-song="[^"]+"><button class="bighit" data-act="playTop"[^>]*><\/button>/);
 assert.match(html, /<span class="ar ellipsis db"><button class="textlink" data-act="go" data-route="album" data-id="al\.names">Names Album<\/button> · 2020<\/span>/);
});

test('without the SoundCloud add-on, or without a set address, an owner stays plain text', () => {
 assert.equal(scOwnerHtml('Forss', 'https://soundcloud.com/forss/sets/soulhack'), 'Forss');
 assert.equal(scOwnerHtml('Forss', ''), 'Forss');
});
