// Color themes from the listener's PC: what the page takes from the host, live switching, the accent from the album cover on
// top, and the way back to Banana's own colors when a theme is gone.
import { afterEach, test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { installEnv } from './env.mjs';

const env = installEnv();
const vars = new Map();
document.documentElement.style = { setProperty: (k, v) => vars.set(k, v), removeProperty: k => vars.delete(k) };
const { cleanThemes, themeChoices, themesNote } = await import('../../ui/js/logic/themes.js');
const { BLACKOUT, BLACKOUT_FILE } = await import('../../ui/js/logic/blackout.js');
const { CHRISTMAS, CHRISTMAS_FILE } = await import('../../ui/js/logic/christmas.js');
const { activeTheme, lookForThemes, openThemesFolder, themeKey, themeOptions } = await import('../../ui/js/themes.js');
const { applySettings } = await import('../../ui/js/appearance.js');
const { onBridge } = await import('../../ui/js/host.js');
const { sectionHtml, setSetting } = await import('../../ui/js/views/settings.js');
const { DEFAULT_SETTINGS, Lib, S, store } = await import('../../ui/js/state.js');
const read = path => readFileSync(new URL('../../' + path, import.meta.url), 'utf8');

const theme = (id, colors, extra = {}) => ({ id, name: id[0].toUpperCase() + id.slice(1), author: 'Someone', version: '1.0', base: 'dark', colors, ...extra });
const arrive = (themes, refused = [], more = false) => onBridge({ op: 'themes', payload: { themes, refused, more } });
const SEA = theme('sea', { '--bg': '#001020', '--accent': '#5fd3c4', '--accent-soft': '#5fd3c426' });
const DAY = theme('day', { '--bg': '#ffffff' }, { base: 'light' });
const own = () => [...vars].filter(([k]) => !k.startsWith('--ui-')).sort();
const windowThemes = () => env.take().filter(([op]) => op === 'windowTheme').map(([, p]) => p.light);

afterEach(() => { Object.assign(store.settings, DEFAULT_SETTINGS); S.cur = null; arrive([]); applySettings(); env.take(); });

test('only names of variables and hex colors get in', () => {
 const bad = cleanThemes({ themes: [
  theme('sea', { '--bg': '#001020', '--s1': 'red', '--s2': 'url(x)', '--s3': '#12345', '--s4': 7, 'color': '#001020', '--BG': '#001020', '--s5': '#001020;}', '--b1': '#0010208' }),
  theme('../up', {}), theme('Sea', {}), theme('a'.repeat(41), {}), null, 'x', { id: 5 }
 ], refused: [null, { folder: 'x', problem: 'badId' }], more: 'yes' });
 assert.deepEqual(bad.themes.map(t => [t.id, t.colors]), [['sea', [['--bg', '#001020']]]]);
 assert.deepEqual(bad.refused, [{ folder: 'x', problem: 'badId', detail: '' }]);
 assert.equal(bad.more, false);
 for (const nothing of [null, undefined, 'x', 5, {}, { themes: 'x', refused: 3 }]) assert.deepEqual(cleanThemes(nothing), { themes: [], refused: [], more: false });
});

test('picking a theme changes the page at once, and Banana\'s own colors come back whole', () => {
 applySettings();
 const before = own();
 arrive([SEA, DAY]);
 assert.deepEqual(own(), before, 'an installed theme does nothing until it is picked');
 assert.equal(env.classes.has('themed'), false);
 env.take();
 setSetting('themePack', 'sea');
 assert.deepEqual(own(), Object.entries(SEA.colors).sort());
 assert.equal(env.classes.has('themed'), true);
 const key = themeKey();
 // The other theme takes every color of the first one away, and its light base is told to the window.
 assert.deepEqual(windowThemes(), []);
 setSetting('themePack', 'day');
 assert.deepEqual(own(), [['--bg', '#ffffff']]);
 assert.equal(env.classes.has('light'), true);
 assert.deepEqual(windowThemes(), [true]);
 assert.notEqual(themeKey(), key, 'what the page draws itself is drawn again');
 setSetting('themePack', '');
 assert.deepEqual(own(), before);
 assert.equal(env.classes.has('light'), false);
 assert.equal(env.classes.has('themed'), false);
 assert.equal(themeKey(), '');
 assert.deepEqual(windowThemes(), [false]);
});

test('the choice under Theme waits while a color theme is on', () => {
 store.settings.theme = 'light';
 arrive([SEA]);
 setSetting('themePack', 'sea');
 assert.equal(env.classes.has('light'), false, 'the base of the theme counts');
 const html = sectionHtml('appearance');
 assert.match(html, /data-set="theme" data-val="dark" aria-checked="true"[^>]* disabled data-locked="true"/);
 assert.match(html, /The color theme decides this\./);
 assert.match(html, /aria-label="From the theme"/);
 setSetting('theme', 'system');
 assert.equal(store.settings.theme, 'light', 'a locked choice is not written');
 setSetting('themePack', '');
 assert.equal(env.classes.has('light'), true);
 assert.doesNotMatch(sectionHtml('appearance'), /The color theme decides this|From the theme/);
});

test('From album art works on top of a theme and hands its accent back', () => {
 arrive([SEA]);
 setSetting('themePack', 'sea');
 Lib.songs.set('t1', { id: 't1', title: 'T', artistName: 'A', albumName: '', durationMs: 1000, transient: true, art: null });
 S.cur = { key: 1, song: 't1' };
 setSetting('accent', 'art');
 assert.match(vars.get('--accent'), /^rgb\(/);
 assert.match(vars.get('--accent-text'), /^rgb\(/);
 assert.equal(vars.get('--bg'), '#001020');
 setSetting('accent', 'banana');
 assert.deepEqual(own(), Object.entries(SEA.colors).sort());
 Lib.songs.delete('t1');
});

test('a theme that goes away or breaks gives way to Banana\'s own colors, says why, and returns', () => {
 store.settings.theme = 'light';
 arrive([SEA]);
 setSetting('themePack', 'sea');
 arrive([]);
 assert.equal(activeTheme(), null);
 assert.deepEqual(own(), []);
 assert.equal(env.classes.has('light'), true, 'the built-in choice counts again');
 let html = sectionHtml('appearance');
 assert.match(html, /the theme &quot;sea&quot; is not in that folder any more/);
 assert.match(html, /data-drop="themePack" data-value="sea"[\s\S]*?>sea \(not available\)<\/span>/);
 assert.equal(store.settings.themePack, 'sea', 'the choice is kept');
 arrive([], [{ folder: 'sea', problem: 'lowContrast', detail: '--text' }]);
 html = sectionHtml('appearance');
 assert.match(html, /sea&quot; can.{1,5}t be used: a color would be too hard to see \(--text\)/);
 arrive([SEA]);
 assert.equal(vars.get('--bg'), '#001020');
});

test('a chosen theme with a color that is too hard to see is also said in a message, once', () => {
 const toast = env.el('#toast');
 const refused = detail => [{ folder: 'sea', problem: 'lowContrast', detail }];
 setSetting('themePack', 'sea');
 arrive([SEA]);
 toast.innerHTML = '';
 arrive([], refused('--ring'));
 assert.match(toast.innerHTML, /own colors are on, because the theme &quot;sea&quot; can.{1,5}t be used: a color would be too hard to see \(--ring\)/);
 toast.innerHTML = '';
 arrive([DAY], refused('--ring'));
 assert.equal(toast.innerHTML, '', 'said already');
 arrive([SEA]);
 arrive([], refused('--knob-off'));
 assert.match(toast.innerHTML, /\(--knob-off\)/, 'broken again');
 toast.innerHTML = '';
 arrive([], [{ folder: 'sea', problem: 'badFile' }]);
 arrive([], [{ folder: 'other', problem: 'lowContrast', detail: '--ring' }]);
 assert.equal(toast.innerHTML, '', 'only the chosen theme, only for a color');
});

test('the picker names every theme once and tells about folders that cannot be used', () => {
 const found = cleanThemes({ themes: [theme('a', {}, { name: 'Sea' }), theme('b', {}, { name: 'Sea' }), theme('c', {}, { name: 'Banana' }), theme('d', {}, { name: '<b>' })],
  refused: ['1', '2', '3', '4', '5'].map(folder => ({ folder, problem: folder === '1' ? 'somethingNew' : 'badId' })), more: true });
 assert.deepEqual(themeChoices(found, ''), [['', 'Banana'], ['banana:blackout', 'Blackout'], ['banana:christmas', 'Christmas'], ['a', 'Sea (a)'], ['b', 'Sea (b)'], ['c', 'Banana (c)'], ['d', '<b>']]);
 const note = themesNote(found, '');
 assert.equal(note[0], 'Can\'t use "1": Banana can\'t use it.');
 assert.deepEqual(note.slice(-2), ['And 2 more that can\'t be used.', 'Only the first 24 folders are read.']);
 assert.deepEqual(themesNote(cleanThemes({}), ''), [], 'nothing wrong, nothing said');
 arrive([theme('d', {}, { name: '<b>' })], [{ folder: '<i>', problem: 'badId' }]);
 const html = sectionHtml('appearance');
 assert.ok(themeOptions().some(([id, name]) => id === 'd' && name === '<b>'));
 assert.doesNotMatch(html.replaceAll('<i></i>', ''), /<i>|<b>/);
 // The page has words for every problem the host can name.
 const rust = read('crates/banana-ipc/src/themes.rs'), body = rust.slice(rust.indexOf('pub enum ThemeProblem {')).split('\n}')[0];
 const names = [...body.matchAll(/^    ([A-Z]\w+),/gm)].map(m => m[1][0].toLowerCase() + m[1].slice(1));
 assert.equal(names.length, 9);
 for (const problem of names) assert.notEqual(themesNote(cleanThemes({ refused: [{ folder: 'x', problem }] }), '')[0], note[0].replace('"1"', '"x"'), problem);
});

test('Blackout is there without a folder, blackens the frame and leaves nothing behind', () => {
 arrive([]);
 env.take();
 assert.ok(themeOptions().some(([id, name]) => id === 'banana:blackout' && name === 'Blackout'));
 setSetting('themePack', BLACKOUT.id);
 assert.equal(vars.get('--bg'), '#000000');
 assert.deepEqual(own(), Object.entries(BLACKOUT_FILE.colors).sort());
 assert.equal(env.classes.has('blackout'), true);
 assert.deepEqual(env.take().filter(([op]) => op === 'windowTheme').map(([, p]) => p), [{ light: false, black: true }]);
 assert.doesNotMatch(sectionHtml('appearance'), /not in that folder|not available/);
 // The folder changing has nothing to do with it.
 arrive([SEA]);
 assert.equal(vars.get('--bg'), '#000000');
 setSetting('themePack', 'sea');
 assert.equal(env.classes.has('blackout'), false);
 assert.deepEqual(own(), Object.entries(SEA.colors).sort());
 assert.deepEqual(env.take().filter(([op]) => op === 'windowTheme').map(([, p]) => p), [{ light: false }]);
});

test('Christmas is there without a folder, tells the window, and leaves nothing behind', () => {
 arrive([]);
 applySettings();
 const before = own();
 env.take();
 assert.ok(themeOptions().some(([id, name]) => id === 'banana:christmas' && name === 'Christmas'));
 setSetting('themePack', CHRISTMAS.id);
 assert.deepEqual(own(), Object.entries(CHRISTMAS_FILE.colors).sort());
 assert.equal(env.classes.has('christmas'), true);
 assert.equal(env.classes.has('blackout'), false);
 assert.deepEqual(env.take().filter(([op]) => op === 'windowTheme').map(([, p]) => p), [{ light: false, christmas: true }]);
 setSetting('themePack', BLACKOUT.id);
 assert.equal(env.classes.has('christmas'), false);
 assert.deepEqual(env.take().filter(([op]) => op === 'windowTheme').map(([, p]) => p), [{ light: false, black: true }]);
 setSetting('themePack', '');
 assert.deepEqual(own(), before);
 assert.equal(env.classes.has('christmas'), false);
 assert.deepEqual(env.take().filter(([op]) => op === 'windowTheme').map(([, p]) => p), [{ light: false }]);
});

test('a theme from the folder cannot turn on the Christmas extras', () => {
 const same = theme('christmas', CHRISTMAS_FILE.colors, { christmas: true });
 const found = cleanThemes({ themes: [same, { ...same, id: CHRISTMAS.id }], refused: [] });
 assert.deepEqual(found.themes.map(t => [t.id, 'christmas' in t]), [['christmas', false]]);
 arrive([same]);
 setSetting('themePack', 'christmas');
 assert.equal(env.classes.has('christmas'), false);
});

test('From album art works on top of Christmas, as on Blackout', () => {
 setSetting('themePack', CHRISTMAS.id);
 Lib.songs.set('t1', { id: 't1', title: 'T', artistName: 'A', albumName: '', durationMs: 1000, transient: true, art: null });
 S.cur = { key: 1, song: 't1' };
 setSetting('accent', 'art');
 assert.match(vars.get('--accent'), /^rgb\(/);
 assert.equal(vars.get('--bg'), CHRISTMAS_FILE.colors['--bg']);
 setSetting('accent', 'banana');
 assert.equal(vars.get('--accent'), CHRISTMAS_FILE.colors['--accent']);
 Lib.songs.delete('t1');
});

test('every Christmas rule needs .christmas, and the stylesheet comes after the themes', () => {
 const css = read('ui/styles/christmas.css').replace(/\/\*[^]*?\*\//g, '').replace(/@keyframes[^{]+\{(?:[^{}]*\{[^}]*\})*[^}]*\}/g, '');
 const selectors = [...css.matchAll(/([^{}]+)\{/g)].flatMap(m => m[1].split(/,(?![^(]*\))/)).map(s => s.trim()).filter(Boolean);
 assert.ok(selectors.length > 10);
 // The one rule without it hides the snow, which only the Christmas theme puts on the page.
 for (const s of selectors) if (s !== '.xmas-snow') assert.match(s, /^:root\.christmas(?![\w-])/, s);
 const html = read('ui/index.html');
 assert.ok(html.indexOf('/styles/christmas.css') > html.indexOf('/styles/themes.css'));
});

test('the snow behind the main area rests under the full screen view', () => {
 assert.match(read('ui/styles/christmas.css'), /:root\.christmas \.side\[inert\]~\.xmas-snow>i\{animation-play-state:paused\}/);
 // It hangs on the sidebar: full screen makes that inert, and the snow goes in right before the main area, so after the sidebar.
 assert.match(read('ui/js/player/fullscreen.js'), /const BEHIND = '#app > \.side, /);
 assert.match(read('ui/js/christmas.js'), /app\.insertBefore\(snow\(\), main\)/);
 const html = read('ui/index.html');
 assert.ok(html.indexOf('<nav class=side') > 0 && html.indexOf('<nav class=side') < html.indexOf('id=main'));
});

test('a theme from the folder cannot pass for Blackout or get more than colors', () => {
 const same = theme('blackout', BLACKOUT_FILE.colors, { black: true });
 const found = cleanThemes({ themes: [same, { ...same, id: BLACKOUT.id }], refused: [] });
 assert.deepEqual(found.themes.map(t => [t.id, 'black' in t]), [['blackout', false]]);
 assert.deepEqual(themeChoices(found, '').slice(1), [[BLACKOUT.id, 'Blackout'], [CHRISTMAS.id, 'Christmas'], ['blackout', 'Blackout (blackout)']]);
 arrive([same]);
 setSetting('themePack', BLACKOUT.id);
 const key = themeKey();
 setSetting('themePack', 'blackout');
 assert.equal(env.classes.has('blackout'), false);
 assert.notEqual(themeKey(), key, 'the same colors, but not the same theme');
});

test('a reason the page does not know gets the plain answer, whatever it is called', () => {
 for (const problem of ['__proto__', 'constructor', 'toString', 'new', '']) {
  const note = themesNote(cleanThemes({ refused: [{ folder: 'x', problem }] }), '');
  assert.equal(note[0], 'Can\'t use "x": Banana can\'t use it.', problem);
 }
});

test('the page looks in the folder again when Banana gets the focus, not more than once a second', t => {
 const now = performance.now() + 5000;
 t.mock.method(performance, 'now', () => now);
 lookForThemes(); lookForThemes();
 assert.deepEqual(env.take().filter(([op]) => op === 'requestThemes'), [['requestThemes', undefined]]);
 performance.now.mock.mockImplementation(() => now + 1001);
 lookForThemes();
 assert.equal(env.take().filter(([op]) => op === 'requestThemes').length, 1);
 assert.match(read('ui/js/host.js'), /addEventListener\?\.\('focus', lookForThemes\)/);
});

test('the built-in themes are untouched: every rule for color themes needs .themed', () => {
 const css = read('ui/styles/themes.css').replace(/\/\*[^]*?\*\//g, '');
 const selectors = [...css.matchAll(/([^{}]+)\{/g)].flatMap(m => m[1].split(/,(?![^(]*\))/)).map(s => s.trim()).filter(Boolean);
 assert.ok(selectors.length > 30);
 for (const s of selectors) assert.match(s, /^:root\.themed(?![\w-])/, s);
 assert.ok(read('ui/index.html').indexOf('/styles/themes.css') > read('ui/index.html').indexOf('/styles/responsive.css'), 'last in the cascade');
});

test('the folder button stands before the shop button and only asks the app to open its own folder', () => {
 arrive([]);
 setSetting('themePack', '');
 const html = sectionHtml('appearance');
 assert.match(html, /class="kib bare" data-act="openThemesFolder" aria-label="Open your themes folder" data-tip><svg/);
 assert.doesNotMatch(html, /LOCALAPPDATA/, 'no path on the page any more');
 env.take();
 assert.equal(openThemesFolder(), true);
 assert.deepEqual(env.take(), [['openThemesFolder', undefined]]);
});
