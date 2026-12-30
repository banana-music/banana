// Keyboard shortcuts: one catalog drives Settings and the shortcut sheet, the resolver gates every chord,
// lists handle Home/End/Page keys, and the L shortcut likes Apple catalog songs on this PC through the shared path.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { installEnv, onMac } from './env.mjs';

const env = installEnv();
const { isMacPlatform, shortcutGroups, shortcutSheetHtml, keysHtml, resolveShortcut, shortcutContext, isTypingTarget, listTargetIndex, LIST_PAGE, LIST_KEYS, openShortcutSheet, closeShortcutSheet, bindShortcutSheet } = await import('../../ui/js/shortcuts.js');
const { S, Lib, store } = await import('../../ui/js/state.js');
const { likeCurrentShortcut } = await import('../../ui/js/actions.js');

const read = rel => readFileSync(new URL('../../' + rel, import.meta.url), 'utf8');
const MAIN = read('ui/js/main.js');
const ITEMS = groups => groups.flatMap(g => g.items);
const itemOf = (groups, id) => ITEMS(groups).find(it => it.id === id);
const displays = (it, id) => itemOf(it, id).keys.map(k => k.display);
const ev = (key, extra = {}) => ({ key, code: '', ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, ...extra });
const OPEN = { editing: false, menuOpen: false, dialogOpen: false, inTab: false, inArrowList: false, onControl: false };

test('the shortcut catalog uses platform-specific Ctrl/Cmd and Alt labels', () => {
 assert.equal(isMacPlatform({ platform: 'MacIntel' }), true);
 assert.equal(isMacPlatform({ platform: 'Win32' }), false);
 assert.equal(isMacPlatform({ platform: 'Linux x86_64' }), false);
 assert.equal(isMacPlatform({ userAgentData: { platform: 'macOS' } }), true);
 assert.equal(isMacPlatform({ userAgent: 'Mozilla/5.0 (Windows NT 10.0)' }), false);
 assert.equal(isMacPlatform(null), false);
 assert.equal(isMacPlatform({}), false);

 const win = shortcutGroups(false), mac = shortcutGroups(true);
 assert.deepEqual(displays(win, 'search'), [['Ctrl', 'K'], ['/']]);
 assert.deepEqual(displays(mac, 'search'), [['⌘', 'K'], ['/']]);
 assert.deepEqual(displays(win, 'find'), [['Ctrl', 'F']]);
 assert.deepEqual(displays(mac, 'find'), [['⌘', 'F']]);
 assert.deepEqual(displays(win, 'next'), [['Ctrl', '→']]);
 assert.deepEqual(displays(mac, 'next'), [['⌘', '→']]);
 assert.deepEqual(displays(win, 'prev'), [['Ctrl', '←']]);
 assert.deepEqual(displays(mac, 'prev'), [['⌘', '←']]);
 assert.deepEqual(displays(win, 'shuffle'), [['Ctrl', 'S']]);
 assert.deepEqual(displays(mac, 'shuffle'), [['⌘', 'S']]);
 assert.deepEqual(displays(win, 'repeat'), [['Ctrl', 'R']]);
 assert.deepEqual(displays(mac, 'repeat'), [['⌘', 'R']]);
 assert.deepEqual(displays(win, 'panel'), [['Alt', 'Shift', 'R']]);
 assert.deepEqual(displays(mac, 'panel'), [['⌥', '⇧', 'R']]);
 assert.deepEqual(displays(win, 'queue'), [['Alt', 'Shift', 'Q']]);
 assert.deepEqual(displays(mac, 'queue'), [['⌥', '⇧', 'Q']]);
 assert.deepEqual(displays(win, 'settings'), [['Ctrl', ',']]);
 assert.deepEqual(displays(mac, 'settings'), [['⌘', ',']]);
 assert.deepEqual(displays(win, 'help'), [['?']]);
 assert.deepEqual(displays(win, 'mute'), [['M']]);
 assert.deepEqual(displays(win, 'like'), [['L']]);
 assert.deepEqual(displays(win, 'back'), [['Alt', '←']]);
 assert.deepEqual(displays(mac, 'back'), [['⌥', '←']]);
 assert.deepEqual(displays(win, 'listMove'), [['↑'], ['↓']]);
 assert.deepEqual(displays(win, 'listEnds'), [['Home'], ['End']]);
 assert.deepEqual(displays(win, 'listPage'), [['Page Up'], ['Page Down']]);

 assert.deepEqual(displays(win, 'context'), [['Menu'], ['Shift', 'F10']]);
 assert.deepEqual(displays(mac, 'context'), [['⌃', 'Return']], 'a Mac has no Menu key, and its F10 needs fn');
 assert.deepEqual(displays(mac, 'placeSongs'), [['⌘', '⇧', 'Return']]);
 assert.match(keysHtml(itemOf(mac, 'context').keys), /aria-label="Control plus Return"/);
 const range = ' toggles a song. Shift+Up or Shift+Down selects a range.';
 assert.equal(itemOf(win, 'selectAll').desc, 'Ctrl+Space' + range);
 assert.equal(itemOf(mac, 'selectAll').desc, 'Shift+Space' + range, 'macOS takes Ctrl+Space and Cmd+Space');

 const all = ITEMS(win);
 assert.deepEqual(displays(win, 'placeSongs'), [['Ctrl', 'Shift', 'Enter']]);
 assert.deepEqual(displays(win, 'lyricsTiming'), [['['], [']']]);
 assert.equal(all.length, 29);
 for (const it of all) {
  assert.ok(it.label, 'label for ' + it.id);
  assert.ok(it.keys.length >= 1 && it.keys.every(c => c.display.length >= 1 && c.spoken.length === c.display.length), 'keys for ' + it.id);
 }
 for (const it of ITEMS(mac)) for (const combo of it.keys) {
  assert.ok(!combo.display.some(k => k === 'Ctrl' || k === 'Alt' || k === 'Shift'), it.id + ' keeps Windows modifier words on macOS');
 }
 assert.match(keysHtml(itemOf(win, 'next').keys), /aria-label="Ctrl plus →"/);
 assert.match(keysHtml(itemOf(mac, 'search').keys), /aria-label="Command plus K or \/"/);
 assert.match(keysHtml(itemOf(mac, 'search').keys), /<kbd class="kbd">⌘<\/kbd><kbd class="kbd">K<\/kbd>/);
 assert.match(keysHtml(itemOf(mac, 'panel').keys), /aria-label="Option plus Shift plus R"/);
});

