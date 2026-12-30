// Lyrics in the Now playing panel and full screen: what the page accepts from the host, the header button, asking once per
// song, escaping, following the clock and dropping late answers. Every line here is made up.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { installEnv, localId, localLibrary, onMac } from './env.mjs';

const env = installEnv();
globalThis.innerWidth = 1600; globalThis.innerHeight = 1000;
const handlers = new Map();
const realAdd = document.addEventListener, realQuery = document.querySelector;
document.addEventListener = (type, fn) => { if (!handlers.has(type)) handlers.set(type, []); handlers.get(type).push(fn); };
document.querySelector = selector => selector === '.side' ? null : realQuery(selector);
const savedGlobals = { ResizeObserver: globalThis.ResizeObserver, addEventListener: globalThis.addEventListener,
  setInterval: globalThis.setInterval, setTimeout: globalThis.setTimeout };
Object.assign(globalThis, { ResizeObserver: class { observe() {} unobserve() {} disconnect() {} }, addEventListener() {}, setInterval() {}, setTimeout() {} });
try { await import('../../ui/js/main.js'); }
finally { document.addEventListener = realAdd; document.querySelector = realQuery; Object.assign(globalThis, savedGlobals); }

const { onBridge } = await import('../../ui/js/host.js');
const { S, store } = await import('../../ui/js/state.js');
const lyrics = await import('../../ui/js/player/lyrics.js');
const timing = await import('../../ui/js/player/lyricsOffset.js');
const { toggleNPLyrics } = await import('../../ui/js/player/nowplaying.js');

const np = env.el('#np');
const synced = { synced: [{ atMs: 4000, text: 'Paper boats on a tin roof' }, { atMs: 8000, text: '' }, { atMs: 12000, text: '<b>loud & clear</b>' }] };
const play = (entry, position = 0) => onBridge({ op: 'snapshot', payload: { state: 'open', rev: entry, playing: false, position_ms: position, shuffle: false, repeat: 'off', can_next: false, has_history: false,
  current: { entry: { id: entry, track: { identity: { local: localId(1) }, title: 'Local Song', artist: 'Artist One', album: 'Quiet Album', durationMs: 180000 }, origin: 'pick' }, availability: { state: 'confirmed' } }, picks: [], lane: [] } });
const asked = () => env.take().filter(([op]) => op === 'requestLyrics').map(([, payload]) => payload.entry);
const drawn = () => lyrics.panelLyrics.element.innerHTML;

onBridge({ op: 'library', payload: localLibrary([{ id: 'al.quiet', size: 2, title: 'Quiet Album' }]) });

test('only well formed lyrics are kept, in time order', () => {
  assert.equal(lyrics.cleanLyrics(null), null);
  assert.equal(lyrics.cleanLyrics({ synced: [] }), null);
  assert.equal(lyrics.cleanLyrics({ plain: [''] }), null);
  assert.deepEqual(lyrics.cleanLyrics({ synced: [{ atMs: 9, text: 'two' }, { atMs: -1, text: 'no' }, { atMs: 'x', text: 'no' }, { atMs: 1, text: 'one' }] }).synced,
    [{ atMs: 1, text: 'one' }, { atMs: 9, text: 'two' }]);
  const long = lyrics.cleanLyrics({ plain: Array(lyrics.LYRIC_LINES + 5).fill('y'.repeat(lyrics.LYRIC_CHARS + 5)) });
  assert.equal(long.plain.length, lyrics.LYRIC_LINES);
  assert.equal(long.plain[0].length, lyrics.LYRIC_CHARS);
});

test('the current line is the last one that has started', () => {
  const lines = synced.synced;
  assert.equal(lyrics.lineAt(lines, 0), -1);
  assert.equal(lyrics.lineAt(lines, 4000), 0);
  assert.equal(lyrics.lineAt(lines, 11999), 1);
  assert.equal(lyrics.lineAt(lines, 999999), 2);
});

