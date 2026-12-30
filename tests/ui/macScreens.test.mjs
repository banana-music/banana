// What Banana for Mac does not do yet (NOT_ON_MAC in ui/js/host.js). On a Mac a control that needs it is gone or says "Not
// available on Mac yet.", nothing is sent for it, and no sentence is about Windows. Windows keeps every control and every word.
// SoundCloud is there from a link, as on Windows. Its search and its account come with the add-on, which is not.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import { installEnv, localId, localLibrary, onMac } from './env.mjs';

const env = installEnv();
// The source menu places itself in the window.
globalThis.innerWidth = 1000; globalThis.innerHeight = 800;
const { A, hasOp, onBridge } = await import('../../ui/js/host.js');
const { updateAction } = await import('../../ui/js/updates.js');
const { H, Lib, S, store } = await import('../../ui/js/state.js');
const { setRoute } = await import('../../ui/js/router.js');
const { viewHome } = await import('../../ui/js/views/home.js');
const { connectMusicHtml, noServiceSearchHtml } = await import('../../ui/js/views/connectMusic.js');
const { emptyLine } = await import('../../ui/js/logic/connectText.js');
const { viewLibrary, viewLiked } = await import('../../ui/js/views/library.js');
const { searchAction, searchSource, viewSearch } = await import('../../ui/js/views/search.js');
const { SECTIONS, lockOf, sectionHtml, settingControl } = await import('../../ui/js/views/settings.js');
const { setListOpen } = await import('../../ui/js/views/settingsKit.js');
const { LOOKUP_TIMEOUT_MS, PLAYLIST_TIMEOUT_MS, SC, addLink, resetLink } = await import('../../ui/js/soundcloud.js');
const { galleryButton, galleryHtml, openGallery, installTheme, removeTheme, onThemeGallery } = await import('../../ui/js/themeGallery.js');
const { openThemesFolder } = await import('../../ui/js/themes.js');
const { renderNP } = await import('../../ui/js/player/nowplaying.js');
const { creditsHtml, headHtml, slotsHtml, toolsHtml } = await import('../../ui/js/player/fullscreen.js');
const { installNowPlayingExtras } = await import('../../ui/js/player/nowPlayingExtras.js');
const { runSongPick, toggleLike } = await import('../../ui/js/actions.js');
const { curSong } = await import('../../ui/js/state.js');
// As main.js does: the Credits card with the real credits takes the place of the plain one.
installNowPlayingExtras();

const NOTE = 'Not available on Mac yet.';
const TRACK = 'https://soundcloud.com/artist/track';
const PLAYLIST = 'https://soundcloud.com/curator/sets/mix';
const settings = (extra = {}) => onBridge({ op: 'settings', payload: { mode: 'local', keepInTray: true, mediaKeys: true, volume: 50, muted: false, folders: [], scan: { state: 'idle', songs: 2, skipped: {} }, ...extra } });
// The choices of a Mac app that can't offer opening at login, the update check or Discord, as when it runs from its disk image and
// was built without Discord's number. It sends the question about Apple Music artist art as Windows does.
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
const MISSING = /data-a(?:ct|sk)="(apple\w*|addon\w+|installAddon|turnOnAddon|openAddonMore|checkAddonUpdates|account\w+|sol\w+|installUpdate)["|]/;
const working = html => [...html.matchAll(/<(?:button|a|input|select)\b[^>]*>/g)].map(m => m[0]).filter(tag => MISSING.test(tag) && !/ disabled/.test(tag));
const ABOUT_WINDOWS = /Windows|LOCALAPPDATA|\bPC\b/;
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
  const missing = /^(apple|provider|soloist)|Soloist|^installUpdate$/;
  const ops = bridgeOps();
  assert.ok(ops.includes('playNow') && ops.includes('appleSearch'), 'the real bridge');
  // An add-on is installed, turned on and signed in on both; Last.fm's is the one a Mac is offered.
  for (const op of ['installAddon', 'uninstallAddon', 'setAddonEnabled', 'addonAccount', 'openAddonSignIn', 'checkAddonUpdates']) assert.equal(onMac(() => hasOp(op)), true, op);
  for (const op of ops) {
    assert.equal(hasOp(op), true, op + ' on Windows');
    assert.equal(onMac(() => hasOp(op)), !missing.test(op) && !op.startsWith('artistLook'), op + ' on a Mac');
  }
});