test('the shortcut sheet lists every catalog item with keycaps and no inline code', () => {
 for (const mac of [false, true]) {
  const html = shortcutSheetHtml(mac), groups = shortcutGroups(mac), items = ITEMS(groups);
  assert.match(html, /<h2 id="shortcutTitle">Keyboard shortcuts<\/h2>/);
  assert.match(html, /data-act="closeShortcuts" aria-label="Close keyboard shortcuts"/);
  for (const g of groups) {
   assert.ok(html.includes('aria-label="' + g.title + '"'), g.title);
   for (const it of g.items) {
    assert.ok(html.includes('data-shortcut="' + it.id + '"'), it.id);
    assert.ok(html.includes(it.label), it.label);
   }
  }
  const keycaps = items.reduce((n, it) => n + it.keys.reduce((m, c) => m + c.display.length, 0), 0);
  assert.equal((html.match(/<kbd class="kbd">/g) || []).length, keycaps);
  assert.doesNotMatch(html, /\sstyle=|\son[a-z]+=|<script/i);
  if (mac) { assert.ok(html.includes('⌘')); assert.ok(!html.includes('>Ctrl<')); }
  else { assert.ok(html.includes('>Ctrl<')); }
 }
});

test('on a Mac a key with Control and Command is left to the menus, where F is full screen; on Windows nothing changes', () => {
 const both = { ctrlKey: true, metaKey: true };
 assert.equal(resolveShortcut(ev('f', both), OPEN), 'find');
 onMac(() => {
  for (const key of ['f', 'k', 's', 'r', 'ArrowRight', '?']) assert.equal(resolveShortcut(ev(key, both), OPEN), null, key);
  assert.equal(resolveShortcut(ev('f', { metaKey: true }), OPEN), 'find');
 });
});