test('the panel asks once per song, draws the answer as text and ignores a late one', () => {
  play(1);
  env.take();
  assert.equal(store.npLyrics === true, false);
  toggleNPLyrics(true);
  assert.match(np.innerHTML, /<h2>Lyrics<\/h2>/);
  assert.match(np.innerHTML, /data-act="lyrics" aria-pressed="true" aria-label="Hide lyrics"/);
  assert.doesNotMatch(np.innerHTML, /data-act="songInfo"|uplist/);
  assert.deepEqual(asked(), [1]);
  play(1, 500);
  assert.deepEqual(asked(), [], 'the same song is not asked for again');

  onBridge({ op: 'lyrics', payload: { entry: 1, lyrics: synced } });
  assert.match(drawn(), /data-act="lyricSeek" data-i="0" data-ms="4000"/);
  assert.match(drawn(), /aria-label="Instrumental break"/);
  assert.match(drawn(), /&lt;b&gt;loud &amp; clear&lt;\/b&gt;/);
  assert.doesNotMatch(drawn(), /<b>/);

  play(2);
  assert.deepEqual(asked(), [2]);
  onBridge({ op: 'lyrics', payload: { entry: 1, lyrics: synced } });
  assert.equal(drawn(), '', 'the last song’s lyrics do not land on this one');
  onBridge({ op: 'lyrics', payload: { entry: 2, lyrics: null } });
  assert.match(drawn(), /No lyrics for this song\./);

  toggleNPLyrics(false);
  assert.match(np.innerHTML, /<h2>Now playing<\/h2>/);
  assert.match(np.innerHTML, /data-act="lyrics" aria-pressed="false" aria-label="Show lyrics"/);
  play(3);
  assert.deepEqual(asked(), [], 'nothing is asked while lyrics are closed');
});

test('plain lyrics have no buttons', () => {
  const html = lyrics.lyricsHtml('ready', { plain: ['First made up line', '', 'Second one'] });
  assert.doesNotMatch(html, /<button/);
  assert.match(html, /lyr-blank/);
  assert.match(lyrics.lyricsHtml('idle', null), /Nothing playing\./);
});

test('the panel counts as off screen behind the full screen view', () => {
  toggleNPLyrics(true);
  const element = lyrics.panelLyrics.element;
  assert.ok(lyrics.panelLyrics.visible());
  element.closest = selector => selector === '[inert]' ? np : null;
  assert.equal(lyrics.panelLyrics.visible(), false);
  delete element.closest;
  toggleNPLyrics(false);
});

test('behind the full screen view the panel\'s lines rest, and stand at the line of now once they are seen again', () => {
  play(31);
  toggleNPLyrics(true);
  const view = lyrics.panelLyrics, element = view.element, all = element.querySelectorAll;
  const line = () => { const has = new Set(), node = { style: {}, children: [], textContent: '', offsetTop: 0, offsetHeight: 44, has, attributes: {}, animated: 0,
    classList: { add: c => has.add(c), remove: c => has.delete(c), contains: c => has.has(c), toggle: (c, on) => on ? has.add(c) : has.delete(c) },
    setAttribute(k, v) { this.attributes[k] = v; }, removeAttribute(k) { delete this.attributes[k]; }, appendChild(c) { this.children.push(c); return c; }, animate() { this.animated++; return { cancel() {} }; } }; return node; };
  const nodes = synced.synced.map(line), create = document.createElement;
  element.querySelectorAll = selector => selector === '.lyr-line' ? nodes : [];
  document.createElement = line; document.createTextNode = () => ({});
  try {
    onBridge({ op: 'lyrics', payload: { entry: 31, lyrics: synced } });
    const now = () => nodes.findIndex(node => node.has.has('is-now'));
    S.posMs = 4500; view.sync();
    assert.equal(now(), 0);
    element.closest = selector => selector === '[inert]' ? np : null;
    S.posMs = 12500; view.sync();
    assert.equal(now(), 0, 'nothing moves there');
    delete element.closest;
    view.sync();
    assert.equal(now(), 2, 'the line of now');
    assert.ok(nodes.every(node => !node.animated && node.style.transition !== undefined && !/ms/.test(node.style.transition)), 'without a slide');
  } finally { element.querySelectorAll = all; document.createElement = create; delete document.createTextNode; toggleNPLyrics(false); }
});

test('the full screen column fills the grid, which centres its other items', async () => {
  const { readFile } = await import('node:fs/promises');
  const css = await readFile(new URL('../../ui/styles/lyrics.css', import.meta.url), 'utf8');
  assert.match(css, /\.fs\.lyr \.fs-lyrics\{[^}]*align-self:stretch/);
});

