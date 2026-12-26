// The sidebar motion handoff on the real playlist sidebar: the search field, rows that fold while you type, the sort menu,
// the glide to a new order, drag and Alt+Arrow reordering, the persisted Custom order and reduced motion. All data is synthetic.
import { componentStyles } from './componentStyles.mjs';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { installEnv, onMac } from './env.mjs';

const env = installEnv();
delete globalThis.window.banana;
globalThis.innerWidth = 1366; globalThis.innerHeight = 900;
const state = await import('../../ui/js/state.js');
const { Lib, store, loadLibrary, save, flushSave, KEY } = state;
const { DEMO } = await import('../../ui/js/demo.js');
loadLibrary(DEMO);
const model = await import('../../ui/js/logic/playlists.js');
const sidebar = await import('../../ui/js/views/sidebar.js');
const motion = await import('../../ui/js/views/sidebarMotion.js');
const menuMod = await import('../../ui/js/ui/menu.js');
const { resetProviderState } = await import('../../ui/js/providers.js');

const read = rel => readFileSync(new URL('../../' + rel, import.meta.url), 'utf8');
const css = read('ui/styles/sidebar-motion.css');
const rules = text => [...text.replace(/\/\*[^]*?\*\//g, '').matchAll(/([^{}]+)\{([^{}]*)\}/g)].map(m => [m[1].trim(), m[2].trim().replace(/;\s+/g, ';')]);
const rule = (text, selector) => { const hits = rules(text).filter(([s]) => s.split(',').map(x => x.trim()).includes(selector)); return hits.length ? hits.map(h => h[1]).join(';') : null; };
const decl = (body, prop) => { const m = new RegExp('(?:^|;)' + prop + ':([^;]*)').exec(body || ''); return m ? m[1] : null; };

const NAMES = ['Alpha', 'Bravo', 'Café', 'Delta', 'Echo', 'Foxtrot'];
function seedPlaylists() {
 resetProviderState();
 store.playlists = NAMES.map((n, i) => ({ id: 'mine.' + i, title: n, source: 'banana', cover: ['orb', '#111111', '#222222', '#333333'], songIds: ['d101', 'd102', 'd103'].slice(0, i % 3 + 1) }));
 for (const k of Object.keys(store.plPlayed)) delete store.plPlayed[k];
 NAMES.forEach((_, i) => { store.plPlayed['mine.' + i] = 100 + (i * 7) % 6; });
 store.plSort = 'custom'; store.plOrder = []; store.plService = 'all'; store.plGroup = false; store.plCollapsed = {};
 sidebar.PLS.open = false; sidebar.PLS.filter = '';
 loadLibrary(DEMO);
}
const html = () => { sidebar.renderPlaylists(); return env.el('#pllist').innerHTML; };
const ids = h => [...h.matchAll(/<div class="plr(?: gone)?" data-mk="r:([^"]+)"/g)].map(m => m[1]);
const shown = h => [...h.matchAll(/<div class="plr" data-mk="r:([^"]+)"/g)].map(m => m[1]);
const folded = h => [...h.matchAll(/<div class="plr gone" data-mk="r:([^"]+)"/g)].map(m => m[1]);
const mine = list => list.filter(x => x.startsWith('mine.'));

test('the numbers are the handoff\'s: timings, drag threshold, row pitch, easings', () => {
 assert.deepEqual({ ...motion.MOTION, edge: undefined, edgeStep: undefined }, {
  searchOpen: 220, searchClose: 160, searchTextDelay: 60, searchText: 120, rowFold: 160, rowFade: 120, menuOpen: 140, menuClose: 100,
  sortMove: 240, sortStagger: 12, sortStaggerMax: 8, dragThreshold: 4, dragLift: 120, dragShift: 160, drop: 200,
  dropEase: 'cubic-bezier(.3,1.3,.5,1)', dragScale: 1.03, ease: 'cubic-bezier(.2,.8,.2,1)', easeIn: 'cubic-bezier(.4,0,1,1)', edge: undefined, edgeStep: undefined
 });
 assert.equal(motion.MOTION.edge, 40); assert.equal(motion.MOTION.edgeStep, 8);
 // Search field.
 assert.equal(decl(rule(css, '.sf'), 'grid-template-rows'), '0fr');
 assert.equal(decl(rule(css, '.sf'), 'visibility'), 'hidden');
 assert.equal(decl(rule(css, '.sf-box'), 'clip-path'), 'inset(0 0 0 calc(100% - 96px) round 10px)');
 assert.equal(decl(rule(css, '.sf-box'), 'transition'), 'clip-path calc(160*1ms*var(--k)) cubic-bezier(.4,0,1,1),opacity calc(160*1ms*var(--k)) cubic-bezier(.4,0,1,1)');
 assert.equal(decl(rule(css, '.pl-search-open .sf'), 'grid-template-rows'), '1fr');
 assert.equal(decl(rule(css, '.pl-search-open .sf-box'), 'clip-path'), 'inset(0 0 0 0 round 10px)');
 assert.equal(decl(rule(css, '.pl-search-open .sf-box'), 'transition'), 'clip-path calc(220*1ms*var(--k)) cubic-bezier(.2,.8,.2,1),opacity calc(220*.5ms*var(--k)) cubic-bezier(.2,.8,.2,1),border-color calc(120ms*var(--k)),box-shadow calc(120ms*var(--k))');
 assert.equal(decl(rule(css, '.pl-search-open .sf-input'), 'transition'), 'opacity calc(120*1ms*var(--k)) calc(60*1ms*var(--k))');
 assert.equal(decl(rule(css, '.sf-input'), 'transition'), 'opacity calc(80ms*var(--k))');
 assert.equal(decl(rule(css, '.sf-box:focus-within'), 'box-shadow'), '0 0 0 3px rgba(255,210,63,.14)');
 assert.equal(decl(rule(css, '.sf-box:focus-within'), 'border-color'), 'var(--accent)');
 assert.equal(decl(rule(css, '.sf-input'), 'caret-color'), 'var(--accent)');
 assert.equal(decl(rule(css, '.sf-input:focus'), 'outline'), 'none', 'the input never draws its own focus box');
 // Rows fold.
 assert.equal(decl(rule(css, '.plr'), 'transition'), 'grid-template-rows calc(160*1ms*var(--k)) cubic-bezier(.2,.8,.2,1),opacity calc(120*1ms*var(--k)) cubic-bezier(.2,.8,.2,1)');
 assert.equal(decl(rule(css, '.plr.gone'), 'grid-template-rows'), '0fr');
 assert.equal(decl(rule(css, '.plr.gone'), 'opacity'), '0');
 assert.equal(decl(rule(css, '.plr.gone .plr-in>.plrow'), 'transform'), 'scale(.96)');
 assert.equal(decl(rule(css, '.plrow mark'), 'background'), 'none');
 assert.equal(decl(rule(css, '.plnomatch'), 'transition'), 'opacity calc(120*1ms*var(--k)),transform calc(120*1ms*var(--k))');
 assert.equal(decl(rule(css, '.plnomatch'), 'transform'), 'translateY(-4px)');
 // Sort menu.
 assert.equal(decl(rule(css, '.menu[data-kind="side"]'), 'animation'), 'menuIn calc(140*1ms*var(--k)) cubic-bezier(.2,.8,.2,1) both');
 assert.equal(decl(rule(css, '.menu[data-kind="side"].closing'), 'animation'), 'menuOut calc(100*1ms*var(--k)) cubic-bezier(.4,0,1,1) both');
 assert.match(css, /@keyframes menuIn\{from\{opacity:0;transform:scale\(\.94\) translateY\(-4px\)\}to\{opacity:1;transform:none\}\}/);
 assert.match(css, /@keyframes menuOut\{from\{opacity:1;transform:none\}to\{opacity:0;transform:scale\(\.97\) translateY\(-2px\)\}\}/);
 assert.equal(decl(rule(css, '.menu[data-kind="side"] [role^="menuitem"] .tick'), 'transition'), 'opacity calc(140*1ms*var(--k)),transform calc(140*1ms*var(--k)) cubic-bezier(.2,1.6,.4,1)');
 assert.equal(decl(rule(css, '.menu[data-kind="side"] [role^="menuitem"] .tick'), 'transform'), 'scale(.4)');
 // Sort glide and the sort icon.
 assert.equal(decl(rule(css, '.pllist.sorting .plr'), 'transition'), 'none');
 assert.match(css, /@keyframes sortTick\{0%\{transform:none\}40%\{transform:translateY\(2px\) scaleY\(\.85\)\}100%\{transform:none\}\}/);
 assert.equal(decl(rule(css, '#plSortBtn.ticked .sorticon'), 'animation'), 'sortTick calc(240*1ms*var(--k)) cubic-bezier(.2,.8,.2,1)');
 // Drag.
 assert.equal(decl(rule(css, '.plr.lifted .plr-in>.plrow'), 'transform'), 'scale(1.03)');
 assert.equal(decl(rule(css, '.plr.lifted .plr-in>.plrow'), 'box-shadow'), '0 12px 30px var(--lift-shadow)');
 assert.match(css, /html\{--k:1\}\n\.side\{--sf-bg:#161410;--sf-line:#2A2620;--lift-bg:#1F1C16;--lift-shadow:rgba\(0,0,0,\.55\)\}/, '--k is 1 on html so the menu outside the sidebar sees it');
 assert.equal(decl(rule(css, '.pllist.drag-on .plr'), 'transition'), 'transform calc(160*1ms*var(--k)) cubic-bezier(.2,.8,.2,1)');
 assert.equal(decl(rule(css, '.pllist.drag-on .plr.dropping'), 'transition'), 'transform calc(200*1ms*var(--k)) cubic-bezier(.3,1.3,.5,1)');
 assert.equal(decl(rule(css, '.plr.lifted .plr-in,.plr.dropping .plr-in'.split(',')[0]), 'overflow'), 'visible');
 // Reduced motion removes everything in the sidebar's motion.
 assert.match(css, /\.reduce-motion \.sf,[^{]*\.reduce-motion \.plr \*[^{]*\{animation:none!important;transition:none!important\}/);
 assert.match(css, /@media \(prefers-reduced-motion:reduce\)\{\.sf,/);
});

test('the sort menu lists Custom order (the default), Recently played, Name and Most songs, with the check on the current one', () => {
 seedPlaylists();
 assert.equal(store.plSort, 'custom');
 const items = sidebar.playlistMenuItems().filter(i => i.group === 'sort' && !i.heading);
 assert.deepEqual(items.map(i => i.label), ['Custom order', 'Recently played', 'Name', 'Most songs']);
 assert.deepEqual(items.map(i => !!i.checked), [true, false, false, false]);
 assert.equal(sidebar.playlistSortIsActive(), false, 'Custom order is the default state');
 sidebar.applyPlaylistMenuChoice('sort:name');
 assert.deepEqual(sidebar.playlistMenuItems().filter(i => i.group === 'sort' && !i.heading).map(i => !!i.checked), [false, false, true, false]);
 assert.equal(sidebar.playlistSortIsActive(), true);
 sidebar.applyPlaylistMenuChoice('sort:custom');
 assert.equal(store.plSort, 'custom');
});

test('accent and case insensitive matching: the matched letters are marked, the rest of the row folds away with no row removed', () => {
 seedPlaylists();
 assert.deepEqual(model.playlistMatch('Café Nights', 'cafe'), { at: 0, len: 4 });
 assert.deepEqual(model.playlistMatch('Night Drive', 'DRIVE'), { at: 6, len: 5 });
 assert.equal(model.playlistMatch('Golden Hour', 'xyz'), null);
 assert.equal(model.playlistMatch('Golden Hour', '  '), null);
 sidebar.PLS.open = true; sidebar.PLS.filter = 'caf';
 const h = html();
 // Every playlist stays in the list (so it can fold and unfold); only the matching one is shown.
 assert.ok(mine(ids(h)).length === 6);
 assert.deepEqual(mine(shown(h)), ['mine.2']);
 assert.equal(mine(folded(h)).length, 5);
 assert.match(h, /<span class="t ellipsis db"><mark>Caf<\/mark>é<\/span>/, 'the matching letters are marked, accents kept');
 // A folded row leaves the tab order and the screen reader's reading; a shown one keeps both. While filtering it says "playlist".
 assert.match(h, /<div class="plr gone" data-mk="r:mine\.0" data-id="mine\.0" inert><div class="plr-in" data-mk="i"><button class="plrow"[^>]* tabindex="-1" aria-roledescription="playlist" data-mk="b">/);
 assert.match(h, /<div class="plr" data-mk="r:mine\.2" data-id="mine\.2"><div class="plr-in" data-mk="i"><button class="plrow"[^>]*aria-roledescription="playlist" data-mk="b">/);
 // No match: the line fades in in place with the query in it.
 sidebar.PLS.filter = 'zzz';
 const none = html();
 assert.deepEqual(mine(shown(none)), []);
 assert.match(none, /<p class="plempty plnomatch show" data-mk="nomatch" role="status">No playlist matches \u201czzz\u201d\.<\/p>/);
 // With a match the line stays in the list but hidden, so it can fade out.
 sidebar.PLS.filter = 'caf';
 assert.match(html(), /<p class="plempty plnomatch" data-mk="nomatch" aria-hidden="true">/);
 // Clearing the search shows every row again with the draggable description.
 sidebar.PLS.filter = '';
 const all = html();
 assert.equal(mine(shown(all)).length, 6);
 assert.equal(folded(all).length, 0);
 assert.match(all, /aria-roledescription="playlist, draggable"/);
 assert.doesNotMatch(all, /plnomatch|<mark>/);
 sidebar.PLS.open = false;
});

test('the search field is always in the page; opening it reveals it, focuses it and makes it tabbable, closing hides it again', () => {
 const index = read('ui/index.html');
 assert.match(index, /<div class=sf id=plSearchRow aria-hidden=true><div class=sf-in><label class=sf-box for=plq>.*<input class=sf-input id=plq type=search placeholder="Find a playlist" aria-label="Find a playlist" autocomplete=off spellcheck=false tabindex=-1><button class="iconbtn sf-x" id=plSearchClose data-act=plSearchClose aria-label="Close playlist search" tabindex=-1>/);
 const side = env.el('.side'), input = env.el('#plq'), row = env.el('#plSearchRow'), clear = env.el('#plSearchRow .sf-x'), btn = env.el('#plSearchBtn');
 const on = new Set();
 side.classList = { toggle: (c, v) => { if (v) on.add(c); else on.delete(c); }, contains: c => on.has(c), add: c => on.add(c), remove: c => on.delete(c) };
 const attrs = {}; row.setAttribute = (k, v) => { attrs[k] = v; }; btn.setAttribute = (k, v) => { attrs['btn.' + k] = v; };
 sidebar.PLS.open = true; sidebar.PLS.filter = 'ab';
 sidebar.renderPlSearch();
 assert.ok(on.has('pl-search-open'));
 assert.equal(attrs['aria-hidden'], 'false'); assert.equal(attrs['btn.aria-expanded'], true); assert.equal(attrs['btn.aria-pressed'], true);
 assert.equal(input.tabIndex, 0); assert.equal(clear.tabIndex, 0); assert.equal(input.value, 'ab');
 sidebar.PLS.open = false; sidebar.PLS.filter = '';
 sidebar.renderPlSearch();
 assert.equal(on.has('pl-search-open'), false);
 assert.equal(attrs['aria-hidden'], 'true');
 assert.equal(input.tabIndex, -1); assert.equal(clear.tabIndex, -1, 'closed: out of the tab order');
 assert.equal(input.value, '', 'closing clears the text');
 const main = read('ui/js/main.js');
 assert.match(main, /case 'plSearch': PLS\.open = !PLS\.open; if \(!PLS\.open\) PLS\.filter = ''; renderPlSearch\(\); renderPlaylists\(\); if \(PLS\.open\) \$\('#plq'\)\.focus\(\); break;/, 'the icon opens it and focuses the input');
 assert.match(main, /case 'plSearchClose': PLS\.open = false; PLS\.filter = ''/, 'the X closes it and clears the text');
 assert.match(main, /if \(t\.id === 'plq'\) \{ e\.preventDefault\(\); PLS\.open = false; PLS\.filter = ''; renderPlSearch\(\); renderPlaylists\(\); \$\('#plSearchBtn'\)\.focus\(\); return; \}/, 'Esc closes it and clears the text');
});

test('Custom order: other sorts never change it; a drag or Alt+Arrow customizes from the order on screen at that moment', () => {
 seedPlaylists();
 // Never customized: Custom order shows the Recently played order, new playlists first.
 const recent = mine(ids(html()));
 assert.deepEqual(recent, ['mine.5', 'mine.4', 'mine.3', 'mine.2', 'mine.1', 'mine.0'].sort((a, b) => store.plPlayed[b] - store.plPlayed[a] || (a < b ? -1 : 1)));
 // Switch to Name, then drag Bravo above Alpha: the list becomes Custom order built from the Name order on screen.
 sidebar.applyPlaylistMenuChoice('sort:name');
 assert.deepEqual(mine(ids(html())), ['mine.0', 'mine.1', 'mine.2', 'mine.3', 'mine.4', 'mine.5']);
 assert.deepEqual(store.plOrder, [], 'choosing a sort does not touch the custom order');
 const onScreen = ids(html());
 const moved = [onScreen[1], onScreen[0], ...onScreen.slice(2)];
 sidebar.reorderShown(moved);
 assert.equal(store.plSort, 'custom');
 assert.deepEqual(mine(store.plOrder), ['mine.1', 'mine.0', 'mine.2', 'mine.3', 'mine.4', 'mine.5']);
 assert.deepEqual(mine(ids(html())), ['mine.1', 'mine.0', 'mine.2', 'mine.3', 'mine.4', 'mine.5']);
 const saved = [...store.plOrder];
 // Other sorts leave it alone, and so does coming back to it.
 for (const sort of ['recent', 'name', 'songs']) {
  sidebar.applyPlaylistMenuChoice('sort:' + sort);
  assert.deepEqual(store.plOrder, saved, 'sort:' + sort + ' keeps the custom order');
 }
 sidebar.applyPlaylistMenuChoice('sort:custom');
 assert.deepEqual(mine(ids(html())), ['mine.1', 'mine.0', 'mine.2', 'mine.3', 'mine.4', 'mine.5']);
 // A new playlist appears first; one that was deleted is skipped.
 store.playlists.push({ id: 'mine.new', title: 'Fresh', source: 'banana', cover: ['orb', '#111111', '#222222', '#333333'], songIds: [] });
 store.plPlayed['mine.new'] = 9999;
 loadLibrary(DEMO);
 assert.equal(mine(ids(html()))[0], 'mine.new');
 store.playlists = store.playlists.filter(p => p.id !== 'mine.new');
 loadLibrary(DEMO);
});

test('the custom order persists across restarts, and Apple Music row ids never reach storage', () => {
 seedPlaylists();
 store.plOrder = ['mine.3', 'apple:library.playlist.n1', 'mine.1', 'appleSaved:2', 'mine.0'];
 store.plSort = 'custom';
 save(); flushSave();
 const raw = JSON.parse(localStorage.getItem(KEY));
 assert.deepEqual(raw.plOrder, ['mine.3', 'mine.1', 'mine.0'], 'only Banana-owned and other non-Apple ids are written');
 assert.equal(raw.plSort, 'custom');
 assert.deepEqual(store.plOrder, ['mine.3', 'apple:library.playlist.n1', 'mine.1', 'appleSaved:2', 'mine.0'], 'this session keeps the Apple places in memory');
 // A restart reads it back: a fresh copy of the state module sees the saved list, with junk and repeats cleaned.
 localStorage.setItem(KEY, JSON.stringify({ ...raw, plOrder: ['mine.3', 7, 'mine.3', 'apple:x', { a: 1 }, 'mine.1', 'a'.repeat(300)] }));
 return import('../../ui/js/state.js?restart').then(fresh => {
  assert.deepEqual(fresh.store.plOrder, ['mine.3', 'mine.1']);
  assert.equal(fresh.store.plSort, 'custom');
  localStorage.setItem(KEY, JSON.stringify({ ...raw, plSort: 'bogus', plOrder: 'nope' }));
  return import('../../ui/js/state.js?restart2');
 }).then(fresh => {
  assert.equal(fresh.store.plSort, 'custom', 'a bad sort falls back to Custom order, the default');
  assert.deepEqual(fresh.store.plOrder, []);
  localStorage.setItem(KEY, JSON.stringify(raw));
 });
});

test('moving a group of rows keeps the playlists that are not on screen in their places', () => {
 const base = ['a', 'b', 'c', 'd', 'e'];
 assert.deepEqual(model.applyShownOrder(base, ['d', 'b']), ['a', 'd', 'c', 'b', 'e']);
 assert.deepEqual(model.applyShownOrder(base, ['e', 'a'], ['z', 'a', 'y']), ['e', 'b', 'c', 'd', 'a', 'z', 'y'], 'saved ids that have no playlist now stay at the end');
 // A playlist that disappears while a row is dragged (a sync, a delete) cannot leave a hole or a stray id in the saved order.
 assert.deepEqual(model.applyShownOrder(['a', 'b', 'c', 'd'], ['c', 'x', 'a'], []), ['c', 'b', 'a', 'd'], 'ids no longer in the list are dropped before the slots are filled');
 assert.deepEqual(model.applyShownOrder(['a', 'b', 'c'], ['b', 'a', 'b'], []), ['b', 'a', 'c'], 'a repeated id counts once');
 assert.deepEqual(model.sortCustom([{ id: 'a' }, { id: 'b' }, { id: 'c' }], ['c', 'a'], { b: 1 }).map(p => p.id), ['b', 'c', 'a']);
 assert.deepEqual(model.sortPlaylists([{ id: 'a', title: 'B' }, { id: 'b', title: 'A' }], 'name', {}, ['a', 'b']).map(p => p.id), ['b', 'a'], 'Name ignores the custom order');
});

/* ---------- Drag, with stand-in rows ---------- */
function fakeList(count, pitch = 54, top = 100) {
 const handlers = new Map(), listClasses = new Set();
 const list = {
  scrollTop: 0, children: [], classes: listClasses,
  classList: { add: c => listClasses.add(c), remove: c => listClasses.delete(c), contains: c => listClasses.has(c) },
  addEventListener(t, f) { if (!handlers.has(t)) handlers.set(t, []); handlers.get(t).push(f); },
  getBoundingClientRect: () => ({ top, bottom: top + 300, left: 0, right: 240, height: 300, width: 240 }),
  contains: el => list.children.includes(el),
  querySelectorAll: () => list.children
 };
 for (let i = 0; i < count; i++) {
  const cls = new Set(['plr']);
  const row = { dataset: { id: 'r' + i }, style: { transform: '' }, cls, parentElement: list, matches: sel => sel === '.plr',
   classList: { add: (...c) => c.forEach(x => cls.add(x)), remove: (...c) => c.forEach(x => cls.delete(x)), contains: c => cls.has(c) },
   getBoundingClientRect: () => ({ top: top + i * pitch, height: 52 }) };
  const button = { closest: sel => sel === '.plrow' ? button : sel === '.plr' ? row : null };
  row.button = button;
  list.children.push(row);
 }
 const fire = (type, ev) => { let prevented = false, stopped = false; const e = { preventDefault() { prevented = true; }, stopPropagation() { stopped = true; }, ...ev }; for (const f of handlers.get(type) || []) f(e); return { prevented, stopped }; };
 return { list, fire };
}
const winHandlers = new Map();
globalThis.window.addEventListener = (t, f) => { if (!winHandlers.has(t)) winHandlers.set(t, new Set()); winHandlers.get(t).add(f); };
globalThis.window.removeEventListener = (t, f) => { if (winHandlers.has(t)) winHandlers.get(t).delete(f); };
const win = (type, ev) => { for (const f of [...(winHandlers.get(type) || [])]) f({ preventDefault() {}, stopPropagation() {}, ...ev }); };
const down = (L, i, y, extra = {}) => L.fire('pointerdown', { button: 0, pointerType: 'mouse', clientY: y, target: L.list.children[i].button, ...extra });
async function tick() { await new Promise(r => setTimeout(r, 0)); }

test('drag arithmetic: the dragged row is clamped to the ends of its list, the target is the nearest spot, rows make way by the row\'s own pitch', () => {
 const tops = [0, 54, 108, 162, 216], uniform = motion.dragGeometry(tops, [46, 46, 46, 46, 46], 1);
 assert.equal(uniform.pitch, 54);
 assert.deepEqual(uniform.slot, [0, 54, 108, 162, 216]);
 assert.equal(motion.slotOffset(-500, uniform), -54);
 assert.equal(motion.slotOffset(500, uniform), 3 * 54);
 assert.equal(motion.slotOffset(70, uniform), 70);
 assert.equal(motion.slotTarget(26, uniform), 1, 'less than half a row stays');
 assert.equal(motion.slotTarget(28, uniform), 2, 'more than half a row moves one');
 assert.equal(motion.slotTarget(-108, motion.dragGeometry(tops, [46, 46, 46, 46, 46], 2)), 0);
 // A taller first row (an unavailable song has a second line): real positions, not one pitch measured from the first two rows.
 const tall = [0, 100, 154, 208, 262], hs = [92, 46, 46, 46, 46];
 const g = motion.dragGeometry(tall, hs, 3);
 assert.equal(g.pitch, 54, 'the dragged row\'s own pitch');
 assert.deepEqual(g.slot, [0, 100, 154, 208, 262], 'the spots are the real row tops, so staying put is offset 0');
 assert.equal(motion.slotTarget(-54, g), 2, 'one row up lands in the third place');
 assert.equal(motion.slotTarget(-108, g), 1, 'two rows up lands in the second place, not the first');
 assert.equal(motion.slotTarget(-208, g), 0);
 assert.equal(motion.slotOffset(-999, g), -208);
 assert.equal(motion.slotOffset(999, g), 54, 'only the last row is below it');
 // The last row is the tall one: its pitch is its height plus the gap.
 const g2 = motion.dragGeometry([0, 54, 108], [46, 46, 92], 0);
 assert.deepEqual(g2.slot, [0, 54, 154], 'the last spot is below the tall last row: its height plus the gap');
 assert.equal(motion.slotTarget(140, g2), 2);
 assert.deepEqual([0, 1, 2, 3, 4].map(i => motion.makeWay(i, 1, 3, 54)), [0, 0, -54, -54, 0], 'moving down: the rows passed move up');
 assert.deepEqual([0, 1, 2, 3, 4].map(i => motion.makeWay(i, 3, 1, 54)), [0, 54, 54, 0, 0], 'moving up: the rows passed move down');
});

test('a press that moves under 4px is a click; past 4px it lifts the row, rows make way, and the drop saves the new order after 200 ms', async () => {
 const L = fakeList(5);
 let drops = [], timers = [];
 const realSet = globalThis.setTimeout;
 globalThis.setTimeout = (f, ms) => { timers.push([f, ms]); return timers.length; };
 try {
  motion.bindListDrag(L.list, { canDrag: () => true, onDrop: (order, box) => drops.push([order, box === L.list]) });
  // Under the threshold: no drag, no lift, the click goes through.
  down(L, 1, 200);
  win('pointermove', { clientY: 203 });
  assert.equal(motion.isDragging(), false);
  assert.equal(L.list.children[1].cls.has('lifted'), false);
  win('pointerup', {});
  assert.deepEqual(drops, []);
  assert.equal(L.fire('click', { target: {} }).prevented, false, 'a click without moving still opens the playlist');
  // Over the threshold: lifted, dragging state on the list.
  down(L, 1, 200);
  win('pointermove', { clientY: 204 });
  assert.equal(motion.isDragging(), true);
  assert.ok(L.list.children[1].cls.has('lifted'));
  assert.ok(L.list.classes.has('drag-on'));
  // Drag 60px down: the row follows the pointer, the next row makes way.
  win('pointermove', { clientY: 260 });
  assert.equal(L.list.children[1].style.transform, 'translateY(60px)');
  assert.equal(L.list.children[2].style.transform, 'translateY(-54px)');
  assert.equal(L.list.children[3].style.transform, '');
  // Far past the end: clamped to the last row.
  win('pointermove', { clientY: 5000 });
  assert.equal(L.list.children[1].style.transform, 'translateY(' + 3 * 54 + 'px)');
  assert.deepEqual(L.list.children.map(r => r.style.transform), ['', 'translateY(162px)', 'translateY(-54px)', 'translateY(-54px)', 'translateY(-54px)']);
  win('pointermove', { clientY: 260 });
  // Release: the row settles (dropping), the order is saved only after the 200 ms settle, then transforms clear in the same task.
  win('pointerup', {});
  assert.ok(L.list.children[1].cls.has('dropping') && !L.list.children[1].cls.has('lifted'));
  assert.equal(L.list.children[1].style.transform, 'translateY(54px)');
  assert.deepEqual(drops, []);
  assert.equal(timers.at(-1)[1], 200);
  assert.equal(motion.isDragging(), true, 'redraws wait until the drop');
  timers.at(-1)[0]();
  assert.deepEqual(drops, [[['r0', 'r2', 'r1', 'r3', 'r4'], true]]);
  assert.equal(motion.isDragging(), false);
  assert.ok(L.list.children.every(r => r.style.transform === '' && !r.cls.has('dropping') && !r.cls.has('lifted')));
  assert.equal(L.list.classes.has('drag-on'), false);
  // The click that follows a real drag is ignored; the next one is not.
  assert.equal(L.fire('click', { target: {} }).prevented, true);
  assert.equal(L.fire('click', { target: {} }).stopped, true);
  timers.at(-2) && timers.at(-2)[0]();
  const lastTimer = timers.filter(([, ms]) => ms === 0).at(-1);
  lastTimer[0]();
  assert.equal(L.fire('click', { target: {} }).prevented, false);
 } finally { globalThis.setTimeout = realSet; }
});

test('no drag starts with the search holding text, from another button, on a folded row, on a touch or with a modifier button; Escape cancels', () => {
 const L = fakeList(4);
 let allowed = false, drops = 0, cancelled = 0;
 motion.bindListDrag(L.list, { canDrag: () => allowed, onDrop: () => { drops++; }, onCancel: () => { cancelled++; } });
 down(L, 1, 200); win('pointermove', { clientY: 300 });
 assert.equal(motion.isDragging(), false, 'canDrag is false while the search has text');
 win('pointerup', {});
 allowed = true;
 down(L, 1, 200, { button: 2 }); win('pointermove', { clientY: 300 });
 assert.equal(motion.isDragging(), false, 'only the main button');
 win('pointerup', {});
 down(L, 1, 200, { pointerType: 'touch' }); win('pointermove', { clientY: 300 });
 assert.equal(motion.isDragging(), false, 'a touch scrolls the list instead');
 win('pointerup', {});
 down(L, 1, 200, { target: { closest: () => null } }); win('pointermove', { clientY: 300 });
 assert.equal(motion.isDragging(), false, 'only a row drags');
 win('pointerup', {});
 L.list.children[1].cls.add('gone');
 down(L, 1, 200); win('pointermove', { clientY: 300 });
 assert.equal(motion.isDragging(), false, 'a folded row cannot be dragged');
 win('pointerup', {});
 L.list.children[1].cls.delete('gone');
 // Escape during a drag puts everything back and saves nothing.
 down(L, 2, 300); win('pointermove', { clientY: 340 });
 assert.equal(motion.isDragging(), true);
 assert.equal(cancelled, 0);
 win('keydown', { key: 'Escape' });
 assert.equal(motion.isDragging(), false);
 assert.equal(cancelled, 1, 'a cancelled drag asks for the redraw that was held back during it');
 assert.ok(L.list.children.every(r => r.style.transform === '' && !r.cls.has('lifted')));
 win('pointerup', {});
 assert.equal(drops, 0);
 assert.equal(L.fire('dragstart', { target: { closest: () => ({}) } }).prevented, true, 'the cover image cannot start the browser\'s own drag');
});

/* The right button's press on a Mac, with a finger that slides past the threshold before it lets go. */
function controlDrag(extra = { ctrlKey: true }) {
 const L = fakeList(4), drops = [];
 motion.bindListDrag(L.list, { canDrag: () => true, onDrop: order => drops.push(order) });
 env.classes.add('reduce-motion');
 try {
  down(L, 0, 200, extra); win('pointermove', { clientY: 290 });
  const lifted = motion.isDragging() || L.list.children[0].cls.has('lifted');
  win('pointerup', {});
  return { lifted, drops };
 } finally { env.classes.delete('reduce-motion'); }
}
const MOVED = { lifted: true, drops: [['r1', 'r2', 'r0', 'r3']] };

test('on a Mac a press with Control is the right button: it lifts no row and saves no order', () => {
 onMac(() => {
  assert.deepEqual(controlDrag(), { lifted: false, drops: [] });
  assert.deepEqual(controlDrag({}), MOVED, 'without the key the row moves');
  assert.deepEqual(controlDrag({ metaKey: true }), MOVED, 'Command is not the right button');
 });
});

test('on Windows a press with Control still drags a playlist', () => {
 assert.deepEqual(controlDrag(), MOVED);
});

test('the edges scroll the list 8px per pointer move within 40px of its top or bottom', () => {
 const L = fakeList(5, 54, 100);
 motion.bindListDrag(L.list, { canDrag: () => true, onDrop() {} });
 L.list.scrollTop = 100;
 down(L, 2, 250); win('pointermove', { clientY: 260 });
 assert.equal(motion.isDragging(), true);
 win('pointermove', { clientY: 110 });
 assert.equal(L.list.scrollTop, 92, 'near the top edge (list top is 100): scrolls up 8');
 win('pointermove', { clientY: 380 });
 assert.equal(L.list.scrollTop, 100, 'near the bottom edge (list bottom is 400): scrolls down 8');
 win('pointermove', { clientY: 250 });
 assert.equal(L.list.scrollTop, 100, 'in the middle: no scroll');
 motion.cancel();
 assert.equal(motion.isDragging(), false);
 win('pointerup', {});
});

test('reduced motion settles the drop at once and skips the glide; the order still saves', () => {
 const L = fakeList(4);
 const drops = [];
 motion.bindListDrag(L.list, { canDrag: () => true, onDrop: order => drops.push(order) });
 env.classes.add('reduce-motion');
 try {
  down(L, 0, 200); win('pointermove', { clientY: 290 }); win('pointerup', {});
  assert.deepEqual(drops, [['r1', 'r2', 'r0', 'r3']], 'dragged 90px (1.7 rows): saved at once, without waiting for the settle');
  const animated = [];
  const rows = [0, 1, 2].map(i => ({ dataset: { id: 'r' + i }, classList: { contains: () => false }, animate: (...a) => animated.push(a), getBoundingClientRect: () => ({ top: i * 54 }) }));
  const list = { classList: { add() {}, remove() {} }, querySelectorAll: () => rows };
  assert.equal(motion.flipRows(list, new Map([['r0', 54], ['r1', 0], ['r2', 108]])), 0);
  assert.deepEqual(animated, []);
 } finally { env.classes.delete('reduce-motion'); }
});

test('the glide: moved rows animate from translateY(old - new) in 240 ms with a 12 ms stagger capped at 8, folded rows do not', () => {
 const animated = [];
 const list = { classes: new Set(), classList: { add(c) { list.classes.add(c); }, remove(c) { list.classes.delete(c); } } };
 const make = (n, gone) => Array.from({ length: n }, (_, i) => ({ dataset: { id: 'r' + i }, classList: { contains: c => c === 'gone' && gone.includes(i) }, animate: (f, o) => animated.push([i, f, o]), getBoundingClientRect: () => ({ top: i * 54 }) }));
 const rows = make(12, [3]);
 list.querySelectorAll = () => rows;
 // Every row was one row lower before (old = new + 54), except r4, which did not move.
 const before = new Map(rows.map((r, i) => [r.dataset.id, i === 4 ? i * 54 : i * 54 + 54]));
 const realSet = globalThis.setTimeout; const timers = [];
 globalThis.setTimeout = (f, ms) => { timers.push([f, ms]); return timers.length; };
 try {
  assert.equal(motion.flipRows(list, before), 10);
  assert.ok(list.classes.has('sorting'), 'the list turns the fold transitions off while it runs');
  assert.deepEqual(animated.map(a => a[0]), [0, 1, 2, 5, 6, 7, 8, 9, 10, 11], 'r3 is folded away and r4 did not move');
  assert.deepEqual(animated[0][1], [{ transform: 'translateY(54px)' }, { transform: 'none' }]);
  assert.deepEqual(animated[0][2], { duration: 240, delay: 0, easing: 'cubic-bezier(.2,.8,.2,1)', fill: 'backwards' });
  assert.deepEqual(animated.map(a => a[2].delay), [0, 12, 24, 36, 48, 60, 72, 84, 96, 96], 'the stagger is 12 ms per moved row, capped at 8 rows');
  assert.equal(timers.at(-1)[1], 240 + 12 * 8 + 30);
  timers.at(-1)[0]();
  assert.equal(list.classes.has('sorting'), false);
 } finally { globalThis.setTimeout = realSet; }
});

test('Alt+Arrow moves the focused playlist one place with the glide, keeps focus on it and does nothing while filtering or at the ends', () => {
 seedPlaylists();
 const list = env.el('#pllist');
 const handlers = new Map();
 list.addEventListener = (t, f) => { if (!handlers.has(t)) handlers.set(t, []); handlers.get(t).push(f); };
 const calls = [];
 sidebar.initPlaylistMotion(() => calls.push('reordered'));
 const keydown = ev => { let prevented = false; const e = { preventDefault() { prevented = true; }, stopPropagation() {}, altKey: true, ctrlKey: false, metaKey: false, shiftKey: false, ...ev }; for (const f of handlers.get('keydown') || []) f(e); return prevented; };
 const mkRow = (id, siblings) => { const cls = new Set(['plr']); const row = { dataset: { id }, classList: { contains: c => cls.has(c) }, get parentElement() { return { children: siblings() }; }, closest: sel => sel === '.plr[data-id]' ? row : null }; return row; };
 html();
 const order = ids(env.el('#pllist').innerHTML);
 const rowsNow = () => ids(env.el('#pllist').innerHTML).map(id => mkRow(id, rowsNow));
 const target = id => ({ closest: sel => sel === '.plr[data-id]' ? rowsNow().find(r => r.dataset.id === id) : null });
 const a = order[1];
 assert.equal(keydown({ key: 'ArrowDown', target: target(a) }), true);
 assert.equal(store.plSort, 'custom');
 const after = ids(env.el('#pllist').innerHTML);
 assert.deepEqual(after.slice(0, 3), [order[0], order[2], a], 'moved down one place');
 assert.deepEqual(calls, ['reordered']);
 assert.equal(keydown({ key: 'ArrowUp', target: target(a) }), true);
 assert.deepEqual(ids(env.el('#pllist').innerHTML).slice(0, 3), [order[0], a, order[2]], 'and back up');
 // The first row cannot go further up.
 const first = ids(env.el('#pllist').innerHTML)[0];
 const before = [...store.plOrder];
 assert.equal(keydown({ key: 'ArrowUp', target: target(first) }), true);
 assert.deepEqual(store.plOrder, before, 'nothing changes at the end of the list');
 // Not while filtering; not without Alt, or with another modifier.
 sidebar.PLS.filter = 'a';
 assert.equal(keydown({ key: 'ArrowDown', target: target(a) }), false);
 sidebar.PLS.filter = '';
 assert.equal(keydown({ key: 'ArrowDown', target: target(a), altKey: false }), false);
 assert.equal(keydown({ key: 'ArrowDown', target: target(a), ctrlKey: true }), false);
 assert.equal(keydown({ key: 'ArrowLeft', target: target(a) }), false, 'Alt+Left stays Back');
 // Moved rows keep their elements: the list is patched, not rebuilt.
 const src = read('ui/js/views/sidebar.js');
 assert.match(src, /reorderShown\(ids, \{flip: true\}\);\n const again = \$\('#pllist \.plr\[data-id="' \+ CSS\.escape\(id\) \+ '"\] \.plrow'\);\n if \(again\) again\.focus\(\);/, 'focus goes back to the moved playlist');
 assert.match(src, /note\.textContent = \(pl \? pl\.title : 'Playlist'\) \+ ' moved to position '/, 'the move is announced');
});

test('a sort pick glides the rows, squashes the sort icon, moves the menu check and closes the menu with the exit animation', () => {
 seedPlaylists();
 const src = read('ui/js/views/sidebar.js');
 assert.match(src, /if \(pick\.startsWith\('sort:'\)\) \{ markMenuCheck\(pick\); tickSortIcon\(\); \}\n renderPlaylists\(\{flip: pick\.startsWith\('sort:'\)\}\);/);
 // The menu: opened from the sort button it grows from there and closes with menuOut before it is hidden.
 const m = env.el('#menu');
 m.offsetWidth = 223; m.offsetHeight = 200;
 const cls = new Set();
 m.classList = { add: c => cls.add(c), remove: c => cls.delete(c), contains: c => cls.has(c), toggle() {} };
 const btn = { getBoundingClientRect: () => ({ left: 160, right: 190, top: 270, bottom: 298 }), setAttribute() {}, focus() {} };
 const realSet = globalThis.setTimeout, timers = [];
 globalThis.setTimeout = (f, ms) => { timers.push([f, ms]); return timers.length; };
 try {
  menuMod.openMenu(btn, sidebar.playlistMenuItems(), { align: 'side', onPick() {} });
  assert.equal(m.dataset.kind, 'side');
  assert.equal(m.style.transformOrigin, '175px 0px', 'the transform origin sits under the button\'s centre');
  assert.equal(m.hidden, false);
  menuMod.closeMenu();
  assert.ok(cls.has('closing'), 'the menu shrinks away first');
  assert.equal(m.hidden, false);
  assert.equal(timers.at(-1)[1], 100);
  menuMod.closeMenu();
  assert.equal(timers.length, 1, 'closing twice starts one exit');
  timers.at(-1)[0]();
  assert.equal(m.hidden, true);
  assert.equal(cls.has('closing'), false);
  // Reopening while it is still closing shows it again at once.
  menuMod.openMenu(btn, sidebar.playlistMenuItems(), { align: 'side', onPick() {} });
  menuMod.closeMenu();
  menuMod.openMenu(btn, sidebar.playlistMenuItems(), { align: 'side', onPick() {} });
  assert.equal(m.hidden, false); assert.equal(cls.has('closing'), false);
  // Another kind of menu goes at once, as before, and reduced motion does too.
  menuMod.closeMenu();
  timers.splice(0).forEach(([f]) => f());
  menuMod.openMenu(null, [{ id: 'x', label: 'X' }], { at: { x: 10, y: 10 }, onPick() {} });
  menuMod.closeMenu();
  assert.equal(m.hidden, true);
  env.classes.add('reduce-motion');
  menuMod.openMenu(btn, sidebar.playlistMenuItems(), { align: 'side', onPick() {} });
  menuMod.closeMenu();
  assert.equal(m.hidden, true, 'reduced motion: no exit animation');
  env.classes.delete('reduce-motion');
 } finally { globalThis.setTimeout = realSet; menuMod.closeMenu(); }
});

test('the sidebar motion is wired into the page: stylesheet, module preload, icons, drag and keys, no focus box', () => {
 const index = read('ui/index.html');
 assert.match(index, /<link rel="stylesheet" href="\/styles\/sidebar-motion\.css">/);
 assert.ok(index.includes('<link rel="modulepreload" href="/js/views/sidebarMotion.js">'));
 const main = read('ui/js/main.js');
 assert.match(main, /initPlaylistMotion\(\(\) => \{ if \(route\.name === 'home'\) renderView\(\{keepFocus: true\}\); \}\);/);
 assert.match(main, /'<span class="sorticon">' \+ icon\('sort'\) \+ '<\/span>'/);
 assert.doesNotMatch(componentStyles, /\.plsearch/, 'the old search box styles are gone');
});

test('a playlist row takes the full width of its wrapper, so the slingshot highlight is the same width on every row', () => {
  // The row is a button inside a block wrapper (.plr-in), where a button shrinks to its content. Without width:100% the
  // highlight, which follows the row's box, would be as wide as each title and would stretch across two rows mid move.
  const row = rule(css, '.plr-in>.plrow');
  assert.match(row, /(^|;)width:100%(;|$)/, row);
  // Every row the sidebar draws is a direct child of that wrapper, in the list and inside groups and folders alike.
  const source = read('ui/js/views/sidebar.js');
  assert.match(source, /<div class="plr-in" data-mk="i">' \+ button \+ '<\/div>/);
  for (const html of source.match(/<div class="plr-in" data-mk="i">[^]{0,40}/g)) {
    assert.doesNotMatch(html, /<div class="plr-in" data-mk="i"><div/, 'no extra wrapper between the cell and the row: ' + html);
  }
  // The highlight spans the row and nothing else: its width comes from the row's box and never from a fixed or text size.
  const sling = rule(read('ui/styles/sidebar.css'), '.sling');
  assert.match(sling, /left:var\(--sl,0\);right:var\(--sr,0\)/);
  assert.doesNotMatch(sling, /(^|;)width:/);
  // The long title is cut with an ellipsis inside the row instead of widening it.
  assert.match(rule(read('ui/styles/sidebar.css'), '.plrow .t') || '', /font-weight:500/);
});
