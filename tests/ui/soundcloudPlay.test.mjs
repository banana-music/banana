// SoundCloud songs play now, play next or go to the end of the queue through the host's link path, the shared song
// menu offers those plus Open on SoundCloud, Apple Music and Spotify, and artist names have their own menu.
// All host data here is synthetic.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { installEnv } from './env.mjs';

const env = installEnv();
globalThis.innerWidth = 1366; globalThis.innerHeight = 900;
const { A, LIB, SET, onBridge, send } = await import('../../ui/js/host.js');
// The fake host never delivers the library or settings, so mark both as already received; bridge messages must not
// add catch-up requests to the calls these tests check.
LIB.got = true; SET.got = true;
const { artistLinkHtml } = await import('../../ui/js/ui/links.js');
const { nowHtml } = await import('../../ui/js/player/bar.js');
const { upRowHtml } = await import('../../ui/js/player/nowplaying.js');
const { S, Lib, loadLibrary, songFromMeta } = await import('../../ui/js/state.js');
const { DEMO } = await import('../../ui/js/demo.js');
const { appleTrackId } = await import('../../ui/js/apple.js');
const { setRoute } = await import('../../ui/js/router.js');
const sc = await import('../../ui/js/soundcloud.js');
const { SC, MESSAGES, playLink, playNextLink, queueLink, addLink } = sc;
const { songMenuItems, runSongPick } = await import('../../ui/js/actions.js');
const { artistMenuTarget, artistMenuItems, runArtistPick, openContextMenuFor } = await import('../../ui/js/rowMenus.js');
const { songInfo, providerLink } = await import('../../ui/js/songInfo.js');

const TRACK = 'https://soundcloud.com/artist/track';
const OTHER = 'https://soundcloud.com/curator/song';
const entry = (id, link, extra = {}) => ({
  entry: { id, track: { identity: { soundCloud: link }, title: 'Title', artist: 'Uploader', album: null, durationMs: null, ...extra }, origin: { soundCloud: {} } },
  availability: { state: 'confirmed' }
});
const snapshot = (current, picks = [], tail = []) => onBridge({ op: 'snapshot', payload: { state: 'open', rev: 1, current, picks, lane: [], tail, playing: true, positionMs: 0, shuffle: false, repeat: 'off', canNext: picks.length + tail.length > 0, hasHistory: false } });
const sent = () => env.take();
const reset = () => { sc.resetLink(); SC.state = 'idle'; SC.later.length = 0; snapshot(null); S.up = []; S.cur = null; sent(); };
const labelsOf = items => items.filter(x => x !== '-' && !x.heading).map(x => x.label);
const scSong = (id = 'sc.search.' + TRACK, link = TRACK) => {
  const s = { id, transient: true, providerSearch: true, providerSource: 'soundcloud', title: 'Night Drive', artistName: 'Uploader', albumName: '', durationMs: 0, identity: { soundCloud: link }, sc: { link, sound: null } };
  Lib.songs.set(id, s);
  return s;
};

test('Play now, Play next and Add to queue send the placement the host reads; Play next keeps the old message', () => {
  reset();
  playLink(TRACK);
  assert.deepEqual(sent(), [['addSoundCloudLink', { permalink: TRACK, placement: 'now' }]]);
  assert.equal(SC.state, 'adding');
  snapshot(entry(21, TRACK));
  assert.equal(SC.state, 'playing', 'the track is current');
  assert.equal(MESSAGES[SC.state], 'Playing now.');

  queueLink(TRACK);
  assert.deepEqual(sent(), [['addSoundCloudLink', { permalink: TRACK, placement: 'end' }]]);
  snapshot(entry(21, TRACK), [], [entry(22, TRACK)]);
  assert.equal(SC.state, 'queued', 'a new entry in the queue tail finishes it');
  assert.equal(MESSAGES[SC.state], 'Added to the end of the queue.');

  playNextLink(TRACK);
  assert.deepEqual(sent(), [['addSoundCloudLink', { permalink: TRACK }]], 'the default placement sends exactly what it always did');
  snapshot(entry(21, TRACK), [entry(23, TRACK)], [entry(22, TRACK)]);
  assert.equal(SC.state, 'added');
  assert.equal(MESSAGES[SC.state], 'Added to Up next.');

  addLink(TRACK, 'sideways');
  assert.deepEqual(sent(), [['addSoundCloudLink', { permalink: TRACK }]], 'an unknown placement is Play next');
  reset();
});