test('an online lookup says it is looking, takes the second answer and credits LRCLIB', () => {
  toggleNPLyrics(false);
  play(4);
  env.take();
  toggleNPLyrics(true);
  assert.deepEqual(asked(), [4]);
  onBridge({ op: 'lyrics', payload: { entry: 4, lyrics: null, online: 'searching' } });
  assert.match(drawn(), /Looking for lyrics online\./);
  onBridge({ op: 'lyrics', payload: { entry: 4, lyrics: { source: 'lrclib', plain: ['A made up line'] } } });
  assert.match(drawn(), /A made up line/);
  assert.match(drawn(), /Lyrics from LRCLIB/);
});

test('Apple Music is credited like LRCLIB, and a source the page does not know is not', () => {
  const credit = source => lyrics.lyricsHtml('ready', lyrics.cleanLyrics({ source, plain: ['A made up line'] }));
  assert.match(credit('appleMusic'), /<p class="lyr-from">Lyrics from Apple Music<\/p>/);
  for (const source of ['file', 'constructor', '<b>', undefined]) assert.doesNotMatch(credit(source), /Lyrics from/);
});

test('an unreachable LRCLIB is not reported as a song without lyrics, and opening again asks again', () => {
  toggleNPLyrics(false);
  play(5);
  env.take();
  toggleNPLyrics(true);
  env.take();
  onBridge({ op: 'lyrics', payload: { entry: 5, lyrics: null, online: 'unreachable' } });
  assert.match(drawn(), /reach LRCLIB/);
  toggleNPLyrics(false);
  toggleNPLyrics(true);
  assert.deepEqual(asked(), [5]);
  toggleNPLyrics(false);
});

test('a file’s own lyrics carry no credit', () => {
  assert.equal(lyrics.cleanLyrics({ source: 'file', plain: ['mine'] }).source, undefined);
});

test('lyrics left open in the tray ask nothing, and a repeated answer is not redrawn', t => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  toggleNPLyrics(false);
  play(7);
  env.take();
  toggleNPLyrics(true);
  env.take();
  onBridge({ op: 'lyrics', payload: { entry: 7, lyrics: null, online: 'searching' } });
  lyrics.panelLyrics.element.innerHTML = 'untouched';
  onBridge({ op: 'lyrics', payload: { entry: 7, lyrics: null, online: 'searching' } });
  assert.equal(drawn(), 'untouched');
  lyrics.setInTray(true);
  t.mock.timers.tick(lyrics.PING_MS * 5);
  assert.deepEqual(asked(), []);
  lyrics.setInTray(false);
  t.mock.timers.tick(lyrics.PING_MS);
  assert.deepEqual(asked(), [7]);
  toggleNPLyrics(false);
});

test('while looking, the page asks again only as long as lyrics are on screen', t => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  toggleNPLyrics(false);
  play(6);
  env.take();
  toggleNPLyrics(true);
  assert.deepEqual(asked(), [6]);
  onBridge({ op: 'lyrics', payload: { entry: 6, lyrics: null, online: 'searching' } });
  t.mock.timers.tick(lyrics.PING_MS);
  assert.deepEqual(asked(), [6]);
  toggleNPLyrics(false);
  env.take();
  t.mock.timers.tick(lyrics.PING_MS * 5);
  assert.deepEqual(asked(), [], 'closed lyrics ask nothing, so nothing is looked up');
  toggleNPLyrics(true);
  t.mock.timers.tick(lyrics.PING_MS);
  assert.deepEqual(asked(), [6]);
  onBridge({ op: 'lyrics', payload: { entry: 6, lyrics: null } });
  t.mock.timers.tick(lyrics.PING_MS * 5);
  assert.deepEqual(asked(), [], 'an answer ends the asking');
  toggleNPLyrics(false);
});

/* ---------- Lyrics timing (lyricsOffset.js) ---------- */
const playSong = (entry, n, position = 0) => onBridge({ op: 'snapshot', payload: { state: 'open', rev: 100 + entry, playing: false, position_ms: position, shuffle: false, repeat: 'off', can_next: false, has_history: false,
  current: { entry: { id: entry, track: { identity: { local: localId(n) }, title: 'Song ' + n, artist: 'Artist One', album: 'Quiet Album', durationMs: 180000 }, origin: 'pick' }, availability: { state: 'confirmed' } }, picks: [], lane: [] } });
const offsetCalls = () => env.take().filter(([op]) => op === 'requestLyricsOffset' || op === 'setLyricsOffset');

