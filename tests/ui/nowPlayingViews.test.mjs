// Full-screen Now playing and the mini player (backlog item 42): the views' markup, the shared transport, sliders and heart,
// open and close with focus and reduced motion, the queue drawer, the slots and actions hooks, the shell messages the mini
// player sends, and the wiring into the page. All data here is synthetic. The pixel checks (sizes, themes, zoom) ran in a real
// browser; this file keeps what can be proved without one.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { installEnv, onMac } from './env.mjs';

const env = installEnv();
const shellEvents = new EventTarget();
globalThis.document.addEventListener = shellEvents.addEventListener.bind(shellEvents);
globalThis.innerWidth = 1366; globalThis.innerHeight = 900;
// A live bridge (the recording one from env.mjs): every operation the page sends is recorded in env.calls.
const bridge = globalThis.window.banana;
const { A, hasOp } = await import('../../ui/js/host.js');
const state = await import('../../ui/js/state.js');
const { S, store, loadLibrary, curSong, Lib } = state;
const { DEMO } = await import('../../ui/js/demo.js');
loadLibrary(DEMO);
const bar = await import('../../ui/js/player/bar.js');
const sliders = await import('../../ui/js/player/sliders.js');
const transport = await import('../../ui/js/player/transport.js');
const fs = await import('../../ui/js/player/fullscreen.js');
const mini = await import('../../ui/js/player/mini.js');
const np = await import('../../ui/js/player/nowplaying.js');
const { renderNP } = np;
const { likeableSong } = await import('../../ui/js/views/shared.js');
const { shortcutGroups, resolveShortcut } = await import('../../ui/js/shortcuts.js');
const reorder = await import('../../ui/js/reorder.js');
const { icon } = await import('../../ui/js/ui/icons.js');

const read = rel => readFileSync(new URL('../../' + rel, import.meta.url), 'utf8');
const ids = DEMO.songs.map(s => s.id);

/* A DOM stand-in rich enough for the views: real class sets, recorded focus calls, and a root whose children (found by
   querySelector) are made on demand and forgotten when its innerHTML is replaced, as the real ones are. */
function fake() {
 const e = {
  hidden: false, disabled: false, dataset: {}, attrs: {}, classes: new Set(), focused: 0, textContent: '', offsetWidth: 0, tabIndex: 0, _html: '', kids: new Map(),
  style: { props: {}, setProperty(k, v) { this.props[k] = v; } },
  setAttribute(k, v) { this.attrs[k] = String(v); }, removeAttribute(k) { delete this.attrs[k]; }, getAttribute(k) { return this.attrs[k] ?? null; },
  focus() { this.focused++; }, addEventListener() {},
  contains() { return false; },
  querySelector(sel) { if (!this.kids.has(sel)) this.kids.set(sel, fake()); return this.kids.get(sel); },
  querySelectorAll() { return []; },
  get innerHTML() { return this._html; }, set innerHTML(v) { this._html = v; this.kids = new Map(); },
  getBoundingClientRect: () => ({ left: 0, right: 0, top: 0, bottom: 0 })
 };
 e.classList = { add: c => e.classes.add(c), remove: c => e.classes.delete(c), toggle: (c, on) => { const v = on === undefined ? !e.classes.has(c) : !!on; if (v) e.classes.add(c); else e.classes.delete(c); return v; }, contains: c => e.classes.has(c) };
 return e;
}
const adopt = sel => { const el = env.el(sel); const f = fake(); for (const k of Object.keys(f)) { const d = Object.getOwnPropertyDescriptor(f, k); Object.defineProperty(el, k, d); } return el; };
const fsEl = adopt('#fs'), miniEl = adopt('#mini'), fsBtn = adopt('#fsBtn'), playBtn = adopt('#playBtn');
const playing = (index = 0, up = 4) => {
 S.cur = { key: 100 + index, song: ids[index] };
 S.up = ids.slice(index + 1, index + 1 + up).map((song, i) => ({ key: 200 + index + i, song }));
 S.playing = true; S.canNext = true; S.posMs = 0; S.at = performance.now();
};
const reduce = on => { if (on) env.classes.add('reduce-motion'); else env.classes.delete('reduce-motion'); };
const key = (k, target) => { let prevented = false; return { key: k, target, preventDefault() { prevented = true; }, get prevented() { return prevented; } }; };

test('the player bar ends with volume and Full screen, and the panel arrow has left it', () => {
 bar.buildBar();
 const right = /<div class="right">[^]*$/.exec(env.el('#bar').innerHTML)[0];
 const at = ['id="muteBtn"', 'id="vol"', 'id="fsBtn"'].map(k => right.indexOf(k));
 assert.ok(at.every((n, i) => n > 0 && (i === 0 || n > at[i - 1])), 'mute, volume, Full screen');
 assert.doesNotMatch(right, /npBtn|toggleNP/);
 // Mash and, without the panel, Friends come in before the mute button, so they lead the row.
 assert.match(read('crates/banana-desktop/assets/listen/panel.js'), /right\.insertBefore\(button, mute\);/);
});

