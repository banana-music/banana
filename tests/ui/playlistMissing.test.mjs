// A playlist whose songs left the library (their folder was removed): what its page says, keeps and restores.
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {installEnv} from './env.mjs';

const env = installEnv();
const {H, Lib, store, loadLibrary} = await import('../../ui/js/state.js');
const {viewPlaylist} = await import('../../ui/js/views/playlist.js');
const {ctxs} = await import('../../ui/js/views/shared.js');
const {onBridge} = await import('../../ui/js/host.js');
const {setRoute} = await import('../../ui/js/router.js');

const id = n => 'l.' + String(n).repeat(32);
const [A, B, C] = [id(1), id(2), id(3)];
const song = (songId, title) => ({id: songId, title, artistName: 'Test artist', durationMs: 60000, identity: {local: songId}});
const library = (...songs) => ({local: true, artists: [], albums: [], songs, playlists: []});
const all = () => library(song(A, 'First'), song(B, 'Second'), song(C, 'Third'));

function page(data, ids = [A, B, C]) {
 store.playlists = [{id: 'local.pl.test', title: 'Road', source: 'banana', songIds: ids.slice()}];
 loadLibrary(data);
 return viewPlaylist('local.pl.test');
}
const rows = html => [...html.matchAll(/<tr [^>]*data-song="([^"]+)"[^]*?<span class="num">(\d+)<\/span>[^]*?<\/tr>/g)];

test('a playlist with some songs gone lists the rest, numbered in order, and says how many are not shown', () => {
 const html = page(library(song(C, 'Third')));
 assert.match(html, /<span class="chip">3 songs<\/span>/);
 assert.doesNotMatch(html, /<span class="chip">1 min<\/span>/);
 assert.match(html, /<div class="plmissing"><p>2 songs aren&#39;t shown because their files aren&#39;t in your music folders\.<\/p>/);
 assert.match(html, /data-act="librarySettings"[^>]*>Add music folders<\/button>/);
 assert.deepEqual(rows(html).map(m => [m[1], m[2]]), [[C, '1']]);
 assert.deepEqual(ctxs.get('playlist:local.pl.test').ids, [C]);
 // Removing the row takes out the third saved song, not the first.
 assert.match(html, /data-act="removeFromPlaylist"[^>]*data-index="2"/);
 assert.deepEqual(store.playlists[0].songIds, [A, B, C]);
});

test('one missing song is named in the singular', () => {
 assert.match(page(library(song(A, 'First'), song(B, 'Second'))), /<p>1 song isn&#39;t shown because its file isn&#39;t in your music folders\.<\/p>/);
});

test('a playlist with every song gone explains itself instead of showing an empty table', () => {
 const html = page(library());
 assert.match(html, /<div class="empty"><p>These 3 songs aren&#39;t shown because their files aren&#39;t in your music folders\.<\/p>/);
 assert.doesNotMatch(html, /<table|class="listtools"|This playlist is empty/);
 assert.match(html, /data-act="playCtx"[^>]*disabled/);
 assert.match(page(library(), [A]), /<p>This song isn&#39;t shown because its file isn&#39;t in your music folders\.<\/p>/);
 assert.deepEqual(store.playlists[0].songIds, [A]);
});

test('songs show again in their places once their folder is back', () => {
 page(library());
 loadLibrary(all());
 const html = viewPlaylist('local.pl.test');
 assert.deepEqual(rows(html).map(m => m[1]), [A, B, C]);
 assert.match(html, /<span class="chip">3 songs<\/span><span class="chip">3 min<\/span>/);
 assert.doesNotMatch(html, /music folders/);
});

test('nothing is called missing while the library loads or is scanned, or for songs that are not files', () => {
 assert.doesNotMatch(page({...library(), loading: true}), /music folders|No songs to show|<table/);
 H.settings = {mode: 'local', scan: {state: 'scanning', found: 0}};
 try {
  assert.doesNotMatch(page(library()), /music folders|No songs to show|<table|This playlist is empty/);
  // The length isn't known while a song is absent; the songs that are there are listed.
  const some = page(library(song(A, 'First')));
  assert.equal(rows(some).length, 1);
  assert.doesNotMatch(some, /music folders|1 min/);
 } finally { H.settings = null; }
 assert.doesNotMatch(page(library(), ['c001']), /music folders/);
});

test('the note comes when a scan ends, also one that changed nothing', () => {
 const settings = scan => onBridge({op: 'settings', payload: {mode: 'local', keepInTray: true, mediaKeys: true, volume: 50, muted: false, folders: [], libraryRev: 4, scan}});
 settings({state: 'scanning', found: 0});
 page(library(song(A, 'First')));
 setRoute({name: 'playlist', id: 'local.pl.test'});
 env.el('#view').innerHTML = viewPlaylist('local.pl.test');
 assert.doesNotMatch(env.el('#view').innerHTML, /music folders/);
 settings({state: 'idle', songs: 1, skipped: {}});
 assert.match(env.el('#view').innerHTML, /2 songs aren&#39;t shown/);
 H.settings = null;
});

test('an empty playlist still says it is empty', () => {
 const html = page(all(), []);
 assert.match(html, /This playlist is empty/);
 assert.doesNotMatch(html, /music folders/);
});