test('a song keeps its timing by an id that lasts: the file, the Apple catalog song, the Spotify track or the SoundCloud sound', () => {
  const track = 'A'.repeat(11) + '0'.repeat(11);
  const key = s => timing.lyricsKey(s);
  assert.equal(key({ id: localId(3), identity: { local: localId(3) } }), 'local:' + localId(3));
  // A song from a search or the queue has a made-up page id; its identity names it.
  assert.equal(key({ id: 'x14', identity: { catalog: '1440000001' }, apple: true }), 'apple:1440000001');
  assert.equal(key({ id: 'x15', identity: { libraryUpload: 'i.Private0' } }), '', 'an id of the listener\'s own library stays out of the file');
  for (const s of [{ id: 'x16', identity: { addon: { source: 'spotify', id: 'spotify:track:' + track } } },
    { id: 'spotify:' + track, identity: { spotify: 'spotify:track:' + track }, service: 'spotify', serviceId: track },
    { id: 'x17', identity: { spotify: 'https://open.spotify.com/track/' + track } }]) assert.equal(key(s), 'spotify:' + track, s.id);
  // A SoundCloud song is one per queue entry; the sound playing names it, never the set it is in.
  const set = 'https://soundcloud.com/made-up/sets/tapes', sound = 'https://soundcloud.com/made-up/tape-one';
  assert.equal(key({ id: 'sc.7', identity: { soundCloud: set }, sc: { link: set, sound } }), 'soundcloud:' + sound);
  assert.equal(key({ id: 'sc.8', identity: { soundCloud: sound }, sc: { link: sound, sound: null } }), 'soundcloud:' + sound);
  assert.equal(key({ id: 'sc.9', identity: { soundCloud: set }, sc: { link: set, sound: null } }), '');
  assert.equal(key({ id: 'x18', identity: { addon: { source: 'radio', id: 'made-up:42' } } }), 'addon:radio:made-up:42');
  for (const s of [null, { id: 'x19', identity: {} }, { id: 'x20', identity: { addon: { source: 'radio', id: 'has space' } } },
    { id: 'x21', identity: { addon: { source: 'radio', id: 'q"uote' } } }, { id: 'x22', identity: { addon: { source: 'radio', id: 'é' } } },
    { id: 'x23', identity: { addon: { source: 'radio', id: 'y'.repeat(timing.KEY_BYTES) } } }]) assert.equal(key(s), '', JSON.stringify(s));
});

test('the timing moves in quarter seconds up to ten either way, and lyricsTime is the song\'s place moved by it', () => {
  for (const [asked, kept] of [[250, 250], [124, 0], [125, 250], [-125, -250], [374, 250], [10001, 10000], [-99999, -10000], [NaN, 0], ['x', 0], [-0, 0]]) assert.equal(timing.cleanOffset(asked), kept, String(asked));
  playSong(30, 2, 5000);
  env.take();
  assert.equal(timing.lyricsOffset(), 0);
  assert.equal(timing.lyricsTime(), 5000);
  const lines = synced.synced;
  assert.equal(lyrics.lineAt(lines, timing.lyricsTime()), 0);
  assert.equal(timing.nudgeLyrics('later'), true);
  assert.equal(timing.lyricsOffset(), -250);
  for (let i = 0; i < 60; i++) timing.nudgeLyrics('earlier');
  assert.equal(timing.lyricsOffset(), 10000, 'it stops at the limit');
  assert.equal(timing.nudgeLyrics('earlier'), false);
  assert.equal(timing.lyricsTime(), 15000);
  assert.equal(lyrics.lineAt(lines, timing.lyricsTime()), 2, 'earlier: a later line is current');
  assert.equal(timing.resetLyricsOffset(), true);
  assert.equal(timing.resetLyricsOffset(), false, 'already 0');
  assert.equal(timing.setLyricsOffset(-1250), true);
  assert.equal(timing.lyricsTime(), 3750);
  assert.equal(lyrics.lineAt(lines, timing.lyricsTime()), -1, 'later: the first line has not started yet');
  const sent = offsetCalls().filter(([op]) => op === 'setLyricsOffset').map(([, p]) => p);
  assert.deepEqual(sent.at(0), { key: 'local:' + localId(2), ms: -250 });
  assert.deepEqual(sent.at(-1), { key: 'local:' + localId(2), ms: -1250 });
  assert.equal(sent.length, 1 + 41 + 1 + 1, 'one message for each change, none at the limit');
  timing.resetLyricsOffset();
  env.take();
});