test('a copy of the song that was already queued does not finish the request', () => {
  reset();
  snapshot(entry(30, 'https://soundcloud.com/a/b'), [entry(31, TRACK)]);
  assert.ok(S.up.length === 1);
  queueLink(TRACK); sent();
  snapshot(entry(30, 'https://soundcloud.com/a/b'), [entry(31, TRACK)]);
  assert.equal(SC.state, 'adding', 'entry 31 was there before the request');
  snapshot(entry(30, 'https://soundcloud.com/a/b'), [entry(31, TRACK)], [entry(32, TRACK)]);
  assert.equal(SC.state, 'queued');
  reset();
});

test('Play now finishes when the track becomes current, also when it was the first song up next', () => {
  reset();
  snapshot(entry(40, 'https://soundcloud.com/a/b'), [entry(41, TRACK)]);
  playLink(TRACK); sent();
  assert.equal(SC.state, 'adding');
  // The core starts the entry that was waiting at the front, so the id is the one up next had.
  snapshot(entry(41, TRACK));
  assert.equal(SC.state, 'playing');
  // Playing the song that already plays again is a new entry, so it is not mistaken for the old one.
  playLink(TRACK); sent();
  snapshot(entry(41, TRACK));
  assert.equal(SC.state, 'adding');
  snapshot(entry(42, TRACK));
  assert.equal(SC.state, 'playing');
  reset();
});

test('Play now ends as added when the host kept the link behind a song the listener chose meanwhile', () => {
  reset();
  snapshot(entry(70, OTHER));
  playLink(TRACK); sent();
  assert.equal(SC.state, 'adding');
  // Another song was started while the link was read: the host adds the link behind it instead of taking over.
  snapshot(entry(72, 'https://soundcloud.com/a/new'), [entry(71, TRACK)]);
  assert.equal(SC.state, 'added');
  assert.equal(MESSAGES[SC.state], 'Added to Up next.');
  reset();
});

test('a different request that arrives while one resolves waits its turn; the same one is dropped', () => {
  reset();
  playLink(TRACK); sent();
  playLink(TRACK);
  assert.deepEqual(sent(), [], 'the same request again changes nothing');
  playLink(OTHER);
  assert.deepEqual(sent(), [], 'the host reads one link at a time');
  onBridge({ op: 'error', payload: { code: 'soundCloudLookupFailed' } });
  assert.deepEqual(sent(), [['addSoundCloudLink', { permalink: OTHER, placement: 'now' }]], 'the newer request goes out once the first is answered');
  assert.equal(SC.state, 'adding');
  playLink('https://soundcloud.com/artist');
  assert.deepEqual(sent(), [], 'text that is no track link never waits');
  snapshot(entry(50, OTHER));
  assert.equal(SC.state, 'playing');
  reset();
});

test('Play next and Add to queue on several songs in a row keep every one, each with its own message and Undo', () => {
  reset();
  const link = n => 'https://soundcloud.com/artist/song-' + n;
  const playing = entry(80, 'https://soundcloud.com/a/b');
  snapshot(playing); sent();
  for (const n of [1, 2, 3, 4]) playNextLink(link(n));
  queueLink(link(5));
  playNextLink(link(3));
  const picks = [], tail = [], asked = [], said = [];
  for (let i = 0; i < 10; i++) {
    const calls = sent();
    if (!calls.length) break;
    assert.equal(calls.length, 1, 'the host reads one link at a time');
    const { permalink, placement } = calls[0][1];
    asked.push(permalink);
    // The host puts Play next at the front and answers with its own message.
    (placement === 'end' ? tail : picks)[placement === 'end' ? 'push' : 'unshift'](entry(81 + i, permalink));
    onBridge({ op: 'notice', payload: { kind: placement === 'end' ? { kind: 'addedAtEnd', title: permalink } : { kind: 'added', title: permalink, then: null }, undo: 81 + i } });
    said.push(document.querySelector('#toast').innerHTML.includes('Undo'));
    snapshot(playing, picks, tail);
  }
  assert.deepEqual(asked, [1, 2, 3, 4, 5].map(link), 'every song once, the repeated press is not a second copy');
  assert.deepEqual(picks.map(e => e.entry.track.identity.soundCloud), [4, 3, 2, 1].map(link), 'the last one pressed plays first');
  assert.deepEqual(said, [true, true, true, true, true]);
  reset();
});