test('one arrow in the corner opens and closes the panel: it points right while open and left while closed', () => {
 const arrow = env.el('#npBtn'), was = store.settings.showNowPlaying;
 const seen = {};
 arrow.setAttribute = (k, v) => { seen[k] = v; };
 for (const [open, name, label] of [[true, 'right', 'Hide Now playing panel'], [false, 'left', 'Show Now playing panel']]) {
  store.settings.showNowPlaying = open; delete bar.barCache.np; bar.renderBar();
  assert.equal(arrow.innerHTML, icon(name, 2));
  assert.equal(seen['aria-expanded'], String(open));
  assert.equal(seen.title, label);
 }
 store.settings.showNowPlaying = was; delete bar.barCache.np; bar.renderBar();
 // The button is in the page itself, outside the panel and the top bar, so a redraw or the slide never takes it or its focus away.
 const page = read('ui/index.html');
 assert.equal((page.match(/data-act=toggleNP/g) || []).length, 1);
 assert.match(page, /<\/main>\s*<button class="iconbtn nparrow" id=npBtn data-act=toggleNP aria-controls=np [^>]*><\/button>\s*<aside class=np id=np/);
 assert.match(read('ui/js/player/fullscreen.js'), /const BEHIND = '[^']*#npBtn[^']*';/, 'full screen covers it, so it stops taking focus there');
 // One place for both states, with its room kept free in the header and, with the panel closed, in the top bar.
 const css = read('ui/styles/player.css');
 assert.match(css, /\.nparrow\{position:absolute;top:24px;right:23px;z-index:21\}/);
 assert.equal((css.match(/\.nparrow\{/g) || []).length, 1);
 assert.doesNotMatch(css, /no-np[^{]*\.nparrow/, 'the closed panel does not move it');
 assert.match(css, /\.nphbtns\{[^}]*margin-right:32px\}/);
 assert.match(css, /\.app\.no-np \.topbar\{padding-right:59px\}/);
});

test('in a narrow window the arrow stays, opens the panel over the page, and a wide window shows it by itself', () => {
 const arrow = env.el('#npBtn'), was = store.settings.showNowPlaying;
 const points = () => arrow.innerHTML === icon('right', 2) ? 'right' : arrow.innerHTML === icon('left', 2) ? 'left' : '';
 store.settings.showNowPlaying = true; np.onPlayerChange();
 try {
  assert.deepEqual([np.npShown(), points()], [true, 'right']);
  env.os.set(np.NP_NARROW, true);
  assert.deepEqual([np.npShown(), points()], [false, 'left'], 'it starts closed there');
  np.setPanelOver(true);
  assert.deepEqual([np.npShown(), points()], [true, 'right']);
  np.setPanelOver(false);
  assert.deepEqual([np.npShown(), points()], [false, 'left']);
  assert.equal(store.settings.showNowPlaying, true, 'closing it there leaves the saved choice alone');
  env.os.set(np.NP_NARROW, false);
  assert.deepEqual([np.npShown(), points()], [true, 'right'], 'wide again: it shows by itself');
  // Open over the page, then wide, then narrow again: closed once more.
  env.os.set(np.NP_NARROW, true); np.setPanelOver(true); env.os.set(np.NP_NARROW, false); env.os.set(np.NP_NARROW, true);
  assert.equal(np.npShown(), false);
  env.os.set(np.NP_NARROW, false);
  // Turned off by the listener in a wide window: it stays off.
  store.settings.showNowPlaying = false; np.onPlayerChange();
  env.os.set(np.NP_NARROW, true); env.os.set(np.NP_NARROW, false);
  assert.deepEqual([np.npShown(), points()], [false, 'left']);
 } finally { env.os.set(np.NP_NARROW, false); store.settings.showNowPlaying = was; np.onPlayerChange(); }
 const main = read('ui/js/main.js');
 assert.match(main, /case 'toggleNP': showPanel\(!npShown\(\)\); break;/);
 assert.match(main, /npNarrow\(\) && npShown\(\)\) \{ e\.preventDefault\(\);[^\n]*showPanel\(false\);/, 'Esc puts it away');
});

test('the full-screen markup is a view of the bar: its controls carry the bar\'s own actions and its sliders the shared slider hooks', () => {
 const html = fs.shellHtml();
 assert.match(html, /<button class="iconbtn fs-close" data-act="closeFS" aria-label="Close full screen Now playing"/);
 for (const [ctl, act] of [['shuffle', 'shuffle'], ['prev', 'prev'], ['play', 'toggle'], ['next', 'next'], ['repeat', 'repeat'], ['mute', 'mute']]) {
  assert.match(html, new RegExp('<button class="ctl[^"]*" data-ctl="' + ctl + '" data-act="' + act + '"'), ctl + ' runs the same action as the bar');
 }
 // The bar's buttons use the same actions: one set of handlers (main.js), one host path (A.*).
 const barHtml = (bar.buildBar(), env.el('#bar').innerHTML);
 for (const act of ['shuffle', 'prev', 'toggle', 'next', 'repeat', 'mute']) assert.ok(barHtml.includes('data-act="' + act + '"'), act);
 assert.match(html, /<div class="seek" role="slider" tabindex="0" aria-label="Seek" aria-valuemin="0" data-slider="seek"[^>]*><div class="track"><div class="fill"><\/div><\/div><div class="knob"><\/div><span class="bubble" hidden><\/span><\/div>/);
 assert.match(html, /<div class="vol" role="slider" tabindex="0" aria-label="Volume" aria-valuemin="0" data-slider="vol" aria-valuemax="100"><div class="track"><div class="fill"><\/div><\/div><div class="knob"><\/div><\/div>/);
 assert.doesNotMatch(html, /<input/, 'no native range input');
 const idsUsed = [...html.matchAll(/ id="([^"]+)"/g)].map(m => m[1]);
 assert.deepEqual(idsUsed.sort(), ['fsQueue']);
 for (const id of ['seek', 'vol', 'tPos', 'tDur', 'playBtn', 'shufBtn', 'repBtn', 'muteBtn', 'prevBtn', 'nextBtn']) assert.ok(!html.includes(' id="' + id + '"'), 'no duplicate id ' + id);
 // The play button has the morph's two halves.
 assert.match(html, /<span class="pm" data-pm="L"><\/span><span class="pm" data-pm="R"><\/span>/);
 const miniHtml = mini.shellHtml();
 for (const needle of ['data-ctl="play"', 'data-ctl="prev"', 'data-ctl="next"', 'data-slider="seek"', 'data-tpos', 'data-mini="art"', 'data-mini="head"']) assert.ok(miniHtml.includes(needle), needle);
 assert.doesNotMatch(miniHtml, / id="/, 'the mini player takes no id');
});

test('the heart in both views is the one shared heart; a song that cannot be liked has none; an unavailable song shows its warning', () => {
 const s = DEMO.songs[0];
 const head = fs.headHtml(s);
 assert.match(head, /<button class="heart fsheart" data-act="like" data-id="[^"]+" aria-pressed="(?:true|false)" aria-label="[^"]+"><svg[^>]*>.*<\/svg><span class="hburst" aria-hidden="true">(?:<i><\/i>){6}<\/span><\/button>/);
 assert.match(mini.headHtml(s), /<button class="heart miniheart" data-act="like" data-id="/);
 assert.equal(likeableSong(s), true);
 const sc = { id: 'sc.x', title: 'S', artistName: 'U', sc: { sound: 's', link: 'https://soundcloud.com/a/b' } };
 const upload = { id: 'ap.up', title: 'Up', artistName: 'A', apple: true };
 const set = { ...sc, sc: { sound: null, link: 'https://soundcloud.com/a/sets/b' } };
 assert.equal(likeableSong(sc), true); assert.equal(likeableSong(set), false, 'a playlist is not a song'); assert.equal(likeableSong(upload), false);
 assert.doesNotMatch(fs.headHtml(upload), /class="heart/);
 assert.doesNotMatch(mini.headHtml(upload), /class="heart/);
 assert.match(fs.headHtml(null), /Nothing playing/);
 assert.match(mini.headHtml(null), /Nothing playing/);
 // title and artist are escaped
 assert.doesNotMatch(fs.headHtml({ ...s, title: '<img src=x>' }), /<img/);
 assert.doesNotMatch(mini.headHtml({ ...s, title: '<img src=x>' }), /<img/);
 S.cur = { key: 5, song: s.id, unavailable: 'fileMissing' }; S.canNext = true;
 assert.match(fs.headHtml(s), /class="npwarn"[^]*data-act="skipCur"[^]*data-act="retryU"/);
 S.cur = null;
});

test('slots and actions: a built-in Credits card, registered cards in order, an empty or failing card is skipped, and bad registrations are refused', () => {
 const s = DEMO.songs[0];
 const html = fs.slotsHtml(s);
 assert.match(html, /<section class="fs-slot" data-slot="credits"><h3>Credits<\/h3><dl class="fs-dl">/);
 assert.match(html, /<dt>Artist<\/dt><dd>/); assert.match(html, /<dt>Album<\/dt>/); assert.match(html, /<dt>Length<\/dt><dd>\d+:\d\d<\/dd>/); assert.match(html, /<dt>From<\/dt><dd>This PC<\/dd>/);
 assert.equal(fs.slotsHtml(null), '');
 assert.equal(fs.registerNowPlayingSlot('lyrics', { title: 'Lyrics', order: 5, render: song => '<p>' + song.title.length + ' chars</p>' }), true);
 assert.equal(fs.registerNowPlayingSlot('hidden', { title: 'Hidden', render: () => '' }), true);
 assert.equal(fs.registerNowPlayingSlot('boom', { title: 'Boom', render: () => { throw new Error('x'); } }), true);
 const withSlots = fs.slotsHtml(s);
 assert.ok(withSlots.indexOf('data-slot="lyrics"') >= 0 && withSlots.indexOf('data-slot="lyrics"') < withSlots.indexOf('data-slot="credits"'), 'order 5 comes before the built-in 10');
 assert.ok(!withSlots.includes('data-slot="hidden"') && !withSlots.includes('data-slot="boom"'), 'an empty or failing card draws nothing and breaks nothing');
 assert.equal(fs.registerNowPlayingSlot('', { render() {} }), false);
 assert.equal(fs.registerNowPlayingSlot('x', {}), false);
 assert.equal(fs.registerNowPlayingSlot('x', { render: 'no' }), false);
 for (const id of ['lyrics', 'hidden', 'boom']) assert.equal(fs.unregisterNowPlayingSlot(id), true);
 assert.equal(fs.unregisterNowPlayingSlot('lyrics'), false);
 assert.ok(!fs.slotsHtml(s).includes('lyrics'));
 // a top-bar action
 const ran = [];
 assert.equal(fs.registerNowPlayingAction({ id: 'info', label: 'Song info', icon: 'info', run: song => ran.push(song && song.id) }), true);
 playing(0);
 assert.match(fs.toolsHtml(), /<button class="iconbtn" data-act="fsAction" data-id="info" aria-label="Song info" title="Song info">/);
 assert.equal(fs.runNowPlayingAction('info'), true);
 assert.deepEqual(ran, [ids[0]], 'the action gets the current song');
 assert.equal(fs.runNowPlayingAction('nope'), false);
 fs.registerNowPlayingAction({ id: 'bad', run() { throw new Error('x'); } });
 assert.equal(fs.runNowPlayingAction('bad'), true, 'a failing action does not break the player');
 assert.equal(fs.registerNowPlayingAction({ id: 'z' }), false);
 fs.unregisterNowPlayingAction('info'); fs.unregisterNowPlayingAction('bad');
 assert.doesNotMatch(fs.toolsHtml(), /fsAction/);
 assert.match(fs.toolsHtml(), /data-act="fsQueue"[^>]*aria-controls="fsQueue"/);
 assert.match(fs.toolsHtml(), /data-act="openMini"/);
});

test('open: draws the view from the player state, focuses Close, makes the shell inert, and a second open does nothing', () => {
 reduce(false);
 playing(0);
 assert.equal(fs.fsOpen(), false);
 assert.equal(fs.openFullscreen({ from: fsBtn }), true);
 assert.equal(fs.fsOpen(), true);
 assert.equal(fsEl.hidden, false);
 assert.ok(fsEl.classes.has('in'), 'it rises in');
 assert.match(fsEl.innerHTML, /data-fs="art"/);
 assert.match(fsEl.querySelector('[data-fs="head"]').innerHTML, new RegExp(DEMO.songs[0].title));
 assert.match(fsEl.querySelector('[data-fs="art"]').innerHTML, /class="art fsart/, 'the big cover');
 assert.match(fsEl.querySelector('[data-fs="slots"]').innerHTML, /data-slot="credits"/);
 assert.equal(fsEl.querySelector('.fs-close').focused, 1, 'focus moves to Close');
 // the transport copy is in step
 assert.equal(fsEl.querySelector('[data-ctl="play"]').attrs['aria-label'], 'Pause');
 assert.equal(fsEl.querySelector('[data-pm="L"]').style.clipPath, bar.SHAPES.pauseL);
 assert.equal(fsEl.querySelector('[data-pm="R"]').style.clipPath, bar.SHAPES.pauseR);
 assert.equal(fs.openFullscreen(), false, 'already open');
 // a player change redraws only what changed
 const art = fsEl.querySelector('[data-fs="art"]'), before = art.innerHTML;
 S.playing = false; fs.renderFullscreen();
 assert.equal(fsEl.querySelector('[data-pm="L"]').style.clipPath, bar.SHAPES.playL, 'paused: the play shape');
 assert.equal(fsEl.querySelector('[data-ctl="play"]').attrs['aria-label'], 'Play');
 assert.equal(art.innerHTML, before, 'the cover is not redrawn for a pause');
 playing(1);
 fs.renderFullscreen();
 assert.match(fsEl.querySelector('[data-fs="head"]').innerHTML, new RegExp(DEMO.songs[1].title), 'a song change redraws the title');
 fs.closeFullscreen();
});

test('close: Esc, the close action and F all work; focus returns to what opened it; reduced motion hides at once and leaves nothing behind', () => {
 playing(0);
 fsBtn.focused = 0;
 reduce(true);
 try {
  fs.openFullscreen({ from: fsBtn });
  const e = key('Escape', {});
  assert.equal(fs.fullscreenKeys(e), true);
  assert.equal(e.prevented, true);
  assert.equal(fs.fsOpen(), false);
  assert.equal(fsEl.hidden, true, 'reduced motion: hidden at once');
  assert.equal(fsEl.innerHTML, '', 'and drawn only while open');
  assert.equal(fsEl.classes.has('in'), false);
  assert.ok(playBtn.focused + fsBtn.focused >= 1, 'focus goes back to the trigger (or the bar\'s play button when it is gone)');
  assert.equal(fs.fullscreenKeys(key('Escape', {})), false, 'closed: Esc is not used');
  assert.equal(fs.closeFullscreen(), false);
 } finally { reduce(false); }
 // with motion on it fades out first: still in the page for the transition, then hidden
 fs.openFullscreen({ from: fsBtn });
 fs.closeFullscreen();
 assert.equal(fsEl.classes.has('in'), false);
 assert.equal(fsEl.hidden, false, 'the fade runs before it is hidden');
 assert.equal(fs.fsOpen(), false);
});

test('the queue drawer shows the real Up next rows through the panel\'s own row markup, closes before the view on Esc, and redraws only when the queue changes', () => {
 reduce(true);
 try {
  playing(0, 4);
  fs.openFullscreen({ from: fsBtn });
  const q = () => fsEl.querySelector('[data-fs="queue"]');
  assert.equal(q().hidden, true, 'closed by default');
  assert.equal(fs.toggleFsQueue(), true);
  assert.equal(q().hidden, false);
  assert.ok(fsEl.classes.has('q-open'));
  const html = q().innerHTML;
  assert.equal((html.match(/class="uprow/g) || []).length, 4);
  for (const act of ['jump', 'removeQ']) assert.ok(html.includes('data-act="' + act + '"'), act + ' is the panel row\'s action');
  assert.ok(html.includes('class="upgrip"') && !html.includes('moveUp') && !html.includes('moveDown'), 'the drawer rows carry the drag grip and no arrows');
  assert.match(html, /<h3 id="fsqh">Up next<\/h3><button class="linkbtn" data-act="clearQ">Clear<\/button>/);
  assert.match(html, /class="uplist fs-uplist" role="list" aria-labelledby="fsqh" tabindex="-1"/);
  // unchanged queue: the list element is not rewritten
  const first = q().innerHTML; q()._html = first + '<!--kept-->'; fs.renderFullscreen();
  assert.ok(q().innerHTML.endsWith('<!--kept-->'), 'no redraw without a change');
  S.up = S.up.slice(1); fs.renderFullscreen();
  assert.equal((q().innerHTML.match(/class="uprow/g) || []).length, 3, 'a change redraws it');
  S.up = []; fs.renderFullscreen();
  assert.match(q().innerHTML, /Nothing queued/);
  // Esc inside the drawer closes only the drawer; outside it closes the view
  const inside = key('Escape', { closest: sel => sel === '#fsQueue' ? {} : null });
  assert.equal(fs.fullscreenKeys(inside), true);
  assert.equal(fs.fsQueueOpen(), false);
  assert.equal(fs.fsOpen(), true);
  assert.equal(fs.fullscreenKeys(key('Escape', { closest: () => null })), true);
  assert.equal(fs.fsOpen(), false);
 } finally { reduce(false); }
});

/* ---------- Sliders ---------- */
function rig() {
 const handlers = new Map();
 const doc = { addEventListener: (t, f) => { if (!handlers.has(t)) handlers.set(t, []); handlers.get(t).push(f); } };
 const captured = [], released = [];
 const mk = (slider, left, width) => {
  const el = { id: '', dataset: { slider }, attrs: { 'aria-disabled': 'false' }, left, width, focused: 0, classes: new Set(),
   getAttribute(k) { return this.attrs[k] ?? null; }, closest(sel) { return sel.split(',').map(x => x.trim()).includes('[data-slider]') ? el : null; },
   getBoundingClientRect() { return { left: this.left, right: this.left + this.width, width: this.width, top: 0, bottom: 16, height: 16 }; },
   querySelector() { return null; },
   setPointerCapture(p) { captured.push([slider, p]); }, releasePointerCapture(p) { released.push([slider, p]); }, focus() { this.focused++; } };
  el.classList = { toggle: (c, on) => { if (on) el.classes.add(c); else el.classes.delete(c); }, contains: c => el.classes.has(c), add: c => el.classes.add(c), remove: c => el.classes.delete(c) };
  return el;
 };
 sliders.initSliders(doc);
 const fire = (type, ev) => { let prevented = false; const e = { preventDefault() { prevented = true; }, stopPropagation() {}, pointerId: 1, pointerType: 'mouse', button: 0, altKey: false, ctrlKey: false, metaKey: false, ...ev }; for (const f of handlers.get(type) || []) f(e); return { prevented, e }; };
 return { seek: mk('seek', 100, 400), vol: mk('vol', 700, 120), fire, captured, released };
}

test('the full-screen and mini sliders are dragged by the bar\'s own code: capture, clamp, frozen time, one commit on release, and the keys', () => {
 playing(0);
 const dur = curSong().durationMs;
 const r = rig();
 env.take();
 const down = r.fire('pointerdown', { target: r.seek, clientX: 200 });
 assert.equal(down.prevented, true);
 assert.deepEqual(r.captured, [['seek', 1]]);
 assert.equal(state.seekDrag, true);
 assert.ok(r.seek.classes.has('is-drag'), 'the slider itself carries the drag state (the bar uses #bar.is-drag-seek)');
 assert.equal(bar.seekPreviewMs, Math.round(dur * 0.25));
 r.fire('pointermove', { target: { closest: () => null }, clientX: 5000 });
 assert.equal(bar.seekPreviewMs, dur, 'clamped at the end, outside the slider');
 r.fire('pointermove', { target: { closest: () => null }, clientX: -900 });
 assert.equal(bar.seekPreviewMs, 0, 'and at the start');
 r.fire('pointerup', { target: { closest: () => null }, clientX: 300 });
 assert.equal(state.seekDrag, false);
 assert.equal(r.seek.classes.has('is-drag'), false);
 const calls = env.take();
 assert.deepEqual(calls.at(-1), ['seekCommit', { position_ms: Math.round(dur * 0.5) }], 'the release is the one seek');
 assert.equal(calls.filter(c => c[0] === 'seekCommit').length, 1);
 // 50 moves at one spot send one message, not fifty (the bridge drops past its rate)
 r.fire('pointerdown', { target: r.seek, clientX: 200 }); env.take();
 for (let i = 0; i < 50; i++) r.fire('pointermove', { target: { closest: () => null }, clientX: 300 });
 assert.ok(env.take().filter(c => c[0] === 'seekPreview').length <= 1);
 r.fire('pointerup', { target: { closest: () => null }, clientX: 300 }); env.take();
 // the volume slider
 r.fire('pointerdown', { target: r.vol, clientX: 700 + 60 });
 assert.ok(r.vol.classes.has('is-drag'));
 r.fire('pointermove', { target: { closest: () => null }, clientX: 9999 });
 assert.equal(S.volume, 100);
 r.fire('pointerup', { target: { closest: () => null }, clientX: 9999 });
 assert.equal(env.take().at(-1)[0], 'setVolume');
 // keys on a data-slider element act on its own kind
 S.posMs = 10000; S.at = performance.now(); S.playing = false;
 const k = r.fire('keydown', { target: r.seek, key: 'ArrowRight' });
 assert.equal(k.prevented, true);
 assert.deepEqual(env.take().at(-1), ['seekCommit', { position_ms: 15000 }]);
 r.fire('keydown', { target: r.seek, key: 'ArrowUp' });
 assert.deepEqual(env.take().at(-1), ['seekCommit', { position_ms: 20000 }], 'Up is like Right');
 S.volume = 50; S.muted = false;
 r.fire('keydown', { target: r.vol, key: 'ArrowLeft' });
 assert.equal(S.volume, 45);
 const ignored = r.fire('keydown', { target: r.vol, key: 'a' });
 assert.equal(ignored.prevented, false);
 // a disabled slider is not dragged
 r.seek.attrs['aria-disabled'] = 'true';
 assert.equal(r.fire('pointerdown', { target: r.seek, clientX: 200 }).prevented, false);
});

test('the transport copy writes only what changed and uses the bar\'s labels and play shapes', () => {
 playing(0);
 const root = fake(), cache = {};
 transport.syncTransport(root, cache);
 const q = sel => root.querySelector(sel);
 assert.equal(q('[data-ctl="shuffle"]').attrs['aria-pressed'], 'false');
 assert.equal(q('[data-ctl="repeat"]').attrs['aria-label'], 'Repeat');
 assert.equal(q('[data-ctl="repeat"]').dataset.mode, 'off');
 assert.equal(q('[data-ctl="prev"]').disabled, false);
 assert.equal(q('[data-ctl="next"]').disabled, false);
 assert.equal(q('[data-ctl="play"]').attrs['aria-label'], bar.playLabel(true));
 S.shuffle = true; S.repeat = 'one'; S.canNext = false;
 transport.syncTransport(root, cache);
 assert.equal(q('[data-ctl="shuffle"]').attrs['aria-pressed'], 'true');
 assert.equal(q('[data-ctl="repeat"]').attrs['aria-label'], 'Repeat one song');
 assert.equal(q('[data-ctl="repeat"]').attrs['aria-pressed'], 'true');
 assert.equal(q('[data-ctl="next"]').disabled, true);
 // unchanged state: nothing is written again
 const play = q('[data-ctl="play"]'); play.attrs['aria-label'] = 'kept';
 transport.syncTransport(root, cache);
 assert.equal(play.attrs['aria-label'], 'kept');
 // nothing playing: Previous and Next are off and the seek is disabled
 S.cur = null; S.up = []; S.playing = false; S.shuffle = false; S.repeat = 'off';
 transport.syncTransport(root, cache);
 assert.equal(q('[data-ctl="prev"]').disabled, true);
 assert.equal(q('[data-slider="seek"]').attrs['aria-disabled'], 'true');
 assert.equal(q('[data-slider="seek"]').tabIndex, -1);
 assert.equal(q('[data-pm="L"]').style.clipPath, bar.SHAPES.playL);
 assert.equal(transport.ctl(null, 'play'), null);
 assert.equal(bar.repeatLabel('all'), 'Repeat all');
});

/* ---------- Mini player ---------- */
test('the mini player tells the shell its mode and the pin, leaves with Esc or the button, and never moves playback', () => {
 playing(0);
 store.miniOnTop = true;
 env.take();
 assert.equal(mini.miniActive(), false);
 assert.equal(mini.enterMini(), true);
 assert.equal(mini.miniActive(), true);
 assert.deepEqual(env.take(), [['windowMode', { mini: true, onTop: true }]], 'one message: mini on, kept on top');
 assert.equal(env.classes.has('mini-mode'), true);
 assert.equal(miniEl.hidden, false);
 assert.match(miniEl.innerHTML, /data-mini="head"/);
 assert.match(miniEl.querySelector('[data-mini="head"]').innerHTML, new RegExp(DEMO.songs[0].title));
 assert.equal(miniEl.querySelector('[data-ctl="play"]').focused, 1, 'focus lands on play');
 assert.equal(mini.enterMini(), false, 'already in it');
 assert.deepEqual(env.take(), []);
 // the pin
 assert.equal(mini.miniPinned(), true);
 assert.equal(mini.setMiniPinned(false), false);
 assert.equal(store.miniOnTop, false, 'remembered');
 assert.deepEqual(env.take(), [['windowMode', { mini: true, onTop: false }]], 'the shell hears the new pin at once');
 assert.match(miniEl.querySelector('[data-mini="win"]').innerHTML, /data-act="miniPin" aria-pressed="false"/);
 mini.setMiniPinned(true);
 assert.deepEqual(env.take(), [['windowMode', { mini: true, onTop: true }]]);
 assert.match(miniEl.querySelector('[data-mini="win"]').innerHTML, /aria-pressed="true"/);
 // the song changes in the mini player
 playing(2); mini.renderMini();
 assert.match(miniEl.querySelector('[data-mini="head"]').innerHTML, new RegExp(DEMO.songs[2].title));
 assert.deepEqual(env.take().filter(c => c[0] !== 'windowMode'), [], 'entering, drawing and pinning sent nothing to the player');
 // Esc leaves; the shell is told to put the window back, with no pin
 const e = key('Escape', {});
 assert.equal(mini.miniKeys(e), true);
 assert.equal(e.prevented, true);
 assert.equal(mini.miniActive(), false);
 assert.deepEqual(env.take(), [['windowMode', { mini: false, onTop: false }]]);
 assert.equal(env.classes.has('mini-mode'), false);
 assert.equal(miniEl.hidden, true);
 assert.equal(miniEl.innerHTML, '');
 assert.equal(mini.miniKeys(key('Escape', {})), false, 'out of it: Esc is not used');
 // setting the pin while it is not shown only remembers it
 mini.setMiniPinned(false);
 assert.deepEqual(env.take(), []);
 assert.equal(mini.exitMini(), false);
 // the button leaves too
 store.miniOnTop = true;
 mini.enterMini(); env.take();
 assert.equal(mini.exitMini(), true);
 assert.deepEqual(env.take(), [['windowMode', { mini: false, onTop: false }]]);
});

test('native window changes update the mini view without sending a second window request', () => {
 playing(0);
 mini.enterMini();
 env.take();
 shellEvents.dispatchEvent(new Event('banana:close-mini'));
 assert.equal(mini.miniActive(), false);
 assert.equal(miniEl.hidden, true);
 assert.deepEqual(env.take(), []);

 shellEvents.dispatchEvent(new Event('banana:open-mini'));
 assert.equal(mini.miniActive(), true);
 assert.equal(miniEl.hidden, false);
 assert.equal(S.playing, true);
 assert.deepEqual(env.take(), []);
 shellEvents.dispatchEvent(new Event('banana:close-mini'));
});

test('the mini player and full screen exclude each other; without the desktop shell the pin says so and is off', () => {
 reduce(true);
 try {
  playing(0);
  fs.openFullscreen({ from: fsBtn });
  assert.equal(mini.enterMini(), true, 'entering the mini player closes full screen');
  assert.equal(fs.fsOpen(), false);
  assert.equal(fs.openFullscreen(), false, 'and full screen will not open over it');
  mini.exitMini();
  assert.equal(fs.openFullscreen({ from: fsBtn }), true);
  fs.closeFullscreen();
 } finally { reduce(false); }
 // a host without the windowMode op (an older one, or a browser): the pin is disabled with an honest reason
 const real = globalThis.window.banana;
 globalThis.window.banana = new Proxy(real, { get: (t, op) => op === 'windowMode' ? undefined : t[op] });
 try {
  assert.equal(hasOp('windowMode'), false);
  assert.equal(mini.miniCanPin(), false);
  const win = mini.winHtml();
  assert.match(win, /data-act="miniPin" aria-pressed="false" aria-label="Keep on top" disabled title="Keeping on top needs the Banana desktop app"/);
  mini.enterMini(); mini.exitMini();
 } finally { globalThis.window.banana = real; }
 assert.equal(mini.miniCanPin(), true);
 assert.match(mini.winHtml(), /title="Keep on top of other windows"/);
 assert.match(mini.winHtml(), /data-act="closeMini" aria-label="Back to the full window"/);
});

test('a Mac has no mini player yet: its two buttons are locked and say so, and nothing else opens it', () => {
 const buttons = () => { renderNP(); return [env.el('#np').innerHTML, fs.toolsHtml()].map(html => html.match(/<button[^>]*data-act="openMini"[^>]*>/g)); };
 const button = state => ['<button class="iconbtn" data-act="openMini" aria-label="Open the mini player"' + state + '>'];
 playing(0);
 env.take();
 onMac(() => {
  assert.deepEqual(buttons(), [button(' disabled title="Not available on Mac yet."'), button(' disabled title="Not available on Mac yet."')], 'the panel and full screen');
  fs.openFullscreen({ from: fsBtn });
  assert.equal(mini.enterMini(), false);
  assert.equal(fs.fsOpen(), true, 'full screen stays as it was');
  fs.closeFullscreen();
  // The menu bar and the app's own window can ask too.
  shellEvents.dispatchEvent(new Event('banana:open-mini'));
  assert.equal(mini.miniActive(), false);
 });
 assert.equal(miniEl.hidden, true);
 assert.equal(env.classes.has('mini-mode'), false);
 assert.deepEqual(env.take().filter(([op]) => op === 'windowMode'), [], 'the app is asked for no window');
 assert.deepEqual(buttons(), [button(' title="Mini player"'), button(' title="Mini player"')], 'Windows keeps both');
 // A locked one is faint and does not light up under the pointer.
 assert.match(read('ui/styles/nowplaying-views.css'), /\.iconbtn\[data-act="openMini"\]:disabled\{opacity:\.4;background:none\}/);
});

// The column scrolls in a short window, and WebKit pulls it up when its parts are replaced (ui/holdHeight.js).
test('the player column keeps its height on a Mac while the next song is put in it', () => {
 const steps = () => {
  playing(0);
  fs.openFullscreen({ from: fsBtn });
  const log = [], head = fsEl.querySelector('[data-fs="head"]'), slots = fsEl.querySelector('[data-fs="slots"]');
  for (const [name, el] of [['head', head], ['slots', slots]]) Object.defineProperty(el, 'innerHTML', { get: () => '', set: () => { log.push(name); } });
  fsEl.querySelector('[data-fs="main"]').firstElementChild = { get offsetHeight() { log.push('laid out'); return 0; }, style: { set minHeight(v) { log.push(v || 'free'); } } };
  try { fs.renderFullscreen(); assert.deepEqual(log, [], 'nothing changed'); playing(1); fs.renderFullscreen(); } finally { fs.closeFullscreen(); }
  return log;
 };
 const real = globalThis.getComputedStyle;
 globalThis.getComputedStyle = () => ({ height: '612.5px' });
 try {
  assert.deepEqual(onMac(steps), ['612.5px', 'laid out', 'head', 'slots', 'laid out', 'free']);
  assert.deepEqual(steps(), ['head', 'slots']);
 } finally { globalThis.getComputedStyle = real; }
});

/* ---------- Wiring ---------- */
test('the views are wired into the page: elements, styles, preloads, actions, keys, the bar and panel buttons, and the shared motion', () => {
 const html = read('ui/index.html');
 assert.match(html, /<section class=fs id=fs aria-label="Now playing" hidden><\/section>/);
 const dupIds = [...html.matchAll(/ id=([\w-]+)[ >]/g)].map(m => m[1]).filter((x, i, all) => all.indexOf(x) !== i);
 assert.deepEqual(dupIds, [], 'no id appears twice in the page');
 assert.match(html, /<section class=mini id=mini aria-label="Mini player" hidden><\/section>/);
 assert.match(html, /<link rel="stylesheet" href="\/styles\/nowplaying-views\.css">/);
 for (const m of ['/js/player/fullscreen.js', '/js/player/mini.js', '/js/player/transport.js']) assert.ok(html.includes('<link rel="modulepreload" href="' + m + '">'), m);
 const main = read('ui/js/main.js');
 for (const c of ["case 'openFS': openFullscreen({from: b})", "case 'closeFS': closeFullscreen()", "case 'fsQueue': toggleFsQueue()", "case 'fsAction': runNowPlayingAction(id, b)", "case 'openMini': enterMini()", "case 'closeMini': exitMini()", "case 'miniPin': setMiniPinned(!miniPinned())", "case 'fullscreen': toggleFullscreen({from: target})"]) assert.ok(main.includes(c), c);
 assert.match(read('ui/js/player/fullscreen.js'), /const BEHIND = '[^']*#selbar'/, 'the selection bar goes inert behind the full-screen view too');
 assert.ok(main.includes("document.querySelector('dialog[open]')") && main.includes('BEHIND_ACTIONS'), 'a modal dialog owns Esc; page shortcuts are gated while a view is open');
 assert.match(main, /fullscreenKeys\(e\) \|\| miniKeys\(e\)/, 'Esc reaches the views before the page\'s own Esc');
 // F is in the one shortcut catalog and its resolver; the sheet and Settings list it
 const interfaceGroup = shortcutGroups(false).find(g => g.title === 'Interface');
 const item = interfaceGroup.items.find(i => i.id === 'fullscreen');
 assert.ok(item, 'listed in the shortcut sheet');
 assert.deepEqual(item.keys[0].display, ['F']);
 const OPEN = { editing: false, menuOpen: false, dialogOpen: false, inTab: false, inArrowList: false, onControl: false };
 assert.equal(resolveShortcut({ key: 'f' }, OPEN), 'fullscreen');
 assert.equal(resolveShortcut({ key: 'f' }, { ...OPEN, editing: true }), null, 'not while typing');
 assert.equal(resolveShortcut({ key: 'f', ctrlKey: true }, OPEN), 'find', 'Ctrl+F is still Find');
 // the bar and the panel open them
 const barSrc = read('ui/js/player/bar.js');
 assert.match(barSrc, /id="fsBtn" data-act="openFS" aria-label="Full screen Now playing"/);
 const np = read('ui/js/player/nowplaying.js');
 assert.match(np, /data-act="openMini"[^]*data-act="lyrics"/);
 assert.doesNotMatch(np, /data-act="openFS" aria-label="Open full screen/, 'Full screen is in the player bar only');
 assert.match(np, /renderBar\(\); renderFullscreen\(\); renderMini\(\);/, 'both redraw with every player change');
 // the song transition has the view as a place
 const st = read('ui/js/player/songTransition.js');
 assert.match(st, /fs: placeShown\('fs'\)/);
 assert.equal((st.match(/\['bar', 'np', 'side', 'fs'\]/g) || []).length, 2, 'run and resume both cover it');
 // the shell
 assert.match(read('crates/banana-ipc/src/bridge.js'), /"windowTheme", "windowMode",/);
});

test('motion and layout: the views reuse the bar\'s controls, tokens and handoff timings, and reduced motion removes every animation and transition in both', () => {
 const css = read('ui/styles/nowplaying-views.css');
 const flat = css.replace(/\/\*[^]*?\*\//g, '');
 // they do not redefine the handoff's controls
 for (const sel of ['.ctl.big .pm{', '.seek .track{', '.seek .knob{', '.hburst', '@keyframes pbPop', '@keyframes pbBurst', '.ctl.tg .dot{']) assert.ok(!flat.includes(sel), 'the handoff owns ' + sel);
 assert.match(flat, /\.fs,\.mini\{--pb-track:#3A352C;--pb-knob:#F5F1E6;--pb-bub-bg:#F5F1E6;--pb-bub-fg:#1A1813\}/, 'the same slider tokens as the bar');
 assert.match(flat, /:root\.light \.fs,:root\.light \.mini\{--pb-track:var\(--track-off\);/);
 // the slider's drag state works on the element itself
 const playbar = read('ui/styles/playbar.css');
 assert.match(playbar, /\.seek\.is-drag \.track,\.vol\.is-drag \.track\{height:8px\}/);
 assert.match(playbar, /\.seek\.is-drag \.knob,\.vol\.is-drag \.knob\{transform:scale\(1\)\}/);
 assert.match(playbar, /\[data-ctl="next"\]\.nudge svg\{animation:pbNudgeR \.3s ease-out\}/);
 assert.match(playbar, /\[data-ctl="prev"\]\.nudge svg\{animation:pbNudgeL \.3s ease-out\}/);
 // the mini player fills a small window and ignores the page zoom
 assert.match(flat, /html\.mini-mode\{zoom:1!important\}/);
 assert.match(flat, /html\.mini-mode \.app>:not\(\.mini\)\{display:none!important\}/);
 assert.match(flat, /\.mini\{position:fixed;inset:0;/);
 // reduced motion, from the setting or the OS
 assert.match(flat, /\.reduce-motion \.fs,\.reduce-motion \.fs \*,\.reduce-motion \.fs \*::before,\.reduce-motion \.fs \*::after,\.reduce-motion \.mini \*,\.reduce-motion \.mini \*::before,\.reduce-motion \.mini \*::after\{animation:none!important;transition:none!important\}/);
 assert.match(flat, /@media \(prefers-reduced-motion:reduce\)\{\.fs,\.fs \*,\.fs \*::before,\.fs \*::after,\.mini \*,\.mini \*::before,\.mini \*::after\{animation:none!important;transition:none!important\}\}/);
 assert.match(read('ui/styles/motion.css'), /\.reduce-motion \*,\.reduce-motion \*::before,\.reduce-motion \*::after\{animation:none!important;transition:none!important\}/);
 // the view rises and fades with the handoff's easing token, and the queue drawer slides
 assert.match(flat, /\.fs\{[^}]*transition:opacity \.26s var\(--ease\),transform \.26s var\(--ease\)\}/);
 assert.match(flat, /@keyframes fsQueueIn\{from\{opacity:0;transform:translateX\(16px\)\}to\{opacity:1;transform:none\}\}/);
 // layout: a two-column stage from 820px wide, the drawer floats under 900px, nothing escapes the window
 assert.match(flat, /@container fsmain \(min-width:820px\)/);
 assert.match(flat, /@media \(max-width:900px\)\{\.fs-queue\{position:absolute;/);
 assert.match(flat, /\.fs-main\{[^}]*overflow-y:auto;container:fsmain\/inline-size/);
});

test('the persisted pin is a plain boolean in the saved state, and the mode itself is never saved', () => {
 const src = read('ui/js/state.js');
 assert.match(src, /miniOnTop: s\.miniOnTop !== false,/, 'on by default');
 assert.match(src, /miniOnTop: store\.miniOnTop,/);
 assert.doesNotMatch(src, /miniActive|mini-mode|miniMode/, 'Banana always starts in the full window');
 assert.equal(typeof Lib.songs.size, 'number');
 assert.equal(typeof bridge.onMessage, 'function');
});

test('the drawer drags and steps exactly like the panel: the same drag binding on #fs, the same one-moveTo drop, Alt+Arrow, and a redraw first cancels a drag', () => {
 // initReorder binds the panel, the page and (new) the full-screen view; the drawer's rows are the panel's rows.
 const bound = new Map();
 const watch = sel => { const el = env.el(sel); el.addEventListener = (t, f, c) => { if (!bound.has(sel)) bound.set(sel, []); bound.get(sel).push(t); }; };
 for (const sel of ['#np', '#view', '#fs']) watch(sel);
 reorder.initReorder();
 for (const t of ['pointerdown', 'click', 'dragstart', 'keydown']) assert.ok(bound.get('#fs').includes(t), '#fs listens for ' + t);
 assert.deepEqual([...new Set(bound.get('#fs'))].sort(), [...new Set(bound.get('#np'))].sort(), 'the same set of listeners as the panel');
 // dropping a drawer row sends ONE moveTo through the same function the panel uses
 S.up = [10, 11, 12, 13].map((k, i) => ({ key: k, song: ids[i + 1] }));
 env.take();
 assert.equal(reorder.moveQueueEntry(['11', '12', '10', '13'], { from: 0, to: 2, id: '10' }), true);
 assert.deepEqual(env.take(), [['moveTo', { entry: 10, before: 13 }]]);
 // source: the binding, the scroller and the redraw guard
 const src = read('ui/js/reorder.js');
 assert.match(src, /if \(fsEl\) bindListDrag\(fsEl, \{\n  row: '\.uprow', handle: '\.uprow', ignore: queueControls[^]*scroller: list => list\.querySelector\('\.fs-uplist'\)/);
 assert.match(src, /if \(fsEl\) fsEl\.addEventListener\('keydown', altStep\)/);
 assert.match(src, /const queueRoot = \(\) =>[^]*'#fsQueue' : '#np'/, 'keyboard focus goes back into the drawer when the step happened there');
 assert.match(read('ui/js/player/fullscreen.js'), /cache\.queue = qk; cancelWithin\(q\);/);
 assert.match(read('ui/js/player/fullscreen.js'), /if \(!r \|\| !open\) return false;\n cancelWithin\(r\);\n open = false;/);
 assert.match(read('ui/js/batch.js'), /t\.closest\('#np, #fs, #mini, #bar, dialog, #menu'\)/, 'Ctrl+A in the views is not "select every song"');
 assert.match(read('ui/styles/selection.css'), /\.uplist\.drag-on \.uprow\.lifted\{/, 'the drawer list is an .uplist, so it takes the lift and make-way styles');
 assert.match(fs.queueHtml(), /class="uplist fs-uplist"/);
});