test('the control says the timing in plain words, and the value resets it', () => {
  assert.deepEqual([0, 500, -250, 1000, -10000].map(timing.timingText), ['0 s', '\u22120.5 s', '+0.25 s', '\u22121 s', '+10 s']);
  assert.equal(timing.timingWords(500), 'Lyrics 0.5 seconds earlier');
  assert.equal(timing.timingWords(-1000), 'Lyrics 1 second later');
  assert.equal(timing.timingWords(0), 'Lyrics timing reset');
  const html = timing.timingHtml(10000);
  assert.match(html, /<button type="button" class="lyr-tbtn" data-lt="earlier" aria-label="Show lyrics 0.25 seconds earlier" title="Earlier \(\[\)" aria-disabled="true">/);
  assert.match(html, /data-lt="reset" aria-label="Reset lyrics timing, now 10 seconds earlier" title="Reset">\u221210 s<\/button>/);
  assert.match(html, /data-lt="later" aria-label="Show lyrics 0.25 seconds later" title="Later \(\]\)">\+<\/button>/);
  assert.match(html, /<span class="sr" aria-live="polite" data-lt="said"><\/span>/);
  assert.match(timing.timingHtml(0), /aria-label="Lyrics timing not changed">0 s</);
  const key = (k, extra = {}) => ({ key: k, defaultPrevented: false, preventDefault() { this.defaultPrevented = true; }, ...extra });
  playSong(31, 2, 0);
  const e = key('[');
  assert.equal(timing.lyricsTimingKey(e), true);
  assert.equal(e.defaultPrevented, true);
  assert.equal(timing.lyricsOffset(), 250);
  assert.equal(timing.lyricsTimingKey(key(']')), true);
  assert.equal(timing.lyricsOffset(), 0);
  for (const other of [key('[', { ctrlKey: true }), key(']', { altKey: true }), key('ArrowUp'), key('Home'), key('[', { defaultPrevented: true })]) assert.equal(timing.lyricsTimingKey(other), false, other.key);
  assert.equal(timing.lyricsOffset(), 0);
  // A keyboard that types [ with AltGr.
  assert.equal(timing.lyricsTimingKey(key('[', { ctrlKey: true, altKey: true, getModifierState: k => k === 'AltGraph' })), true);
  assert.equal(timing.lyricsOffset(), 250);
  timing.resetLyricsOffset();
  env.take();
});

test('on a Mac the brackets of a keyboard that types them with Option set the timing; on Windows Alt and a bracket do nothing', () => {
  const typed = (key, extra = {}) => timing.lyricsTimingKey({ key, altKey: true, preventDefault() {}, getModifierState: () => false, ...extra });
  playSong(31, 2, 0);
  assert.equal(typed('['), false);
  onMac(() => {
    assert.equal(typed('['), true);
    assert.equal(timing.lyricsOffset(), 250);
    assert.equal(typed(']'), true);
    assert.equal(typed(']', { shiftKey: true }), true);
    assert.equal(timing.lyricsOffset(), -250);
    for (const other of [{ metaKey: true }, { ctrlKey: true }]) assert.equal(typed('[', other), false, 'with Command or Control it is another key');
  });
  timing.resetLyricsOffset();
  env.take();
});