test('a song that fails among several says so and the others still go in; a newer Play now goes first', () => {
  env.el('#q').value = '';
  document.getElementById = id => env.el('#' + id);
  reset();
  playNextLink(TRACK); sent();
  playNextLink(OTHER);
  onBridge({ op: 'error', payload: { code: 'soundCloudLookupFailed' } });
  assert.match(document.querySelector('#toast').innerHTML, /private or removed/);
  assert.deepEqual(sent(), [['addSoundCloudLink', { permalink: OTHER }]]);
  playNextLink(TRACK);
  playLink('https://soundcloud.com/a/one');
  playLink('https://soundcloud.com/a/two');
  snapshot(entry(90, 'https://soundcloud.com/a/b'), [entry(91, OTHER)]);
  assert.deepEqual(sent(), [['addSoundCloudLink', { permalink: 'https://soundcloud.com/a/two', placement: 'now' }]]);
  snapshot(entry(92, 'https://soundcloud.com/a/two'), [entry(91, OTHER)]);
  assert.deepEqual(sent(), [['addSoundCloudLink', { permalink: TRACK }]]);
  snapshot(entry(92, 'https://soundcloud.com/a/two'), [entry(93, TRACK), entry(91, OTHER)]);
  assert.deepEqual(sent(), []);
  delete document.getElementById;
  reset();
});

test('a Play now that waited is added next when the listener started another song meanwhile', () => {
  reset();
  playLink(TRACK); sent();
  playLink(OTHER);
  assert.deepEqual(sent(), [], 'the second link waits for the first');
  // The listener starts a song from the library while the first link is still being read.
  send('playNow', { track: { identity: { local: 'x' }, title: 'Local', artist: 'A', album: null, durationMs: 1000 }, origin: 'pick' });
  sent();
  onBridge({ op: 'error', payload: { code: 'soundCloudLookupFailed' } });
  assert.deepEqual(sent(), [['addSoundCloudLink', { permalink: OTHER }]], 'it no longer plays over the song they chose');
  snapshot(entry(60, 'https://soundcloud.com/a/b'), [entry(61, OTHER)]);
  assert.equal(SC.state, 'added');
  reset();
  // Without another choice in between, the waiting Play now still plays.
  playLink(TRACK); sent();
  playLink(OTHER); sent();
  onBridge({ op: 'error', payload: { code: 'soundCloudLookupFailed' } });
  assert.deepEqual(sent(), [['addSoundCloudLink', { permalink: OTHER, placement: 'now' }]]);
  // Skipping, jumping and starting a collection count as choosing too.
  for (const op of ['next', 'previous', 'jump', 'startCollection']) {
    reset();
    playLink(TRACK); sent();
    playLink(OTHER);
    send(op, op === 'jump' ? { entry: 1 } : op === 'startCollection' ? { source: { kind: 'library', id: 'library', title: 'Library' }, startAt: 0 } : undefined); sent();
    onBridge({ op: 'error', payload: { code: 'soundCloudLookupFailed' } });
    assert.deepEqual(sent(), [['addSoundCloudLink', { permalink: OTHER }]], op);
  }
  reset();
});

test('a Play now that came too late keeps its place among the songs sent to Play next', () => {
  reset();
  playNextLink(TRACK); sent();
  playNextLink(OTHER);
  playLink('https://soundcloud.com/a/late');
  playNextLink('https://soundcloud.com/a/last');
  send('next'); sent();
  const picks = [], asked = [];
  for (let i = 0; i < 6 && SC.state === 'adding'; i++) {
    asked.push(SC.link);
    picks.unshift(entry(100 + i, SC.link));
    snapshot(entry(99, 'https://soundcloud.com/a/b'), picks);
  }
  assert.deepEqual(asked, [TRACK, OTHER, 'https://soundcloud.com/a/late', 'https://soundcloud.com/a/last']);
  assert.ok(sent().every(([, p]) => !p.placement), 'none of them plays at once');
  reset();
});

