// Full screen, lyrics only: which lines get the screen, how a line is split, and the mode itself (what turns it on, what Esc
// closes, songs without timed lines, a paused song, seeking, the resting top bar). Every line here is made up.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { installEnv, localId, localLibrary } from './env.mjs';
import { installScreen } from './screen.mjs';

const env = installEnv();
globalThis.innerWidth = 1600; globalThis.innerHeight = 1000;

/* Just enough of a page for the line and its letters. */
function page(className = '') {
  const classes = new Set(className.split(' ').filter(Boolean)), attrs = new Map(), style = { setProperty() {}, removeProperty() {} };
  const self = {
    children: [], parent: null, style, hidden: false, textContent: '', dataset: {}, clientWidth: 0, clientHeight: 0, offsetHeight: 0, scrollWidth: 0,
    get className() { return [...classes].join(' '); },
    set className(v) { classes.clear(); for (const c of v.split(' ').filter(Boolean)) classes.add(c); },
    classList: { add: (...c) => c.forEach(x => classes.add(x)), remove: (...c) => c.forEach(x => classes.delete(x)), contains: c => classes.has(c),
      toggle(c, on) { const v = on === undefined ? !classes.has(c) : !!on; if (v) classes.add(c); else classes.delete(c); return v; } },
    setAttribute: (k, v) => attrs.set(k, String(v)), removeAttribute: k => attrs.delete(k), getAttribute: k => attrs.get(k) ?? null,
    appendChild(c) { c.parent = self; self.children.push(c); return c; },
    remove() { if (self.parent) self.parent.children = self.parent.children.filter(c => c !== self); },
    contains: el => el === self || self.children.some(c => c.contains && c.contains(el)),
    focus() { document.activeElement = self; }, addEventListener() {}, querySelector: () => null, querySelectorAll: () => []
  };
  return self;
}
const all = el => el.children.flatMap(c => [c, ...all(c)]);
const parts = { main: page(), line: page(), linestage: page(), queue: page(), art: page(), head: page(), slots: page(), tools: page(), from: page(), lyrics: page() };
parts.queue.hidden = true;
const top = page(), lyricsButton = page(), root = page('fs');
root.hidden = true;
let focusInTop = null, clock = 1000, frame = null;
top.querySelector = s => s === ':focus-visible' ? focusInTop : null;
root.querySelector = s => { const m = /^\[data-fs="(\w+)"\]$/.exec(s); return m ? parts[m[1]] : s === '.fs-top' ? top : s.includes('data-id="lyrics"') ? lyricsButton : null; };
const handlers = new Map(), realQuery = document.querySelector;
document.addEventListener = (type, fn) => { if (!handlers.has(type)) handlers.set(type, []); handlers.get(type).push(fn); };
document.querySelector = s => s === '#fs' ? root : s === '#menu' ? menu : s === 'dialog[open]' ? null : realQuery(s);
document.createElement = () => page();
const menu = page(); menu.hidden = true;
Object.defineProperty(performance, 'now', { configurable: true, value: () => clock });
globalThis.requestAnimationFrame = f => { frame = f; return 1; };
globalThis.cancelAnimationFrame = () => { frame = null; };
const timers = new Map(); let timerId = 0;
globalThis.setTimeout = (f, ms) => { timers.set(++timerId, { f, at: clock + (ms || 0) }); return timerId; };
globalThis.clearTimeout = id => { timers.delete(id); };
/* Moves the clock in 16 ms steps, with the timers that are due and one frame each. */
const pass = ms => { for (const end = clock + ms; clock < end;) { clock += 16; for (const [id, t] of [...timers]) if (t.at <= clock) { timers.delete(id); t.f(); } const f = frame; frame = null; if (f) f(clock); } };

const { fslLayers } = await import('../../ui/js/logic/fullscreenLyricsMotion.js');
const { LETTERS_MAX, focusLines, splitLine } = await import('../../ui/js/logic/fullscreenLyricsLines.js');
const { onBridge } = await import('../../ui/js/host.js');
const { S, store } = await import('../../ui/js/state.js');
const { applyMotion } = await import('../../ui/js/motion.js');
const fs = await import('../../ui/js/player/fullscreen.js');
const mode = await import('../../ui/js/player/fullscreenLyrics.js');
const read = p => readFileSync(new URL('../../' + p, import.meta.url), 'utf8');

