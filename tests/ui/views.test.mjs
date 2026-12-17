// What the page renders: host text is always escaped, and the Wave 5 copy and controls stay as shipped.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { installEnv, localId } from './env.mjs';

const env = installEnv();
const { onBridge } = await import('../../ui/js/host.js');
const { Lib, S, H, store, loadLibrary } = await import('../../ui/js/state.js');
const { DEMO } = await import('../../ui/js/demo.js');
const { viewHome } = await import('../../ui/js/views/home.js');
const { viewLibrary, viewLiked } = await import('../../ui/js/views/library.js');
const { viewAlbum } = await import('../../ui/js/views/album.js');
const { viewPlaylist } = await import('../../ui/js/views/playlist.js');
const { viewArtist } = await import('../../ui/js/views/artist.js');
const { viewSearch } = await import('../../ui/js/views/search.js');
const { renderNav, renderPlaylists } = await import('../../ui/js/views/sidebar.js');
const shared = await import('../../ui/js/views/shared.js');
const measureCols = () => shared.measureCols();
const cols = () => [shared.shelfCols, shared.circleCols];
const { renderNP } = await import('../../ui/js/player/nowplaying.js');
const { nowHtml } = await import('../../ui/js/player/bar.js');
const { sectionHtml } = await import('../../ui/js/views/settings.js');
const { toast } = await import('../../ui/js/ui/toast.js');

const BAD = '"><button data-act="rescan">x</button><img src=x onerror=alert(1)>';
const ESCAPED = '&quot;&gt;&lt;button data-act=&quot;rescan&quot;&gt;x&lt;/button&gt;&lt;img src=x onerror=alert(1)&gt;';
const assertEscaped = (html, where) => {
  assert.ok(!html.includes('<button data-act="rescan">'), where + ': raw markup from host text');
  assert.ok(!html.includes('<img src=x'), where + ': raw image from host text');
  assert.ok(html.includes(ESCAPED), where + ': the hostile text is shown, escaped');
};

test('the demo library offers Add to library; local music does not', () => {
  loadLibrary(DEMO);
  assert.match(viewAlbum('al.shoreline'), /data-act="libToggle"/);
  onBridge({ op: 'settings', payload: { mode: 'local', keepInTray: true, mediaKeys: true, volume: 50, muted: false, folders: [BAD], scan: { state: 'idle', songs: 2, skipped: {} } } });
  assert.doesNotMatch(viewAlbum('al.shoreline'), /libToggle/);
});

test('host text is escaped in every view, panel and dialog', () => {
  const id = n => localId(n);
  onBridge({ op: 'library', payload: {
    local: true,
    artists: [{ id: 'ar.bad', name: BAD, avatar: ['#111111', '#222222', '#333333'] }],
    albums: [{ id: 'al.bad', title: BAD, artistId: 'ar.bad', genre: BAD, released: '2020', added: '2026-01-01', cover: ['orb', '#111111', '#222222', '#333333'], songIds: [id(1), id(2)] }],
    songs: [1, 2].map(n => ({ id: id(n), title: BAD, artistId: 'ar.bad', albumId: 'al.bad', durationMs: 1000, identity: { local: id(n) } })),
    playlists: [{ id: 'pl.bad', title: BAD, cover: ['orb', '#111111', '#222222', '#333333'], songIds: [id(1)] }]
  } });
  assert.equal(Lib.songs.get(id(1)).title, BAD);
  store.likes.add(id(1));
  const track = n => ({ identity: { local: id(n) }, title: BAD, artist: BAD, album: BAD, durationMs: 1000 });
  onBridge({ op: 'snapshot', payload: { state: 'open', current: { entry: { id: 1, track: track(1) }, availability: { state: 'confirmed' } }, lane: [{ entry: { id: 2, track: track(2) }, availability: { state: 'queued' } }], picks: [], playing: false, position_ms: 0 } });
  assertEscaped(viewHome(), 'home');
  assertEscaped(viewLibrary(), 'library');
  assertEscaped(viewLiked(), 'liked songs');
  assertEscaped(viewAlbum('al.bad'), 'album');
  assertEscaped(viewPlaylist('pl.bad'), 'playlist');
  assertEscaped(viewArtist('ar.bad'), 'artist');
  assertEscaped(viewSearch(BAD), 'search');
  onBridge({ op: 'searchResults', payload: { queryId: 0, tracks: [track(2)] } });
  assertEscaped(viewSearch('x'), 'search results');
  renderPlaylists(); assertEscaped(env.el('#pllist').innerHTML, 'sidebar playlists');
  renderNP(); assertEscaped(env.el('#np').innerHTML, 'Now playing');
  assertEscaped(nowHtml(Lib.songs.get(S.cur.song)), 'player bar');
  assert.doesNotMatch(nowHtml(Lib.songs.get(S.cur.song)), /nowin|nowfix|class="now un"/, 'an available song keeps the shipped bar markup');
  assertEscaped(sectionHtml('library'), 'settings folders');
  toast(BAD); assertEscaped(env.el('#toast').innerHTML, 'toast');
  onBridge({ op: 'prompt', payload: { id: 9, source: { title: BAD }, total: 2, already_queued: 1, surviving_picks: 0 } });
  assertEscaped(env.el('#keep').innerHTML, 'keep queue prompt');
  onBridge({ op: 'notice', payload: { kind: { kind: 'removed', title: BAD } } });
  assertEscaped(env.el('#toast').innerHTML, 'notice');
});