test('pressing the song that is being read once more adds no second copy, and makes it the Play now that counts', () => {
  reset();
  playNextLink(TRACK); sent();
  playNextLink(OTHER);
  playNextLink(TRACK);
  assert.deepEqual(SC.later.map(r => r.link), [OTHER]);
  reset();
  playLink(TRACK); sent();
  playLink(OTHER);
  playLink(TRACK);
  assert.deepEqual(SC.later, [], 'the other song would have played over the one pressed last');
  reset();
});

test('Clear drops the SoundCloud songs still waiting to join Up next; a waiting Play now still plays', () => {
  reset();
  const playing = entry(110, 'https://soundcloud.com/a/b');
  for (const up of [[], [entry(111, 'https://soundcloud.com/a/c')]]) {
    snapshot(playing, up); sent();
    playNextLink(TRACK);
    playNextLink(OTHER);
    queueLink('https://soundcloud.com/a/end');
    sent();
    A.clear();
    assert.deepEqual(sent().map(([op]) => op), up.length ? ['clearQueue'] : []);
    onBridge({ op: 'error', payload: { code: 'soundCloudLookupFailed' } });
    assert.deepEqual(sent(), [], 'nothing follows');
  }
  playNextLink(TRACK);
  playNextLink(OTHER);
  playLink('https://soundcloud.com/a/now');
  sent();
  A.clear(); sent();
  onBridge({ op: 'error', payload: { code: 'soundCloudLookupFailed' } });
  assert.deepEqual(sent(), [['addSoundCloudLink', { permalink: 'https://soundcloud.com/a/now', placement: 'now' }]]);
  reset();
});

test('SoundCloud uploader names are rendered as artist menu targets on every surface', () => {
  reset();
  const s = scSong();
  const marked = 'data-artist-name="Uploader" data-artist-source="soundcloud"';
  assert.ok(artistLinkHtml(s).includes(marked), 'rows and panels');
  S.cur = { key: 'k1', song: s.id }; S.up = [];
  assert.ok(nowHtml(s).includes(marked), 'the play bar');
  const row = upRowHtml({ key: 'k2', id: 2, song: s.id }, 0, [{ key: 'k2', id: 2, song: s.id }]);
  assert.ok(row.includes(marked), 'Up next');
  // The markup the page draws is what the shared menu reads.
  const target = artistMenuTarget(fakeEl({ artistName: 'Uploader', artistSource: 'soundcloud' }, { 'data-artist-name': 'self' }));
  assert.deepEqual(artistMenuItems(target).map(x => x.label), ['Copy artist name', 'Search for artist']);
  // Names that are not SoundCloud's are left plain.
  assert.ok(!artistLinkHtml({ id: 'x', title: 'T', artistName: 'Someone' }).includes('data-artist-name'));
  // A name with markup in it stays text.
  const odd = { ...s, artistName: '"><img src=x onerror=1>' };
  assert.ok(!artistLinkHtml(odd).includes('<img'));
  reset();
});

