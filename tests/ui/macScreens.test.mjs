// What Banana for Mac does not do yet (NOT_ON_MAC in ui/js/host.js). On a Mac a control that needs it is gone or says "Not
// available on Mac yet.", nothing is sent for it, and no sentence is about Windows. Windows keeps every control and every word.
// SoundCloud is there from a link, as on Windows. The add-ons for Spotify and SoundCloud are offered as on Windows, and an installed
// one has its account, its library and its search, with Soloist for Spotify and the shelves on Home for SoundCloud.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import { installEnv, localId, localLibrary, onMac } from './env.mjs';

const env = installEnv();
// The source menu places itself in the window.
globalThis.innerWidth = 1000; globalThis.innerHeight = 800;
const { A, hasOp, onBridge } = await import('../../ui/js/host.js');
const { activeSearchProviderSources, addonSignIn, addonSignOut, canProviderBrowse, confirmUninstallAddon, installAddon, openAddonSignIn, pickAddonMore, requestProviderRelated, requestUninstallAddon, resetAddons } = await import('../../ui/js/addons.js');
const { resetSoloist } = await import('../../ui/js/soloist.js');
const { AP } = await import('../../ui/js/apple.js');
const { updateAction } = await import('../../ui/js/updates.js');
const { H, Lib, S, store } = await import('../../ui/js/state.js');
const { setRoute } = await import('../../ui/js/router.js');
const { viewHome } = await import('../../ui/js/views/home.js');
const { connectMusicHtml, noServiceSearchHtml } = await import('../../ui/js/views/connectMusic.js');
const { emptyLine } = await import('../../ui/js/logic/connectText.js');
const { viewLibrary, viewLiked } = await import('../../ui/js/views/library.js');
const { sourceTabsHtml } = await import('../../ui/js/views/appleLibrary.js');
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
// What SoundCloud's add-on says while it runs and nobody connected an account.
const SIGNED_OUT = { state: 'on', capabilities: ['search', 'resolve', 'browse', 'browseTracks', 'account', 'catalogSearch', 'library', 'related', 'home'], account: { state: 'signedOut' } };
// What Spotify's says. Each test puts the account in.
const SPOTIFY = { ...ADDONS[0], state: 'on', disclaimer: 'Unofficial. Needs Spotify Premium. Your account could be limited or banned.', capabilities: ['search', 'resolve', 'browse', 'browseTracks', 'account', 'play', 'library'] };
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
const MISSING = /data-a(?:ct|sk)="(apple(?!Settings)\w*|account\w+|installUpdate)["|]/;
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
/** The services that Settings offers to play songs from. */
const playFrom = html => [...html.matchAll(/ data-set="playFrom" data-val="(\w+)"/g)].map(m => m[1]);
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
  const missing = /^apple|^installUpdate$/;
  const ops = bridgeOps();
  assert.ok(ops.includes('playNow') && ops.includes('appleSearch'), 'the real bridge');
  // An add-on is installed, turned on and signed in on both.
  for (const op of ['installAddon', 'uninstallAddon', 'setAddonEnabled', 'addonAccount', 'openAddonSignIn', 'checkAddonUpdates']) assert.equal(onMac(() => hasOp(op)), true, op);
  for (const op of ops) {
    assert.equal(hasOp(op), true, op + ' on Windows');
    assert.equal(onMac(() => hasOp(op)), !missing.test(op), op + ' on a Mac');
  }
});

const RISKS = { Spotify: 'Unofficial. Needs Premium. Use at your own risk. Connecting also shows your Spotify library in Banana.', SoundCloud: 'Unofficial. Use at your own risk.' };

