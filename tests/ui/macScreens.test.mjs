// What Banana for Mac does not do yet (NOT_ON_MAC in ui/js/host.js). On a Mac a control that needs it is gone or says "Not
// available on Mac yet.", and nothing is sent for it. Windows keeps every control and every word.
// The mini player's buttons are in nowPlayingViews.test.mjs.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import { installEnv, localId, localLibrary, onMac } from './env.mjs';

const env = installEnv();
// The source menu places itself in the window.
globalThis.innerWidth = 1000; globalThis.innerHeight = 800;
const { A, hasOp, onBridge } = await import('../../ui/js/host.js');
const { H, Lib, S, store } = await import('../../ui/js/state.js');
const { setRoute } = await import('../../ui/js/router.js');
const { viewHome } = await import('../../ui/js/views/home.js');
const { viewLibrary, viewLiked } = await import('../../ui/js/views/library.js');
const { searchAction, searchSource, viewSearch } = await import('../../ui/js/views/search.js');
const { SECTIONS, lockOf, sectionHtml, settingControl } = await import('../../ui/js/views/settings.js');
const { setListOpen } = await import('../../ui/js/views/settingsKit.js');
const { SC, addLink, resetLink } = await import('../../ui/js/soundcloud.js');
const { galleryButton, galleryHtml, openGallery } = await import('../../ui/js/themeGallery.js');
const { renderNP } = await import('../../ui/js/player/nowplaying.js');
const { creditsHtml, headHtml, slotsHtml, toolsHtml } = await import('../../ui/js/player/fullscreen.js');
const { installNowPlayingExtras } = await import('../../ui/js/player/nowPlayingExtras.js');
const { runSongPick } = await import('../../ui/js/actions.js');
const { curSong } = await import('../../ui/js/state.js');
// As main.js does: the Credits card with the real credits takes the place of the plain one.
installNowPlayingExtras();