const timed = { synced: [{ atMs: 0, text: 'Paper boats on a roof' }, { atMs: 4000, text: 'Tin drums in the rain' }, { atMs: 8000, text: '' }, { atMs: 12000, text: 'Home before the lamps' }] };
const plain = { plain: ['No times here', 'None at all'] };
const play = (entry, position = 0, playing = true) => onBridge({ op: 'snapshot', payload: { state: 'open', rev: entry, playing, position_ms: position, shuffle: false, repeat: 'off', can_next: false, has_history: false,
  current: { entry: { id: entry, track: { identity: { local: localId(1) }, title: 'Local Song', artist: 'Artist One', album: 'Quiet Album', durationMs: 180000 }, origin: 'pick' }, availability: { state: 'confirmed' } }, picks: [], lane: [] } });
const playSoundCloud = (entry, position = 0) => onBridge({ op: 'snapshot', payload: { state: 'open', rev: entry, playing: true, position_ms: position, shuffle: false, repeat: 'off', can_next: false, has_history: false,
  current: { entry: { id: entry, track: { identity: { soundCloud: 'https://soundcloud.com/made-up/tape-loop' }, title: 'Tape Loop', artist: 'Made Up', durationMs: 180000 }, origin: 'pick' }, availability: { state: 'confirmed' } }, picks: [], lane: [] } });
const answer = (entry, lyrics) => onBridge({ op: 'lyrics', payload: { entry, lyrics } });
const shown = () => parts.linestage.children.map(l => l.children[0].getAttribute('aria-label'));
const key = (k, inQueue = false) => ({ key: k, preventDefault() {}, target: { closest: s => inQueue && s === '#fsQueue' ? {} : null } });
const move = (screenX, screenY) => { for (const f of handlers.get('pointermove')) f({ screenX, screenY }); };
const has = c => root.classList.contains(c);

onBridge({ op: 'library', payload: localLibrary([{ id: 'al.quiet', size: 2, title: 'Quiet Album' }]) });

test('the motion is the board\'s own file', () => {
  assert.equal(createHash('sha256').update(read('ui/js/logic/fullscreenLyricsMotion.js')).digest('hex'), '8bb3350be8a69bcb08f7725740cbe6c75d576c650bbe94e969010442f1845e77');
});

test('every line lasts until the next, gaps in a row are one, and a line and its translation are the first of them', () => {
  const lines = focusLines([{ atMs: 5000, text: 'One' }, { atMs: 5000, text: 'Uno' }, { atMs: 9000, text: '' }, { atMs: 9500, text: '♪' }, { atMs: 12000, text: 'Two' }], 60000);
  assert.deepEqual(lines.map(l => [l.text ? l.text.join('') : '', l.start, l.end]), [['', 0, 5], ['One', 5, 9], ['', 9, 12], ['Two', 12, 20]]);
  assert.equal(focusLines([{ atMs: 2000, text: 'Soon' }], 60000).length, 1, 'a short start needs no dots');
  assert.equal(focusLines([{ atMs: 0, text: 'One' }, { atMs: 9000, text: '' }], 60000)[1].end, 60, 'the last dots count down to the end of the song');
  assert.equal(focusLines([{ atMs: 0, text: 'One' }], 0)[0].end, 8, 'a song of unknown length');
  for (const l of lines) assert.ok(l.end > l.start);
});

test('a line is split into what a reader sees as letters, and joined scripts into words', () => {
  assert.deepEqual(splitLine('  Hi   you ').units, ['H', 'i', ' ', 'y', 'o', 'u']);
  const family = '\u{1F469}\u200D\u{1F469}\u200D\u{1F467}', mixed = splitLine('e\u0301 ' + family);
  assert.deepEqual(mixed.units, ['e\u0301', ' ', family]);
  assert.deepEqual(mixed.words.map(w => [w.units[0].emoji, w.units[0].tall]), [[false, true], [true, true]]);
  const arabic = splitLine('قلبي يغني now');
  assert.deepEqual(arabic.units, ['قلبي', ' ', 'يغني', ' ', 'n', 'o', 'w']);
  assert.equal(arabic.rtl, true);
  assert.deepEqual(arabic.words.map(w => w.rtl), [true, true, false]);
  assert.deepEqual(splitLine('मेरा दिल').units, ['मेरा', ' ', 'दिल']);
  const japanese = splitLine('夜空に「歌」、響く');
  assert.ok(japanese.words.length > 2, 'a line without spaces can wrap');
  assert.ok(japanese.words.every(w => !/^[」、]/.test(w.units[0].ch) && !/[「]$/.test(w.units.at(-1).ch)));
  assert.equal(japanese.units.join(''), '夜空に「歌」、響く');
  assert.equal(splitLine('la '.repeat(LETTERS_MAX)).words[0].units.length, 1, 'a very long line moves word by word');
});