test('Accounts on a Mac offer the add-ons for Spotify and SoundCloud as on Windows, with the risk beside Install', () => {
  settings(MAC_APP);
  const show = addons => { onBridge({ op: 'addons', payload: { addons, can_check_updates: true } }); env.take(); };
  const accounts = () => {
    const html = onMac(() => sectionHtml('accounts'));
    assert.equal(html, sectionHtml('accounts'), 'the same page as on Windows');
    assert.doesNotMatch(html, ABOUT_WINDOWS);
    assert.ok(!html.includes(NOTE));
    assert.deepEqual(env.take(), [], 'nothing goes to the app before a press');
    return html;
  };
  const seen = html => rowsOf(html).map(({ name, tile, marks, lines, buttons }) => [name, tile, marks, lines, buttons]);
  const services = (line, button) => ['Spotify', 'SoundCloud'].map(name => [name, 'Not connected', [RISKS[name]], [line], [button(name)]]);
  const updates = ['Add-on updates', '', [], [], ['Check for add-on updates']];
  resetAddons();
  assert.deepEqual(seen(accounts()), services('Loading...', name => 'Install ' + name + ', off'), 'before the app has listed its add-ons');
  show([]);
  assert.deepEqual(seen(accounts()), [...services('Not installed', name => 'Install ' + name + ', off'), updates], 'an app that lists none');
  show(ADDONS);
  const offered = accounts();
  assert.deepEqual(seen(offered), [...services('Not installed', name => 'Install ' + name), updates], 'no Apple Music, no Soloist and nothing to play from');
  for (const { html } of rowsOf(offered).slice(0, 2)) assert.ok(html.indexOf('Unofficial.') < html.indexOf('data-act="installAddon"'), 'the risk comes before the button');
  show(ADDONS.map(a => ({ ...a, state: 'installing' })));
  assert.deepEqual(seen(accounts()), [...services('Installing...', () => 'Downloading and checking the add-on., at work'), updates]);
  // Copied in by hand, each has a row of its own under the ones that Banana offers.
  show(ADDONS.map(a => ({ ...a, official: false, state: 'on', capabilities: [...a.capabilities, 'account'], account: { state: 'signedOut' } })));
  const copied = accounts();
  assert.deepEqual(rowsOf(copied).map(({ name, buttons }) => [name, buttons]), [
    ['Spotify', ['Install Spotify, off']], ['SoundCloud', ['Install SoundCloud, off']],
    ['Spotify (unofficial) Not from Banana', ['More for Spotify (unofficial)', 'Connect Spotify (unofficial)']], ['SoundCloud (unofficial) Not from Banana', ['More for SoundCloud (unofficial)', 'Connect SoundCloud (unofficial)']],
    ['Add-on updates', ['Check for add-on updates']], ['Play songs from', []]
  ]);
  assert.deepEqual(playFrom(copied), ['soundcloud', 'local'], 'SoundCloud needs no account to play');
  resetAddons();
  H.settings = null;
  env.take();
});

test('Install on a Mac asks for the add-on of that service, and a release without files for a Mac says so and can be tried again', () => {
  settings(MAC_APP);
  onMac(() => {
    for (const [i, name] of ['Spotify', 'SoundCloud'].entries()) {
      const { id } = ADDONS[i], show = over => onBridge({ op: 'addons', payload: { addons: ADDONS.map(a => a.id === id ? { ...a, ...over } : a) } });
      const row = () => rowsOf(sectionHtml('accounts')).find(row => row.id === id);
      resetAddons();
      show({});
      env.take();
      assert.ok(row().html.includes('data-act="installAddon" data-addon="' + id + '"'), name);
      assert.equal(installAddon(id), true);
      assert.deepEqual(env.take(), [['installAddon', { id }]]);
      show({ state: 'installing' });
      assert.equal(installAddon(id), false, 'once');
      show({ problem: 'notForMac' });
      assert.deepEqual([row().lines, row().buttons], [['Not available for Mac yet.'], ['Install ' + name]]);
      env.take();
      assert.equal(installAddon(id), true);
      assert.deepEqual(env.take(), [['installAddon', { id }]]);
      // No other reason speaks of Windows either.
      for (const problem of ['notPublished', 'unreachable', 'rateLimited', 'refused', 'downloadFailed', 'badSignature', 'badPackage', 'sessionNotRemoved', 'notRemoved', 'oldDataNotRemoved']) {
        show({ problem });
        assert.notEqual(row().lines[0], 'Not installed', problem);
        assert.doesNotMatch(row().html, ABOUT_WINDOWS, problem);
      }
    }
  });
  resetAddons();
  H.settings = null;
  env.take();
});