test('the resolver covers every app-wide shortcut and stays quiet while typing, in menus or in tabs', () => {
 assert.equal(resolveShortcut(ev('k', { ctrlKey: true }), OPEN), 'search');
 assert.equal(resolveShortcut(ev('K', { metaKey: true }), OPEN), 'search');
 assert.equal(resolveShortcut(ev('f', { ctrlKey: true }), OPEN), 'find');
 assert.equal(resolveShortcut(ev('F', { metaKey: true }), OPEN), 'find');
 assert.equal(resolveShortcut(ev('s', { ctrlKey: true }), OPEN), 'shuffle');
 assert.equal(resolveShortcut(ev('S', { metaKey: true }), OPEN), 'shuffle');
 assert.equal(resolveShortcut(ev('r', { ctrlKey: true }), OPEN), 'repeat');
 assert.equal(resolveShortcut(ev('R', { metaKey: true }), OPEN), 'repeat');
 assert.equal(resolveShortcut(ev('m'), OPEN), 'mute');
 assert.equal(resolveShortcut(ev('M', { shiftKey: true }), OPEN), 'mute');
 assert.equal(resolveShortcut(ev('l'), OPEN), 'like');
 assert.equal(resolveShortcut(ev('L', { shiftKey: true }), OPEN), 'like');
 assert.equal(resolveShortcut(ev('/'), OPEN), 'search');
 assert.equal(resolveShortcut(ev('?', { shiftKey: true }), OPEN), 'help');
 assert.equal(resolveShortcut(ev(' '), OPEN), 'playPause');
 assert.equal(resolveShortcut(ev(' '), { ...OPEN, onControl: true }), null, 'Space belongs to the focused button or link');
 assert.equal(resolveShortcut(ev('ArrowDown'), OPEN), null, 'bare Down is not a playback shortcut');
 assert.equal(resolveShortcut(ev('ArrowUp'), OPEN), null, 'bare Up is not a playback shortcut');
 const mainTarget = { id: 'main', tagName: 'MAIN', isContentEditable: false, closest: () => null };
 assert.equal(resolveShortcut(ev('ArrowDown'), shortcutContext(mainTarget)), null, 'ArrowDown on #main scrolls instead of skipping songs');
 assert.equal(resolveShortcut(ev('ArrowUp'), shortcutContext(mainTarget)), null, 'ArrowUp on #main scrolls instead of skipping songs');
 assert.equal(resolveShortcut(ev('ArrowDown'), { ...OPEN, inArrowList: true }), null, 'list rows keep the arrows');
 assert.equal(resolveShortcut(ev('ArrowUp'), { ...OPEN, inArrowList: true }), null);
 assert.equal(resolveShortcut(ev('ArrowRight', { ctrlKey: true }), OPEN), 'next');
 assert.equal(resolveShortcut(ev('ArrowLeft', { metaKey: true }), OPEN), 'prev');
 assert.equal(resolveShortcut(ev('ArrowRight', { ctrlKey: true }), { ...OPEN, inArrowList: true }), 'next', 'the Ctrl/Cmd arrows still skip songs from a row');
 assert.equal(resolveShortcut(ev('®', { altKey: true, shiftKey: true, code: 'KeyR' }), OPEN), 'togglePanel', 'macOS Option+Shift+R reports the KeyR code');
 assert.equal(resolveShortcut(ev('œ', { altKey: true, shiftKey: true, code: 'KeyQ' }), OPEN), 'focusQueue', 'macOS Option+Shift+Q reports the KeyQ code');
 assert.equal(resolveShortcut(ev('ArrowLeft', { altKey: true }), OPEN), 'back');
 assert.equal(resolveShortcut(ev('ArrowRight', { altKey: true }), OPEN), 'fwd');
 assert.equal(resolveShortcut(ev('ArrowLeft', { altKey: true, ctrlKey: true }), OPEN), null);
 assert.equal(resolveShortcut(ev('f'), OPEN), 'fullscreen', 'F shows or leaves full screen Now playing');
  assert.equal(resolveShortcut(ev('F', { shiftKey: true }), OPEN), 'fullscreen');
  for (const bad of [ev('k'), ev('s'), ev('r'), ev('x', { ctrlKey: true }), ev('f', { altKey: true }), ev('k', { ctrlKey: true, shiftKey: true }), ev('?', { ctrlKey: true, altKey: true }), ev('Enter'), ev('Escape')]) assert.equal(resolveShortcut(bad, OPEN), null, 'unhandled key ' + JSON.stringify(bad.key));
 for (const gate of ['editing', 'menuOpen', 'dialogOpen', 'inTab']) {
  const blocked = { ...OPEN, [gate]: true };
  for (const e of [ev('k', { ctrlKey: true }), ev('f', { ctrlKey: true }), ev('s', { ctrlKey: true }), ev('r', { ctrlKey: true }), ev('m'), ev('l'), ev('f'), ev('?', { shiftKey: true }), ev(' '), ev('ArrowDown'), ev('ArrowUp', { altKey: true })]) assert.equal(resolveShortcut(e, blocked), null, gate + ' blocks ' + e.key);
 }
 assert.equal(resolveShortcut(ev('m', { repeat: true }), OPEN), null);
 assert.equal(resolveShortcut(ev('m', { isComposing: true }), OPEN), null);
 assert.equal(resolveShortcut(ev('m', { defaultPrevented: true }), OPEN), null);
});