test('Accounts on a Mac say Spotify and SoundCloud are not there yet, with nothing to press and no risk text', () => {
  settings(MAC_APP);
  // Even an app that lists those two changes nothing there. The check for updates is for the add-ons a Mac does have.
  const updates = ['Add-on updates', '', [], [], ['Check for add-on updates']];
  for (const addons of [[], ADDONS]) {
    onBridge({ op: 'addons', payload: { addons, can_check_updates: true } });
    env.take();
    const html = onMac(() => sectionHtml('accounts'));
    assert.deepEqual(rowsOf(html).map(({ name, tile, marks, lines, buttons }) => [name, tile, marks, lines, buttons]), [['Spotify', '', [], [NOTE], []], ['SoundCloud', '', [], [NOTE], []], updates], 'no Apple Music, no Soloist and nothing to play from');
    assert.doesNotMatch(html, /Unofficial|nstall|onnect|<a /);
    assert.deepEqual(env.take(), []);
  }
  // Copied in by hand, one can be turned off and removed. It still gets no sign-in and is no service to play from.
  onBridge({ op: 'addons', payload: { addons: ADDONS.map(a => ({ ...a, official: false, state: 'on', account: { state: 'signedOut' } })), can_check_updates: true } });
  const copied = onMac(() => sectionHtml('accounts'));
  assert.deepEqual(rowsOf(copied).map(({ id, lines, buttons }) => [id, lines, buttons]), [
    ['spotify-librespot', [NOTE], []], ['soundcloud-web', [NOTE], []],
    ['spotify-librespot', ['Installed'], ['More for Spotify (unofficial)']], ['soundcloud-web', ['Installed'], ['More for SoundCloud (unofficial)']], ['', [], ['Check for add-on updates']]
  ]);
  assert.doesNotMatch(copied, /onnect|Play songs from/);
  onBridge({ op: 'addons', payload: { addons: ADDONS.map(a => ({ ...a, state: 'on' })), can_check_updates: true } });
  const windows = sectionHtml('accounts');
  assert.match(windows, /Unofficial\. Needs Premium\./);
  assert.match(windows, /Play songs from/);
  onBridge({ op: 'addons', payload: { addons: ADDONS } });
  assert.deepEqual(rowsOf(sectionHtml('accounts')).flatMap(row => row.buttons).filter(button => button.startsWith('Install')), ['Install Spotify', 'Install SoundCloud'], 'Install for both on Windows');
  env.take();
});

test('a pasted SoundCloud link asks the app on a Mac as on Windows, in the same words', () => {
  // The button, and the sentence under it.
  const panel = (link, invalid) => {
    const html = viewSearch(link);
    if (invalid) assert.match(html, /class="scmsg warn" role="status">/, link);
    return /data-act="scAdd"([^>]*)>([^<]*)<\/button><\/div><p class="scmsg[^"]*" role="status">([^<]*)<\/p>/.exec(html).slice(1);
  };
  const real = globalThis.setTimeout;
  const paste = (link, invalid) => {
    const waits = [];
    resetLink();
    env.take();
    setRoute({ name: 'search', q: link });
    const shown = [panel(link, invalid)];
    globalThis.setTimeout = (fn, ms) => { waits.push(ms); return 0; };
    try { addLink(link); } finally { globalThis.setTimeout = real; }
    if (invalid) assert.equal(SC.state, 'failed', link);
    shown.push(panel(link, invalid));
    const sent = env.take();
    if (SC.state === 'adding') onBridge({ op: 'error', payload: { code: 'soundCloudLookupFailed' } });
    shown.push(panel(link, invalid));
    return { sent, waits, shown };
  };
  const ready = ['', 'Add to queue', ''], adding = [' disabled aria-busy="true"', 'Adding'];
  const failed = ['', 'Add to queue', 'Couldn&#39;t open that link. Check that it is public, then try again.'];
  const wrong = why => Array(3).fill([' disabled', 'Add to queue', why]);
  for (const [link, sent, waits, shown] of [
    [TRACK, [['addSoundCloudLink', { permalink: TRACK }]], [LOOKUP_TIMEOUT_MS], [ready, [...adding, 'Getting the details from SoundCloud.'], failed]],
    [PLAYLIST, [['addSoundCloudLink', { permalink: PLAYLIST }]], [PLAYLIST_TIMEOUT_MS], [ready, [...adding, 'Reading the playlist from SoundCloud. A long one takes a moment.'], failed]],
    ['https://on.soundcloud.com/AbCd', [], [], wrong('Short links don&#39;t work here. Open the link in your browser, then copy the full address.')],
    ['https://soundcloud.com/artist/track/s-AbC123', [], [], wrong('Private links can&#39;t play here. Use a public track or playlist.')],
    ['https://soundcloud.com/artist', [], [], wrong('That isn&#39;t a SoundCloud track or playlist link. Open it on SoundCloud and copy its address.')]
  ]) {
    const invalid = sent.length === 0;
    assert.deepEqual(onMac(() => paste(link, invalid)), { sent, waits, shown }, link + ' on a Mac');
    assert.deepEqual(paste(link, invalid), { sent, waits, shown }, link + ' on Windows');
  }
  resetLink();
  setRoute({ name: 'home' });
});