test('a SoundCloud song menu plays, queues and opens through the host paths', () => {
  reset();
  const s = scSong();
  const items = songMenuItems(s.id);
  assert.deepEqual(labelsOf(items), ['Play now', 'Play next', 'Add to queue', 'Like song', 'Don\'t recommend this song', 'Don\'t recommend this artist', 'Song info and credits', 'Copy title', 'Copy artist and title', 'Share', 'Open on SoundCloud']);
  for (const hidden of ['lib', 'radio', 'album', 'artist']) assert.equal(items.some(x => x && x.id === hidden), false, hidden);
  assert.equal(items.some(x => x && String(x.id).startsWith('pl:')), false, 'never a local playlist');

  assert.equal(runSongPick(s.id, 'play'), true);
  assert.deepEqual(sent(), [['addSoundCloudLink', { permalink: TRACK, placement: 'now' }]]);
  snapshot(entry(60, TRACK));
  assert.equal(runSongPick(s.id, 'next'), true);
  assert.deepEqual(sent(), [['addSoundCloudLink', { permalink: TRACK }]]);
  snapshot(entry(60, TRACK), [entry(61, TRACK)]);
  assert.equal(runSongPick(s.id, 'queue'), true);
  assert.deepEqual(sent(), [['addSoundCloudLink', { permalink: TRACK, placement: 'end' }]]);
  snapshot(entry(60, TRACK), [entry(61, TRACK)], [entry(62, TRACK)]);

  assert.equal(runSongPick(s.id, 'play', { playable: false }), false, 'an unavailable row plays nothing');
  assert.deepEqual(sent(), []);
  assert.equal(labelsOf(songMenuItems(s.id, { playable: false })).includes('Play now'), false);

  // Open on SoundCloud is a new-window request for the track page, which the desktop sends to the default browser.
  const opened = [];
  const make = document.createElement;
  document.createElement = () => ({ click() { opened.push({ href: this.href, target: this.target, rel: this.rel }); } });
  try {
    assert.equal(runSongPick(s.id, 'open'), true);
  } finally { document.createElement = make; }
  assert.deepEqual(opened, [{ href: TRACK, target: '_blank', rel: 'noopener noreferrer' }]);
  Lib.songs.delete(s.id);
  reset();
});

test('a SoundCloud song with no canonical link offers no play items', () => {
  reset();
  const s = scSong('sc.bad', 'https://evil.test/a/b');
  assert.deepEqual(labelsOf(songMenuItems(s.id)), ['Don\'t recommend this song', 'Don\'t recommend this artist', 'Song info and credits', 'Copy title', 'Copy artist and title', 'Share']);
  assert.equal(runSongPick(s.id, 'play'), false);
  assert.deepEqual(sent(), []);
  Lib.songs.delete(s.id);
});

test('Apple Music and Spotify songs offer Open only when their page address is known', () => {
  reset();
  loadLibrary(DEMO);
  const apple = appleTrackId({ identity: { catalog: '7001' }, title: 'Hit', artist: 'Singer', album: 'Record', durationMs: 1000 });
  assert.equal(labelsOf(songMenuItems(apple)).includes('Open on Apple Music'), false, 'no storefront, no invented address');
  Lib.songs.get(apple).appleStorefront = 'us';
  assert.deepEqual(providerLink(Lib.songs.get(apple)), { service: 'Apple Music', url: 'https://music.apple.com/us/song/7001' });
  assert.equal(labelsOf(songMenuItems(apple)).at(-1), 'Open on Apple Music');
  assert.deepEqual(labelsOf(songMenuItems(apple)).filter(l => /link|Share/.test(l)), ['Share']);

  const id = 'provider.search.spotify.x';
  const spotify = { id, transient: true, providerSearch: true, providerSource: 'spotify', service: 'spotify', serviceId: 'spotify:track:4cOdK2wGLETKBW3PvgPWqT', title: 'Song', artistName: 'Artist', albumName: '', durationMs: 0, identity: { spotify: 'spotify:track:4cOdK2wGLETKBW3PvgPWqT' } };
  Lib.songs.set(id, spotify);
  assert.deepEqual(songInfo(id).link, { service: 'Spotify', url: 'https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT' });
  assert.equal(songInfo(id).source, 'Spotify');
  assert.equal(labelsOf(songMenuItems(id)).at(-1), 'Open on Spotify');
  for (const identity of [{ spotify: 'spotify:album:4cOdK2wGLETKBW3PvgPWqT' }, { spotify: 'spotify:track:short' }, { spotify: 'https://open.spotify.com.evil.test/track/4cOdK2wGLETKBW3PvgPWqT' }, { spotify: 'spotify:track:4cOdK2wGLETKBW3PvgPW"x' }]) {
    Object.assign(spotify, { identity, serviceId: identity.spotify });
    assert.equal(songInfo(id).link, null, identity.spotify);
    assert.equal(labelsOf(songMenuItems(id)).some(l => l.startsWith('Open on')), false, identity.spotify);
  }
  Lib.songs.delete(id);

  // What a playback add-on really sends: the host's add-on identity, through songFromMeta (which sets service, not serviceId).
  const real = songFromMeta({ identity: { addon: { source: 'spotify', id: 'spotify:track:4cOdK2wGLETKBW3PvgPWqT' } }, title: 'Real', artist: 'Band', album: null, durationMs: 1000 });
  assert.equal(Lib.songs.get(real).service, 'spotify');
  assert.equal(Lib.songs.get(real).serviceId, undefined);
  assert.deepEqual(songInfo(real).link, { service: 'Spotify', url: 'https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT' });
  assert.equal(songInfo(real).source, 'Spotify');
  assert.deepEqual(labelsOf(songMenuItems(real)).filter(l => /Spotify|Share/.test(l)), ['Share', 'Open on Spotify']);
  const other = songFromMeta({ identity: { addon: { source: 'other', id: 'spotify:track:4cOdK2wGLETKBW3PvgPWqT' } }, title: 'Other', artist: 'Band', album: null, durationMs: 1000 });
  assert.equal(songInfo(other).link, null, 'only a Spotify add-on track names a Spotify page');
  const bad = songFromMeta({ identity: { addon: { source: 'spotify', id: 'spotify:album:4cOdK2wGLETKBW3PvgPWqT' } }, title: 'Album', artist: 'Band', album: null, durationMs: 1000 });
  assert.equal(songInfo(bad).link, null);
  for (const key of [real, other, bad]) Lib.songs.delete(key);
});

