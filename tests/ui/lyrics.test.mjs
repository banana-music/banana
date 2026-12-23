// Lyrics in the Now playing panel and full screen: what the page accepts from the host, the header button, asking once per
// song, escaping, following the clock and dropping late answers. Every line here is made up.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { installEnv, localId, localLibrary } from './env.mjs';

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
const { store } = await import('../../ui/js/state.js');
const lyrics = await import('../../ui/js/player/lyrics.js');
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
