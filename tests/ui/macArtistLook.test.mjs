// Apple Music's art on the Spotify and SoundCloud artist pages of a Mac. It works there as on Windows (artistLook.test.mjs):
// nothing is asked before the listener says yes, and it needs neither an Apple Music account nor the player for Apple Music, so
// it is there in a Mac app that has said nothing about Apple Music. The host data here is made up.
import test, { beforeEach } from 'node:test';
import assert from 'node:assert/strict';
import { installEnv, onMac } from './env.mjs';

const env = installEnv();
globalThis.innerWidth = 1000; globalThis.innerHeight = 800;
const { LIB, SET, hasOp, onBridge } = await import('../../ui/js/host.js');
LIB.got = true; SET.got = true;
const { onAddons, providerArtistState, resetAddons } = await import('../../ui/js/addons.js');
const { AP } = await import('../../ui/js/apple.js');
const { AM, syncArtistMotion } = await import('../../ui/js/appleArtistMotion.js');
const { LK, headerLook, lookQuestion, setArtistLook } = await import('../../ui/js/artistLook.js');
const { STATES } = await import('../../ui/js/logic/appleWire.js');
const { applyMotion } = await import('../../ui/js/motion.js');
const { setRoute } = await import('../../ui/js/router.js');
const { H, store } = await import('../../ui/js/state.js');
const { APPLE_ART } = await import('../../ui/js/views/integrations.js');
const { viewSpotifyArtist } = await import('../../ui/js/views/spotify.js');

const BAND = '0OdUWJ0sBjDrqHygGUXeCF', REF = 'spotify:artist:' + BAND, LINK = 'https://soundcloud.com/someone';
const art = (n, type = 'jpg') => '/art/' + String(n).padStart(32, '0') + '.' + type;
const VIDEO = '/media/' + '7'.repeat(32) + '.mp4';
const SPOTIFY = { id: 'spotify-librespot', name: 'Spotify (unofficial)', version: '1.0.0', kind: 'provider', source: 'spotify', official: true, capabilities: ['search', 'browse', 'account'], state: 'on', account: { state: 'signedIn', display: 'someone' } };
const song = (id, title, durationMs) => ({ identity: { addon: { source: 'spotify', id: 'spotify:track:' + id } }, title, artist: 'Band', album: 'First', durationMs });
const ASKED = { source: 'spotify', artist: REF, name: 'Band', songs: [{ title: 'One', durationMs: 200000 }, { title: 'Two', durationMs: 210000 }] };

let id = 1000, asked = [];
for (const op of ['providerArtist', 'artistLook', 'artistLookMotion', 'setSetting']) window.banana[op] = payload => { asked.push([op, payload]); return ++id; };
const calls = op => asked.filter(call => call[0] === op).map(call => call[1]);
const settings = look => onBridge({ op: 'settings', payload: { mode: 'local', keepInTray: true, mediaKeys: true, volume: 50, muted: false, folders: [], scan: { state: 'idle', songs: 0, skipped: {} }, ...(look === undefined ? {} : { appleArtistLook: look }) } });
/** Opens the Spotify page of the artist, gives it Spotify's answer and returns what it shows. */
function open(look) {
  settings(look);
  onAddons({ addons: [SPOTIFY] });
  setRoute({ name: 'spotifyArtist', id: BAND });
  viewSpotifyArtist(BAND);
  onBridge({ op: 'providerArtist', payload: { source: 'spotify', query_id: id, failed: false, artist: { id: REF, name: 'Band', permalink: 'https://open.spotify.com/artist/' + BAND },
    tracks: [song('2TpxZ7JUBn3uw46aR7qd6V', 'One', 200000), song('3TpxZ7JUBn3uw46aR7qd6V', 'Two', 210000)], credits: [[], []], collections: [] } });
  return viewSpotifyArtist(BAND);
}
const answer = payload => onBridge({ op: 'artistLook', payload: { request: [...LK.looks.values()].at(-1).request, ...payload } });
const mode = () => { const head = headerLook('spotify', REF, providerArtistState('spotify', REF)); return [head.mode, head.from].filter(Boolean).join(' '); };
/** The page's header with a place for the video, and the video elements made for it. */
function stage() {
  const videos = [], slot = { appendChild() {} }, realCreate = document.createElement;
  document.createElement = tag => {
    if (tag !== 'video') return realCreate(tag);
    const video = { log: [], play() { this.log.push('play'); }, pause() { this.log.push('pause'); }, load() {}, remove() { this.log.push('remove'); }, removeAttribute(name) { this.log.push('unset ' + name); } };
    videos.push(video);
    return video;
  };
  return {
    videos,
    sync: () => syncArtistMotion({ querySelector: s => s === '.arthead' ? { clientWidth: 1200, querySelector: inner => inner === '.motionslot' ? slot : null } : null }),
    end() { document.createElement = realCreate; }
  };
}
function reset() {
  setRoute({ name: 'home' });
  syncArtistMotion({});
  LK.looks.clear(); LK.visit = null;
  resetAddons();
  H.settings = null;
  AP.status = null;
  asked = [];
}
beforeEach(reset);