test('synced lyrics ask the desktop for the saved timing once, and its answer moves the lines', () => {
  toggleNPLyrics(false);
  // A file that plays before the library has it keeps the same id.
  playSong(32, 5, 3900);
  env.take();
  toggleNPLyrics(true);
  onBridge({ op: 'lyrics', payload: { entry: 32, lyrics: synced } });
  const key = 'local:' + localId(5);
  assert.deepEqual(offsetCalls(), [['requestLyricsOffset', { key }]]);
  assert.equal(lyrics.panelLyrics.timing.shown, true, 'the control shows with synced lines');
  lyrics.panelLyrics.sync();
  assert.deepEqual(offsetCalls(), [], 'asked once');
  onBridge({ op: 'lyricsOffset', payload: { key, ms: 500 } });
  assert.equal(timing.lyricsOffset(), 500);
  assert.equal(lyrics.lineAt(synced.synced, timing.lyricsTime()), 0, '3.9 s plays, the line of 4 s shows');
  for (const bad of [{ key, ms: 2.5 }, { key, ms: '750' }, { key: 'has space', ms: 750 }, null]) onBridge({ op: 'lyricsOffset', payload: bad });
  assert.equal(timing.lyricsOffset(), 500, 'malformed answers are dropped');
  onBridge({ op: 'lyricsOffset', payload: { key: 'local:' + localId(1), ms: 750 } });
  assert.equal(timing.lyricsOffset(), 500, 'another song\'s answer is kept for that song only');
  timing.nudgeLyrics('earlier');
  assert.deepEqual(offsetCalls(), [['setLyricsOffset', { key, ms: 750 }]]);
  // The desktop's answer is the value it saved.
  onBridge({ op: 'lyricsOffset', payload: { key, ms: 760 } });
  assert.equal(timing.lyricsOffset(), 750);
  // Plain lyrics show no control and ask nothing.
  playSong(33, 1, 0);
  onBridge({ op: 'lyrics', payload: { entry: 33, lyrics: { plain: ['A made up line'] } } });
  assert.equal(lyrics.panelLyrics.timing.shown, false);
  assert.deepEqual(offsetCalls(), []);
  // Back to the song: its value is known, so nothing is asked again.
  playSong(34, 5, 0);
  onBridge({ op: 'lyrics', payload: { entry: 34, lyrics: synced } });
  assert.equal(timing.lyricsOffset(), 750);
  assert.deepEqual(offsetCalls(), []);
  timing.resetLyricsOffset();
  toggleNPLyrics(false);
  env.take();
});

test('fast presses all count: an answer to an older press, while newer ones are on their way, changes nothing', () => {
  playSong(37, 7, 0);
  env.take();
  const key = 'local:' + localId(7);
  const answer = ms => onBridge({ op: 'lyricsOffset', payload: { key, ms } });
  // Eight presses of "earlier", or a held [ key, each answered one press behind.
  for (let i = 1; i <= 8; i++) {
    timing.nudgeLyrics('earlier');
    if (i > 1) answer((i - 1) * 250);
    assert.equal(timing.lyricsOffset(), i * 250, 'press ' + i + ' counts from the one before, and nothing jumps back');
  }
  answer(2000);
  assert.equal(timing.lyricsOffset(), 2000);
  const sets = offsetCalls().map(([, p]) => p.ms);
  assert.deepEqual(sets, [250, 500, 750, 1000, 1250, 1500, 1750, 2000], 'what is saved is the last press');
  // Two on their way: the older answer waits for the newer one, which says what is saved.
  timing.nudgeLyrics('later');
  timing.nudgeLyrics('later');
  answer(1750);
  assert.equal(timing.lyricsOffset(), 1500);
  answer(1500);
  assert.equal(timing.lyricsOffset(), 1500);
  timing.resetLyricsOffset();
  answer(0);
  env.take();
});