const NOTE = 'Not available on Mac yet.';
const TRACK = 'https://soundcloud.com/artist/track';
const PLAYLIST = 'https://soundcloud.com/curator/sets/mix';
const settings = (extra = {}) => onBridge({ op: 'settings', payload: { mode: 'local', keepInTray: true, mediaKeys: true, volume: 50, muted: false, folders: [], scan: { state: 'idle', songs: 2, skipped: {} }, ...extra } });
// The choices the Mac app sends. It cannot start with the system, show a Discord card or look for a new version. It sends the
// question about Apple Music artist art as Windows does.
const MAC_APP = { openAtStartup: false, discord: false, autoUpdate: false, locked: ['openAtStartup', 'discord', 'autoUpdate'], appleArtistLook: null };
const addon = (id, name, source, disclaimer) => ({ id, name, source, disclaimer, version: '0.1.0', kind: 'provider', official: true, capabilities: ['search', 'play'], state: 'available' });
const ADDONS = [addon('spotify-librespot', 'Spotify (unofficial)', 'spotify', 'Unofficial. Needs Premium.'), addon('soundcloud-web', 'SoundCloud (unofficial)', 'soundcloud', 'Unofficial. Use at your own risk.')];
const MUSIC = localLibrary([{ id: 'al.one', size: 3 }]);
/** Home before any music is in Banana, the first screen of a new listener. */
function emptyHome() {
  onBridge({ op: 'library', payload: localLibrary([], { artists: [] }) });
  try { return viewHome(); } finally { onBridge({ op: 'library', payload: MUSIC }); }
}
const toaster = await import('../../ui/js/ui/toast.js');
const toast = () => env.el('#toast').innerHTML;
/** Picks a source from the menu in the search field. */
const pickSource = id => {
  searchAction('findSource', { getAttribute: () => 'false', setAttribute() {}, focus() {}, getBoundingClientRect: () => ({ left: 0, right: 0, top: 0, bottom: 0 }) });
  env.el('#menu')._onPick(id);
};
/** The controls that only work with something a Mac does not have yet. */
const MISSING = /data-a(?:ct|sk)="(openMini|scAdd|apple\w*|addon\w+|installAddon|turnOnAddon|openAddonMore|checkAddonUpdates|account\w+|sol\w+|themeGallery|installTheme|removeTheme|checkForUpdate|installUpdate|openReleasePage)["|]/;
const working = html => [...html.matchAll(/<(?:button|a|input|select)\b[^>]*>/g)].map(m => m[0]).filter(tag => MISSING.test(tag) && !/ disabled/.test(tag));
const plain = html => html.replace(/<[^>]*>/g, '').replace(/&#39;/g, '\'').replace(/&quot;/g, '"').replace(/&amp;/g, '&');
/** The rows of a page of Settings as a person meets them: the words on the tile, the name, the words of the marks, the lines
    under the name, and the buttons by their names, with the ones that are off, at work or wait for the listener. */
const rowsOf = html => html.split('<div class="krow').slice(1).map(part => {
  const row = part.split('</section>')[0], all = (find, words) => [...row.matchAll(find)].map(m => plain(m[1] + (words ? words(m) : '')));
  const state = ([tag, , face]) => / class="kib[^"]* working"/.test(tag) ? ', at work' : / disabled/.test(tag) ? ', off' : /class="kdot"/.test(face) ? ', needs you' : '';
  return {
    id: /data-addon-row="([^"]*)"/.exec(row)?.[1] ?? '', tile: /class="ktile[^>]* data-say="([^"]*)"/.exec(row)?.[1] ?? '',
    name: all(/class="kname"[^>]*>(.*?)<\/span>(?=<button type="button" class="kmark|<\/span>)/g)[0],
    marks: all(/<button type="button" class="kmark[^>]*? aria-label="([^"]*)"/g), lines: all(/<span class="ksm[^>]*>(.*?)<\/span>(?=<span class="ksm|<\/span>)/g),
    buttons: all(/<button type="button" class="k(?!mark)[^>]*? aria-label="([^"]*)"[^>]*>(.*?)<\/button>/g, state), html: row
  };
});
const rowNamed = (html, name) => rowsOf(html).filter(row => row.name === name);
/** Every page of Settings, also with each of its lists open. */
const LISTS = { audio: ['fmt'], shortcuts: ['keys-search-and-lists', 'keys-songs-and-selection', 'keys-interface', 'keys-playback'] };
const everySection = () => Object.fromEntries(SECTIONS.flatMap(([id]) => [['settings ' + id, sectionHtml(id)], ...(LISTS[id] || []).map(list => {
  setListOpen(list, true, true);
  const html = sectionHtml(id);
  setListOpen('keys-playback', true, true);
  return ['settings ' + id + ', ' + list + ' open', html];
})]));

/** Every operation of the real bridge.js, which is the same on both systems. */
function bridgeOps() {
  const window = vm.createContext({ location: { origin: 'banana://localhost' }, ipc: { postMessage() {} } });
  window.window = window;
  vm.runInContext(readFileSync(new URL('../../crates/banana-ipc/src/bridge.js', import.meta.url), 'utf8') + '("banana://localhost");', window);
  return Object.keys(window.banana);
}

test('on a Mac the page takes what the app does not do yet for missing, and on Windows it has every operation', () => {
  const missing = /^(apple|provider|soloist)|soundCloud|SoundCloud|addon|Addon|Soloist|^(windowMode|checkForUpdate|dismissUpdate|openReleasePage|installUpdate|requestThemeGallery|installTheme|removeTheme)$/;
  const ops = bridgeOps();
  assert.ok(ops.includes('playNow') && ops.includes('appleSearch'), 'the real bridge');
  for (const op of ops) {
    assert.equal(hasOp(op), true, op + ' on Windows');
    assert.equal(onMac(() => hasOp(op)), !missing.test(op) && !op.startsWith('artistLook'), op + ' on a Mac');
  }
});

test('Accounts on a Mac say Spotify and SoundCloud are not there yet, with nothing to press and no risk text', () => {
  settings(MAC_APP);
  // Even an app that sends its add-ons changes nothing there.
  for (const addons of [[], ADDONS, ADDONS.map(a => ({ ...a, state: 'on' }))]) {
    onBridge({ op: 'addons', payload: { addons, can_check_updates: true } });
    env.take();
    const html = onMac(() => sectionHtml('accounts'));
    assert.deepEqual(rowsOf(html).map(({ name, tile, marks, lines, buttons }) => [name, tile, marks, lines, buttons]), [['Spotify', '', [], [NOTE], []], ['SoundCloud', '', [], [NOTE], []]], 'two rows: no Apple Music, no Soloist and nothing to play from');
    assert.doesNotMatch(html, /Unofficial|nstall|onnect|<a /);
    assert.deepEqual(env.take(), []);
  }
  const windows = sectionHtml('accounts');
  assert.match(windows, /Unofficial\. Needs Premium\./);
  assert.match(windows, /Play songs from/);
  onBridge({ op: 'addons', payload: { addons: ADDONS } });
  assert.deepEqual(rowsOf(sectionHtml('accounts')).flatMap(row => row.buttons).filter(button => button.startsWith('Install')), ['Install Spotify', 'Install SoundCloud'], 'Install for both on Windows');
  env.take();
});

test('a pasted SoundCloud link is answered at once on a Mac, and nothing is sent', () => {
  const timers = [];
  const real = globalThis.setTimeout;
  resetLink();
  env.take();
  // What is wrong with a link comes second there: a better one would not play either.
  for (const link of [TRACK, PLAYLIST, 'https://on.soundcloud.com/AbCd', 'https://soundcloud.com/artist/track/s-AbC123', 'https://soundcloud.com/artist']) {
    onMac(() => {
      setRoute({ name: 'search', q: link });
      assert.match(viewSearch(link), /data-act="scAdd" disabled>Add to queue<\/button><\/div><p class="scmsg warn" role="status">Not available on Mac yet\.<\/p>/, link);
      globalThis.setTimeout = (fn, ms) => { timers.push(ms); return 0; };
      try { addLink(link); } finally { globalThis.setTimeout = real; }
      assert.equal(SC.state, 'failed', link);
      assert.match(viewSearch(link), /role="status">Not available on Mac yet\.<\/p>/, link);
    });
    resetLink();
  }
  assert.deepEqual(env.take(), []);
  assert.deepEqual(timers, [], 'nothing waits for an answer');
  assert.match(viewSearch(TRACK), /data-act="scAdd">Add to queue<\/button><\/div><p class="scmsg" role="status"><\/p>/);
  addLink(TRACK);
  assert.deepEqual(env.take(), [['addSoundCloudLink', { permalink: TRACK }]], 'Windows asks the app');
  onBridge({ op: 'error', payload: { code: 'soundCloudLookupFailed' } });
  resetLink();
  setRoute({ name: 'home' });
});

test('a SoundCloud song played or added from its row on a Mac gets the same answer, and nothing is sent', () => {
  const id = 'sc.row';
  Lib.songs.set(id, { id, transient: true, title: 'Song', artistName: 'Artist', albumName: '', durationMs: 0, sc: { link: TRACK } });
  // The search field holds no link, so no panel shows the answer and a toast does.
  env.el('#q').value = '';
  document.getElementById = wanted => env.el('#' + wanted);
  const asks = { doubleClick: () => A.playSong(id), next: () => runSongPick(id, 'next'), queue: () => runSongPick(id, 'queue') };
  resetLink();
  env.take();
  for (const [name, ask] of Object.entries(asks)) {
    env.el('#toast').innerHTML = '';
    onMac(ask);
    assert.equal(toast(), '<span>' + NOTE + '</span>', name);
    assert.deepEqual(env.take(), [], name);
  }
  for (const [name, ask] of Object.entries(asks)) {
    ask();
    assert.deepEqual(env.take().map(([op, p]) => [op, p.permalink]), [['addSoundCloudLink', TRACK]], name + ' on Windows');
    onBridge({ op: 'error', payload: { code: 'soundCloudLookupFailed' } });
  }
  resetLink();
  Lib.songs.delete(id);
  delete document.getElementById;
});

test('a search source a Mac does not have yet says so when it is picked, and the source stays', () => {
  env.take();
  onMac(() => {
    for (const kept of ['all', 'local']) {
      pickSource(kept);
      for (const id of ['apple', 'spotify', 'soundcloud']) {
        env.el('#toast').innerHTML = '';
        pickSource(id);
        assert.equal(searchSource(), kept, id);
        assert.equal(toast(), '<span>' + NOTE + '</span>', id);
      }
    }
  });
  assert.deepEqual(env.take(), []);
  env.el('#toast').innerHTML = '';
  for (const id of ['apple', 'spotify', 'soundcloud', 'local', 'all']) {
    pickSource(id);
    assert.equal(searchSource(), id);
    assert.equal(toast(), '', id + ' on Windows');
  }
  // The message goes by itself after four seconds. The test does not wait for it.
  clearTimeout(toaster.toastTimer);
  env.take();
});

test('what the Mac app cannot do yet stays locked with one sentence, with no button beside it', () => {
  const SENDS = 'Sends your Spotify songs, and the one playing now.';
  const press = key => settingControl({ dataset: { set: key }, disabled: false, getAttribute: () => 'switch', setAttribute() {} });
  // Whatever the app sends for Discord: it never says that only this build is without it.
  for (const extra of [MAC_APP, { ...MAC_APP, locked: ['openAtStartup', 'autoUpdate'], discord: true }]) {
    settings(extra);
    env.take();
    onMac(() => {
      const system = sectionHtml('system'), integrations = sectionHtml('integrations');
      const [login, updates, discord, lastfm] = [rowNamed(system, 'Open Banana when you log in'), rowNamed(system, 'Check for updates automatically'), rowNamed(integrations, 'Discord status'), rowNamed(integrations, 'Last.fm')].map(([row]) => row);
      assert.deepEqual([login.marks, updates.marks, discord.marks], [[NOTE], ['Asks GitHub about once a day. ' + NOTE], ['Shows the song you\'re playing on your profile.', NOTE]]);
      assert.deepEqual(lastfm.marks, [SENDS, NOTE]);
      assert.match(lastfm.html, /data-act="lastfmSwitch" aria-checked="false"[^>]* disabled>/);
      for (const [key, { html }] of Object.entries({ openAtStartup: login, autoUpdate: updates, discord })) assert.match(html, new RegExp('data-set="' + key + '" aria-checked="false"[^>]* disabled data-locked="true">'), key);
      assert.doesNotMatch(system, /Check now|checkForUpdate/);
      assert.doesNotMatch(integrations, /igoptions/, 'no choices for a card that cannot show');
      for (const key of ['openAtStartup', 'autoUpdate', 'discord']) press(key);
    });
    assert.deepEqual(env.take(), [], 'a locked switch sends nothing');
  }
  settings({ ...MAC_APP, locked: ['discord'] });
  assert.equal(lockOf('discord').note, 'Not available in this build.', 'Windows keeps its sentence');
  assert.deepEqual(rowNamed(sectionHtml('integrations'), 'Last.fm')[0].marks, [SENDS]);
  assert.match(sectionHtml('system'), /data-act="checkForUpdate" aria-label="Check now"/);
  env.take();
});

test('an older app on Windows lacks the same operations, and the page keeps the words it has for it', () => {
  const bridge = window.banana;
  window.banana = new Proxy(bridge, { get: (target, op) => ['installAddon', 'addSoundCloudLink', 'appleSearch', 'providerSearch', 'windowMode'].includes(op) ? undefined : target[op] });
  try {
    assert.equal(hasOp('installAddon'), false);
    assert.match(sectionHtml('accounts'), /Play songs from/);
    for (const [name, html] of Object.entries(everySection())) assert.doesNotMatch(html, /on Mac yet/, name);
    assert.match(toolsHtml(), /data-act="openMini" aria-label="Open the mini player" title="Mini player">/);
    assert.match(viewSearch(TRACK), />SoundCloud links play in the Banana desktop app\.</);
    assert.match(viewSearch('https://soundcloud.com/artist'), /data-act="scAdd" disabled>[^]*role="status">That isn&#39;t a SoundCloud track or playlist link/);
    env.el('#toast').innerHTML = '';
    pickSource('spotify');
    assert.equal(searchSource(), 'spotify');
    assert.equal(toast(), '');
    pickSource('all');
  } finally { window.banana = bridge; }
  env.take();
});

test('a Mac shows no theme gallery, even when the app has one', () => {
  onMac(() => {
    assert.deepEqual([galleryButton(true), galleryHtml(true)], ['', '']);
    assert.equal(openGallery(), false);
    assert.doesNotMatch(sectionHtml('appearance'), /themeGallery/);
  });
  assert.deepEqual(env.take(), []);
  assert.match(galleryButton(true), /data-act="themeGallery"/);
});

test('a Mac has no switch for artist art before it has a page to show it on', () => {
  for (const answer of [null, true, false]) {
    settings({ ...MAC_APP, appleArtistLook: answer });
    const [row] = rowNamed(sectionHtml('integrations'), 'Apple Music artist art');
    assert.match(row?.html || '', /class="ktile applemusic"[^]*data-set="appleArtistLook"/, answer + ' on Windows');
    assert.doesNotMatch(onMac(() => sectionHtml('integrations')), /appleArtistLook|applemusic|artist art/, answer + ' on a Mac');
  }
});

test('no screen on a Mac has a working control for what is missing', () => {
  onBridge({ op: 'library', payload: MUSIC });
  settings({ ...MAC_APP, watchFolders: true, audioOutput: { selected: '', devices: [], webFallback: [], quality: { exclusive: false, sampleRate: 'source', bitDepth: 'source', resampler: 'balanced' }, path: { sourceRate: 44100, streamRate: 48000, mode: 'shared' } } });
  onBridge({ op: 'addons', payload: { addons: ADDONS } });
  store.likes.add(localId(1));
  const track = { identity: { local: localId(1) }, title: 'Song 1', artist: 'Artist One', album: 'al.one', durationMs: 180000 };
  onBridge({ op: 'snapshot', payload: { state: 'open', rev: 1, current: { entry: { id: 1, track }, availability: { state: 'confirmed' } }, picks: [], lane: [], playing: true, positionMs: 0, shuffle: false, repeat: 'off', canNext: false, hasHistory: false } });
  assert.equal(S.cur.song, localId(1));
  env.take();
  const screens = () => {
    renderNP();
    const drawn = { home: viewHome(), 'empty home': emptyHome(), search: viewSearch(''), results: viewSearch('song'), lyrics: viewSearch('lyrics:love'), link: viewSearch(TRACK), library: viewLibrary({ name: 'library' }), liked: viewLiked({ name: 'liked' }), playing: env.el('#np').innerHTML, full: headHtml(curSong()) + toolsHtml() + slotsHtml(curSong()), credits: creditsHtml(curSong()) };
    return { ...drawn, ...everySection() };
  };
  const mac = onMac(screens);
  // A search for lyrics asks for the ones in the files, which a Mac has.
  assert.deepEqual(env.take().filter(([op]) => op !== 'lyricsSearch'), [], 'looking at the screens asks the app for nothing else');
  for (const [name, html] of Object.entries(mac)) {
    assert.ok(html.length > 100, name + ' is drawn');
    assert.deepEqual(working(html), [], name);
  }
  // The same page on Windows has them, so the lists above look at the right things.
  const windows = Object.entries(screens()).flatMap(([name, html]) => working(html).length ? [name] : []);
  assert.deepEqual(windows, ['home', 'empty home', 'results', 'lyrics', 'link', 'playing', 'full', 'settings accounts']);
  store.likes.delete(localId(1));
  H.settings = null;
  env.take();
});