test('shortcutContext recognizes typing fields, controls, menu/tab targets and queue rows', () => {
 assert.equal(isTypingTarget({ tagName: 'INPUT', isContentEditable: false, closest: () => null }), true);
 assert.equal(isTypingTarget({ tagName: 'TEXTAREA', isContentEditable: false, closest: () => null }), true);
 assert.equal(isTypingTarget({ tagName: 'SELECT', isContentEditable: false, closest: () => null }), true);
 assert.equal(isTypingTarget({ tagName: 'DIV', isContentEditable: true, closest: () => null }), true);
 assert.equal(isTypingTarget({ tagName: 'SPAN', isContentEditable: false, closest: sel => sel.includes('contenteditable') ? {} : null }), true, 'a child inside a contenteditable title is typing');
 assert.equal(isTypingTarget({ tagName: 'BODY', isContentEditable: false, closest: () => null }), false);
 assert.equal(isTypingTarget(null), false);

 const target = hit => ({ tagName: 'DIV', closest: sel => hit(sel) ? {} : null });
 const button = shortcutContext(target(sel => sel.includes('button')));
 assert.deepEqual(button, { editing: false, menuOpen: false, dialogOpen: false, inTab: false, inArrowList: false, onControl: true });
 assert.equal(shortcutContext(target(sel => sel.includes('tablist'))).inTab, true);
 assert.equal(shortcutContext(target(sel => sel.includes('.uprow'))).inArrowList, true);
 assert.equal(shortcutContext(target(sel => sel.includes('.rz-handle'))).inArrowList, true);
 assert.equal(shortcutContext(target(sel => sel.includes('input, textarea'))).editing, true);
 assert.equal(shortcutContext(target(() => false), { menuOpen: true }).menuOpen, true);
 assert.equal(shortcutContext(null).editing, false);

 // Handoff keys keep their own behaviour: the seek/volume sliders own arrows, Home and End; Alt+Arrow on a playlist row
 // belongs to sidebar reordering (Up/Down passthrough) while Alt+Left/Right stays Back/Forward elsewhere.
 const slider = shortcutContext(target(sel => sel.includes('[role=slider]') || sel.includes('#seek')));
 assert.equal(slider.inArrowList, true);
 assert.equal(slider.onControl, true);
 for (const key of ['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'Home', 'End', 'PageUp', 'PageDown', ' ']) assert.equal(resolveShortcut(ev(key), slider), null, 'slider key ' + key);
 assert.equal(resolveShortcut(ev('ArrowRight', { ctrlKey: true }), slider), 'next', 'Ctrl/Cmd+arrow still skips songs from a slider');
 assert.equal(resolveShortcut(ev('ArrowDown', { altKey: true }), OPEN), null, 'Alt+Down passes through to sidebar playlist reordering');
 assert.equal(resolveShortcut(ev('ArrowUp', { altKey: true }), OPEN), null, 'Alt+Up passes through to sidebar playlist reordering');
 assert.equal(resolveShortcut(ev('ArrowLeft', { altKey: true }), OPEN), 'back');
 assert.equal(resolveShortcut(ev('ArrowRight', { altKey: true }), OPEN), 'fwd');

 // Wiring: the sheet and resolver are connected, and the page keeps the typing guard in front of every shortcut.
 assert.match(MAIN, /bindShortcutSheet\(\);/);
 assert.match(MAIN, /const action = resolveShortcut\(e, shortcutContext\(t, \{dialogOpen: !!document\.querySelector\('dialog\[open\]'\), menuOpen: !\$\('#menu'\)\.hidden\}\)\);/);
 assert.match(MAIN, /if \(isTypingTarget\(t\)\) return;\n[^]*?const action = resolveShortcut\(e, shortcutContext\(t, \{dialogOpen: !!document\.querySelector\('dialog\[open\]'\), menuOpen: !\$\('#menu'\)\.hidden\}\)\);/);
 assert.ok(MAIN.indexOf('const action = resolveShortcut(') < MAIN.indexOf('if (rowTypeAheadKey(t, e)) return;'), 'shortcuts resolve before focused-row type-ahead');
 assert.equal(resolveShortcut(ev('m'), shortcutContext(target(() => false), { dialogOpen: true })), null, 'a dialog stops shortcuts behind it');
 assert.equal(resolveShortcut(ev('m'), shortcutContext(target(() => false), { menuOpen: true })), null, 'an open menu stops shortcuts behind it');
 assert.match(MAIN, /\[role=slider\]/, 'the handoff slider keys stay documented next to the shortcut layer');
 assert.match(MAIN, /initSliders\(\);/);
 assert.match(MAIN, /if \(isSettingsShortcut\(e\)\) \{ e\.preventDefault\(\); settingsOpen \? closeSettings\(\) : openSettings\(\); return; \}/, 'Ctrl+, keeps working from the search box and Settings fields');
 assert.match(MAIN, /\$\('#shortcutHelpBtn'\)\.innerHTML = icon\('help', 2\);/);
 assert.match(MAIN, /case 'shortcutHelp': openShortcutSheet\(\); break;/);
 assert.match(MAIN, /case 'closeShortcuts': closeShortcutSheet\(\); break;/);
 assert.match(read('ui/js/player/nowplaying.js'), /<div class="uplist" role="list" aria-labelledby="uph" tabindex="-1">/);
 assert.match(read('ui/index.html'), /<dialog id=shortcuts aria-labelledby=shortcutTitle><\/dialog>/);
 assert.match(read('ui/styles/controls.css'), /\.topbar \.help\+\.gear\{margin-left:0\}/);
 assert.match(read('ui/styles/settings.css'), /\.sheetwin\{display:flex;flex-direction:column;width:min\(700px,calc\(var\(--ui-view-w,100vw\) - 48px\)\)/);
});

test('list navigation handles arrows, Home, End and Page keys with clamping', () => {
 assert.equal(listTargetIndex(0, 10, 'ArrowDown'), 1);
 assert.equal(listTargetIndex(9, 10, 'ArrowDown'), 9);
 assert.equal(listTargetIndex(0, 10, 'ArrowUp'), 0);
 assert.equal(listTargetIndex(5, 10, 'Home'), 0);
 assert.equal(listTargetIndex(0, 10, 'End'), 9);
 assert.equal(listTargetIndex(0, 10, 'PageDown'), LIST_PAGE);
 assert.equal(listTargetIndex(9, 10, 'PageUp'), 9 - LIST_PAGE);
 assert.equal(listTargetIndex(2, 10, 'PageDown', 4), 6);
 assert.equal(listTargetIndex(1, 3, 'PageDown', 6), 2);
 assert.equal(listTargetIndex(0, 10, 'PageUp'), 0);
 assert.equal(listTargetIndex(0, 0, 'ArrowDown'), -1);
 assert.equal(listTargetIndex(-1, 3, 'ArrowDown'), -1);
 assert.equal(listTargetIndex(5, 3, 'ArrowDown'), -1);
 assert.equal(listTargetIndex(1, 3, 'Enter'), -1);
 assert.deepEqual(LIST_KEYS, ['ArrowUp', 'ArrowDown', 'Home', 'End', 'PageUp', 'PageDown']);
 assert.match(MAIN, /moveRowFocus\(rows, rowEntry\(t\), e\.key\)/);
 assert.match(MAIN, /moveRowFocus\(rows, upRow, e\.key\)/);
 assert.match(MAIN, /if \(npShown\(\) && first\) \{ first\.focus\(\{preventScroll: true\}\); return true; \}/);
 assert.match(MAIN, /case 'togglePanel': showPanel\(!npShown\(\)\); return true;/);
 assert.match(MAIN, /if \(!npNarrow\(\)\) \{ setSetting\('showNowPlaying', on\); return; \}/);
});

test('the shortcut sheet opens, refuses a second copy and closes through its dialog', () => {
 const d = env.el('#shortcuts'); d.open = false;
 bindShortcutSheet();
 assert.equal(openShortcutSheet(), true);
 assert.equal(d.open, true);
 assert.match(d.innerHTML, /<h2 id="shortcutTitle">Keyboard shortcuts<\/h2>/);
 assert.equal(openShortcutSheet(), false, 'already open');
 closeShortcutSheet();
 assert.equal(d.open, false);
});

test('the L shortcut likes Apple catalog and SoundCloud songs on this PC and leaves unresolved entries alone', () => {
 const catalog = 'shortcut-like-43', appleId = 'apple:' + catalog, uploadId = 'apple:shortcut-upload-43', scId = 'sc:shortcut-43';
 const oldCur = S.cur;
 try {
  for (const k of Object.keys(store.appleLikes)) delete store.appleLikes[k];
  Lib.songs.set(appleId, { id: appleId, apple: true, title: 'Catalog Song', artistName: 'Artist', albumName: 'Album', durationMs: 1000, identity: { catalog } });
  S.cur = { key: 1, song: appleId };
  assert.equal(likeCurrentShortcut(), true);
  assert.equal(store.appleLikes[catalog].catalog, catalog);
  assert.match(env.el('#toast').innerHTML, /Added to Liked songs on this PC/);
  assert.equal(likeCurrentShortcut(), true);
  assert.equal(catalog in store.appleLikes, false);
  assert.match(env.el('#toast').innerHTML, /Removed from Liked songs/);

  Lib.songs.set(uploadId, { id: uploadId, apple: true, title: 'Upload', identity: { catalog: 123 }, durationMs: 1000 });
  S.cur = { key: 2, song: uploadId };
  assert.equal(likeCurrentShortcut(), false, 'an unresolved Apple item has no catalog id to like');
  assert.equal(Object.keys(store.appleLikes).length, 0);

  Lib.songs.set(scId, { id: scId, sc: { link: 'https://soundcloud.com/a/b' }, title: 'SoundCloud item' });
  S.cur = { key: 3, song: scId };
  assert.equal(likeCurrentShortcut(), true);
  assert.equal(store.scLikes['https://soundcloud.com/a/b'].title, 'SoundCloud item');
  assert.equal(likeCurrentShortcut(), true);
  assert.deepEqual(store.scLikes, {});
  Lib.songs.set(scId, { id: scId, sc: { link: 'https://soundcloud.com/a/sets/b' }, title: 'SoundCloud playlist' });
  assert.equal(likeCurrentShortcut(), false, 'a playlist is not a song');

  const spotifyId = 'spotify:shortcut-43';
  Lib.songs.set(spotifyId, { id: spotifyId, title: 'Spotify track', identity: { addon: { source: 'spotify', id: 'track-43' } } });
  S.cur = { key: 4, song: spotifyId };
  env.el('#toast').innerHTML = '';
  assert.equal(likeCurrentShortcut(), false, 'an add-on song cannot be liked');
  assert.equal(env.el('#toast').innerHTML, '', 'no toast is shown for an add-on song');
  assert.equal(store.likes.has(spotifyId), false);
  Lib.songs.delete(spotifyId);
 } finally {
  S.cur = oldCur;
  for (const id of [appleId, uploadId, scId]) Lib.songs.delete(id);
  for (const k of Object.keys(store.appleLikes)) delete store.appleLikes[k];
 }
});

test('the page leaves the media keys to the app, so one press does one thing', () => {
 for (const key of ['MediaPlayPause', 'MediaPlay', 'MediaPause', 'MediaStop', 'MediaTrackNext', 'MediaTrackPrevious']) {
  assert.equal(resolveShortcut({ key, code: key }, {}), null, key);
 }
 const files = readdirSync(new URL('../../ui/js/', import.meta.url), { recursive: true }).filter(file => file.endsWith('.js'));
 assert.ok(files.length > 50);
 for (const file of files) assert.doesNotMatch(read('ui/js/' + file.replaceAll('\\', '/')), /mediaSession|['"]Media(Play|Pause|Stop|Track)/, file);
});