test('on a Mac nothing is asked of Apple before the listener says yes, and only the first page asks them', () => onMac(() => {
  for (const look of [undefined, null, false]) {
    const html = open(look);
    assert.match(html, /<h1>Band<\/h1>/);
    assert.deepEqual([calls('artistLook'), calls('artistLookMotion')], [[], []], String(look));
    assert.equal(lookQuestion(), look === null, String(look));
    assert.equal(html.includes('class="lookask"'), look === null, String(look));
    reset();
  }
}));

test('the question on a Mac page is answered with Yes or No, and Yes asks about the artist on screen', () => onMac(() => {
  const html = open(null);
  assert.ok(html.includes('<p>' + APPLE_ART.question + '</p>'));
  assert.match(html, /data-act="artistLookYes"[^>]*>Yes<\/button><button [^>]*data-act="artistLookNo"[^>]*>No</);
  setArtistLook(false);
  setArtistLook(true);
  assert.deepEqual(calls('setSetting'), [{ key: 'appleArtistLook', value: false }, { key: 'appleArtistLook', value: true }]);
  assert.deepEqual(calls('artistLook'), [], 'the app has not taken the answer yet');
  settings(true);
  const after = viewSpotifyArtist(BAND);
  assert.deepEqual(calls('artistLook'), [ASKED]);
  assert.doesNotMatch(after, /lookask/);
}));

test('a Mac shows artist art without the player for Apple Music, and whatever the account says', () => onMac(() => {
  for (const state of [null, ...STATES]) {
    if (state) onBridge({ op: 'appleStatus', payload: { state } });
    assert.equal(hasOp('appleSearch'), state !== null, 'without a status there is no player');
    open(true);
    assert.deepEqual(calls('artistLook'), [ASKED], String(state));
    answer({ banner: art(1), logo: art(2, 'png') });
    assert.equal(mode(), 'banner apple', String(state));
    assert.deepEqual(asked.filter(([op]) => op.startsWith('apple')), [], String(state));
    reset();
  }
}));

test('a SoundCloud artist gets the same header on a Mac', () => onMac(() => {
  settings(true);
  setRoute({ name: 'scArtist', id: LINK });
  const entry = { artist: { name: 'Someone', verified: true }, tracks: [{ title: 'One', durationMs: 180000 }, { title: 'Two', durationMs: 190000 }], collections: [], art: [] };
  assert.equal(headerLook('soundcloud', LINK, entry).mode, 'hold');
  assert.deepEqual(calls('artistLook'), [{ source: 'soundcloud', artist: LINK, name: 'Someone', songs: entry.tracks, verified: true }]);
  answer({ banner: art(1) });
  assert.deepEqual([headerLook('soundcloud', LINK, entry).mode, headerLook('soundcloud', LINK, entry).banner], ['banner', art(1)]);
}));

test('a Mac draws the page that Windows draws, before and after the answer', () => {
  const pages = () => {
    const shown = [null, false].map(look => { const html = open(look); reset(); return html; });
    shown.push(open(true));
    answer({ banner: art(1), logo: art(2, 'png') });
    shown.push(viewSpotifyArtist(BAND));
    reset();
    return shown;
  };
  const windows = pages();
  assert.match(windows[3], /class="arthead wide"[^]*class="heromedia"[^]*class="wordmark"/);
  assert.deepEqual(onMac(pages), windows);
});