const fakeEl = (dataset, parents = {}) => {
  const el = { dataset, classList: { contains: () => false }, textContent: dataset.title || '', closest: sel => {
    for (const [pattern, found] of Object.entries(parents)) if (sel.includes(pattern)) return found === 'self' ? el : found;
    return null;
  } };
  return el;
};

test('an artist name has its own menu: SoundCloud copies or searches, Apple opens the artist', async () => {
  reset();
  const s = scSong();
  const row = fakeEl({ song: s.id });
  const name = fakeEl({ artistName: '  Night   Owl ' }, { 'data-artist-name': 'self', 'data-song': row });
  const target = artistMenuTarget(name);
  assert.deepEqual({ kind: target.kind, source: target.source, name: target.name }, { kind: 'artist', source: 'soundcloud', name: 'Night Owl' });
  assert.deepEqual(artistMenuItems(target).map(x => x.label), ['Copy artist name', 'Search for artist']);
  assert.equal(artistMenuTarget(fakeEl({ artistName: '   ' }, { 'data-artist-name': 'self' })), null, 'an empty name has no menu');
  const local = scSong('local.row');
  delete local.sc;
  assert.equal(artistMenuTarget(fakeEl({ artistName: 'X' }, { 'data-artist-name': 'self', 'data-song': fakeEl({ song: 'local.row' }) })), null, 'only SoundCloud names are handled here');
  assert.equal(artistMenuTarget(fakeEl({ artistName: 'X', artistSource: 'soundcloud' }, { 'data-artist-name': 'self' })).source, 'soundcloud', 'the page can name the source itself');

  // The right-click goes to the artist menu, not the song's.
  const menu = env.el('#menu');
  assert.equal(openContextMenuFor(name, { x: 5, y: 5 }), true);
  assert.match(menu.innerHTML, /data-mi="copyName"/);
  assert.match(menu.innerHTML, /data-mi="search"/);
  assert.doesNotMatch(menu.innerHTML, /data-mi="play"/);
  // The title and the row background still open the song menu.
  const title = fakeEl({}, { 'data-song': row });
  assert.equal(openContextMenuFor(title, { x: 5, y: 5 }), true);
  assert.match(menu.innerHTML, /data-mi="play"/);
  assert.match(menu.innerHTML, /data-mi="open"/);

  let copied = null;
  const before = Object.getOwnPropertyDescriptor(globalThis, 'navigator');
  Object.defineProperty(globalThis, 'navigator', { value: { clipboard: { writeText: async text => { copied = text; } } }, configurable: true, writable: true });
  try {
    assert.equal(runArtistPick(target, 'copyName'), true);
    await new Promise(resolve => setTimeout(resolve, 0));
    assert.equal(copied, 'Night Owl');
  } finally { if (before) Object.defineProperty(globalThis, 'navigator', before); else delete globalThis.navigator; }

  setRoute({ name: 'home' });
  env.el('#q').value = '';
  assert.equal(runArtistPick(target, 'search'), true);
  assert.equal(env.el('#q').value, 'Night Owl');

  const apple = artistMenuTarget(fakeEl({ id: 'art1', title: 'The Band' }, { 'data-route="appleArtist"': 'self' }));
  assert.deepEqual({ kind: apple.kind, source: apple.source, id: apple.id }, { kind: 'artist', source: 'apple', id: 'art1' });
  assert.equal(openContextMenuFor(fakeEl({ id: 'art1', title: 'The Band' }, { 'data-route="appleArtist"': 'self' }), { x: 5, y: 5 }), true);
  assert.match(menu.innerHTML, /data-mi="open"/);
  Lib.songs.delete(s.id); Lib.songs.delete('local.row');
  reset();
});

