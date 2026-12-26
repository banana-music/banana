// Settings as the top-bar gear, and the bigger cover that moves between the player bar, the
// Now playing view and the bottom of the sidebar. Runs the real page entry (main.js) against the
// minimal DOM stand-in, so click and keyboard handlers are exercised as wired, not copied.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { join, dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { installEnv, localId } from './env.mjs';

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
const UI = join(ROOT, 'ui');
const read = p => readFileSync(join(ROOT, p), 'utf8');
const MAIN = read('ui/js/main.js');
const STYLES = join(UI, 'styles');
const css = Object.fromEntries(readdirSync(STYLES).filter(f => f.endsWith('.css')).map(f => [f, readFileSync(join(STYLES, f), 'utf8').replace(/\/\*[\s\S]*?\*\//g, '')]));

// Rules as [media/container key or null, selector list, declarations], like layout.test.mjs.
function rules(src) {
 const out = [];
 const walk = (s, media) => {
  let i = 0;
  while (i < s.length) {
   const open = s.indexOf('{', i); if (open < 0) break;
   const head = s.slice(i, open).trim();
   let depth = 1, j = open + 1;
   while (depth && j < s.length) { if (s[j] === '{') depth++; else if (s[j] === '}') depth--; j++; }
   const body = s.slice(open + 1, j - 1);
   if (head.startsWith('@media')) { const m = /max-width:\s*(\d+)px/.exec(head); walk(body, m ? +m[1] : head); }
   else if (head.startsWith('@container')) { const n = /^@container\s+([\w-]+)/.exec(head), m = /max-width:\s*(\d+)px/.exec(head); walk(body, n && m ? n[1] + ':' + m[1] : head); }
   else if (!head.startsWith('@')) out.push([media, head.split(',').map(x => x.trim()), body]);
   i = j;
  }
 };
 walk(src, null);
 return out;
}
const all = Object.values(css).flatMap(rules);
const decl = (body, prop) => { const m = new RegExp('(?:^|;)\\s*' + prop + '\\s*:\\s*([^;]+)').exec(body); return m ? m[1].trim() : null; };
const find = (selector, prop, media = null) => all.filter(([m, sels, body]) => m === media && sels.includes(selector) && decl(body, prop) !== null).map(([, , body]) => decl(body, prop)).pop() ?? null;
const selectorBody = (selector, media = null) => all.filter(([m, sels, body]) => m === media && sels.includes(selector)).map(([, , body]) => body).pop() ?? '';

// ---------- the page stand-in: real handlers, real class lists on the elements that change ----------
const env = installEnv();
localStorage.setItem('banana.ui.v1', JSON.stringify({ coverInSidebar: true, settings: { resume: false } }));
let receiveHostMessage;
window.banana.onMessage = fn => { receiveHostMessage = fn; };
const handlers = {};
document.addEventListener = (type, fn) => { (handlers[type] ||= []).push(fn); };
window.addEventListener = () => {};
globalThis.addEventListener = () => {};
globalThis.ResizeObserver = class { observe() {} disconnect() {} };
const realSetInterval = globalThis.setInterval;
globalThis.setInterval = () => 0;

function liveClasses(el) {
 const set = new Set();
 el.classList = {
  add: (...c) => c.forEach(x => set.add(x)), remove: (...c) => c.forEach(x => set.delete(x)),
  toggle: (c, on) => { const v = on === undefined ? !set.has(c) : !!on; if (v) set.add(c); else set.delete(c); return v; },
  contains: c => set.has(c)
 };
 return set;
}
for (const sel of ['#app', '#np', '#sideCover', '#settings', '#barNow', '#view']) liveClasses(env.el(sel));
env.el('.side').append = () => {};
env.el('#menu').hidden = true;
// The two arrows only move focus where the real buttons would; remember how they were focused.
for (const sel of ['#sideCover .coverarrow', '#barNow .coverarrow']) {
 const el = env.el(sel);
 el.focus = function (opts) { el._focused = true; el._focusOptions = opts; document.activeElement = el; };
 el.matches = s => s === ':focus-visible' && document.activeElement === el;
}

await import('../../ui/js/main.js');
env.take();  // startup handshake calls made by main.js itself

const { Sim, onBridge } = await import('../../ui/js/host.js');
const { Lib, S, store, KEY, loadLibrary, save, flushSave } = await import('../../ui/js/state.js');
const { DEMO } = await import('../../ui/js/demo.js');
const router = await import('../../ui/js/router.js');
const { nowHtml } = await import('../../ui/js/player/bar.js');
const { renderNP, toggleCoverInSidebar, onPlayerChange } = await import('../../ui/js/player/nowplaying.js');
const cover = await import('../../ui/js/player/cover.js');
const { openSettings, closeSettings, setSettingsTab, isSettingsShortcut } = await import('../../ui/js/views/settings.js');
const { icon } = await import('../../ui/js/ui/icons.js');

const stored = () => JSON.parse(localStorage.getItem(KEY) || 'null');
function fireClick(act, dataset = {}) {
 const b = { dataset: { act, ...dataset }, disabled: false };
 b.closest = sel => sel === '[data-act]' ? b : null;
 for (const h of handlers.click || []) h({ target: b });
 return b;
}
function fireKey(key, extra = {}) {
 const t = { id: '', tagName: 'BODY', isContentEditable: false, closest: () => null, matches: () => false };
 let prevented = false;
 for (const h of handlers.keydown || []) h({ key, target: t, preventDefault() { prevented = true; }, ...extra });
 return prevented;
}
const html = sel => env.el(sel).innerHTML;
const upRows = () => (html('#np').match(/class="uprow/g) || []).length;
// Golden Hour in order, then three more library songs, so eleven songs wait in Up next:
// Blue Hour (Afterglow) and Harbor (Live) (Live at Dusk) follow Low Tide (Shoreline).
const LONG_QUEUE = ['c001', 'c002', 'c003', 'c004', 'c005', 'c006', 'c007', 'c008', 'c009', 'd101', 'd102', 'd103'];
// The env carries a host bridge, so A.* would talk to the host; drive the built-in demo engine directly,
// as the page does when the bridge is absent.
function startLongQueue() {
 Sim.start(LONG_QUEUE.slice(), 0, { kind: 'playlist', id: 'pl.golden-hour', title: 'Golden Hour' });
}
function resetCover() {
 store.coverInSidebar = false; flushSave();
 setSettingsTab('playback');
 if (env.el('#settings').open) closeSettings();
 loadLibrary(DEMO);
}

test('live launch keeps the saved sidebar cover preference until the first song arrives', () => {
 assert.equal(S.cur, null);
 assert.equal(env.el('#sideCover').hidden, true);
 assert.doesNotMatch(env.el('#barNow').outerHTML, /barcover|showCover/);
 assert.equal(store.coverInSidebar, true);
 assert.equal(stored().coverInSidebar, true);

 receiveHostMessage({ op: 'snapshot', payload: {
  state: 'open', playing: true,
  current: {
   entry: { id: 1, track: { identity: { local: localId(1) }, title: 'First song', durationMs: 180000 } },
   availability: { state: 'confirmed' }
  }
 } });
 assert.match(env.el('#barNow').outerHTML, /First song/);
 assert.equal(env.el('#sideCover').hidden, false);
 assert.match(html('#sideCover'), /data-act="hideCover"/);
 assert.doesNotMatch(env.el('#barNow').outerHTML, /barcover|showCover/);
 assert.equal(stored().coverInSidebar, true);
 fireClick('hideCover');
 assert.equal(stored().coverInSidebar, false);
 assert.match(env.el('#barNow').outerHTML, /barcover/);
});

// ---------- Settings: gear in the top bar ----------

test('Settings is a gear at the far right of the top bar and the sidebar has no Settings row', () => {
 const page = read('ui/index.html');
 const side = /<nav class=side[^]*?<\/nav>/.exec(page)[0];
 const top = /<div class=topbar id=topbar>[^]*?(?=<div class=view)/.exec(page)[0];
 assert.doesNotMatch(side, /settingsBtn|data-act=["']?settings|>\s*Settings\s*</, 'the sidebar no longer holds Settings');
 assert.match(top, /<\/div><button class="circle help" id=shortcutHelpBtn data-act=shortcutHelp aria-label="Keyboard shortcuts" title="Keyboard shortcuts" aria-keyshortcuts="\?"><\/button><button class="circle gear" id=settingsBtn data-act=settings aria-label="Settings" title="Settings"><\/button><\/div>\s*$/, 'the help and gear buttons sit after search at the end of the top bar row');
 assert.ok(top.indexOf('id=back') < top.indexOf('id=fwd') && top.indexOf('id=fwd') < top.indexOf('id=q') && top.indexOf('id=q') < top.indexOf('id=shortcutHelpBtn') && top.indexOf('id=shortcutHelpBtn') < top.indexOf('id=settingsBtn'), 'back, forward, search, shortcuts help, then the gear');
 // Sidebar order: logo, Home, Library, Liked songs, Playlists header, playlist list, cover slot, demo note.
 const order = ['class=brand', 'id=nav', 'class=rule', 'class=plhead', 'id=plFilterPill', 'id=plSearchRow', 'id=pllist', 'id=sideCover', 'id=demo'].map(k => side.indexOf(k));
 assert.ok(order.every((n, i) => n > 0 && (i === 0 || n > order[i - 1])), 'sidebar order is ' + JSON.stringify(order));
 // Gear look: 36px round, same dark circle as back/forward, 19px gear, stroke 2, warm grey, hover lift.
 const gear = selectorBody('.topbar .gear');
 for (const [prop, val] of [['margin-left', 'auto'], ['width', '36px'], ['height', '36px'], ['border-radius', '50%'], ['border', '0'], ['background', 'var(--circle)'], ['color', 'var(--text)']]) assert.equal(decl(gear, prop), val, 'gear ' + prop + ' uses the same theme token as Back/Forward');
 assert.equal(find('.topbar .gear svg', 'width'), '19px');
 assert.equal(find('.topbar .gear svg', 'height'), '19px');
 const help = selectorBody('.topbar .help');
 for (const [prop, val] of [['margin-left', 'auto'], ['width', '36px'], ['height', '36px'], ['border-radius', '50%'], ['border', '0'], ['background', 'var(--circle)'], ['color', 'var(--text)']]) assert.equal(decl(help, prop), val, 'help ' + prop);
 assert.equal(find('.topbar .help svg', 'width'), '19px');
 assert.equal(find('.topbar .help svg', 'height'), '19px');
 assert.equal(find('.topbar .help+.gear', 'margin-left'), '0', 'the gear follows the help button without a second auto gap');
 const gearHover = selectorBody('.topbar .gear:hover:not(:disabled)');
 assert.equal(decl(gearHover, 'background'), 'var(--s5)');
 assert.equal(decl(gearHover, 'color'), 'var(--text)');
 assert.doesNotMatch(Object.values(css).join('\n'), /\.side \.navitem\.settings/, 'the old pinned Settings row style is gone');
 assert.match(MAIN, /\$\('#settingsBtn'\)\.innerHTML = icon\('settings', 2\);/, 'main.js draws the gear with stroke 2 and no label');
 const svg = icon('settings', 2);
 assert.match(svg, /^<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"/);
 assert.equal((svg.match(/<path /g) || []).length, 1);
 assert.equal((svg.match(/<circle /g) || []).length, 1);
});

test('the gear click, Ctrl+comma and the Apple Settings links all open the existing Settings window', () => {
 resetCover();
 const dialog = env.el('#settings');
 assert.equal(dialog.open, false);
 // Gear click through the real click handler.
 fireClick('settings');
 assert.equal(dialog.open, true, 'the gear opens Settings');
 assert.match(html('#settings'), /^<div class="setwin">.*role="tablist".*id="tab-accounts".*aria-selected="true".*aria-controls="setPanel".*id="setPanel" role="tabpanel" tabindex="0" aria-labelledby="tab-accounts"/);
 assert.doesNotMatch(html('#settings'), /data-act="settings"/, 'the window itself is unchanged and holds no gear');
 // The close button closes it again.
 fireClick('closeSettings');
 assert.equal(dialog.open, false);
 // Ctrl+comma (and Cmd+comma) toggle it; a plain comma or another chord does not.
 let prevented = fireKey(',');
 assert.equal(prevented, false); assert.equal(dialog.open, false, 'a plain comma does nothing');
 prevented = fireKey(',', { ctrlKey: true, key: '.' });
 assert.equal(prevented, false); assert.equal(dialog.open, false, 'Ctrl+. is not the shortcut');
 prevented = fireKey(',', { ctrlKey: true });
 assert.equal(prevented, true); assert.equal(dialog.open, true, 'Ctrl+, opens Settings');
 prevented = fireKey(',', { ctrlKey: true });
 assert.equal(prevented, true); assert.equal(dialog.open, false, 'Ctrl+, closes it again');
 prevented = fireKey(',', { metaKey: true });
 assert.equal(prevented, true); assert.equal(dialog.open, true, 'Cmd+, works too');
 closeSettings();
 assert.equal(dialog.open, false);
 // Ctrl+, still works from a text field such as the search box or a Settings field.
 const field = { id: 'q', tagName: 'INPUT', isContentEditable: false, closest: () => null, matches: () => false, value: '' };
 prevented = fireKey(',', { ctrlKey: true, target: field });
 assert.equal(prevented, true); assert.equal(dialog.open, true, 'Ctrl+, opens Settings from a text field');
 prevented = fireKey(',', { ctrlKey: true, target: field });
 assert.equal(prevented, true); assert.equal(dialog.open, false, 'Ctrl+, closes Settings again from a text field');
 assert.equal(isSettingsShortcut(null), false);
 assert.equal(isSettingsShortcut({ ctrlKey: true, key: ',' }), true);
 assert.equal(isSettingsShortcut({ metaKey: true, key: ',' }), true);
 assert.equal(isSettingsShortcut({ ctrlKey: true, altKey: true, key: ',' }), true, 'Ctrl+Alt+, still carries the chord');
 assert.equal(isSettingsShortcut({ ctrlKey: false, metaKey: false, key: ',' }), false);
 // Alternate entry point: the Open Settings link on an unconnected Apple Music search section opens at Accounts.
 assert.match(MAIN, /case 'appleSettings': setSettingsTab\('accounts'\); openSettings\(\); break;/);
 fireClick('appleSettings');
 assert.equal(dialog.open, true, 'Open Settings opens the window');
 assert.match(html('#settings'), /id="tab-accounts" data-act="setTab" data-tab="accounts" aria-selected="true"/);
 assert.match(html('#settings'), /id="setPanel" role="tabpanel" tabindex="0" aria-labelledby="tab-accounts"/);
 closeSettings();
 // Programmatic entry used by other modules still opens it at the chosen tab.
 setSettingsTab('library'); openSettings();
 assert.equal(dialog.open, true);
 assert.match(html('#settings'), /aria-labelledby="tab-library"/);
 closeSettings();
 setSettingsTab('playback');
});

// ---------- Bigger cover ----------

test('the small player-bar cover has an up arrow that is hidden until hover or keyboard focus', () => {
 // Exact arrow styling from the brief.
 const base = selectorBody('.coverarrow');
 assert.equal(decl(base, 'position'), 'absolute');
 assert.equal(decl(base, 'border-radius'), '50%');
 assert.equal(decl(base, 'background'), 'rgba(14,13,11,.78)');
 assert.equal(decl(base, 'box-shadow'), '0 2px 8px rgba(0,0,0,.4)');
 assert.equal(decl(base, 'color'), '#F5F1E6');
 assert.equal(decl(base, 'opacity'), '0');
 assert.equal(decl(base, 'pointer-events'), 'none');
 const small = selectorBody('.barcover .coverarrow');
 assert.equal(decl(small, 'top'), '4px'); assert.equal(decl(small, 'right'), '4px');
 assert.equal(decl(small, 'width'), '24px'); assert.equal(decl(small, 'height'), '24px');
 const smallSvg = selectorBody('.barcover .coverarrow svg');
 assert.equal(decl(smallSvg, 'width'), '14px'); assert.equal(decl(smallSvg, 'height'), '14px');
 // Hover and focus-within on the cover reveal it, both for the player bar and the sidebar cover.
 const reveal = all.filter(([, sels, body]) => sels.includes('.barcover:hover>.coverarrow') && sels.includes('.barcover:focus-within>.coverarrow') && decl(body, 'opacity') === '1')[0];
 assert.ok(reveal, 'the arrow reveals on hover and keyboard focus');
 for (const s of ['.sidecover:hover>.coverarrow', '.sidecover:focus-within>.coverarrow']) assert.ok(reveal[1].includes(s), s + ' also reveals the down arrow');
 assert.equal(decl(reveal[2], 'pointer-events'), 'auto');
 assert.match(read('ui/js/ui/icons.js'), /up: '<path d="m18 15-6-6-6 6"\/>'/, 'chevron-up points up');

 resetCover();
 startLongQueue();
 const s = Lib.songs.get(S.cur.song);
 assert.ok(s && s.albumId, 'a library song is playing');
 const bar = env.el('#barNow').outerHTML;
 assert.match(bar, /^<div class="now" id="barNow"><div class="barcover"><button class="open" data-act="openFS" aria-label="Open full screen Now playing">/);
 assert.match(bar, /<span class="art ">.*?<\/span><\/button><button class="coverarrow up" data-act="showCover" aria-label="Show bigger cover" title="Show bigger cover"><svg[^>]*stroke-width="2\.4"[^>]*><path d="m18 15-6-6-6 6"\/><\/svg><\/button><\/div><div class="ellipsis">/, 'the arrow is a sibling of the full-screen button');
 // The arrow does not depend on the right panel: it stays in place when the panel is hidden.
 store.settings.showNowPlaying = false; onPlayerChange();
 assert.match(env.el('#barNow').outerHTML, /data-act="showCover" aria-label="Show bigger cover"/);
 store.settings.showNowPlaying = true; onPlayerChange();
 // A song without an album can open the same full-screen view.
 const bare = cover.barCoverHtml({ id: 'x', title: 'Loose track', artistName: 'Someone', durationMs: 1000 });
 assert.match(bare, /^<div class="barcover"><button class="open" data-act="openFS"[^>]*><span class="art ">.*<\/span><\/button><button class="coverarrow up" data-act="showCover"/);
 assert.doesNotMatch(bare, /data-route="album"/);
 // Nothing playing: no cover and no arrow at all.
 assert.doesNotMatch(nowHtml(null), /barcover|coverarrow|showCover/);
});

test('the up arrow moves the cover to the sidebar, drops the panel cover and shows every Up next row', () => {
 resetCover();
 startLongQueue();
 assert.equal(S.up.length, 11, 'eleven songs are queued');
 assert.equal(upRows(), 11, 'the Now playing view beside its big cover shows all eleven songs');
 assert.match(html('#np'), /class="art bigart"/);
 assert.equal(env.el('#np').classList.contains('cover-side'), false);
 assert.equal(env.el('#sideCover').hidden, true);
 assert.match(env.el('#barNow').outerHTML, /class="barcover"/);

 fireClick('showCover');
 assert.equal(store.coverInSidebar, true, 'the choice is stored');
 assert.equal(cover.coverInSidebar(), true);
 assert.equal(stored().coverInSidebar, true, 'written at once, so a reload right after keeps it');
 const np = html('#np');
 assert.doesNotMatch(np, /bigart/, 'the Now playing view drops its own big cover');
 assert.equal(upRows(), 11, 'Up next shows all eleven songs');
 assert.equal(env.el('#np').classList.contains('cover-side'), true);
 assert.match(np, /^<div class="nphead">.*?<div class="nptitle"><div class="ellipsis"><h3 class="ellipsis" tabindex="0">Low Tide<\/h3><div class="sub ellipsis">.*?Shoreline.*?<\/div><\/div><\/div>/, 'title, artist and album move to the top');
 assert.doesNotMatch(np, /class="heart|data-act="like"/, 'the panel has no heart: the play bar heart is the one like button');
 assert.ok(np.indexOf('nptitle') < np.indexOf('class="rule"') && np.indexOf('class="rule"') < np.indexOf('class="uphead"'), 'title block sits above the rule and queue');
 assert.equal(find('.np.cover-side .nptitle', 'margin-top'), '0');

 const side = env.el('#sideCover');
 assert.equal(side.hidden, false);
 assert.match(side.innerHTML, /^<button class="open" data-act="go" data-route="album" data-id="al\.shoreline" aria-label="Open Shoreline"><span class="art ">.*<\/span><\/button><button class="coverarrow down" data-act="hideCover" aria-label="Hide bigger cover" title="Hide bigger cover"><svg[^>]*stroke-width="2\.4"[^>]*><path d="m6 9 6 6 6-6"\/><\/svg><\/button>$/);
 assert.equal(env.el('#app').classList.contains('cover-side'), true);
 const bar = env.el('#barNow').outerHTML;
 assert.doesNotMatch(bar, /barcover|showCover/, 'the small cover leaves the player bar');
 assert.match(bar, /^<div class="now no-cover" id="barNow"><div class="ellipsis"><div class="tl ellipsis" tabindex="0">Low Tide<\/div>/, 'title and artist remain, starting where the cover was');
 // Moving the cover leaves the route, page and panel visibility alone.
 assert.deepEqual(router.route, { name: 'home' });
 assert.equal(store.settings.showNowPlaying, true);
 // All eleven queued songs are drawn while the cover is in the sidebar.
 assert.ok(html('#np').includes('aria-label="Play First Light by Mae Ellis now"'), 'the last song is drawn');
 assert.ok(html('#np').includes('Salt Lines'), 'no queued song is dropped at eleven');
});

test('Up next renders at most 25 queued songs in both cover modes and scrolls inside its own list', () => {
 resetCover();
 const ids = DEMO.songs.map(s => s.id);
 assert.ok(ids.length > 26);
 Sim.start(ids, 0, { kind: 'playlist', id: 'pl.golden-hour', title: 'Golden Hour' });
 assert.equal(S.up.length, ids.length - 1);
 assert.equal(upRows(), 25, 'the rail renders at most 25 rows beside the big cover');
 const np = html('#np');
 assert.ok(np.includes('data-song="' + ids[25] + '"'), 'the 25th queued song is drawn');
 assert.equal(np.includes('data-song="' + ids[26] + '"'), false, 'the 26th queued song is not drawn');
 const list = selectorBody('.uplist');
 assert.match(decl(list, 'overflow-y'), /^(?:auto|scroll)$/);
 assert.match(decl(list, 'min-height'), /^0(?:px)?$/);
 assert.match(read('ui/styles/player.css'), /\.uplist::-webkit-scrollbar\{width:4px\}/);
 fireClick('showCover');
 assert.equal(upRows(), 25, 'the sidebar cover mode still caps at 25 rows');
 assert.ok(html('#np').includes('data-song="' + ids[25] + '"'));
 fireClick('hideCover');
 resetCover();
});

test('the down arrow restores everything, and the choice survives a reload', async () => {
 resetCover();
 startLongQueue();
 fireClick('showCover');
 assert.equal(env.el('#sideCover').hidden, false);
 fireClick('hideCover');
 assert.equal(store.coverInSidebar, false);
 assert.equal(stored().coverInSidebar, false);
 assert.equal(cover.coverInSidebar(), false);
 assert.equal(env.el('#sideCover').hidden, true);
 assert.equal(html('#sideCover'), '');
 assert.equal(env.el('#app').classList.contains('cover-side'), false);
 assert.equal(env.el('#np').classList.contains('cover-side'), false);
 assert.match(html('#np'), /class="art bigart"/, 'the Now playing cover returns');
 assert.equal(upRows(), 11, 'Up next goes back to all eleven songs');
 assert.match(env.el('#barNow').outerHTML, /^<div class="now" id="barNow"><div class="barcover">.*data-act="showCover"/, 'the small cover returns to the player bar');
 assert.equal(router.route.name, 'home', 'the hide arrow never navigates');

 // Persistence: state.js reads the boolean back from the same localStorage key on a fresh launch.
 fireClick('showCover');
 assert.equal(stored().coverInSidebar, true);
 const fresh = await import('../../ui/js/state.js?reload=on');
 assert.equal(fresh.store.coverInSidebar, true, 'a reload remembers the sidebar cover');
 localStorage.setItem(KEY, JSON.stringify({ coverInSidebar: false }));
 assert.equal((await import('../../ui/js/state.js?reload=off')).store.coverInSidebar, false);
 localStorage.setItem(KEY, JSON.stringify({ coverInSidebar: 'yes' }));
 assert.equal((await import('../../ui/js/state.js?reload=bad')).store.coverInSidebar, false, 'only a real true counts');
 // restore the stored page state for the following tests
 fireClick('hideCover');
 save(); flushSave();
});

test('keyboard activation moves focus to the arrow that reverses the move; a mouse click does not', () => {
 resetCover();
 startLongQueue();
 const upArrow = env.el('#barNow .coverarrow'), downArrow = env.el('#sideCover .coverarrow');
 delete upArrow._focused; delete downArrow._focused;
 // Mouse: no :focus-visible on the clicked arrow, so focus stays off the destination arrow.
 document.activeElement = null;
 fireClick('showCover');
 assert.equal(downArrow._focused, undefined, 'a mouse click leaves the down arrow unfocused, as in the stills');
 fireClick('hideCover');
 assert.equal(upArrow._focused, undefined, 'and the same coming back');
 // Keyboard: the active arrow is :focus-visible; the destination arrow is focused with no scroll jump.
 document.activeElement = { matches: s => s === ':focus-visible' };
 fireClick('showCover');
 assert.equal(downArrow._focused, true, 'focus follows the cover to Hide bigger cover');
 assert.deepEqual(downArrow._focusOptions, { preventScroll: true });
 fireClick('hideCover');
 assert.equal(upArrow._focused, true, 'focus follows the cover back to Show bigger cover');
 assert.deepEqual(upArrow._focusOptions, { preventScroll: true });
 document.activeElement = null;
 assert.equal(env.el('#sideCover').hidden, true);
});

test('clicking the big cover opens the song album, and nothing playing hides the cover', () => {
 // A queue-only song (no album page) still gets the big cover and its down arrow, with no album link.
 const loose = cover.sideCoverHtml({ id: 'x', title: 'Loose track', artistName: 'Someone', durationMs: 1000 });
 assert.match(loose, /^<span class="art ">.*<\/span><button class="coverarrow down" data-act="hideCover" aria-label="Hide bigger cover"/);
 assert.doesNotMatch(loose, /data-route="album"/);
 resetCover();
 startLongQueue();
 fireClick('showCover');
 const open = /data-act="go" data-route="album" data-id="([^"]+)"/.exec(html('#sideCover'));
 assert.deepEqual(open && open[1], 'al.shoreline');
 fireClick('go', { route: 'album', id: 'al.shoreline' });
 assert.deepEqual(router.route, { name: 'album', id: 'al.shoreline' }, 'the cover opens the song album through the existing album route');
 assert.match(html('#view'), /<h1>Shoreline<\/h1>/);
 assert.equal(env.el('#sideCover').hidden, false, 'opening the album keeps the big cover in the sidebar');

 // Closing playback hides the cover and up arrow while preserving the saved position.
 onBridge({ op: 'snapshot', payload: { state: 'closed' } });
 assert.equal(S.cur, null);
 assert.equal(store.coverInSidebar, true);
 assert.equal(stored().coverInSidebar, true);
 assert.equal(env.el('#sideCover').hidden, true);
 assert.equal(html('#sideCover'), '');
 assert.equal(env.el('#app').classList.contains('cover-side'), false);
 assert.match(html('#np'), /class="bigart art blank npblank"/, 'the panel returns to its blank cover');
 assert.doesNotMatch(html('#np'), /cover-side/);
 assert.doesNotMatch(env.el('#barNow').outerHTML, /barcover|showCover/, 'no up arrow with nothing playing');
 assert.equal(toggleCoverInSidebar(true), false, 'nothing to move: there is no cover');
 assert.equal(store.coverInSidebar, true);
 // The cover returns to the sidebar when another song starts.
 Sim.start(LONG_QUEUE.slice(), 0, { kind: 'playlist', id: 'pl.golden-hour', title: 'Golden Hour' });
 assert.equal(env.el('#sideCover').hidden, false);
 assert.doesNotMatch(html('#np'), /class="art bigart"/);
 assert.equal(upRows(), 11);
});

test('the big cover follows the song wherever it lives', () => {
 resetCover();
 startLongQueue();
 const panelBefore = /<span class="art bigart">.*?<\/span><div class="nptitle">/.exec(html('#np'))[0];
 fireClick('showCover');
 const sideBefore = html('#sideCover');
 assert.match(sideBefore, /data-id="al\.shoreline"/);
 Sim.skip(false);
 assert.equal(Lib.songs.get(S.cur.song).title, 'Blue Hour');
 const sideAfter = html('#sideCover');
 assert.notEqual(sideAfter, sideBefore, 'the big sidebar cover changes with the song');
 assert.match(sideAfter, /data-id="al\.afterglow" aria-label="Open Afterglow"/);
 assert.match(html('#np'), /<h3 class="ellipsis" tabindex="0">Blue Hour<\/h3>/);
 assert.equal(upRows(), 10, 'ten songs are left after one skip, all shown while the cover is in the sidebar');
 assert.doesNotMatch(env.el('#barNow').outerHTML, /barcover/, 'the bar stays without its small cover');
 // Back in the panel it changes with the song too.
 fireClick('hideCover');
 const panelMid = /<span class="art bigart">.*?<\/span><div class="nptitle">/.exec(html('#np'))[0];
 assert.notEqual(panelMid, panelBefore, 'the panel cover changed while the cover was away');
 assert.match(panelMid, /<rect width="100" height="100" fill="#C9573F"\/>/, 'Afterglow artwork');
 Sim.skip(false);
 assert.equal(Lib.songs.get(S.cur.song).title, 'Harbor (Live)');
 const panelAfter = /<span class="art bigart">.*?<\/span><div class="nptitle">/.exec(html('#np'))[0];
 assert.notEqual(panelAfter, panelMid, 'the panel cover follows the next song');
 assert.match(panelAfter, /<rect width="100" height="100" fill="#272B33"\/>/, 'Live at Dusk artwork');
 assert.match(env.el('#barNow').outerHTML, /<div class="barcover"><button class="open" data-act="openFS"/);
});

test('the sidebar cover follows the sidebar width with 12px corners and shadow, and its down arrow sits 8px in', () => {
 const side = selectorBody('.sidecover');
 assert.match(decl(side, '--cover-side'), /^clamp\(88px,calc\(100vh - var\(--bar\) - 568px\),calc\(var\(--sidebar\) - 32px\)\)$/, 'sidebar width minus its 32px padding when there is room (208px at 240px), shrinking on short windows');
 assert.equal(decl(side, 'width'), 'var(--cover-side)');
 assert.equal(decl(side, 'height'), 'var(--cover-side)');
 assert.equal(decl(side, 'margin-top'), '12px');
 assert.equal(find('.sidecover .open', 'display'), 'block');
 assert.equal(find('.sidecover .open', 'border-radius'), '12px');
 assert.equal(find('.sidecover .art', 'border-radius'), '12px');
 assert.equal(find('.sidecover .art', 'box-shadow'), '0 12px 32px rgba(0,0,0,.45)');
 const down = selectorBody('.sidecover .coverarrow');
 assert.equal(decl(down, 'top'), '8px'); assert.equal(decl(down, 'right'), '8px');
 assert.equal(decl(down, 'width'), '30px'); assert.equal(decl(down, 'height'), '30px');
 assert.equal(find('.sidecover .coverarrow svg', 'width'), '16px');
 assert.equal(find('.sidecover .coverarrow svg', 'height'), '16px');
 assert.ok(selectorBody('.sidecover[hidden]').includes('display:none'));
 // A small cover left in the bar keeps its own position when the album cover is gone.
 const barCover = selectorBody('.now .barcover');
 assert.equal(decl(barCover, 'width'), '56px'); assert.equal(decl(barCover, 'height'), '56px');
 assert.equal(find('.now .barcover .open', 'border-radius'), '6px');
});

test('short windows shrink the big cover so the playlist list keeps scrolling room', () => {
 // The sidebar list scrolls on its own and takes the leftover height.
 const list = selectorBody('.pllist');
 for (const [prop, val] of [['flex', '1'], ['min-height', '0'], ['overflow-y', 'auto'], ['overflow-x', 'hidden'], ['scrollbar-gutter', 'stable'], ['margin-right', '-4px'], ['padding-bottom', '6px']]) assert.equal(decl(list, prop), val, 'playlist list ' + prop);
 assert.equal(find('.pllist::-webkit-scrollbar', 'width'), '4px');
 assert.equal(find('.pllist::-webkit-scrollbar-thumb', 'background'), 'var(--b3)');
 assert.match(css['sidebar.css'], /@supports not selector\(::-webkit-scrollbar\)\{\.pllist\{scrollbar-width:thin;scrollbar-color:var\(--b3\) transparent\}\}/);
 // Short windows compact the sidebar chrome and shrink the cover further.
 const short = '@media (max-height:840px)';
 assert.equal(find('.side', 'padding-top', short), '12px');
 assert.equal(find('.side', 'padding-bottom', short), '12px');
 assert.equal(find('.brand', 'margin-bottom', short), '10px');
 assert.equal(find('.navitem', 'height', short), '38px');
 assert.equal(find('.rule', 'margin', short), '12px 0 10px');
 assert.equal(find('.pllist', 'margin-top', short), '4px');
 assert.equal(find('.demo', 'padding-top', short), '10px');
 const coverShort = all.find(([m, sels, body]) => m === short && sels.includes('.sidecover') && decl(body, '--cover-side'))[2];
 const m = /^clamp\((\d+)px,calc\(100vh - var\(--bar\) - (\d+)px\),calc\(var\(--sidebar\) - 32px\)\)$/.exec(decl(coverShort, '--cover-side'));
 assert.ok(m, 'short-window cover size formula follows sidebar width too');
 assert.equal(decl(coverShort, 'margin-top'), '8px');
 // Work out the list room the two formulas leave: sidebar height is 100vh - bar; at the 240px default the
 // sidebar cover cap is 208px, and a dragged 360px sidebar raises the cap to 328px while 200px lowers it to 168px.
 const clamp = (lo, v, hi) => Math.max(lo, Math.min(hi, v));
 const coverMax = sidebar => sidebar - 32;
 assert.equal(coverMax(240), 208); assert.equal(coverMax(360), 328); assert.equal(coverMax(200), 168);
 const room = (h, compact) => {
  const sideH = h - 88;
  const cover = compact ? clamp(+m[1], h - 88 - +m[2], coverMax(240)) : clamp(88, h - 88 - 568, coverMax(240));
  const overhead = compact ? 276 : 356;   // paddings, brand, nav, rule, header, list margin and demo note
  const gap = compact ? 8 : 12;
  return { cover, list: sideH - overhead - gap - cover };
 };
 assert.deepEqual(room(1080, false), { cover: 208, list: 416 }, '1080p keeps the full 208px cover and the full list');
 assert.deepEqual(room(900, false), { cover: 208, list: 236 });
 assert.ok(room(800, true).list >= 200 && room(760, true).list >= 200 && room(720, true).list >= 200 && room(640, true).list >= 200, 'the list keeps about 200px down to 640px tall');
 assert.equal(room(760, true).cover, 188);
 assert.equal(room(720, true).cover, 148);
 assert.equal(room(640, true).cover, 68);
 assert.equal(room(560, true).cover, 64, 'the cover never shrinks below 64px');
 assert.ok(room(560, true).list >= 120, 'at the 560px minimum window the list still shows over two rows');
 // The playlist list never takes a scrollbar on the shell regions; only its own overflow-y.
 for (const [mm, sels, b] of all) for (const s of ['.app', '.side', '.np', '.bar', 'html', 'body']) if (sels.includes(s)) for (const p of ['overflow', 'overflow-y']) assert.ok(!/auto|scroll/.test(decl(b, p) || ''), s + ' ' + p + ' at ' + mm);
});

test('Reduce animations swaps the cover with no flying layer and no text slide', () => {
 const motion = css['motion.css'];
 assert.match(motion, /\.reduce-motion \.coverfly\{display:none!important\}/);
 assert.match(motion, /\.reduce-motion \.cover-arriving\{opacity:1!important\}/);
 assert.match(motion, /\.reduce-motion \*,[^{]*\{animation:none!important;transition:none!important\}/);
 assert.match(motion, /@media \(prefers-reduced-motion:reduce\)\{[^@]*\*,[^{]*\{animation:none!important;transition:none!important\}/);
 // The movement itself: about 250ms, a flying layer laid over the source box, corner radius corrected in scaled pixels.
 assert.equal(cover.COVER_DURATION, 250);
 assert.match(css['player.css'], /\.coverfly\{position:fixed;z-index:45;overflow:hidden;border-radius:12px;background:var\(--s4\);pointer-events:none;transform-origin:top left\}/);
 assert.match(css['player.css'], /\.app\.cover-left #barNow>\.ellipsis,\.app\.cover-left #barNow \.nowin>\.ellipsis\{animation:barTextLeft \.25s var\(--ease\)\}/);
 assert.match(css['player.css'], /\.app\.cover-right #barNow>\.ellipsis,\.app\.cover-right #barNow \.nowin>\.ellipsis\{animation:barTextRight \.25s var\(--ease\)\}/);

 // Drive flyCover with a stand-in app layer so the geometry and the reduced-motion skip are checked.
 const app = env.el('#app');
 const appended = [];
 app.append = el => appended.push(el);
 const realCreate = document.createElement;
 let anim = null;
 document.createElement = () => {
  const el = { className: '', innerHTML: '', attrs: {}, removed: false, style: { props: {}, setProperty(k, v) { this.props[k] = v; } }, setAttribute(k, v) { this.attrs[k] = v; }, remove() { this.removed = true; } };
  el.animate = (frames, opts) => { anim = { frames, opts, onfinish: null }; return anim; };
  return el;
 };
 try {
  const from = { left: 24, top: 1008, width: 56, height: 56 }, to = { left: 16, top: 725, width: 208, height: 208 };
  const lowTide = { id: 'c001', title: 'Low Tide', albumId: 'al.shoreline' };
  let revealed = 0;
  // Normal motion: the cover grows from the bar box to the sidebar box.
  env.classes.delete('reduce-motion');
  assert.equal(cover.flyCover(from, lowTide, to, () => { revealed++; }, true), true);
  assert.equal(appended.length, 1);
  const layer = appended[0];
  assert.equal(layer.className, 'coverfly');
  assert.equal(layer.attrs['aria-hidden'], 'true');
  assert.deepEqual(layer.style.props, { left: '24px', top: '1008px', width: '56px', height: '56px' });
  assert.equal(anim.opts.duration, 250);
  assert.equal(anim.opts.easing, 'cubic-bezier(.2,.7,.2,1)');
  assert.deepEqual(anim.frames[0], { transform: 'none', borderRadius: '6px' });
  assert.equal(anim.frames[1].transform, 'translate(-8px,-283px) scale(3.7142857142857144)');
  assert.equal(anim.frames[1].borderRadius, (12 / (208 / 56)) + 'px');
  assert.equal(revealed, 0, 'the destination waits until the layer lands');
  anim.onfinish();
  assert.equal(layer.removed, true); assert.equal(revealed, 1);
  anim.onfinish(); assert.equal(revealed, 1, 'finishing twice reveals once');
  // Shrinking back: from the sidebar box to the bar box, radius from 12px toward the scaled 6px.
  revealed = 0;
  cover.flyCover(to, lowTide, from, () => { revealed++; }, false);
  assert.equal(anim.frames[0].borderRadius, '12px');
  assert.equal(anim.frames[1].borderRadius, (6 / (56 / 208)) + 'px');
  assert.equal(anim.frames[1].transform, 'translate(8px,283px) scale(0.2692307692307692)');
  anim.oncancel();
  assert.equal(appended[1].removed, true); assert.equal(revealed, 1);
  // Reduce animations: no layer is made, the destination is revealed at once.
  env.classes.add('reduce-motion');
  revealed = 0; const before = appended.length;
  assert.equal(cover.flyCover(from, { id: 'c001' }, to, () => { revealed++; }, true), false);
  assert.equal(appended.length, before, 'no flying layer under reduced motion');
  assert.equal(revealed, 1, 'instant swap');
  // Missing boxes (nothing to fly from) also swap instantly.
  env.classes.delete('reduce-motion');
  assert.equal(cover.flyCover(null, { id: 'c001' }, to, () => { revealed++; }, true), false);
 } finally { document.createElement = realCreate; delete app.append; }
 liveClasses(env.el('#app'));  // a fresh class list for the real toggle below

 // Toggling with Reduce animations on leaves no arriving state and no slide class behind.
 env.classes.add('reduce-motion');
 store.coverInSidebar = false; flushSave();
 startLongQueue();
 fireClick('showCover');
 assert.equal(env.el('#sideCover').hidden, false);
 assert.equal(env.el('#sideCover').classList.contains('cover-arriving'), false, 'the sidebar cover appears at once');
 assert.equal(env.el('#app').classList.contains('cover-left'), false, 'no text slide under reduced motion');
 assert.equal(env.el('#app').classList.contains('cover-side'), true);
 fireClick('hideCover');
 assert.equal(env.el('#sideCover').hidden, true);
 assert.equal(env.el('#app').classList.contains('cover-right'), false);
 env.classes.delete('reduce-motion');
});

test('the Now playing cover folds away and back instead of vanishing when the cover moves', async () => {
 // The move measures the panel cover before the redraw drops it, then folds it.
 const NP = read('ui/js/player/nowplaying.js');
 assert.match(NP, /const panelCover = next \? rectOf\(\$\('#np \.bigart'\)\) : null;\n rememberCover\(next\);\n resetNPKey\(\);\n onPlayerChange\(\);\n foldPanelCover\(next, s, panelCover\);/);
 assert.match(css['player.css'], /\.np \.bigart\.coverfold\{overflow:hidden;transform-origin:top center;pointer-events:none\}/);
 assert.match(css['motion.css'], /\.reduce-motion \.coverfold\{display:none!important\}/);

 const np = env.el('#np');
 const anims = [];
 const animate = el => (frames, opts) => { const a = { frames, opts, onfinish: null, oncancel: null, cancelled: false, cancel() { this.cancelled = true; } }; anims.push(a); return a; };
 const copy = { attrs: {}, removed: false, setAttribute(k, v) { this.attrs[k] = v; }, remove() { this.removed = true; } };
 copy.animate = animate(copy);
 let inserted = null;
 const head = { insertAdjacentHTML(pos, markup) { inserted = { pos, markup }; this.nextElementSibling = copy; } };
 const big = { getBoundingClientRect: () => ({ left: 1100, top: 82, width: 318, height: 318 }) };
 big.animate = animate(big);
 const realQuery = np.querySelector;
 np.querySelector = sel => sel === '.nphead' ? head : sel === '.bigart' ? big : null;
 try {
  env.classes.delete('reduce-motion');
  // Leaving for the sidebar: a copy of the panel cover takes its place and folds from its height to zero.
  assert.equal(cover.foldPanelCover(true, { id: 'c001' }, { left: 1100, top: 82, width: 318, height: 318 }), true);
  assert.equal(inserted.pos, 'afterend');
  assert.match(inserted.markup, /^<span class="art bigart coverfold"/);
  assert.equal(copy.attrs['aria-hidden'], 'true');
  let a = anims.at(-1);
  assert.equal(a.opts.duration, cover.COVER_DURATION);
  assert.equal(a.opts.easing, cover.COVER_EASE);
  assert.deepEqual(a.frames[0], { height: '318px', opacity: 1, transform: 'none' });
  assert.deepEqual(a.frames[1], { height: '0px', opacity: 0, transform: 'scale(.92)', marginTop: '0px' });
  assert.equal(copy.removed, false, 'the copy stays while it folds');
  a.onfinish();
  assert.equal(copy.removed, true, 'and is gone once folded');
  // Coming back: the real panel cover unfolds from zero to its own height and stays.
  assert.equal(cover.foldPanelCover(false, { id: 'c001' }, null), true);
  a = anims.at(-1);
  assert.deepEqual(a.frames[0], { height: '0px', opacity: 0, transform: 'scale(.92)', marginTop: '0px' });
  assert.deepEqual(a.frames[1], { height: '318px', opacity: 1, transform: 'none' });
  // A quick second move cuts the first short instead of stacking two.
  copy.removed = false;
  assert.equal(cover.foldPanelCover(true, { id: 'c001' }, { left: 0, top: 0, width: 318, height: 318 }), true);
  assert.equal(a.cancelled, true, 'the unfold in progress is stopped');
  const leaving = anims.at(-1);
  cover.foldPanelCover(false, { id: 'c001' }, null);
  assert.equal(leaving.cancelled, true);
  assert.equal(copy.removed, true, 'the cut-short copy is removed');
  // Reduce animations: nothing is drawn or animated.
  env.classes.add('reduce-motion');
  inserted = null; const count = anims.length;
  assert.equal(cover.foldPanelCover(true, { id: 'c001' }, { left: 0, top: 0, width: 318, height: 318 }), false);
  assert.equal(inserted, null); assert.equal(anims.length, count);
  env.classes.delete('reduce-motion');
  // No measured panel cover (it was not shown): nothing to fold.
  assert.equal(cover.foldPanelCover(true, { id: 'c001' }, null), false);
  // Reduce animations turned on in the middle of an unfold, from the app setting: the real cover's animation stops at once.
  const { applyMotion } = await import('../../ui/js/motion.js');
  const app = env.el('#app');
  assert.equal(cover.foldPanelCover(false, { id: 'c001' }, null), true);
  const unfold = anims.at(-1);
  cover.slideBar(1);
  assert.equal(app.classList.contains('cover-left'), true);
  store.settings.reduceMotion = true; applyMotion();
  assert.equal(unfold.cancelled, true, 'the unfold is settled when the setting turns on');
  assert.equal(app.classList.contains('cover-left'), false, 'and the text slide ends');
  store.settings.reduceMotion = false; applyMotion();
  // From the OS: the same.
  assert.equal(cover.foldPanelCover(false, { id: 'c001' }, null), true);
  const unfold2 = anims.at(-1);
  env.os.set('(prefers-reduced-motion: reduce)', true);
  assert.equal(unfold2.cancelled, true, 'the unfold is settled when the OS asks for less motion');
  // Already reduced: turning it on again settles nothing new, and a flight in progress is ended too.
  env.os.set('(prefers-reduced-motion: reduce)', false);
  assert.equal(cover.foldPanelCover(true, { id: 'c001' }, { left: 0, top: 0, width: 318, height: 318 }), true);
  const fold = anims.at(-1);
  store.settings.reduceMotion = true; applyMotion();
  assert.equal(fold.cancelled, true);
  assert.equal(copy.removed, true, 'the folding copy goes at once');
 } finally { np.querySelector = realQuery; store.settings.reduceMotion = false; env.os.set('(prefers-reduced-motion: reduce)', false); env.classes.delete('reduce-motion'); }
});

test('reduced motion turning on ends a cover flight in progress at once, revealing its destination', () => {
 const app = env.el('#app');
 const realAppend = app.append;
 const layers = [];
 const realCreate = document.createElement;
 document.createElement = () => { const el = realCreate(); el.removed = false; el.remove = () => { el.removed = true; }; el.animate = () => ({ cancel() {} }); layers.push(el); return el; };
 app.append = () => {};
 env.classes.delete('reduce-motion');
 let revealed = 0;
 try {
  assert.equal(cover.flyCover({ left: 0, top: 0, width: 56, height: 56 }, { id: 'c001' }, { left: 0, top: 400, width: 208, height: 208 }, () => { revealed++; }, true), true);
  assert.equal(revealed, 0);
  env.os.set('(prefers-reduced-motion: reduce)', true);
  assert.equal(layers.at(-1).removed, true, 'the flying layer is gone');
  assert.equal(revealed, 1, 'and the cover where it lands is shown');
 } finally { document.createElement = realCreate; app.append = realAppend; env.os.set('(prefers-reduced-motion: reduce)', false); env.classes.delete('reduce-motion'); }
});

// A last check that main.js does not depend on a Settings node in the sidebar.
test('main.js wires every Settings entry without a sidebar Settings element', () => {
 assert.match(MAIN, /case 'settings': openSettings\(\); break;/);
 assert.match(MAIN, /if \(isSettingsShortcut\(e\)\) \{ e\.preventDefault\(\); settingsOpen \? closeSettings\(\) : openSettings\(\); return; \}/);
 assert.match(MAIN, /case 'showCover': toggleCoverInSidebar\(true, \{focus: keyboardFocus\(\)\}\); break;/);
 assert.match(MAIN, /case 'hideCover': toggleCoverInSidebar\(false, \{focus: keyboardFocus\(\)\}\); break;/);
 assert.doesNotMatch(MAIN, /settingsBtn'\)\.innerHTML = .*<span>Settings/, 'no text row is ever drawn for Settings');
});

// Put the process timer back; main.js already holds the stubbed interval and will not keep the test run alive.
globalThis.setInterval = realSetInterval;

test('local output picker uses host devices and reports the actual stream format', async () => {
 const {H} = await import('../../ui/js/state.js');
 const {cleanSettings} = await import('../../ui/js/logic/settingsModel.js');
 const {sectionHtml, setSetting} = await import('../../ui/js/views/settings.js');
 const {dropChoices} = await import('../../ui/js/views/settingsKit.js');
 const old = H.settings;
 const previous = window.banana.setSetting;
 const sent = [];
 window.banana.setSetting = p => sent.push(p);
 try {
  H.settings = cleanSettings({
   mode: 'local', keepInTray: true, mediaKeys: true, volume: 100, muted: false,
   audioOutput: {
    selected: 'headphones',
    devices: [{id: 'speakers', name: 'Speakers <USB>', systemDefault: true}, {id: 'headphones', name: 'Headphones'}],
    path: {sourceRate: 44100, streamRate: 48000, usedSystemFallback: true}
   }
  });
  const html = sectionHtml('audio');
  // The device list is Banana's own menu: the button shows the chosen one, the menu all of them.
  assert.match(html, /data-drop="outputDevice" data-value="headphones"/);
  assert.deepEqual(dropChoices('outputDevice').map(c => c.label), ['System default', 'Speakers <USB> (system default)', 'Headphones']);
  assert.match(html, /Source 44\.1 kHz, output stream 48 kHz\. Resampled by Banana/);
  assert.match(html, /Using the system default because the selected device is unavailable/);
  assert.match(html, /data-set="exclusive"[^>]* disabled/);
  setSetting('outputDevice', 'speakers');
  setSetting('outputDevice', '');
  assert.deepEqual(sent, [{key: 'outputDevice', value: 'speakers'}, {key: 'outputDevice', value: ''}]);
  H.settings.audioOutput.path.streamRate = 44100;
  assert.match(sectionHtml('audio'), /No resampling by Banana/);
  assert.doesNotMatch(html, /id="dsc-outputDevice"/, 'nothing to say while the chosen device works');
  H.settings = cleanSettings({...H.settings, audioOutput: {...H.settings.audioOutput, webFallback: ['soundcloud', 'nonsense']}});
  assert.match(sectionHtml('audio'), /SoundCloud cannot use this device and plays on the Windows default/);
  H.settings = cleanSettings({...H.settings, audioOutput: {...H.settings.audioOutput, webFallback: ['appleMusic', 'soundcloud']}});
  assert.match(sectionHtml('audio'), /Apple Music and SoundCloud cannot use this device and play on the Windows default/);
  H.settings = cleanSettings({...H.settings, audioOutput: {...H.settings.audioOutput, switchFailed: true}});
  assert.match(sectionHtml('audio'), /Could not switch output\. Playback is still on the previous device/);
  assert.doesNotMatch(sectionHtml('audio'), /Using the system default because/);
  H.settings.audioOutput.devices.pop();
  assert.match(sectionHtml('audio'), /data-value="headphones"[^>]*><span class="kddv"[^>]*>Saved device unavailable/);
  assert.match(sectionHtml('audio'), /The saved device is not connected, so Banana plays on the Windows default/);
 } finally {
  H.settings = old;
  if (previous) window.banana.setSetting = previous;
  else delete window.banana.setSetting;
 }
});

test('exclusive mode, rate, depth and resampler are the host\'s, honest about the stream, and locked where they cannot apply', async () => {
 const {H} = await import('../../ui/js/state.js');
 const {cleanSettings} = await import('../../ui/js/logic/settingsModel.js');
 const {sectionHtml, setSetting, settingControl, lockOf, notBitPerfect, SHARED_DEPTH_NOTE, REFUSAL_TEXT} = await import('../../ui/js/views/settings.js');
 const {LOCAL_ONLY_KEYS} = await import('../../ui/js/logic/appleText.js');
 // Rate, depth and resampler are in the list under Local playback format, open here.
 const kit = await import('../../ui/js/views/settingsKit.js');
 kit.setListOpen('fmt', true);
 const old = H.settings;
 const previous = window.banana.setSetting;
 const sent = [];
 window.banana.setSetting = p => sent.push(p);
 const flat = {available: true, lock: null, eqOn: false, preset: 'flat', steps: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0], custom: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0], normalization: 'off', bands: [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000], loudness: {source: 'idle'}};
 const host = (quality, path, extra = {}) => cleanSettings({mode: 'local', keepInTray: true, mediaKeys: true, volume: 100, muted: false, sound: flat, ...extra,
  audioOutput: {selected: '', devices: [{id: 'speakers', name: 'Speakers', systemDefault: true}], path, switchFailed: false, quality}});
 const control = (html, key) => [...html.matchAll(new RegExp('<(?:button|select|input)\\b[^>]*data-set="' + key + '"[^>]*>', 'g'))].map(m => m[0]);
 const checked = (html, key) => control(html, key).filter(c => c.includes('aria-checked="true"')).map(c => /data-val="([^"]+)"/.exec(c)?.[1] ?? c);
 const shared = {exclusive: false, sampleRate: 'source', bitDepth: 'source', resampler: 'balanced'};
 try {
  // An older host sends no choices: the controls stay locked as before.
  H.settings = host(undefined, null);
  assert.equal(H.settings.audioOutput.quality, null);
  assert.match(control(sectionHtml('audio'), 'exclusive')[0], /disabled/);

  // A host that sends them makes exclusive mode, rate and resampler live; bit depth waits for exclusive mode and says why.
  H.settings = host(shared, {sourceRate: 44100, streamRate: 48000, usedSystemFallback: false, sourceBits: 16, mode: 'shared', streamBits: 24, streamFloat: true});
  let html = sectionHtml('audio');
  assert.doesNotMatch(control(html, 'exclusive')[0], /disabled/);
  assert.match(control(html, 'exclusive')[0], /aria-checked="false"/);
  assert.ok(control(html, 'sampleRate').every(c => !c.includes('disabled')));
  assert.ok(control(html, 'resampler').every(c => !c.includes('disabled')));
  assert.deepEqual(checked(html, 'sampleRate'), ['source']);
  assert.deepEqual(checked(html, 'bitDepth'), ['source']);
  assert.deepEqual(checked(html, 'resampler'), ['balanced']);
  assert.ok(control(html, 'bitDepth').every(c => c.includes('disabled')));
  assert.equal(lockOf('bitDepth').note, SHARED_DEPTH_NOTE);
  assert.match(html, /Takes the output device for local files; other apps go silent until paused\./);
  // Resume stays concise.
  assert.match(sectionHtml('playback'), /id="dsc-resume">Only for songs from your folders\./);
  // In shared mode nothing claims a bit depth Windows does not report, even if a host sent one.
  assert.match(html, /Source 44\.1 kHz 16-bit, output stream 48 kHz\. Resampled by Banana\. Shared mode: Windows mixes this stream with other apps and may convert it\./);
  const pathLine = /id="dsc-outputPath">([^<]*)</.exec(html)[1];
  assert.doesNotMatch(pathLine, /24-bit|float|Bit-perfect/);

  // Choices are sent to the host as the wire names them; the page changes nothing itself.
  settingControl({dataset: {set: 'exclusive'}, disabled: false, getAttribute: k => k === 'role' ? 'switch' : null});
  setSetting('sampleRate', '96000');
  setSetting('resampler', 'best');
  setSetting('sampleRate', '22050');
  setSetting('bitDepth', '24');
  assert.deepEqual(sent, [{key: 'exclusive', value: true}, {key: 'sampleRate', value: '96000'}, {key: 'resampler', value: 'best'}], 'a bad rate and a locked depth are not sent');
  assert.equal(H.settings.audioOutput.quality.exclusive, false);

  // Exclusive and bit-perfect: a 16-bit file in a 24-bit stream at its own rate, full volume, nothing in the path.
  const exclusivePath = {sourceRate: 44100, streamRate: 44100, usedSystemFallback: false, sourceBits: 16, sourceChannels: 2, streamChannels: 2, mode: 'exclusive', streamBits: 24, streamFloat: false, exclusiveRefused: null};
  H.settings = host({...shared, exclusive: true}, exclusivePath);
  html = sectionHtml('audio');
  assert.match(control(html, 'exclusive')[0], /aria-checked="true"/);
  assert.ok(control(html, 'bitDepth').every(c => !c.includes('disabled')), 'bit depth is live in exclusive mode');
  assert.match(html, /Source 44\.1 kHz 16-bit, output stream 44\.1 kHz 24-bit\. No resampling by Banana\. Exclusive mode\. Bit-perfect\./);
  // Each thing that changes the samples is named.
  assert.deepEqual(notBitPerfect(exclusivePath, {volume: 80, muted: false, sound: {...flat, eqOn: true, steps: [2, 0, 0, 0, 0, 0, 0, 0, 0, 0], normalization: 'track'}}),
   ['the volume is below 100%', 'the equalizer is on', 'volume normalization is on']);
  assert.deepEqual(notBitPerfect({...exclusivePath, streamRate: 48000, streamBits: 16, sourceBits: 24}, {volume: 100, muted: false, sound: flat}),
   ['the file is resampled', 'the stream has fewer bits than the file']);
  assert.deepEqual(notBitPerfect({...exclusivePath, sourceBits: null}, {volume: 100, muted: false, sound: flat}), ['the file has no fixed bit depth']);
  // Changed channels are named too: a mono file copied to two, or a surround file cut to two.
  assert.deepEqual(notBitPerfect({...exclusivePath, sourceChannels: 1}, {volume: 100, muted: false, sound: flat}), ['the file has 1 channel and the stream 2']);
  assert.deepEqual(notBitPerfect({...exclusivePath, sourceChannels: 6}, {volume: 100, muted: false, sound: flat}), ['the file has 6 channels and the stream 2']);
  assert.equal(cleanSettings({mode: 'local', keepInTray: true, mediaKeys: true, volume: 100, muted: false, audioOutput: {devices: [], path: {...exclusivePath, sourceChannels: 99}}}).audioOutput.path.sourceChannels, null);
  assert.deepEqual(notBitPerfect({...exclusivePath, sourceBits: 24, streamBits: 32, streamFloat: true}, {volume: 100, muted: true, sound: {...flat, eqOn: true}}),
   ['the volume is below 100%'], 'a flat equalizer that is on changes nothing; 32-bit float carries 24 bits');
  // A crossfade mixes the end of one song into the next, so the line cannot claim unchanged samples while it is on.
  assert.deepEqual(notBitPerfect(exclusivePath, {volume: 100, muted: false, sound: {...flat, crossfade: true}}), ['crossfade is on']);
  assert.deepEqual(notBitPerfect(exclusivePath, {volume: 100, muted: false, sound: {...flat, crossfade: false}}), []);
  assert.deepEqual(notBitPerfect(exclusivePath, {volume: 100, muted: false, sound: {...flat, crossfade: null}}), [], 'a host that does not send it fades nothing');
  assert.deepEqual(notBitPerfect(exclusivePath, {volume: 70, muted: false, sound: {...flat, crossfade: true}}), ['the volume is below 100%', 'crossfade is on']);
  H.settings = host({...shared, exclusive: true}, exclusivePath, {volume: 60});
  assert.match(sectionHtml('audio'), /Not bit-perfect because the volume is below 100%\./);

  // Refused: shared mode, and the reason in plain words.
  for (const [reason, text] of Object.entries(REFUSAL_TEXT)) {
   H.settings = host({...shared, exclusive: true}, {sourceRate: 44100, streamRate: 44100, usedSystemFallback: false, sourceBits: 16, mode: 'shared', exclusiveRefused: reason});
   html = sectionHtml('audio');
   assert.ok(html.includes('Exclusive mode is on, but ' + text.replace(/"/g, '&quot;').replace(/'/g, '&#39;') + ', so Banana is playing in shared mode.'), reason);
   assert.doesNotMatch(html, /Bit-perfect/);
  }

  // A SoundCloud or Apple Music song locks the choices and says why; the saved values still show.
  H.settings = host({...shared, exclusive: true, sampleRate: '96000'}, null);
  for (const key of ['exclusive', 'sampleRate', 'bitDepth', 'resampler']) assert.ok(LOCAL_ONLY_KEYS.includes(key), key + ' is local only for Apple Music');
  const {S, Lib} = await import('../../ui/js/state.js');
  const before = S.cur;
  Lib.songs.set('sc-song', {id: 'sc-song', title: 'Set', artistName: 'x', albumName: 'y', durationMs: 1000, sc: true});
  S.cur = {song: 'sc-song', key: 'ksc'};
  try {
   html = sectionHtml('audio');
   for (const key of ['exclusive', 'sampleRate', 'bitDepth', 'resampler']) {
    assert.ok(control(html, key).every(c => c.includes('disabled') && c.includes('data-locked="true"')), key + ' is locked for SoundCloud');
    assert.equal(lockOf(key).note, 'Not used for SoundCloud.');
   }
   assert.match(control(html, 'exclusive')[0], /aria-checked="true"/, 'the saved choice still shows');
   assert.deepEqual(checked(html, 'sampleRate'), ['96000']);
   setSetting('sampleRate', '48000');
   assert.equal(sent.length, 3, 'nothing is sent while locked');
  } finally {
   S.cur = before;
   Lib.songs.delete('sc-song');
  }
 } finally {
  kit.setListOpen('fmt', false);
  H.settings = old;
  if (previous) window.banana.setSetting = previous;
  else delete window.banana.setSetting;
 }
});