test('the video on a Mac page: its still picture first, then one silent looping video, let go on leaving', () => onMac(() => {
  const { videos, sync, end } = stage();
  try {
    open(true);
    answer({ motion: true });
    sync();
    assert.deepEqual(calls('artistLookMotion'), [{ request: [...LK.looks.values()].at(-1).request, wide: false, still: false }]);
    onBridge({ op: 'artistLookMotion', payload: { request: AM.request, still: art(4) } });
    sync();
    assert.equal(mode(), 'motion apple');
    assert.equal(videos.length, 0, 'no video before the clip is there');
    onBridge({ op: 'artistLookMotion', payload: { request: AM.request, still: art(4), video: VIDEO } });
    assert.match(viewSpotifyArtist(BAND), new RegExp('class="arthead wide motion"[^]*<img alt="" src="' + art(4) + '"><div class="motionslot">'));
    sync(); sync();
    assert.equal(videos.length, 1);
    assert.deepEqual([videos[0].src, videos[0].muted, videos[0].loop, videos[0].playsInline], [VIDEO, true, true, true]);
    assert.equal(videos[0].log.at(-1), 'play');
    setRoute({ name: 'home' });
    sync();
    assert.deepEqual(calls('artistLookMotion').at(-1), { wide: false, still: false });
    assert.equal(videos[0].log.at(-1), 'remove');
  } finally { end(); }
}));

test('with Reduce animations, in Banana or in macOS, a Mac asks for the still picture alone and makes no video', () => onMac(() => {
  const { videos, sync, end } = stage();
  const ways = [on => { store.settings.reduceMotion = on; applyMotion(); }, on => { env.os.set('(prefers-reduced-motion: reduce)', on); applyMotion(); }];
  try {
    for (const reduce of ways) {
      reduce(true);
      try {
        open(true);
        answer({ motion: true });
        sync();
        assert.deepEqual(calls('artistLookMotion').map(({ wide, still }) => ({ wide, still })), [{ wide: false, still: true }]);
        // Even a clip that comes anyway is not played.
        onBridge({ op: 'artistLookMotion', payload: { request: AM.request, still: art(4), video: VIDEO } });
        sync();
        assert.equal(mode(), 'motion apple');
        assert.ok(viewSpotifyArtist(BAND).includes('src="' + art(4) + '"'));
        assert.equal(videos.length, 0);
      } finally { reduce(false); }
      reset();
    }
  } finally { end(); }
}));

test('Reduce animations turned on while the video plays on a Mac lets the video go and leaves the still picture', () => onMac(() => {
  const { videos, sync, end } = stage();
  try {
    open(true);
    answer({ motion: true });
    sync();
    onBridge({ op: 'artistLookMotion', payload: { request: AM.request, still: art(4), video: VIDEO } });
    sync();
    assert.equal(videos[0].log.at(-1), 'play');
    store.settings.reduceMotion = true;
    applyMotion();
    // At once, before the page is drawn again: it stops, and its clip and its place on the page are gone.
    assert.deepEqual(videos[0].log.slice(-3), ['pause', 'unset src', 'remove']);
    assert.equal(AM.player, null);
    sync();
    assert.equal(videos.length, 1, 'no other video is made');
    assert.equal(mode(), 'motion apple');
    assert.ok(viewSpotifyArtist(BAND).includes('src="' + art(4) + '"'));
  } finally { store.settings.reduceMotion = false; applyMotion(); end(); }
}));

test('turning it off on a Mac forgets what Apple answered, so turning it on asks again', () => onMac(() => {
  open(true);
  answer({ banner: art(1), logo: art(2, 'png') });
  assert.equal(mode(), 'banner apple');
  assert.equal(LK.looks.size, 1);
  settings(false);
  assert.equal(LK.looks.size, 0);
  asked = [];
  settings(true);
  viewSpotifyArtist(BAND);
  assert.deepEqual(calls('artistLook'), [ASKED]);
  assert.notEqual(mode(), 'banner apple', 'nothing of the old answer shows');
}));

test('turning it off on a Mac takes Apple\'s art away, lets the video go and asks nothing more', () => onMac(() => {
  const { videos, sync, end } = stage();
  try {
    open(true);
    answer({ motion: true, logo: art(2, 'png') });
    const { request } = [...LK.looks.values()].at(-1);
    sync();
    onBridge({ op: 'artistLookMotion', payload: { request: AM.request, still: art(4), video: VIDEO } });
    sync();
    assert.equal(mode(), 'motion apple');
    asked = [];
    settings(false);
    sync();
    assert.deepEqual(asked, [['artistLookMotion', { wide: false, still: false }]]);
    assert.equal(videos[0].log.at(-1), 'remove');
    onBridge({ op: 'artistLook', payload: { request, banner: art(1) } });
    assert.equal(mode(), 'plain');
    assert.doesNotMatch(viewSpotifyArtist(BAND), /wordmark|heromedia|lookask/);
    // The next visit asks nothing either.
    setRoute({ name: 'home' }); setRoute({ name: 'spotifyArtist', id: BAND });
    viewSpotifyArtist(BAND);
    assert.deepEqual(calls('artistLook'), []);
  } finally { end(); }
}));