test('an unavailable current song shows its reason with Skip and Retry', () => {
  const track = n => ({ identity: { local: localId(n) }, title: 'Song', durationMs: 1000 });
  onBridge({ op: 'snapshot', payload: { state: 'open', current: { entry: { id: 7, track: track(1) }, availability: { state: 'unavailable', reason: 'fileMissing' } }, lane: [{ entry: { id: 8, track: track(2) }, availability: { state: 'queued' } }], picks: [], can_next: true } });
  const bar = nowHtml(Lib.songs.get(S.cur.song));
  assert.match(bar, /<span class="warn">File not found<\/span>/);
  assert.match(bar, /<button class="mini" data-act="skipCur">Skip<\/button><button class="mini" data-act="retryU" data-key="7">Retry<\/button>/);
  // One inner row the bar can restack in narrow windows; the buttons stay together after the text.
  assert.match(bar, /^<div class="now un" id="barNow"><div class="nowin">.*<div class="ar ellipsis"><span class="warn">File not found<\/span><\/div><\/div><span class="nowfix"><button class="mini" data-act="skipCur">Skip<\/button><button class="mini" data-act="retryU" data-key="7">Retry<\/button><\/span><\/div><\/div>$/);
  renderNP();
  assert.match(env.el('#np').innerHTML, /<div class="npwarn"><span class="warn" role="status">File not found<\/span><button class="mini" data-act="skipCur">Skip/);
  onBridge({ op: 'snapshot', payload: { state: 'open', current: { entry: { id: 7, track: track(1) }, availability: { state: 'unavailable', reason: 'decodeFailed' } }, lane: [], picks: [], can_next: false } });
  assert.match(nowHtml(Lib.songs.get(S.cur.song)), /data-act="skipCur" disabled>Skip/, 'Skip waits for a next song');
});

test('settings say what Banana really does', () => {
  const note = 'Saved for later. Banana doesn\'t use these settings yet.';
  assert.ok(sectionHtml('playback').includes(note));
  assert.ok(sectionHtml('audio').includes(note));
  const lib = sectionHtml('library');
  assert.match(lib, /Use Rescan now to find new files\. Coming in a later update\.<\/div><\/div><button class="switch" role="switch" data-set="watchFolders" aria-checked="false"[^>]* disabled data-locked="true">/);
  assert.match(lib, /Uses the cover inside the file before cover\.jpg\. Always on for now\. Choosing comes in a later update\.<\/div><\/div><button class="switch" role="switch" data-set="preferEmbedded" aria-checked="true"[^>]* disabled data-locked="true">/);
  const sys = sectionHtml('system');
  assert.match(sys, /data-set="keepInTray" aria-checked="true"/, 'the host owns keep in tray');
  assert.match(sys, /data-set="openAtStartup" aria-checked="false"[^>]* disabled data-locked="true"/);
  assert.equal(H.settings.mode, 'local');
});

// R2 content views (HANDOFF stills 01-09).
test('an album ends with its release date, song count and length', () => {
  loadLibrary(DEMO);
  const html = viewAlbum('al.shoreline');
  // Shoreline: released 2019-04-12, 7 songs, 1,533 s.
  assert.match(html, /<\/table><div class="albfoot">12 April 2019 · 7 songs, 26 min<\/div>$/);
});

test('the Liked songs nav icon is drawn at the smaller HANDOFF size', () => {
  renderNav();
  const nav = env.el('#nav').innerHTML;
  assert.equal((nav.match(/class="ic-sm"/g) || []).length, 1);
  assert.match(nav, /<svg class="ic-sm"[^>]*>[^]*?<\/svg><span>Liked songs<\/span>/);
});

test('shelves keep the HANDOFF row of 6 cards and 7 artists when the panel is off', () => {
  const view = env.el('#view');
  view.clientWidth = 1340; measureCols();
  assert.deepEqual(cols(), [6, 7]);
  // Panel off at 1920: the main area could fit 8 cards, but a 6-song shelf would leave two empty.
  view.clientWidth = 1680; measureCols();
  assert.deepEqual(cols(), [6, 7]);
  // Narrow windows still drop columns (this stub keeps the 40px page padding).
  view.clientWidth = 826; measureCols();
  assert.deepEqual(cols(), [3, 4]);
});