test('a SoundCloud song played or added from its row on a Mac is asked for as on Windows, and a failure is said', () => {
  const id = 'sc.row';
  Lib.songs.set(id, { id, transient: true, title: 'Song', artistName: 'Artist', albumName: '', durationMs: 0, sc: { link: TRACK } });
  // The search field holds no link, so no panel shows the answer and a toast does.
  env.el('#q').value = '';
  document.getElementById = wanted => env.el('#' + wanted);
  resetLink();
  env.take();
  for (const [name, ask, placement] of [
    ['double click', () => A.playSong(id), { placement: 'now' }],
    ['Play next', () => runSongPick(id, 'next'), {}],
    ['Add to queue', () => runSongPick(id, 'queue'), { placement: 'end' }]
  ]) {
    for (const [system, on] of [['a Mac', onMac], ['Windows', fn => fn()]]) {
      env.el('#toast').innerHTML = '';
      on(() => {
        ask();
        assert.deepEqual(env.take(), [['addSoundCloudLink', { permalink: TRACK, ...placement }]], name + ' on ' + system);
        assert.equal(toast(), '', name + ' on ' + system);
        onBridge({ op: 'error', payload: { code: 'soundCloudLookupFailed' } });
        assert.match(toast(), /^<span>Couldn(&#39;|')t get that song from SoundCloud\. It may be private or removed\.<\/span>$/, name + ' on ' + system);
      });
    }
  }
  clearTimeout(toaster.toastTimer);
  resetLink();
  Lib.songs.delete(id);
  delete document.getElementById;
});

test('while a SoundCloud song plays a Mac shows what Windows shows, but for the words about Windows', () => {
  // With a chosen output, which SoundCloud's player cannot use on a Mac, every note about SoundCloud is there.
  const quality = { exclusive: false, sampleRate: 'source', bitDepth: 'source', resampler: 'balanced' };
  settings({ ...MAC_APP, audioOutput: { selected: 'usb', devices: [{ id: 'usb', name: 'USB' }], webFallback: ['soundcloud'], quality } });
  const track = { identity: { soundCloud: TRACK }, title: 'Song', artist: 'Uploader', album: null, durationMs: 180000 };
  onBridge({ op: 'snapshot', payload: { state: 'open', rev: 1, current: { entry: { id: 1, track, origin: { soundCloud: {} } }, availability: { state: 'confirmed' } }, picks: [], lane: [], playing: true, positionMs: 0, shuffle: false, repeat: 'off', canNext: false, hasHistory: false } });
  const player = () => {
    renderNP();
    return env.el('#np').innerHTML + headHtml(curSong()) + toolsHtml() + slotsHtml(curSong());
  };
  assert.match(player(), new RegExp('href="' + TRACK + '"'), 'with the link to the song that SoundCloud asks for');
  assert.equal(onMac(player), player());
  for (const [name, html] of Object.entries(onMac(everySection))) assert.doesNotMatch(html, ABOUT_WINDOWS, name);
  assert.match(onMac(() => sectionHtml('audio')), />SoundCloud plays only on the system default on a Mac\.</);
  onBridge({ op: 'snapshot', payload: { state: 'closed' } });
  H.settings = null;
  env.take();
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
  const press = key => settingControl({ dataset: { set: key }, disabled: false, getAttribute: () => 'switch', setAttribute() {} });
  settings(MAC_APP);
  env.take();
  onMac(() => {
    const system = sectionHtml('system'), integrations = sectionHtml('integrations');
    const [login, updates, discord] = [rowNamed(system, 'Open Banana when you log in'), rowNamed(system, 'Check for updates automatically'), rowNamed(integrations, 'Discord status')].map(([row]) => row);
    // Banana for a Mac can show the card, so a build without Discord's number says that it is the build.
    assert.deepEqual([login.marks, updates.marks, discord.marks], [['Move Banana to your Applications folder first.'], ['Asks GitHub about once a day. ' + NOTE], ['Shows the song you\'re playing on your profile.', 'Not available in this build.']]);
    for (const [key, { html }] of Object.entries({ openAtStartup: login, autoUpdate: updates, discord })) assert.match(html, new RegExp('data-set="' + key + '" aria-checked="false"[^>]* disabled data-locked="true">'), key);
    assert.doesNotMatch(system, /Check now|checkForUpdate/);
    assert.doesNotMatch(integrations, /igoptions/, 'no choices for a card that cannot show');
    for (const key of ['openAtStartup', 'autoUpdate', 'discord']) press(key);
  });
  assert.deepEqual(env.take(), [], 'a locked switch sends nothing');
  settings({ ...MAC_APP, locked: ['discord'] });
  assert.equal(lockOf('discord').note, 'Not available in this build.', 'Windows has the same sentence');
  assert.match(sectionHtml('system'), /data-act="checkForUpdate" aria-label="Check now"/);
  env.take();
});

test('a build with the number of Discord has its switch on a Mac, off at first, and the choices about the card', () => {
  const build = { ...MAC_APP, locked: ['openAtStartup', 'autoUpdate'], discordCard: { cover: true, smallImage: 'logo', time: 'bar', order: 'songArtistAlbum', memberName: 'song', whenPaused: 'show', bananaButton: true, songButton: true, openSongIn: 'match', liveLyrics: false } };
  const press = key => settingControl({ dataset: { set: key }, disabled: false, getAttribute: () => 'switch', setAttribute() {} });
  const drawn = key => new RegExp('<button type="button" class="ksw" role="switch" data-set="' + key + '"[^>]*>').exec(sectionHtml('integrations'))[0];
  settings(build);
  env.take();
  onMac(() => {
    assert.match(drawn('discord'), /aria-checked="false"/);
    assert.doesNotMatch(drawn('discord'), /disabled|data-locked/);
    press('discord');
    assert.deepEqual(env.take(), [['setSetting', { key: 'discord', value: true }]]);
    settings({ ...build, discord: true });
    assert.match(drawn('discord'), /aria-checked="true"/);
    assert.match(drawn('discordCover'), /aria-checked="true"/);
    assert.doesNotMatch(drawn('discordCover'), /disabled/);
    assert.doesNotMatch(sectionHtml('integrations'), ABOUT_WINDOWS);
  });
  env.take();
});

test('a Mac offers the release page and respects dismissal and the automatic check setting', () => {
  onMac(() => {
    const available = { state: 'available', version: '9.0.0', dismissed: false };
    const latest = payload => onBridge({ op: 'updateStatus', payload });
    const notice = env.el('#updateNotice');
    const locked = MAC_APP.locked.filter(key => key !== 'autoUpdate');
    settings({ ...MAC_APP, locked, autoUpdate: true });
    latest(available);
    assert.equal(notice.hidden, false);
    assert.match(notice.innerHTML, /data-act="openReleasePage"/);
    assert.match(notice.innerHTML, /data-act="dismissUpdate"/);
    assert.equal(notice.innerHTML.match(/data-act=/g)?.length, 2);
    const system = () => sectionHtml('system');
    assert.match(system(), /data-act="checkForUpdate"/);
    assert.match(system(), /data-act="openReleasePage"/);
    env.take();
    updateAction('openReleasePage');
    updateAction('dismissUpdate');
    assert.deepEqual(env.take(), [['openReleasePage', undefined], ['dismissUpdate', undefined]]);
    latest({ ...available, dismissed: true });
    assert.equal(notice.hidden, true);
    latest({ state: 'notForMac' });
    assert.equal(notice.hidden, true);
    assert.match(plain(system()), /The newest Banana isn't out for Mac yet/);
    assert.doesNotMatch(system(), /data-act="openReleasePage"/);
    latest({ state: 'failed' });
    assert.equal(notice.hidden, true);
    assert.match(plain(system()), /Couldn't check just now/);
    settings({ ...MAC_APP, locked, autoUpdate: false });
    latest(available);
    assert.equal(notice.hidden, true);
    assert.match(system(), /data-act="checkForUpdate"/);
    env.take();
    updateAction('checkForUpdate');
    assert.deepEqual(env.take(), [['checkForUpdate', undefined]]);
    latest({ state: 'idle' });
    settings(MAC_APP);
    env.take();
  });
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

test('a Mac has the theme gallery, asks for nothing before it is opened, and blames macOS for a folder it cannot change', () => {
  const answer = (state, problem) => onThemeGallery({ status: 'ready', themes: [{ id: 'sea', name: 'Sea', author: 'Someone', state, preview: null }], answered: problem === undefined ? null : { id: 'sea', problem } });
  onMac(() => {
    assert.match(galleryButton(true), /data-act="themeGallery" aria-label="Browse more color themes"/);
    assert.deepEqual([galleryButton(false), galleryHtml(false), galleryHtml(true)], ['', '', ''], 'a run without the gallery, and one with it closed');
    assert.deepEqual(env.take(), []);
    assert.equal(openGallery(), true);
    answer('available');
    assert.equal(installTheme('sea'), true);
    answer('available', 'notWritten');
    assert.match(galleryHtml(true), /macOS would not change the themes folder\./);
    assert.doesNotMatch(galleryHtml(true), ABOUT_WINDOWS);
    assert.equal(installTheme('sea'), true);
    answer('installed', null);
    assert.equal(removeTheme('sea'), true);
    answer('available', null);
  });
  assert.deepEqual(env.take().map(([op]) => op), ['requestThemeGallery', 'installTheme', 'installTheme', 'removeTheme']);
  answer('available', 'notWritten');
  assert.match(galleryHtml(true), /Windows would not change the themes folder\./);
});

test('a Mac has no switch for artist art before it has a page to show it on', () => {
  for (const answer of [null, true, false]) {
    settings({ ...MAC_APP, appleArtistLook: answer });
    const [row] = rowNamed(sectionHtml('integrations'), 'Apple Music artist art');
    assert.match(row?.html || '', /class="ktile applemusic"[^]*data-set="appleArtistLook"/, answer + ' on Windows');
    assert.doesNotMatch(onMac(() => sectionHtml('integrations')), /appleArtistLook|applemusic|artist art/, answer + ' on a Mac');
  }
});

test('the open at login switch uses the Mac host choice', () => {
  onMac(() => {
    for (const on of [false, true]) {
      settings({ ...MAC_APP, openAtStartup: on, locked: MAC_APP.locked.filter(key => key !== 'openAtStartup') });
      env.take();
      const [row] = rowNamed(sectionHtml('system'), 'Open Banana when you log in');
      assert.deepEqual(row.marks, []);
      assert.match(row.html, new RegExp('role="switch" data-set="openAtStartup" aria-checked="' + on + '"'));
      assert.doesNotMatch(row.html, /data-locked/);
      settingControl({ dataset: { set: 'openAtStartup' }, disabled: false, getAttribute: () => 'switch', setAttribute() {} });
      assert.deepEqual(env.take(), [['setSetting', { key: 'openAtStartup', value: !on }]]);
    }
  });
});

test('the sentences about the computer fit the one Banana runs on', () => {
  const audio = extra => settings({ ...MAC_APP, audioOutput: { selected: '', devices: [{ id: 'usb', name: 'USB' }], webFallback: [], ...extra } });
  const both = (extra, section, windows, mac) => {
    audio(extra);
    const [w, m] = [sectionHtml(section), onMac(() => sectionHtml(section))];
    assert.ok(w.includes(windows), windows);
    assert.ok(m.includes(mac), mac);
    assert.equal(w.includes(mac) || m.includes(windows), false, 'one sentence each');
  };
  both({}, 'system', '>Open Banana when Windows starts<', '>Open Banana when you log in<');
  // The folder for the listener's own themes opens from its button on both, and neither names where it is.
  for (const system of [fn => fn(), onMac]) {
    const html = system(() => sectionHtml('appearance'));
    assert.deepEqual(rowNamed(html, 'Color theme')[0].buttons.slice(0, 1), ['Open your themes folder']);
    assert.doesNotMatch(html, /LOCALAPPDATA|Application Support/);
    env.take();
    assert.equal(system(openThemesFolder), true);
    assert.deepEqual(env.take(), [['openThemesFolder', undefined]]);
  }
  both({ selected: 'gone' }, 'audio', 'so Banana plays on the Windows default.', 'so Banana plays on the system default.');
  both({ selected: 'usb', webFallback: ['soundcloud'] }, 'audio', '>SoundCloud cannot use this device and plays on the Windows default. Another program may be holding it.<', '>SoundCloud plays only on the system default on a Mac.<');
  const fallback = { selected: 'usb', webFallback: ['appleMusic'] };
  audio(fallback);
  assert.match(sectionHtml('audio'), /plays on the Windows default/);
  assert.doesNotMatch(onMac(() => sectionHtml('audio')), /Apple Music cannot use this device/);
});

test('a sentence says "this Mac" on a Mac and "this PC" anywhere else, and nothing else in it changes', () => {
  onBridge({ op: 'library', payload: MUSIC });
  settings(MAC_APP);
  onBridge({ op: 'addons', payload: { addons: ADDONS } });
  const accounts = '<button class="btn ghost" data-act="appleSettings" data-fk="set">Open Accounts</button>';
  // Second in each line: the words that offer the music services. Only Windows has them here: this Mac
  // app has no Apple Music helper, and a Mac is not offered an add-on for the other two yet.
  for (const [draw, services, ...sentences] of [
    [viewHome, [connectMusicHtml()], '>Genres on this PC<'],
    [emptyHome, [', or install an add-on for Spotify or SoundCloud', accounts], '<p>Choose a folder on this PC'],
    [() => viewSearch(''), [], '>Browse by genre on this PC<', ' aria-label="Browse on this PC genres"'],
    [() => viewSearch('song'), [noServiceSearchHtml()], ' aria-label="Artist One, This PC artist page"'],
    [() => viewSearch('lyrics:love'), [noServiceSearchHtml()], '>Searching lyrics on this PC…<'],
    [() => sectionHtml('playback'), [], 'in the same genre for songs on this PC.<'],
    [() => creditsHtml(Lib.songs.get(localId(1))), [], '<dt>From</dt><dd>This PC</dd>']
  ]) {
    const windows = draw(), mac = onMac(draw);
    for (const sentence of sentences) {
      assert.ok(windows.includes(sentence), sentence);
      assert.ok(mac.includes(sentence.replace('PC', 'Mac')), sentence);
    }
    assert.equal(windows.includes('>Open Accounts</button>'), services.length > 0, sentences[0]);
    assert.doesNotMatch(mac, /Open Accounts/, sentences[0]);
    let rest = windows;
    for (const part of services) {
      assert.equal(rest.split(part).length, 2, part);
      rest = rest.replace(part, '');
    }
    assert.equal(mac.replace(/([Tt]his) Mac\b/g, '$1 PC'), rest, sentences[0]);
  }
  // Every line about the folder, also the ones a Mac shows only once it has the services.
  for (const ways of [{}, { installed: true }, { apple: true }, { addons: true }, { apple: true, addons: true }]) {
    const [pc, mac] = ['PC', 'Mac'].map(computer => emptyLine({ ...ways, computer }));
    assert.match(pc, /^Choose a folder on this PC[,.]/);
    assert.equal(mac, pc.replace('this PC', 'this Mac'));
  }
  // Likes come along when the listener brings Banana's folder from a computer that had Apple Music. Without it the heart still
  // works, and the message says where the like is kept.
  store.appleLikes['42'] = { catalog: '42', title: 'Kept', artist: 'Someone', album: '', durationMs: 1000, likedAt: 1 };
  const likeAgain = () => {
    assert.match(viewLiked({ name: 'liked' }), />Kept</);
    toggleLike('appleLike:42');
    toggleLike('appleLike:42');
    return toast();
  };
  assert.equal(likeAgain(), '<span>Added to Liked songs on this PC</span>');
  assert.equal(onMac(likeAgain), '<span>Added to Liked songs on this Mac</span>');
  clearTimeout(toaster.toastTimer);
  delete store.appleLikes['42'];
  env.take();
});

test('no screen on a Mac speaks of Windows or has a working control for what is missing', () => {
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
    assert.doesNotMatch(html, ABOUT_WINDOWS, name);
    assert.deepEqual(working(html), [], name);
  }
  // The same page on Windows has them, so the lists above look at the right things.
  const windows = Object.entries(screens()).flatMap(([name, html]) => working(html).length ? [name] : []);
  assert.deepEqual(windows, ['home', 'empty home', 'results', 'lyrics', 'settings accounts']);
  store.likes.delete(localId(1));
  H.settings = null;
  env.take();
});