test('a timing saved under the id a song had before Apple moved it goes over to the new id, once', () => {
  const show = (entry, catalog, movedFrom) => {
    onBridge({ op: 'snapshot', payload: { state: 'open', rev: 200 + entry, playing: false, position_ms: 0, shuffle: false, repeat: 'off', can_next: false, has_history: false,
      current: { entry: { id: entry, track: { identity: { catalog }, title: 'Moved ' + entry, artist: 'Artist One', album: 'Quiet Album', durationMs: 180000 }, origin: 'pick' }, availability: { state: 'confirmed' }, ...(movedFrom ? { movedFrom } : {}) }, picks: [], lane: [] } });
    onBridge({ op: 'lyrics', payload: { entry, lyrics: synced } });
  };
  const answer = (id, ms) => onBridge({ op: 'lyricsOffset', payload: { key: 'apple:' + id, ms } });
  const ask = id => ['requestLyricsOffset', { key: 'apple:' + id }], set = (id, ms) => ['setLyricsOffset', { key: 'apple:' + id, ms }];
  toggleNPLyrics(false);
  playSong(60, 1, 0);
  toggleNPLyrics(true);
  env.take();
  show(61, '9002', { catalog: '9001' });
  assert.deepEqual(offsetCalls(), [ask('9001'), ask('9002')], 'the old id first');
  answer('9001', 1500);
  assert.equal(timing.lyricsOffset(), 0, 'nothing moves before the new id has answered');
  answer('9002', 0);
  assert.equal(timing.lyricsOffset(), 1500);
  assert.deepEqual(offsetCalls(), [set('9002', 1500), set('9001', 0)], 'saved under the new id before the old one goes');
  answer('9002', 1500); answer('9001', 0);
  // A reset stays a reset, also when the song comes from a row with the old id again.
  timing.resetLyricsOffset();
  assert.deepEqual(offsetCalls(), [set('9002', 0)]);
  answer('9002', 0);
  show(62, '9002', { catalog: '9001' });
  assert.equal(timing.lyricsOffset(), 0);
  assert.deepEqual(offsetCalls(), []);

  // The new id's own timing wins.
  show(63, '9004', { catalog: '9003' });
  answer('9003', 1000); answer('9004', -500);
  assert.equal(timing.lyricsOffset(), -500);
  assert.deepEqual(offsetCalls(), [ask('9003'), ask('9004'), set('9003', 0)]);
  // An early press counts from the timing that goes over.
  show(64, '9006', { catalog: '9005' });
  timing.nudgeLyrics('earlier');
  answer('9005', 1000); answer('9006', 0);
  assert.equal(timing.lyricsOffset(), 1250);
  assert.deepEqual(offsetCalls(), [ask('9005'), ask('9006'), set('9006', 1250), set('9005', 0)]);
  // Its lyrics were already on screen when Apple moved it: the old id is not asked twice.
  show(65, '9007');
  answer('9007', 750);
  show(65, '9008', { catalog: '9007' });
  answer('9008', 0);
  assert.equal(timing.lyricsOffset(), 750);
  assert.deepEqual(offsetCalls(), [ask('9007'), ask('9008'), set('9008', 750), set('9007', 0)]);
  // Nothing saved under either, and a movedFrom that names no song.
  show(66, '9010', { catalog: '9009' });
  answer('9009', 0); answer('9010', 0);
  show(67, '9011', '9010');
  answer('9011', 0);
  assert.equal(timing.lyricsOffset(), 0);
  assert.deepEqual(offsetCalls(), [ask('9009'), ask('9010'), ask('9011')]);
  toggleNPLyrics(false);
  env.take();
});

test('a press before the saved timing came is put on it, never over it', () => {
  toggleNPLyrics(false);
  playSong(38, 8, 0);
  env.take();
  toggleNPLyrics(true);
  onBridge({ op: 'lyrics', payload: { entry: 38, lyrics: synced } });
  const key = 'local:' + localId(8);
  assert.deepEqual(offsetCalls(), [['requestLyricsOffset', { key }]]);
  // Saved: 3 s. One early press of "earlier" before the answer.
  assert.equal(timing.nudgeLyrics('earlier'), true);
  assert.equal(timing.lyricsOffset(), 0, 'nothing moves before the saved value is known');
  assert.deepEqual(offsetCalls(), [], 'and nothing is saved over it');
  onBridge({ op: 'lyricsOffset', payload: { key, ms: 3000 } });
  assert.equal(timing.lyricsOffset(), 3250, 'the press counts from the saved 3 s');
  assert.deepEqual(offsetCalls(), [['setLyricsOffset', { key, ms: 3250 }]]);
  onBridge({ op: 'lyricsOffset', payload: { key, ms: 3250 } });
  assert.equal(timing.lyricsOffset(), 3250);
  // A reset pressed before the answer wins over the saved value, and the steps after it count from 0.
  playSong(39, 9, 0);
  env.take();
  onBridge({ op: 'lyrics', payload: { entry: 39, lyrics: synced } });
  const other = 'local:' + localId(9);
  assert.deepEqual(offsetCalls(), [['requestLyricsOffset', { key: other }]]);
  timing.resetLyricsOffset();
  timing.nudgeLyrics('later');
  onBridge({ op: 'lyricsOffset', payload: { key: other, ms: 4000 } });
  assert.equal(timing.lyricsOffset(), -250);
  assert.deepEqual(offsetCalls(), [['setLyricsOffset', { key: other, ms: -250 }]]);
  onBridge({ op: 'lyricsOffset', payload: { key: other, ms: -250 } });
  timing.resetLyricsOffset();
  onBridge({ op: 'lyricsOffset', payload: { key: other, ms: 0 } });
  playSong(40, 8, 0);
  timing.resetLyricsOffset();
  onBridge({ op: 'lyricsOffset', payload: { key, ms: 0 } });
  toggleNPLyrics(false);
  env.take();
});