test('the motion counts the pieces it is given', () => {
  const lines = focusLines([{ atMs: 0, text: 'قلبي يغني' }, { atMs: 4000, text: 'x' }], 9000);
  const [layer] = fslLayers(lines, 2, -1, null, false);
  assert.deepEqual(layer.letters.map(l => l.ch), ['قلبي', ' ', 'يغني']);
});

test('timed lyrics turn the mode on: the player rests, one line shows, and Esc turns it off before it closes full screen', () => {
  play(1, 1000);
  assert.equal(fs.openFullscreen(), true);
  fs.toggleFsLyrics();
  assert.equal(mode.lineModeState().view, 'player', 'nothing moves until the lyrics are there');
  answer(1, timed);
  assert.deepEqual([has('fsl'), has('lyr'), parts.main.getAttribute('aria-hidden'), parts.main.getAttribute('inert')], [true, false, 'true', '']);
  pass(200);
  assert.deepEqual(shown(), [], 'the line waits for the player to clear');
  pass(1000);
  assert.deepEqual(shown(), ['Paper boats on a roof']);
  pass(2500);
  assert.deepEqual(shown(), ['Tin drums in the rain']);
  const letter = all(parts.linestage).find(e => e.classList.contains('fsl-letter'));
  assert.match(letter.style.transform, /^translate3d\(0, -?[\d.]+px, 0\) scale\([\d.]+\)$/);
  assert.equal(fs.fullscreenKeys(key('Escape')), true);
  assert.deepEqual([fs.fsOpen(), has('fsl'), parts.main.getAttribute('inert')], [true, false, null]);
  assert.equal(shown().length, 1, 'the line leaves by itself');
  pass(600);
  assert.deepEqual([shown().length, mode.lineModeState().running], [0, false]);
  fs.fullscreenKeys(key('Escape'));
  assert.equal(fs.fsOpen(), false);
});

test('Esc closes Up next first when focus is in it', () => {
  play(1, 1000); fs.openFullscreen(); fs.toggleFsLyrics(true); fs.toggleFsQueue(true);
  fs.fullscreenKeys(key('Escape', true));
  assert.deepEqual([fs.fsQueueOpen(), mode.lineModeOn(), fs.fsOpen()], [false, true, true]);
  fs.fullscreenKeys(key('Escape'));
  assert.deepEqual([mode.lineModeOn(), fs.fsOpen()], [false, true]);
  pass(800);
});

test('a seek to before the switch, a paused song and turning the mode off while paused', () => {
  play(1, 13000); fs.toggleFsLyrics(true); pass(1500);
  assert.deepEqual(shown(), ['Home before the lamps']);
  play(1, 2000); pass(500);
  assert.deepEqual(shown(), ['Paper boats on a roof'], 'the switch does not hide what was sung before it');
  play(1, 2000, false); pass(100);
  assert.equal(mode.lineModeState().running, false, 'a paused song holds still');
  play(1, 6000, false); pass(50);
  assert.deepEqual(shown(), ['Tin drums in the rain']);
  fs.toggleFsLyrics(false); pass(600);
  assert.deepEqual(shown(), []);
  fs.toggleFsLyrics(true); pass(1500);
  assert.deepEqual([shown(), mode.lineModeState().running], [['Tin drums in the rain'], false]);
});

