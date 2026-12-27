import { componentStyles } from '../componentStyles.mjs';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  env, libLogic, AB, router, go, back, fwd, openSettingsAt, closeSettings, read, view, browses, ALL,
  GEN, advanceGeneration, status, bstate, connectApple, openLibrary, openLiked
} from './fixture.mjs';

// ---------- history, focus, settings and layout guards ----------

test('Library source and section and Liked filters live in history; Back and Forward restore them and their controls are focus keys', () => {
 connectApple();
 openLibrary('songs', 'apple');
 assert.deepEqual(router.route, { name: 'library', source: 'apple', section: 'songs' });
 go(libLogic.libRoute('apple', 'playlists'));
 assert.deepEqual(router.route, { name: 'library', source: 'apple', section: 'playlists' });
 go({ name: 'library', source: 'pc' });
 assert.deepEqual(router.route, { name: 'library', source: 'pc' });
 back();
 assert.deepEqual(router.route, { name: 'library', source: 'apple', section: 'playlists' });
 assert.match(view(), /data-section="playlists" data-fk="lib:sec:playlists" aria-pressed="true"/);
 back();
 assert.deepEqual(router.route, { name: 'library', source: 'apple', section: 'songs' });
 assert.match(view(), /data-source="apple" data-fk="lib:src:apple" aria-pressed="true"/);
 fwd();
 assert.equal(router.route.section, 'playlists');
 openLiked('all');
 go(libLogic.likedRoute('pc'));
 go(libLogic.likedRoute('apple'));
 back();
 assert.deepEqual(router.route, { name: 'liked', filter: 'pc' });
 assert.match(view(), /data-filter="pc" data-fk="liked:f:pc" aria-pressed="true"/);
 fwd();
 assert.deepEqual(router.route, { name: 'liked', filter: 'apple' });
 // Every new control has a stable data-fk and the main.js click wiring maps it to the route helpers.
 const main = read('ui/js/main.js');
 assert.match(main, /case 'libSource': go\(libRoute\(cleanLibSource\(b\.dataset\.source\)\)\); break;/);
 assert.match(main, /case 'libSection': if \(route\.name === 'library' && \['apple', 'soundcloud', 'spotify'\]\.includes\(route\.source\)\) go\(libRoute\(route\.source, b\.dataset\.section\)\); break;/);
 assert.deepEqual(libLogic.libRoute(libLogic.cleanLibSource('spotify')), { name: 'library', source: 'spotify', section: 'likes' });
 assert.deepEqual(libLogic.libRoute('spotify', 'playlists'), { name: 'library', source: 'spotify', section: 'playlists' });
 assert.deepEqual(libLogic.libRoute(libLogic.cleanLibSource('apple')), { name: 'library', source: 'apple', section: 'songs' });
 assert.deepEqual(libLogic.libRoute(libLogic.cleanLibSource('soundcloud')), { name: 'library', source: 'soundcloud', section: 'playlists' });
 assert.deepEqual(libLogic.libRoute(libLogic.cleanLibSource('elsewhere')), { name: 'library', source: 'pc' });
 assert.match(main, /case 'likedFilter': go\(likedRoute\(b\.dataset\.filter, store\.likedAppleList\)\); break;/);
 // The single Apple Music shortcut is gone: sidebar Apple rows are browse controls handled by browseAct.
 assert.doesNotMatch(main, /appleSidebarPlaylists/);
 assert.doesNotMatch(main, /case 'appleSidebarOpen'|case 'appleSidebarRetry'/, 'they fall through to browseAct');
 assert.match(read('ui/js/appleBrowse.js'), /case 'appleSidebarOpen': \{/);
 assert.match(main, /AB\.onSidebar = renderPlaylists;/);
 // A new account generation voids the old pages: the current route (Liked at Apple Music) asks Favorites for the new generation.
 env.take();
 advanceGeneration(9);
 status('unavailable'); status('connected');
 bstate(GEN, { ...ALL, favorites: true });
 assert.equal(AB.gen, GEN);
 assert.deepEqual(browses(), [{ view: 'libraryPlaylists', refresh: false }, { view: 'favorites', refresh: false }], 'the new generation reads its own sidebar playlists and favorites');
 // Leave no pending browse timer behind for the test process to wait on.
 status('notInstalled');
});

test('styles and semantics: source/filter controls, Apple cards, upload rows and detail headers hold at every width', () => {
 const css = componentStyles, resp = read('ui/styles/responsive.css');
 assert.match(css, /\.srctab\{[^}]*color:var\(--text2\)/);
 assert.match(css, /\.srctab\[aria-pressed="true"\]\{background:var\(--accent-soft\);color:var\(--accent-text\);font-weight:600\}/);
 assert.match(css, /\.pilltab\[aria-pressed="true"\]\{background:var\(--s5\);color:var\(--accent-text\);font-weight:600\}/);
 assert.match(css, /\.tt tbody tr\.off \.n \.rowplay,\.tt tbody tr\.off:hover \.n \.rowplay,\.tt tbody tr\.off:focus-within \.n \.rowplay\{display:none\}/);
 assert.match(css, /\.tt tbody tr\.off:hover \.n \.num,\.tt tbody tr\.off:focus-within \.n \.num\{visibility:visible\}/);
 assert.match(css, /\.aplcard \.plcard\{display:flex;align-items:center;gap:16px;width:100%;height:96px;padding:0 12px;border-radius:12px;background:var\(--s4\);text-align:left/);
 assert.match(css, /\.aplcard \.hoverplay\{top:26px;right:48px;width:44px;height:44px\}/);
 assert.doesNotMatch(css, /plappleart|plshortcut/, 'the shortcut tile styles are gone with the shortcut');
 assert.match(css, /\.plskelrow\{flex:none;display:flex;align-items:center;gap:12px;height:52px;padding:0 8px\}/, 'loading rows hold the real row size');
 assert.match(css, /@media \(hover:none\)\{\.card \.hoverplay,\.cardmore,\.tt \.lk \.iconbtn\{opacity:1;transform:none\}\}/, 'touch keeps card and row controls visible');
 const at760 = resp.slice(resp.indexOf('@container main (max-width:760px){'), resp.indexOf('\n}', resp.indexOf('@container main (max-width:760px){')));
 assert.match(at760, /\n \.tt th\.al,\.tt td\.al\{display:none\}/, 'the Album column leaves at 760px rather than squeezing');
 assert.match(at760, /\n \.colhead\{flex-direction:column;align-items:flex-start\}/, 'Apple detail headers stack at 760px');
 assert.match(at760, /\n \.colacts\{flex-wrap:wrap\}/, 'and their actions wrap');
 const at1000 = resp.slice(resp.indexOf('@container main (max-width:1000px){'), resp.indexOf('\n}', resp.indexOf('@container main (max-width:1000px){')));
 assert.match(at1000, /\.plcards\{grid-template-columns:repeat\(2,minmax\(0,1fr\)\)\}/, 'playlist tiles keep two columns on narrow panes');
 assert.match(at760, /\.aplcard \.hoverplay\{top:30px;right:44px;width:36px;height:36px\}/);
 // Every Apple Library/Liked row is built through esc(): hostile text stays text and no inline handlers or scripts appear.
 const src = read('ui/js/views/appleLibrary.js') + read('ui/js/views/appleBrowse.js') + read('ui/js/views/library.js') + read('ui/js/logic/appleLibrary.js');
 assert.doesNotMatch(src, /\son[a-z]+\s*=|<script|javascript:|style\s*=/i);
 assert.match(read('ui/js/views/appleBrowse.js'), /const t = esc\(it\.track\.title\)/, 'row titles are escaped');
 assert.match(read('ui/js/views/appleLibrary.js'), /esc\(it\.title\)/, 'card and artist labels are escaped');
 // The Apple Library/Liked helper modules are preloaded like every other page module.
 const page = read('ui/index.html');
 for (const mod of ['/js/logic/appleLibrary.js', '/js/views/appleLibrary.js']) assert.ok(page.includes('<link rel="modulepreload" href="' + mod + '">'), mod + ' is preloaded');
 // The local Apple Settings link still lands on Accounts, and Settings at Library still works.
 openSettingsAt('library');
 assert.match(env.el('#settings').innerHTML, /aria-labelledby="tab-library"/);
 closeSettings();
});