test('songs that left the queue are dropped after a while, not the queued, shown or recent ones', async () => {
  const { SC_KEPT } = await import('../../ui/js/scQueueSongs.js');
  const { store } = await import('../../ui/js/state.js');
  reset();
  const link = n => 'https://soundcloud.com/artist/long-' + n;
  const recent = [...store.recent], all = document.querySelectorAll;
  store.recent = ['sc.1001'];
  document.querySelectorAll = css => css === '[data-song], [data-id]' ? [{ dataset: { song: 'sc.1002' } }] : all(css);
  try {
    const last = 1000 + SC_KEPT + 50;
    for (let n = 1000; n <= last; n++) snapshot(entry(n, link(n)), [], [entry(5000, link(5000))]);
    const held = id => Lib.songs.has('sc.' + id);
    assert.ok(held(last) && held(5000), 'queued');
    assert.ok(held(1002), 'on the page');
    // Recently played (on since 0.2.0) adds each SoundCloud song as it plays, so the list is no longer just sc.1001.
    assert.ok(store.recent.length > 0 && store.recent.every(id => !id.startsWith('sc.') || Lib.songs.has(id)), 'every recent one stays');
    assert.ok(!held(1000) && !held(1003), 'the oldest are gone');
    assert.ok(held(last - 1) && held(last - 50), 'the last ones stay');
    // Undo or Previous sends a dropped entry again.
    snapshot(entry(1003, link(1003)));
    assert.equal(Lib.songs.get('sc.1003').sc.link, link(1003));
  } finally {
    store.recent = recent;
    document.querySelectorAll = all;
    reset();
  }
});

test('a bigger cover replaces the one shown only once it can be drawn', async () => {
 const {scSong} = await import('../../ui/js/soundcloud.js'), {Lib} = await import('../../ui/js/state.js');
 const small = '/art/' + 'a'.repeat(32) + '.jpg', big = '/art/' + 'b'.repeat(32) + '.jpg', gone = '/art/' + 'c'.repeat(32) + '.jpg';
 const entry = {id: 9901, track: {identity: {soundCloud: 'https://soundcloud.com/artist/covered'}, title: 'Covered', artist: 'Artist'}, origin: {soundCloud: {}}};
 const loads = [], had = globalThis.Image;
 globalThis.Image = class { decode() { return new Promise((ok, bad) => loads.push({src: this.src, ok, bad})); } };
 try {
  const id = scSong(entry, small), shown = () => Lib.songs.get(id).art, settled = () => new Promise(r => setTimeout(r));
  assert.equal(shown(), small);
  scSong(entry, big); scSong(entry, big);
  assert.deepEqual(loads.map(l => l.src), [big], 'loaded once');
  assert.equal(shown(), small);
  loads[0].ok(); await settled();
  assert.equal(shown(), big);
  scSong(entry, big);
  assert.equal(shown(), big);
  scSong(entry, gone); loads[1].bad(new Error('gone')); await settled();
  scSong(entry, gone);
  assert.equal(shown(), big, 'one that does not load changes nothing');
  assert.equal(loads.length, 2);
 } finally { if (had) globalThis.Image = had; else delete globalThis.Image; Lib.songs.delete('sc.9901'); }
});