test('small corrections of the song\'s clock never move the line back, and a place alone moves a paused line', () => {
  play(1, 4600); pass(1200);
  const y = () => all(parts.linestage).filter(e => e.classList.contains('fsl-letter')).map(e => +/90deg, #F5F1E6 (-?\d+)%/.exec(e.style.backgroundImage)[1]);
  let before = y();
  for (let i = 0; i < 12; i++) { S.posMs = 5800 + i * 100 + (i % 2 ? 30 : -30); S.at = clock; pass(100); const now = y(); assert.ok(now.every((v, k) => v >= before[k]), 'step ' + i); before = now; }
  play(1, 2000, false); pass(400);
  assert.deepEqual(shown(), ['Paper boats on a roof']);
  S.posMs = 6000; S.at = clock; pass(300);
  assert.deepEqual(shown(), ['Tin drums in the rain']);
});

test('the next song: timed lines follow without the player, other lyrics bring back the list', () => {
  play(2, 0); pass(300);
  assert.equal(has('fsl'), true, 'the answer is still on its way');
  answer(2, timed); pass(900);
  assert.deepEqual([has('fsl'), shown()], [true, ['Paper boats on a roof']]);
  play(3, 0); answer(3, plain); pass(700);
  assert.deepEqual([has('fsl'), has('lyr'), shown(), parts.main.getAttribute('inert')], [false, true, [], null]);
  play(4, 0); answer(4, timed);
  assert.deepEqual([has('fsl'), has('lyr')], [true, true], 'the cover fades from where it is');
  pass(700);
  assert.equal(has('lyr'), false);
  play(5, 0); pass(1200);
  assert.deepEqual([has('fsl'), has('lyr')], [false, true], 'a slow answer does not leave an empty screen');
  answer(5, null);
  assert.equal(mode.lineModeState().view, 'list');
});

test('a SoundCloud song keeps the list, with its uploader and logo, and the songs around it keep the mode', () => {
  play(10, 0); answer(10, timed); pass(1200);
  assert.equal(has('fsl'), true);
  playSoundCloud(11, 0);
  assert.deepEqual([has('fsl'), has('lyr'), parts.main.getAttribute('inert')], [false, true, null], 'at once, not after the lyrics');
  assert.match(parts.head.innerHTML, /Made Up/);
  assert.match(parts.slots.innerHTML, /class="sccredit"/);
  answer(11, timed); pass(900);
  assert.deepEqual([mode.lineModeState().view, shown()], ['list', []], 'timed lines do not turn the mode on');
  play(12, 0); pass(300);
  assert.deepEqual([has('fsl'), has('lyr')], [false, true], 'the list stays until the next lyrics are there');
  answer(12, timed);
  assert.deepEqual([has('fsl'), has('lyr')], [true, true]);
  pass(1200);
  assert.deepEqual([has('lyr'), shown()], [false, ['Paper boats on a roof']]);
  play(13, 0); answer(13, null); pass(700);
  assert.equal(mode.lineModeState().view, 'list');
});

test('hidden controls give up the focus to the Lyrics button', () => {
  const heart = parts.main.appendChild(page());
  heart.focus();
  play(6, 0); answer(6, timed);
  assert.equal(document.activeElement, lyricsButton);
  parts.main.children = [];
});

test('the top bar rests after 2.5 s, not under focus, Up next or a menu, and a move, a tap or a key brings it back', () => {
  move(10, 10); pass(2400);
  assert.equal(has('fsl-idle'), false);
  pass(200);
  assert.equal(has('fsl-idle'), true);
  move(10, 10);
  assert.equal(has('fsl-idle'), true, 'the pointer did not move');
  move(11, 10);
  assert.equal(has('fsl-idle'), false);
  menu.hidden = false; pass(3000);
  assert.equal(has('fsl-idle'), false);
  menu.hidden = true; focusInTop = lyricsButton; pass(3000);
  assert.equal(has('fsl-idle'), false);
  focusInTop = null; pass(600);
  assert.equal(has('fsl-idle'), true);
  for (const type of ['keydown', 'pointerdown']) {
    assert.equal(has('fsl-idle'), true, type);
    for (const f of handlers.get(type)) f({ key: 'Shift', type, target: root });
    assert.equal(has('fsl-idle'), false, type);
    pass(2600);
  }
  fs.toggleFsLyrics(false); pass(5000);
  assert.equal(has('fsl-idle'), false, 'only while the mode is on');
});

test('closing in the middle of a switch leaves nothing running, and the next opening starts in the mode', () => {
  fs.toggleFsLyrics(true); pass(100); fs.closeFullscreen();
  assert.equal(mode.lineModeState().running, false);
  pass(400);
  assert.equal(root.className, 'fs');
  parts.linestage.children = [];
  fs.openFullscreen();
  assert.deepEqual([has('fsl'), has('fsl-ready')], [true, true]);
  pass(1200);
  assert.equal(shown().length, 1);
});

test('reduced motion: the lines only fill', () => {
  store.settings.reduceMotion = true; applyMotion();
  play(6, 5000); pass(300);
  const letters = all(parts.linestage).filter(e => e.classList.contains('fsl-letter'));
  assert.ok(letters.length > 5);
  for (const l of letters) assert.deepEqual([l.style.transform, l.style.filter, l.style.opacity], ['translate3d(0, 0.000px, 0) scale(1.000)', 'none', '1.000']);
  assert.equal(new Set(letters.map(l => l.style.backgroundImage)).size > 1, true);
  store.settings.reduceMotion = false; applyMotion();
  fs.closeFullscreen({ restoreFocus: false });
});

test('the mode has its own lyrics timing control, and [ and ] move the line at once, also while paused', () => {
  play(20, 3000, false);
  parts.linestage.children = [];
  fs.openFullscreen(); fs.toggleFsLyrics(true); answer(20, timed); pass(1500);
  assert.equal(mode.lineModeOn(), true);
  const control = parts.line.children.find(c => c.className.includes('lyr-timing-fsl'));
  assert.ok(control, 'in the line\'s layer, outside the line\'s stage');
  assert.deepEqual([control.hidden, control.getAttribute('role'), control.getAttribute('aria-label')], [false, 'group', 'Lyrics timing']);
  assert.deepEqual(shown(), ['Paper boats on a roof']);
  // The desktop says what is saved for the song (it was asked when its lyrics first showed); presses before that wait for it.
  env.take();
  onBridge({ op: 'lyricsOffset', payload: { key: 'local:' + localId(1), ms: 0 } });
  const press = (k, target = root) => { const e = { key: k, target, defaultPrevented: false, preventDefault() { this.defaultPrevented = true; } }; for (const f of handlers.get('keydown')) f(e); return e; };
  assert.equal(press('[').defaultPrevented, true);
  for (let i = 0; i < 7; i++) press('[');
  pass(600);
  assert.deepEqual(shown(), ['Tin drums in the rain'], '3 s plays and the lyrics show as at 5 s');
  // Up next keeps the keys.
  const queued = { closest: s => s.startsWith('#fsQueue') ? {} : null }, contains = root.contains;
  root.contains = el => el === queued || contains(el);
  assert.equal(press(']', queued).defaultPrevented, false);
  root.contains = contains;
  assert.equal(press(']').defaultPrevented, true);
  for (let i = 0; i < 7; i++) press(']');
  pass(600);
  assert.deepEqual(shown(), ['Paper boats on a roof']);
  const sent = env.take().filter(([op]) => op === 'setLyricsOffset').map(([, p]) => p);
  assert.deepEqual(sent.map(p => p.ms), [250, 500, 750, 1000, 1250, 1500, 1750, 2000, 1750, 1500, 1250, 1000, 750, 500, 250, 0]);
  assert.ok(sent.every(p => p.key === 'local:' + localId(1)));
  fs.toggleFsLyrics(false); pass(700);
  assert.equal(control.hidden, true, 'only in the mode');
  fs.closeFullscreen({ restoreFocus: false }); pass(400);
});

test('a line moves 60 times a second, on a screen with 60 frames as on one with 180, and in every frame of one with 90', () => {
  pass(1000);
  const screen = installScreen();
  try {
    play(30, 3000);
    parts.linestage.children = [];
    fs.openFullscreen(); fs.toggleFsLyrics(true); answer(30, timed);
    for (const [hz, wanted] of [[180, 60], [90, 90], [60, 60]]) {
      screen.run(6000, hz);
      play(30, 4500);
      const before = screen.turns;
      screen.run(3000, hz);
      const turns = (screen.turns - before) / 3;
      assert.ok(turns >= wanted - 3 && turns <= wanted + 6, hz + ' frames a second: ' + turns);
    }
    play(30, 4500, false);
    screen.run(2000, 180);
    assert.equal(mode.lineModeState().running, false, 'a paused song holds still');
    fs.closeFullscreen({ restoreFocus: false });
    screen.run(1000, 180);
    assert.equal(screen.waiting, 0, 'nothing waits once it is closed');
  } finally { screen.remove(); }
});

test('the styles carry the board\'s numbers', () => {
  const css = read('ui/styles/fullscreen-lyrics.css');
  for (const part of ['translateX(28px) scale(.94)', 'translateX(-28px) scale(.94)', 'blur(14px)', 'opacity 320ms cubic-bezier(.4,0,1,1),transform 520ms cubic-bezier(.4,0,.2,1),filter 360ms cubic-bezier(.4,0,1,1),visibility 0ms linear 560ms',
    'transition-delay:40ms,40ms,40ms,600ms', 'opacity 380ms cubic-bezier(.4,0,.2,1) 120ms,transform 620ms cubic-bezier(.22,1,.36,1) 120ms,filter 460ms cubic-bezier(.4,0,.2,1) 120ms', 'transition-delay:170ms',
    'transform:scale(1.06)', 'transform 1400ms cubic-bezier(.22,1,.36,1)', 'rgba(10,9,8,.24)', 'opacity 900ms ease', 'rgba(255,210,63,.14)', 'translateY(-8px)', '700 76px/1.14 var(--display)', 'max-width:1360px', 'text-wrap:balance']) assert.ok(css.includes(part), part);
  assert.ok(css.includes('.fs.lyr .fs-slots:has(.sccredit){display:block}'), 'the list keeps the SoundCloud logo');
  assert.match(css, /\.fs-bg\{isolation:isolate\}/, 'the extra dark layer stays behind the line');
});