test('an installed add-on for Spotify has its account on a Mac, with the risk above the button', () => {
  const ADDRESS = 'https://spotify.example.com/pair?code=ABCD-1234', RISK = 'Unofficial. Needs Premium. Use at your own risk.';
  const signingIn = { state: 'signingIn', url: ADDRESS, code: 'ABCD-1234' };
  const show = over => {
    resetAddons();
    settings({ ...MAC_APP, spotifyLibrary: false });
    onBridge({ op: 'addons', payload: { addons: [{ ...SPOTIFY, ...over }, ADDONS[1]] } });
    env.take();
  };
  const row = id => rowsOf(sectionHtml('accounts')).find(row => row.id === id);
  // Behind the risk mark, as on Windows: the risk, then what else connecting does.
  const LIBRARY = ' Connecting also shows your Spotify library in Banana.', MORE = 'More for Spotify';
  for (const [over, said, ...buttons] of [
    [{ account: { state: 'checking' } }, ['Checking your account...'], MORE, 'Checking your account..., at work'],
    [{ account: { state: 'signedOut' } }, [], MORE, 'Connect Spotify'],
    [{ account: { state: 'signedOut', problem: 'signInFailed' } }, ['Sign-in did not work. Try again.'], MORE, 'Connect Spotify'],
    [{ account: { state: 'signedOut', problem: 'signInPremium', needs: 'premium' } }, ['Sign-in did not work. Check that your account has Premium, then try again.'], MORE, 'Connect Spotify'],
    [{ account: signingIn }, ['Finish in your browser.', ADDRESS, 'Your code: ABCD-1234'], 'Open link', 'Cancel'],
    [{ account: { state: 'signedIn', display: 'Someone' } }, ['Someone'], MORE, 'Disconnect Spotify'],
    [{ account: { state: 'signedIn', display: 'Someone', problem: 'signOutFailed' } }, ['Someone', 'Sign-out did not work. Try again.'], MORE, 'Disconnect Spotify'],
    [{ update: true, account: { state: 'signedOut' } }, [], MORE, 'Update available, needs you'],
    [{ state: 'off' }, ['Off'], MORE, 'Turn on'],
    [{ state: 'failed', problem: 'stopped' }, ['Stopped unexpectedly.'], MORE, 'Restart'],
    [{ state: 'installing' }, ['Installing...'], 'Downloading and checking the add-on., at work']
  ]) {
    show(over);
    const name = JSON.stringify(over), mac = onMac(() => row('spotify-librespot')), windows = row('spotify-librespot');
    assert.deepEqual(mac.lines, said, name);
    assert.deepEqual(mac.buttons, buttons, name);
    assert.equal(mac.tile, over.account?.state === 'signedIn' ? 'Connected' : 'Not connected', name);
    assert.deepEqual(mac.marks, [RISK + LIBRARY], name);
    assert.match(mac.html, /<button type="button" class="kmark w" aria-label="Unofficial\./, 'as the amber mark of a risk: ' + name);
    assert.ok(mac.html.indexOf(RISK) > 0 && mac.html.indexOf(RISK) < mac.html.indexOf('<button type="button" class="kib'), 'the risk comes before every button: ' + name);
    assert.equal(mac.html, windows.html, 'the same row as on Windows: ' + name);
    const all = onMac(() => sectionHtml('accounts'));
    assert.equal(rowNamed(all, 'Spotify').length, 1, name);
    assert.doesNotMatch(all, /Soloist/, name);
    assert.ok(!all.includes(NOTE), name);
    assert.doesNotMatch(all, ABOUT_WINDOWS, name);
    assert.deepEqual(env.take(), [], name);
  }

  // What is pressed goes to the app: the sign-in, the browser for Open link, and the way out. A script presses nothing.
  onMac(() => {
    const id = 'spotify-librespot';
    for (const [account, press, ...sent] of [
      [{ state: 'signedOut' }, () => addonSignIn(id, true), ['addonAccount', { id, action: 'signIn' }]],
      [{ state: 'signedOut' }, () => pickAddonMore(id, 'connect', true), ['addonAccount', { id, action: 'signIn' }]],
      [{ state: 'signedOut' }, () => addonSignIn(id, false)],
      [{ state: 'signedOut' }, () => openAddonSignIn(id, true)],
      [signingIn, () => openAddonSignIn(id, true), ['openAddonSignIn', { id }]],
      [signingIn, () => openAddonSignIn(id, false)],
      [signingIn, () => addonSignOut(id), ['addonAccount', { id, action: 'signOut' }]],
      [{ state: 'signedIn' }, () => addonSignOut(id), ['addonAccount', { id, action: 'signOut' }]],
      [{ state: 'signedIn' }, () => requestUninstallAddon(id) && confirmUninstallAddon(id), ['uninstallAddon', { id }]]
    ]) {
      show({ account });
      assert.equal(press(), sent.length > 0);
      assert.deepEqual(env.take(), sent);
    }
  });

  // Once it is uninstalled its row offers it again, and the keyboard goes on from there.
  const find = document.querySelector, focused = [];
  document.querySelector = asked => /setPanel|data-addon-row/.test(asked) ? { focus: () => focused.push(asked) } : find(asked);
  // It is in Settings, and in no list of songs.
  document.activeElement = { dataset: { addonRow: 'spotify-librespot' }, closest: asked => asked.startsWith('.tt ') ? null : {} };
  try {
    onMac(() => {
      show({ account: { state: 'signedIn' } });
      requestUninstallAddon('spotify-librespot');
      confirmUninstallAddon('spotify-librespot');
      focused.length = 0;
      onBridge({ op: 'addons', payload: { addons: ADDONS } });
      assert.deepEqual(focused, ['#settings .sbody [data-addon-row="spotify-librespot"]']);
      const { tile, marks, lines, buttons } = row('spotify-librespot');
      assert.deepEqual([tile, marks, lines, buttons], ['Not connected', [RISK + LIBRARY], ['Not installed'], ['Install Spotify']]);
    });
  } finally {
    document.querySelector = find;
    document.activeElement = null;
  }

  // One copied in by hand has only its own words about the risk, as on Windows.
  resetAddons();
  onBridge({ op: 'addons', payload: { addons: [{ ...SPOTIFY, id: 'mine', name: 'Mine', official: false, disclaimer: 'Made at home.', account: { state: 'signedOut' } }, ...ADDONS] } });
  const mine = onMac(() => row('mine'));
  assert.deepEqual([mine.name, mine.marks, mine.buttons], ['Mine Not from Banana', ['Made at home.'], ['More for Mine', 'Connect Mine']]);
  assert.deepEqual(onMac(() => rowsOf(sectionHtml('accounts')).map(row => row.id)), ['spotify-librespot', 'soundcloud-web', 'mine']);
  assert.deepEqual(row('mine').marks, ['Made at home.']);
  resetAddons();
  H.settings = null;
  env.take();
});

test('an installed add-on for SoundCloud has its account on a Mac, with the window to sign in and the choice for Home', () => {
  const id = 'soundcloud-web', MORE = 'More for SoundCloud';
  const show = over => {
    resetAddons();
    settings({ ...MAC_APP, soundcloudHome: true });
    onBridge({ op: 'addons', payload: { addons: [ADDONS[0], { ...ADDONS[1], ...SIGNED_OUT, ...over }] } });
    env.take();
  };
  const row = () => rowsOf(sectionHtml('accounts')).find(row => row.id === id);
  for (const [account, said, ...buttons] of [
    [{ state: 'checking' }, ['Checking your account...'], MORE, 'Checking your account..., at work'],
    [{ state: 'signedOut' }, [], MORE, 'Connect SoundCloud'],
    [{ state: 'signedOut', problem: 'signInFailed' }, ['Sign-in did not work. Try again.'], MORE, 'Connect SoundCloud'],
    [{ state: 'signingIn', window: true }, ['Finish in the SoundCloud window.'], 'Show window', 'Cancel'],
    [{ state: 'signedIn', display: 'Someone' }, ['Someone'], MORE, 'Disconnect SoundCloud'],
    [{ state: 'signedIn', display: 'Someone', problem: 'signOutFailed' }, ['Someone', 'Sign-out did not work. Try again.'], MORE, 'Disconnect SoundCloud']
  ]) {
    const name = JSON.stringify(account);
    show({ account });
    const mac = onMac(row);
    assert.deepEqual([mac.lines, mac.buttons], [said, buttons], name);
    assert.equal(mac.tile, account.state === 'signedIn' ? 'Connected' : 'Not connected', name);
    assert.deepEqual(mac.marks, ['Unofficial. Use at your own risk.'], name);
    assert.equal(mac.html, row().html, 'the same row as on Windows: ' + name);
    assert.doesNotMatch(onMac(() => sectionHtml('accounts')), ABOUT_WINDOWS, name);
    assert.deepEqual(env.take(), [], name);
  }
  onMac(() => {
    for (const [account, press, ...sent] of [
      [{ state: 'signedOut' }, () => addonSignIn(id, true), ['addonAccount', { id, action: 'signIn' }]],
      [{ state: 'signedOut' }, () => addonSignIn(id, false)],
      [{ state: 'signingIn', window: true }, () => openAddonSignIn(id, true), ['openAddonSignIn', { id }]],
      [{ state: 'signingIn', window: true }, () => addonSignOut(id), ['addonAccount', { id, action: 'signOut' }]],
      [{ state: 'signedIn' }, () => addonSignOut(id), ['addonAccount', { id, action: 'signOut' }]],
      [{ state: 'signedIn' }, () => pickAddonMore(id, 'soundcloudHome', true), ['setSetting', { key: 'soundcloudHome', value: false }]],
      [{ state: 'signedIn' }, () => requestUninstallAddon(id) && confirmUninstallAddon(id), ['uninstallAddon', { id }]]
    ]) {
      show({ account });
      assert.equal(press(), sent.length > 0);
      assert.deepEqual(env.take(), sent);
    }
    // Once it is gone its row offers it again.
    onBridge({ op: 'addons', payload: { addons: ADDONS } });
    assert.deepEqual([row().tile, row().lines, row().buttons], ['Not connected', ['Not installed'], ['Install SoundCloud']]);
  });
  resetAddons();
  H.settings = null;
  env.take();
});

test('with an account at Spotify or SoundCloud a Mac asks for the likes and playlists there and shows them, as on Windows', () => {
  const visit = (account, soundCloud = { state: 'signedIn', display: 'Someone' }) => {
    resetAddons();
    settings({ ...MAC_APP, spotifyLibrary: true });
    env.take();
    onBridge({ op: 'addons', payload: { addons: [{ ...SPOTIFY, account }, { ...ADDONS[1], ...SIGNED_OUT, account: soundCloud }] } });
    setRoute({ name: 'liked' });
    const liked = viewLiked({ name: 'liked' });
    const asked = env.take().filter(([op]) => op === 'providerLibrary').map(([, p]) => p.source + ' ' + p.list).sort();
    return { liked: ['Spotify', 'SoundCloud'].filter(name => liked.includes(name)), asked, from: playFrom(sectionHtml('accounts')) };
  };
  try {
    const signedIn = { state: 'signedIn', display: 'Someone' };
    const mac = onMac(() => visit(signedIn)), windows = visit(signedIn);
    assert.deepEqual(mac, {
      liked: ['Spotify', 'SoundCloud'], from: ['spotify', 'soundcloud', 'local'],
      asked: ['soundcloud likedPlaylists', 'soundcloud likes', 'soundcloud playlists', 'spotify likes', 'spotify playlists']
    });
    assert.deepEqual(mac.asked, windows.asked);
    assert.deepEqual(mac.liked, windows.liked);
    const out = onMac(() => visit({ state: 'signedOut' }, { state: 'signedOut' }));
    assert.deepEqual([out.asked, out.liked, out.from], [[], [], ['soundcloud', 'local']]);
    setRoute({ name: 'home' });
    onBridge({ op: 'addons', payload: { addons: [{ ...SPOTIFY, account: { state: 'signedOut' } }, ADDONS[1]] } });
    assert.match(onMac(emptyHome), /<p>Choose a folder on this Mac, or connect a service\.<\/p>[^]*>Open Accounts</);
  } finally {
    resetAddons();
    H.settings = null;
    setRoute({ name: 'home' });
    env.take();
  }
});

test('Liked songs with a Spotify account says "this Mac" on a Mac, with likes, without them and in each filter', () => {
  const bridge = window.banana, had = Object.hasOwn(bridge, 'providerLibrary'), before = bridge.providerLibrary;
  let request = 0;
  bridge.providerLibrary = () => ++request;
  const liked = { identity: { addon: { source: 'spotify', id: 'spotify:track:' + 'C'.repeat(22) } }, title: 'From Spotify', artist: 'Band', album: 'Album', durationMs: 180000 };
  // Each source as the filter, with the account's likes there.
  const visit = () => {
    resetAddons();
    onBridge({ op: 'library', payload: MUSIC });
    settings({ ...MAC_APP, spotifyLibrary: true });
    onBridge({ op: 'addons', payload: { addons: [{ ...SPOTIFY, account: { state: 'signedIn', display: 'Someone' } }] } });
    const draw = filter => { setRoute({ name: 'liked', filter }); return viewLiked({ name: 'liked', filter }); };
    draw('all');
    // The likes and the playlists are asked for at once, and only the request for the likes takes these songs.
    for (let id = 1; id <= request; id++) onBridge({ op: 'providerLibrary', payload: { source: 'spotify', query_id: id, list: 'likes', tracks: [liked], failed: false } });
    return Object.fromEntries(['all', 'pc', 'spotify'].map(filter => [filter, draw(filter)]));
  };
  const button = '>On this PC</button>';
  try {
    for (const [likes, sentences] of [
      [true, { all: ['<h2 id="like-pc">On this PC</h2>', ' aria-label="On this PC liked songs"'], pc: [' aria-label="Liked songs on this PC"'] }],
      [false, { all: ['<h2 id="like-pc">On this PC</h2>', '>Songs you like on this PC show up here.<'], pc: ['>Tap the heart on a song to keep it here.<'] }]
    ]) {
      if (likes) store.likes.add(localId(1)); else store.likes.delete(localId(1));
      const mac = onMac(visit), windows = visit();
      for (const [filter, html] of Object.entries(mac)) {
        const name = filter + (likes ? ' with likes' : ' without likes');
        for (const sentence of [button, ...(sentences[filter] || [])]) {
          assert.ok(windows[filter].includes(sentence), name + ' on Windows: ' + sentence);
          assert.ok(html.includes(sentence.replace('PC', 'Mac')), name + ': ' + sentence);
        }
        assert.equal(html.includes('>From Spotify<'), filter !== 'pc', name);
        assert.doesNotMatch(html, ABOUT_WINDOWS, name);
        assert.equal(html.replaceAll('this Mac', 'this PC'), windows[filter], name);
      }
    }
    // Library names its sources the same way, once a Mac has a second one there.
    assert.ok(sourceTabsHtml('pc').includes(button));
    assert.ok(onMac(() => sourceTabsHtml('pc')).includes('>On this Mac</button>'));
  } finally {
    if (had) bridge.providerLibrary = before; else delete bridge.providerLibrary;
    store.likes.delete(localId(1));
    resetAddons();
    H.settings = null;
    setRoute({ name: 'home' });
    env.take();
  }
});

test('installed add-ons for Spotify and SoundCloud are searched on a Mac as on Windows, and SoundCloud has its shelves on Home', () => {
  const bridge = window.banana, before = { ...bridge }, asked = [];
  for (const op of ['providerSearch', 'providerSearchCatalog', 'providerHome', 'providerArtist', 'providerCollection', 'providerArtistTracks', 'providerRelated', 'providerLookup']) bridge[op] = p => { asked.push([op, p.source]); return asked.length; };
  const everything = ['search', 'resolve', 'browse', 'browseTracks', 'account', 'play', 'library', 'catalogSearch', 'related', 'home'];
  const running = ADDONS.map(a => ({ ...a, state: 'on', capabilities: everything, account: { state: 'signedIn', display: 'Someone' } }));
  // Home asks for its first shelf right after it is drawn. That runs in the visit, while the page is still on that system.
  const later = [], { queueMicrotask } = globalThis;
  globalThis.queueMicrotask = fn => later.push(fn);
  // What the page would ask of each: a search, a page of an artist, related songs and the shelves on Home.
  const visit = () => {
    resetAddons();
    asked.length = 0;
    setRoute({ name: 'home' });
    settings({ ...MAC_APP, soundcloudHome: true });
    onBridge({ op: 'addons', payload: { addons: running } });
    for (const source of ['spotify', 'soundcloud']) requestProviderRelated(source, 'ref');
    viewHome();
    for (const fn of later.splice(0)) fn();
    setRoute({ name: 'search', q: 'night' });
    viewSearch('night');
    return { asked: [...new Set(asked.map(([, source]) => source))], shelves: asked.filter(([op]) => op === 'providerHome').map(([, source]) => source), searched: activeSearchProviderSources(), pages: ['spotify', 'soundcloud'].filter(canProviderBrowse) };
  };
  try {
    const both = ['spotify', 'soundcloud'], mac = onMac(visit);
    assert.deepEqual([mac.asked, mac.searched, mac.pages], [both, both, both]);
    assert.ok(mac.shelves.length > 0 && mac.shelves.every(source => source === 'soundcloud'), mac.shelves.join());
    assert.deepEqual(visit(), mac);
  } finally {
    globalThis.queueMicrotask = queueMicrotask;
    for (const op of Object.keys(bridge)) if (!(op in before)) delete bridge[op];
    Object.assign(bridge, before);
    setRoute({ name: 'home' });
    resetAddons();
    H.settings = null;
    env.take();
  }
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
  const note = />SoundCloud plays only on the system default on a Mac\.</;
  assert.match(onMac(() => sectionHtml('audio')), note);
  // Spotify's player has nothing to say there, as on Windows.
  onBridge({ op: 'addons', payload: { addons: ADDONS.map(a => ({ ...a, state: 'on' })) } });
  assert.match(onMac(() => sectionHtml('audio')), note);
  resetAddons();
  onBridge({ op: 'snapshot', payload: { state: 'closed' } });
  H.settings = null;
  env.take();
});

test('Apple Music without its helper is the one search source a Mac turns down, and the source stays', () => {
  for (const state of ['available', 'off', 'on']) {
    onBridge({ op: 'addons', payload: { addons: ADDONS.map(a => ({ ...a, state })) } });
    env.take();
    onMac(() => {
      for (const kept of ['spotify', 'soundcloud', 'local', 'all']) {
        env.el('#toast').innerHTML = '';
        pickSource(kept);
        assert.deepEqual([searchSource(), toast()], [kept, ''], state);
        pickSource('apple');
        assert.deepEqual([searchSource(), toast()], [kept, '<span>' + NOTE + '</span>'], state);
      }
      // Without its add-on a service finds nothing, and the results say what to do about it.
      if (state === 'on') return;
      for (const [id, name] of [['spotify', 'Spotify'], ['soundcloud', 'SoundCloud']]) {
        const line = 'Nothing from ' + name + '. ' + (state === 'off' ? 'Turn on' : 'Install') + ' the ' + name + ' add-on in Settings to search it. Try All sources.';
        pickSource(id);
        assert.ok(plain(viewSearch('zzzz')).includes(line), name + ' ' + state);
      }
    });
    assert.deepEqual(env.take(), []);
  }
  resetAddons();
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

test('the switch for artist art is on a Mac as it is on Windows, off until the listener says yes', () => {
  const rows = () => rowNamed(sectionHtml('integrations'), 'Apple Music artist art').map(row => row.html);
  for (const answer of [null, true, false]) {
    settings({ ...MAC_APP, appleArtistLook: answer });
    const mac = onMac(rows);
    assert.equal(mac.length, 1, answer + ' on a Mac');
    assert.match(mac[0], new RegExp('class="ktile applemusic"[^]*role="switch" data-set="appleArtistLook" aria-checked="' + (answer === true) + '"'));
    assert.doesNotMatch(mac[0], / disabled|data-locked/);
    assert.deepEqual(mac, rows(), answer + ' on Windows');
    env.take();
    onMac(() => settingControl({ dataset: { set: 'appleArtistLook' }, disabled: false, getAttribute: () => 'switch', setAttribute() {} }));
    assert.deepEqual(env.take(), [['setSetting', { key: 'appleArtistLook', value: answer !== true }]]);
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
  // Second in each line: the words that offer the add-ons for the music services, on both.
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
    assert.equal(mac.includes('>Open Accounts</button>'), services.length > 0, sentences[0]);
    for (const part of services) assert.equal(mac.split(part).length, 2, part);
    assert.equal(mac.replace(/([Tt]his) Mac\b/g, '$1 PC'), windows, sentences[0]);
  }
  // Every line about the folder.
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

test('on a Mac nothing of Soloist shows until the add-on for Spotify is installed, as on Windows', () => {
  settings(MAC_APP);
  // What the app answers for a listener whom Spotify refuses and who has nothing of Soloist yet.
  const view = { state: 'notSetUp', useSoloist: true, program: false, keySaved: false, paired: false, refused: true, needsSetup: true };
  const signedIn = { ...SPOTIFY, account: { state: 'signedIn', display: 'Someone' } };
  resetAddons();
  resetSoloist();
  env.take();
  onMac(() => {
    onBridge({ op: 'addons', payload: { addons: ADDONS, can_check_updates: true } });
    onBridge({ op: 'soloist', payload: view });
    assert.equal(env.el('#soloist').open, false);
    assert.doesNotMatch(sectionHtml('accounts'), /Soloist/);
    // Installed: the row is under Spotify's, and the guide opens for the refused account.
    env.take();
    onBridge({ op: 'addons', payload: { addons: [signedIn, ADDONS[1]], can_check_updates: true } });
    assert.equal(env.el('#soloist').open, true);
    const accounts = sectionHtml('accounts'), [spotify] = rowNamed(accounts, 'Spotify');
    assert.equal(spotify.buttons[0], 'Set up Soloist, Spotify\'s own player. Spotify refused to play a song here., needs you');
    assert.match(spotify.html, /data-act="solSetup"/);
    assert.doesNotMatch(accounts, ABOUT_WINDOWS);
    assert.match(env.el('#soloistBody').innerHTML, /soloist_release_osx_arm64\.tar\.gz/);
    assert.doesNotMatch(env.el('#soloistBody').innerHTML, ABOUT_WINDOWS);
    // Uninstalled, but Soloist could not be deleted with it: the row of Spotify says so and has the way to try again.
    onBridge({ op: 'addons', payload: { addons: ADDONS, can_check_updates: true } });
    onBridge({ op: 'soloist', payload: { ...view, refused: false, needsSetup: false, keySaved: true, problem: 'removeFailed' } });
    const [left] = rowNamed(sectionHtml('accounts'), 'Spotify');
    assert.deepEqual([left.marks, left.lines[0], left.buttons], [[RISKS.Spotify], 'Not installed', ['Remove', 'Install Spotify']]);
    assert.match(left.lines[1], /couldn't remove Soloist, so your key may still be on this Mac/);
    assert.equal(left.lines.length, 2);
  });
  env.el('#soloist').close();
  resetSoloist();
  resetAddons();
  env.take();
});

test('no screen on a Mac speaks of Windows or has a working control for what is missing', () => {
  onBridge({ op: 'library', payload: MUSIC });
  settings({ ...MAC_APP, watchFolders: true, audioOutput: { selected: '', devices: [], webFallback: [], quality: { exclusive: false, sampleRate: 'source', bitDepth: 'source', resampler: 'balanced' }, path: { sourceRate: 44100, streamRate: 48000, mode: 'shared' } } });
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
  // The add-ons for Spotify and SoundCloud as they are offered, off, waiting for a sign-in and connected.
  const on = account => [{ ...SPOTIFY, account }, { ...ADDONS[1], ...SIGNED_OUT, account }];
  for (const [state, addons] of Object.entries({ offered: ADDONS, off: ADDONS.map(a => ({ ...a, state: 'off' })), 'signed out': on({ state: 'signedOut' }), connected: on({ state: 'signedIn', display: 'Someone' }) })) {
    resetAddons();
    onBridge({ op: 'addons', payload: { addons } });
    env.take();
    const mac = onMac(screens), asked = env.take();
    // A search for lyrics asks for the ones in the files, which a Mac has.
    if (state === 'offered') assert.deepEqual(asked.filter(([op]) => op !== 'lyricsSearch'), [], 'looking at the screens asks the app for nothing else');
    for (const [name, html] of Object.entries(mac)) {
      assert.ok(html.length > 100, name + ' is drawn, ' + state);
      assert.doesNotMatch(html, ABOUT_WINDOWS, name + ', ' + state);
      assert.deepEqual(working(html), [], name + ', ' + state);
    }
  }
  // With the helper for Apple Music the page has them, so the list above looks at the right things.
  onBridge({ op: 'appleStatus', payload: { state: 'signedOut', click: 1 } });
  assert.deepEqual(Object.entries(onMac(screens)).flatMap(([name, html]) => working(html).length ? [name] : []), ['settings accounts']);
  AP.status = null;
  resetAddons();
  onBridge({ op: 'snapshot', payload: { state: 'closed' } });
  store.likes.delete(localId(1));
  H.settings = null;
  env.take();
});