test('a question the desktop never answered is asked again, and the presses held for it still count', t => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  toggleNPLyrics(false);
  playSong(41, 10, 0);
  env.take();
  toggleNPLyrics(true);
  onBridge({ op: 'lyrics', payload: { entry: 41, lyrics: synced } });
  const key = 'local:' + localId(10);
  assert.deepEqual(offsetCalls(), [['requestLyricsOffset', { key }]]);
  timing.nudgeLyrics('earlier');
  lyrics.panelLyrics.sync();
  assert.deepEqual(offsetCalls(), [], 'not asked twice while the first question may still be answered');
  // Dropped on the way: five seconds later it counts as lost, and the lyrics on screen ask again.
  t.mock.timers.tick(5000);
  lyrics.panelLyrics.sync();
  assert.deepEqual(offsetCalls(), [['requestLyricsOffset', { key }]]);
  onBridge({ op: 'lyricsOffset', payload: { key, ms: 1000 } });
  assert.equal(timing.lyricsOffset(), 1250, 'the held press counts from the saved second');
  assert.deepEqual(offsetCalls(), [['setLyricsOffset', { key, ms: 1250 }]]);
  onBridge({ op: 'lyricsOffset', payload: { key, ms: 1250 } });
  timing.resetLyricsOffset();
  onBridge({ op: 'lyricsOffset', payload: { key, ms: 0 } });
  toggleNPLyrics(false);
  env.take();
});

test('a clicked line moves the song to its start less the timing, so that line is the one shown', () => {
  playSong(35, 2, 0);
  timing.setLyricsOffset(1500);
  assert.equal(timing.lyricSeekMs(12000), 10500);
  assert.equal(timing.lyricSeekMs(1000), 0, 'never before the start');
  env.take();
  const line = { dataset: { act: 'lyricSeek', ms: '12000' }, disabled: false, closest: s => s === '[data-act]' ? line : null };
  const click = { target: { closest: s => s === '[data-act]' ? line : null }, isTrusted: true, preventDefault() {} };
  for (const f of handlers.get('click')) f(click);
  assert.deepEqual(env.take().filter(([op]) => op === 'seekCommit').map(([, p]) => p.position_ms), [10500]);
  assert.equal(lyrics.lineAt(synced.synced, timing.lyricsTime()), 2);
  timing.resetLyricsOffset();
  S.posMs = 0;
  env.take();
});

test('the timing control sits outside the list, quiet until used, and rests with the full screen top bar', async () => {
  const { readFile } = await import('node:fs/promises');
  const css = await readFile(new URL('../../ui/styles/lyrics.css', import.meta.url), 'utf8');
  assert.match(css, /\.lyr-timing\{display:flex;flex:none;[^}]*color:var\(--faint\)\}/);
  assert.match(css, /\.lyr-timing\[hidden\]\{display:none\}/);
  assert.match(css, /\.lyr-timing:hover,\.lyr-timing:focus-within\{color:var\(--text2\)\}/);
  assert.match(css, /\.fs\.fsl-idle \.lyr-timing-fsl:not\(:focus-within\)\{opacity:0;pointer-events:none\}/);
  // The panel's control is the lyrics view's sibling, never inside its scrolling list.
  assert.notEqual(lyrics.panelLyrics.timing.element, lyrics.panelLyrics.element);
  assert.equal(lyrics.panelLyrics.timing.element.className, 'lyr-timing lyr-timing-np');
});

test('without the desktop\'s operations the timing lasts until the page closes', () => {
  const bridge = window.banana;
  window.banana = new Proxy(bridge, { get: (target, op) => op === 'requestLyricsOffset' || op === 'setLyricsOffset' ? undefined : target[op] });
  try {
    playSong(36, 2, 0);
    toggleNPLyrics(true);
    onBridge({ op: 'lyrics', payload: { entry: 36, lyrics: synced } });
    timing.nudgeLyrics('later');
    assert.equal(timing.lyricsOffset(), -250);
    assert.deepEqual(offsetCalls(), []);
    timing.resetLyricsOffset();
    toggleNPLyrics(false);
  } finally { window.banana = bridge; }
});
