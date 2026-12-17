// Multi-service playlists: the provider-aware model, merged and grouped sidebar, menu, filter pill,
// search, sync failure and empty states, playlist pages, and Settings Accounts.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { installEnv } from './env.mjs';

const env = installEnv();
const { P, SYNC_RETRY_MS, applyProviderAccounts, applyProviderAction, applyProviderFixture, cleanProviderAccounts, connectedServices, failedServices, multiService, providerLikedIds, resetProviderState, servicePlaylistCount } = await import('../../ui/js/providers.js');
const { Lib, store, save, flushSave, KEY, DEFAULT_SETTINGS, loadLibrary } = await import('../../ui/js/state.js');
const model = await import('../../ui/js/logic/playlists.js');
const { cleanLibrary } = await import('../../ui/js/logic/clean.js');
const { DEMO } = await import('../../ui/js/demo.js');
const { viewPlaylist } = await import('../../ui/js/views/playlist.js');
const { viewLiked } = await import('../../ui/js/views/library.js');
const sidebar = await import('../../ui/js/views/sidebar.js');
const { renderPlaylists, renderPlSearch, playlistMenuItems, applyPlaylistMenuChoice, playlistSortIsActive, PLS, effectiveServiceFilter } = sidebar;
const { sectionHtml, setSetting, SECTIONS, sectionHtml: section, setSettingsTab } = await import('../../ui/js/views/settings.js');
const { serviceIcon, serviceStack, SERVICE_PATHS } = await import('../../ui/js/ui/icons.js');
const { openMenu, closeMenu } = await import('../../ui/js/ui/menu.js');

const read = rel => readFileSync(new URL('../../' + rel, import.meta.url), 'utf8');
const fixture = name => { PLS.open = false; PLS.filter = ''; store.plSort = 'recent'; return applyProviderFixture(name); };
const listHtml = () => { renderPlaylists(); return env.el('#pllist').innerHTML; };
const rowIds = html => [...html.matchAll(/class="plrow"[^>]*data-id="([^"]+)"/g)].map(m => m[1]);
const groupIds = html => [...html.matchAll(/class="plgroup"[^>]*aria-label="([^"]+)"/g)].map(m => m[1]);

function withTimers(fn) {
 const timers = [];
 const real = globalThis.setTimeout;
 globalThis.setTimeout = (f, ms) => { timers.push([f, ms]); return timers.length; };
 try { return fn(timers); } finally { globalThis.setTimeout = real; }
}

test('the playlist model orders services and keeps mixed playlists in Banana', () => {
 assert.deepEqual(model.SERVICES, ['apple', 'spotify', 'soundcloud']);
 assert.deepEqual(model.orderServices(['soundcloud', 'apple', 'spotify', 'apple', 'bogus']), ['apple', 'spotify', 'soundcloud']);
 assert.equal(model.playlistSource({source: 'spotify'}), 'spotify');
 assert.equal(model.playlistSource({source: 'bogus'}), 'banana');
 assert.equal(model.playlistSource({local: true}), 'banana');
 const songs = {
  's.apple': {service: 'apple', serviceId: 'a1'},
  's.spot': {service: 'spotify', serviceId: 'p2'},
  's.cloud': {service: 'soundcloud', serviceId: 'c3'}
 };
 const lookup = id => songs[id];
 // Stored order is not display order: Apple Music, Spotify, SoundCloud everywhere.
 const mixed = {id: 'pl.mixed', title: 'Mix', source: 'banana', songIds: ['s.cloud', 's.apple', 's.spot']};
 assert.equal(model.playlistSource(mixed), 'banana');
 assert.deepEqual(model.playlistServices(mixed, lookup), ['apple', 'spotify', 'soundcloud']);
 assert.equal(model.isMixedPlaylist(mixed, lookup), true);
 assert.equal(model.playlistTag(mixed, lookup), 'Mixed');
 assert.equal(model.playlistFooter(mixed, lookup), 'Made in Banana · songs from Apple Music, Spotify and SoundCloud');
 // A streaming playlist can only ever carry that service, even if a stray field says otherwise.
 const spotify = {id: 'pl.sp', title: 'Road', source: 'spotify', services: ['apple', 'soundcloud'], songIds: ['s.apple']};
 assert.deepEqual(model.playlistServices(spotify, lookup), ['spotify']);
 assert.equal(model.isMixedPlaylist(spotify, lookup), false);
 assert.equal(model.playlistTag(spotify, lookup), 'Spotify');
 assert.equal(model.playlistFooter(spotify, lookup), 'From your Spotify library · synced today');
 // Each song in a Banana playlist carries its own service and service id.
 fixture('all');
 const everything = Lib.playlists.get('pl.everything-i-love');
 assert.equal(everything.source, 'banana');
 assert.deepEqual(model.playlistServices(everything, id => Lib.songs.get(id)), ['apple', 'spotify', 'soundcloud']);
 const used = [...new Set(everything.songIds.map(id => Lib.songs.get(id)))];
 assert.deepEqual([...new Set(used.map(s => s.service))].sort(), ['apple', 'soundcloud', 'spotify']);
 assert.ok(used.every(s => typeof s.serviceId === 'string' && s.serviceId.startsWith(s.service + ':')));
});

test('filtering by a service includes mixed playlists that contain it', () => {
 const lookup = id => ({'a': {service: 'apple'}, 'p': {service: 'spotify'}, 's': {service: 'soundcloud'}}[id]);
 const list = [
  {id: 'a', title: 'Apple only', source: 'apple', songIds: ['a']},
  {id: 'p', title: 'Spotify only', source: 'spotify', songIds: ['p']},
  {id: 'ps', title: 'Late night', source: 'banana', songIds: ['p', 's']},
  {id: 'aps', title: 'Everything', source: 'banana', songIds: ['a', 'p', 's']}
 ];
 assert.deepEqual(model.filterByService(list, 'spotify', lookup).map(p => p.id), ['p', 'ps', 'aps']);
 assert.deepEqual(model.filterByService(list, 'soundcloud', lookup).map(p => p.id), ['ps', 'aps']);
 assert.deepEqual(model.filterByService(list, 'all', lookup).map(p => p.id), ['a', 'p', 'ps', 'aps']);
 assert.deepEqual(model.groupPlaylists(model.sortPlaylists(list, 'recent', {ps: 5, a: 4, aps: 3, p: 2}), {connected: ['soundcloud', 'apple', 'spotify'], lookup}).map(g => [g.id, g.playlists.map(p => p.id)]), [
  ['apple', ['a']], ['spotify', ['p']], ['mixed', ['ps', 'aps']]
 ]);
});

test('host library cleaning preserves typed playlist sources and per-song service ids', () => {
 const raw = {
  songs: [
   {id: 'fx.one', title: 'One', identity: {catalog: 'fx.one'}, service: 'spotify', serviceId: 'spotify:track:1'},
   {id: 'fx.two', title: 'Two', identity: {catalog: 'fx.two'}, service: 'bogus', serviceId: 'bad id'},
   {id: 'fx.three', title: 'Three', identity: {catalog: 'fx.three'}, service: 'apple', serviceId: 'a3'}
  ],
  playlists: [
   {id: 'pl.mix', title: 'Mix', source: 'banana', services: ['soundcloud', 'apple'], songIds: ['fx.one', 'fx.two', 'fx.three']},
   {id: 'pl.sp', title: 'SP', source: 'spotify', songIds: ['fx.one']}
  ]
 };
 const lib = cleanLibrary(raw);
 const one = lib.songs.find(s => s.id === 'fx.one'), two = lib.songs.find(s => s.id === 'fx.two');
 assert.equal(one.service, 'spotify');
 assert.equal(one.serviceId, 'spotify:track:1');
 assert.equal(two.service, undefined);
 assert.equal(two.serviceId, undefined);
 const mix = lib.playlists.find(p => p.id === 'pl.mix');
 assert.equal(mix.source, 'banana');
 assert.deepEqual(mix.services, ['apple', 'soundcloud']);
 assert.equal(lib.playlists.find(p => p.id === 'pl.sp').source, 'spotify');
});

test('all connected services show one merged list sorted by Recently played with screen reader labels', () => {
 fixture('all');
 const html = listHtml();
 assert.deepEqual(rowIds(html), [
  'pl.golden-hour', 'pl.late-night-mix', 'pl.car-singalongs', 'pl.night-drive', 'pl.everything-i-love',
  'pl.bedroom-demos', 'pl.metalcore-essentials', 'pl.heavy-rotation', 'pl.shoegaze-haze', 'pl.sunday-slow',
  'pl.deep-focus', 'pl.rainy-bus-rides', 'pl.underground-finds', 'pl.mixes-to-keep', 'pl.2016-throwback'
 ]);
 // No visible service name in a row: it is in the screen-reader text beside the count.
 const golden = /data-id="pl\.golden-hour"[^]*?<\/button>/.exec(html)[0];
 assert.match(golden, /class="svc-logo sm"/);
 assert.match(golden, /<span class="sr">Apple Music, 9 songs<\/span>/);
 assert.match(golden, /aria-hidden="true">9 songs<\/span>/);
 const car = /data-id="pl\.car-singalongs"[^]*?<\/button>/.exec(html)[0];
 assert.match(car, /<span class="sr">Spotify, 22 songs<\/span>/);
 assert.match(car, /aria-hidden="true">22 songs<\/span>/);
 // Mixed rows use stacks and the ordered "A and B, N songs" label.
 const late = /data-id="pl\.late-night-mix"[^]*?<\/button>/.exec(html)[0];
 assert.match(late, /<span class="svc-stack sm" aria-hidden="true">/);
 assert.equal((late.match(/class="svc-dot"/g) || []).length, 2);
 assert.match(late, /<span class="sr">Spotify and SoundCloud, 7 songs<\/span>/);
 const stackOrder = [late.indexOf('M23.994 6.124'), late.indexOf('M12 0C5.4'), late.indexOf('M23.999 14.165')];
 assert.ok(stackOrder[0] === -1, 'Late night mix does not include Apple Music');
 assert.ok(stackOrder[1] > 0 && stackOrder[2] > stackOrder[1], 'Spotify sits before SoundCloud in the stack');
 const everything = /data-id="pl\.everything-i-love"[^]*?<\/button>/.exec(html)[0];
 assert.equal((everything.match(/class="svc-dot"/g) || []).length, 3);
 assert.match(everything, /<span class="sr">Apple Music, Spotify and SoundCloud, 8 songs<\/span>/);
 assert.doesNotMatch(html, /<span class="s plsub">Apple Music<\/span>/);
});

test('one connected service keeps today\'s single-service look and the legacy page stays unchanged', () => {
 fixture('single');
 const html = listHtml();
 assert.deepEqual(rowIds(html), ['pl.golden-hour', 'pl.everything-i-love', 'pl.heavy-rotation', 'pl.sunday-slow', 'pl.deep-focus']);
 assert.doesNotMatch(html, /svc-logo|svc-stack|<span class="sr">/);
 assert.match(html, /Golden Hour[\s\S]*?9 songs/);
 const items = playlistMenuItems();
 assert.deepEqual(items.map(i => i.id || i.heading), ['Sort by', 'sort:recent', 'sort:name', 'sort:songs']);
 assert.ok(!items.some(i => i.id === 'show:spotify' || i.id === 'group:service'));
 assert.equal(playlistSortIsActive(), false);
 assert.equal(effectiveServiceFilter(), 'all');
 // Legacy production data without provider state also renders the shipped single-service look.
 resetProviderState();
 loadLibrary(DEMO);
 const legacy = listHtml();
 assert.ok(rowIds(legacy).includes('pl.golden-hour'));
 assert.doesNotMatch(legacy, /svc-logo|svc-stack/);
 assert.deepEqual(connectedServices(), []);
 assert.equal(multiService(), false);
});

test('logo stacks use official monochrome marks, row-sized circles and Banana\'s row tokens', () => {
 assert.deepEqual(Object.keys(SERVICE_PATHS).sort(), ['apple', 'soundcloud', 'spotify']);
 for (const id of ['apple', 'spotify', 'soundcloud']) {
  const svg = serviceIcon(id, 'sm');
  assert.match(svg, /^<svg class="svc-logo sm" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">/);
  assert.match(svg, /<path d="M/);
  assert.doesNotMatch(svg, /#[0-9A-Fa-f]{3,6}|style=/);
 }
 const stack = serviceStack(['apple', 'spotify', 'soundcloud'], 'sm');
 assert.equal((stack.match(/class="svc-dot"/g) || []).length, 3);
 assert.ok(stack.indexOf('M23.994 6.124') < stack.indexOf('M12 0C5.4'));
 assert.ok(stack.indexOf('M12 0C5.4') < stack.indexOf('M23.999 14.165'));
 const css = read('ui/styles/components.css');
 assert.match(css, /\.svc-logo\{[^}]*width:12px;height:12px;color:#8E8778/);
 assert.match(css, /\.svc-logo\.lg\{[^}]*width:14px;height:14px;color:#A39C8A/);
 assert.match(css, /\.svc-stack \.svc-dot\{[^}]*width:16px;height:16px;border-radius:50%;background:var\(--side-bg\)/);
 assert.match(css, /\.svc-stack \.svc-dot\+\.svc-dot\{margin-left:-6px\}/);
 assert.match(css, /\.svc-stack \.svc-dot:nth-child\(2\)\{z-index:1\}/);
 assert.match(css, /\.plrow:hover \.svc-stack \.svc-dot\{background:linear-gradient\(var\(--hover\),var\(--hover\)\),var\(--side-bg\)\}/);
 assert.match(css, /\.plrow\[aria-current="page"\] \.svc-stack \.svc-dot\{background:var\(--s5\)\}/);
 assert.match(css, /\.svc-stack\.lg \.svc-dot \.svc-logo\{width:14px;height:14px;color:#A39C8A\}/);
 // The playlist list scrolls inside the fixed sidebar so lower rows and a short-window sync card stay reachable.
 assert.match(css, /\.pllist\{[^}]*overflow-y:auto[^}]*scrollbar-width:none/);
 // Existing theme tokens stay exactly as shipped.
 const tokens = read('ui/styles/tokens.css');
 assert.match(tokens, /:root\{[^]*?--bg:#0E0D0B/);
 assert.match(tokens, /--accent:#FFD23F/);
 assert.match(tokens, /:root\.light\{[^}]*--bg:#F7F3EA/);
});

test('disconnecting a service hides its own playlists and keeps only connected logos on mixed rows', () => {
 fixture('all');
 assert.equal(applyProviderAction('soundcloud', 'disconnect'), true);
 assert.deepEqual(connectedServices(), ['apple', 'spotify']);
 const html = listHtml();
 assert.ok(!rowIds(html).includes('pl.bedroom-demos'), 'SoundCloud-only playlists leave the list');
 assert.ok(rowIds(html).includes('pl.late-night-mix'));
 const late = /data-id="pl\.late-night-mix"[^]*?<\/button>/.exec(html)[0];
 assert.equal((late.match(/class="svc-dot"/g) || []).length, 0);
 assert.match(late, /class="svc-logo sm"/);
 assert.match(late, /<span class="sr">Spotify, 7 songs<\/span>/);
 const everything = /data-id="pl\.everything-i-love"[^]*?<\/button>/.exec(html)[0];
 assert.equal((everything.match(/class="svc-dot"/g) || []).length, 2);
 assert.match(everything, /<span class="sr">Apple Music and Spotify, 8 songs<\/span>/);
 // Disconnected songs stay in the mixed playlist, greyed out with a reconnect hint.
 env.el('#view').innerHTML = viewPlaylist('pl.everything-i-love');
 const page = env.el('#view').innerHTML;
 assert.equal((page.match(/class="off"/g) || []).length, 2);
 assert.match(page, /Reconnect SoundCloud to play/);
 assert.equal((page.match(/class="tr-svc"/g) || []).length, 8);
});

test('sort, filter and group menu items, active sort state, filter pill and clearing', () => {
 fixture('all');
 let items = playlistMenuItems();
 assert.deepEqual(items.map(i => typeof i === 'string' ? i : i.heading || i.id), ['Sort by', 'sort:recent', 'sort:name', 'sort:songs', '-', 'Show', 'show:all', 'show:apple', 'show:spotify', 'show:soundcloud', '-', 'group:service']);
 assert.equal(items.find(i => i.id === 'sort:recent').checked, true);
 assert.equal(items.find(i => i.id === 'show:all').checked, true);
 assert.equal(items.find(i => i.id === 'group:service').checkbox, true);
 assert.equal(items.find(i => i.id === 'group:service').checked, false);
 for (const id of ['apple', 'spotify', 'soundcloud']) assert.match(items.find(i => i.id === 'show:' + id).icon, /class="svc-logo lg muted"/);
 // Render the real menu markup once for its roles, headings and icons.
 const button = {getBoundingClientRect: () => ({left: 0, right: 0, top: 0, bottom: 0}), setAttribute() {}, focus() {}};
 env.el('#menu').offsetWidth = 208; env.el('#menu').offsetHeight = 320;
 globalThis.innerWidth = 1920; globalThis.innerHeight = 1080;
 openMenu(button, items, {align: 'side', onPick() {}});
 const menu = env.el('#menu').innerHTML;
 assert.match(menu, /<div class="mh mh-sub" role="presentation">Sort by<\/div>/);
 assert.match(menu, /<button role="menuitemradio" aria-checked="true" tabindex="-1" data-mi="sort:recent">/);
 assert.match(menu, /<div class="mh mh-sub" role="presentation">Show<\/div>/);
 assert.match(menu, /data-mi="show:spotify">[^]*?<span class="mi-ic"><svg class="svc-logo lg muted"/);
 assert.match(menu, /<button role="menuitemcheckbox" aria-checked="false" tabindex="-1" data-mi="group:service">/);
 closeMenu();
 assert.equal(playlistSortIsActive(), false);
 // Choosing a sort marks the control active.
 assert.equal(applyPlaylistMenuChoice('sort:name'), true);
 assert.equal(store.plSort, 'name');
 assert.equal(playlistSortIsActive(), true);
 assert.deepEqual(rowIds(listHtml()).slice(0, 3), ['pl.2016-throwback', 'pl.bedroom-demos', 'pl.car-singalongs']);
 // Choosing a service applies the filter, shows the pill and keeps mixed playlists with that service.
 assert.equal(applyPlaylistMenuChoice('sort:recent'), true);
 assert.equal(applyPlaylistMenuChoice('show:spotify'), true);
 const filtered = listHtml();
 assert.deepEqual(rowIds(filtered), ['pl.late-night-mix', 'pl.car-singalongs', 'pl.night-drive', 'pl.everything-i-love', 'pl.metalcore-essentials', 'pl.shoegaze-haze', 'pl.rainy-bus-rides', 'pl.2016-throwback']);
 const pill = env.el('#plFilterPill').innerHTML;
 assert.match(pill, /class="plfilterpill"/);
 assert.match(pill, /<svg class="svc-logo lg muted"/);
 assert.match(pill, /<span class="plfilter-t">Only Spotify<\/span>/);
 assert.match(pill, /data-act="plClearService"[^>]*aria-label="Show all services instead of only Spotify"/);
 assert.equal(playlistSortIsActive(), true);
 items = playlistMenuItems();
 assert.equal(items.find(i => i.id === 'show:spotify').checked, true);
 assert.match(items.find(i => i.id === 'show:spotify').icon, /class="svc-logo lg muted"/);
 // Back to all clears the pill; back to recent is the default state.
 applyPlaylistMenuChoice('show:all');
 assert.equal(env.el('#plFilterPill').innerHTML, '');
 applyPlaylistMenuChoice('sort:recent');
 assert.equal(playlistSortIsActive(), false);
 // Group by service also turns the sort control active.
 applyPlaylistMenuChoice('group:service');
 assert.equal(store.plGroup, true);
 assert.equal(playlistSortIsActive(), true);
 applyPlaylistMenuChoice('group:service');
 assert.equal(store.plGroup, false);
 assert.equal(applyPlaylistMenuChoice('unknown'), false);
});

test('grouped mode shows one section per service, drops service logos inside service groups and remembers collapsed groups', () => {
 fixture('all');
 applyPlaylistMenuChoice('group:service');
 let html = listHtml();
 assert.deepEqual(groupIds(html), ['Apple Music', 'Spotify', 'SoundCloud', 'Mixed']);
 const counts = [...html.matchAll(/class="plgroup-count">(\d+)</g)].map(m => +m[1]);
 assert.deepEqual(counts, [4, 6, 3, 2]);
 const sections = [...html.matchAll(/<section class="plgroup"[^]*?<\/section>/g)].map(m => m[0]);
 const apple = sections[0], spotify = sections[1], soundcloud = sections[2], mixed = sections[3];
 assert.match(apple, /aria-expanded="true"[^]*?aria-controls="plgroup-apple"/);
 assert.match(apple, /<svg class="svc-logo lg muted"/);
 assert.doesNotMatch(apple, /class="svc-stack/);
 assert.ok(!/plrow"[\s\S]*?svc-logo/.test(apple), 'single service group rows drop the logo');
 assert.equal((apple.match(/class="plrow"/g) || []).length, 4);
 assert.doesNotMatch(apple, /<span class="sr">Apple Music/);
 assert.match(spotify, /<span class="plgroup-name">Spotify<\/span>/);
 assert.match(soundcloud, /<span class="plgroup-name">SoundCloud<\/span>/);
 const mixedHead = /<button class="plgroup-head"[^]*?<\/button>/.exec(mixed)[0];
 assert.match(mixedHead, /class="svc-stack lg"/);
 assert.equal((mixedHead.match(/class="svc-dot"/g) || []).length, 3);
 // Mixed rows keep their own stacks.
 assert.equal((mixed.match(/class="svc-stack sm"/g) || []).length, 2);
 // Collapse Apple through the menu state and persist it; rows disappear and the chevron flips.
 store.plCollapsed = {...store.plCollapsed, apple: true};
 save(); flushSave();
 const stored = JSON.parse(localStorage.getItem(KEY));
 assert.equal(stored.plCollapsed.apple, true);
 html = listHtml();
 const collapsedApple = [...html.matchAll(/<section class="plgroup"[^]*?<\/section>/g)].map(m => m[0])[0];
 assert.match(collapsedApple, /aria-expanded="false"/);
 assert.doesNotMatch(collapsedApple, /class="plrow"/);
 assert.match(collapsedApple, /class="plgroup-count">4</);
 // The grouped-collapsed fixture remembers Apple and Spotify folded, leaving SoundCloud and Mixed open.
 fixture('grouped-collapsed');
 html = listHtml();
 const folded = [...html.matchAll(/<section class="plgroup"[^]*?<\/section>/g)].map(m => m[0]);
 assert.match(folded[0], /aria-expanded="false"/);
 assert.match(folded[1], /aria-expanded="false"/);
 assert.match(folded[2], /aria-expanded="true"/);
 assert.match(folded[3], /aria-expanded="true"/);
 assert.equal((folded[2].match(/class="plrow"/g) || []).length, 3);
 assert.equal((folded[3].match(/class="plrow"/g) || []).length, 2);
});

test('playlist search covers every service, respects the filter and hides empty groups', () => {
 fixture('all');
 PLS.open = true; PLS.filter = 'ro';
 renderPlSearch();
 assert.match(env.el('#plSearchRow').innerHTML, /value="ro"/);
 assert.match(env.el('#plSearchRow').innerHTML, /aria-label="Find a playlist"/);
 let html = listHtml();
 assert.deepEqual(rowIds(html), ['pl.bedroom-demos', 'pl.heavy-rotation', 'pl.underground-finds', 'pl.2016-throwback']);
 // Respect the active Spotify filter: only the Spotify-owned throwback matches.
 store.plService = 'spotify';
 html = listHtml();
 assert.deepEqual(rowIds(html), ['pl.2016-throwback']);
 assert.match(env.el('#plFilterPill').innerHTML, /Only Spotify/);
 // Grouped search hides groups with no match.
 applyPlaylistMenuChoice('show:all');
 applyPlaylistMenuChoice('group:service');
 html = listHtml();
 assert.deepEqual(groupIds(html), ['Apple Music', 'Spotify', 'SoundCloud']);
 assert.ok(!html.includes('>Mixed<'));
 // A search with no matches keeps the empty line.
 PLS.filter = 'zzzz-no-playlist';
 assert.match(listHtml(), /No playlists match\./);
 PLS.open = false; PLS.filter = '';
 renderPlSearch();
});

test('a service that fails to sync keeps its last playlists and shows a retry card in merged and grouped views', () => {
 fixture('spotify-failed');
 assert.deepEqual(failedServices(), ['spotify']);
 assert.deepEqual(connectedServices(), ['apple', 'spotify', 'soundcloud']);
 let html = listHtml();
 assert.equal(rowIds(html).length, 15);
 assert.match(html, /class="plsync" role="status"/);
 assert.match(html, /Spotify didn&#39;t sync/);
 assert.match(html, /Showing your Spotify playlists from the last sync\. Banana retries in a minute\./);
 assert.match(html, /<button class="plsyncbtn primary" data-act="accountRetry" data-service="spotify">Retry<\/button>/);
 assert.match(html, /<button class="plsyncbtn" data-act="accountSignIn" data-service="spotify">Sign in again<\/button>/);
 assert.ok(html.indexOf('class="plsync"') < html.indexOf('class="plrow"'), 'merged sync card sits above the rows');
 // Grouped: the card lives inside the Spotify group, above its rows, and other groups are untouched.
 fixture('spotify-failed-grouped');
 html = listHtml();
 const sections = [...html.matchAll(/<section class="plgroup"[^]*?<\/section>/g)].map(m => m[0]);
 const spotify = sections.find(s => s.includes('aria-label="Spotify"') || s.includes('>Spotify<'));
 assert.ok(spotify.includes('Spotify didn&#39;t sync'));
 assert.ok(spotify.indexOf('Spotify didn&#39;t sync') < spotify.indexOf('pl.car-singalongs'));
 assert.match(spotify, /aria-controls="plgroup-spotify"/);
 assert.ok(!sections.find(s => s.includes('aria-label="Apple Music"')).includes('plsync'));
 // Retry resolves the fixture account and the card disappears.
 assert.equal(applyProviderAction('spotify', 'retry'), true);
 assert.deepEqual(failedServices(), []);
 assert.doesNotMatch(listHtml(), /plsync/);
 // The quiet automatic retry is one minute, and only one timer is armed per failed service.
 fixture('spotify-failed');
 withTimers(timers => {
  listHtml();
  assert.equal(timers.length, 1);
  assert.equal(timers[0][1], 60000);
  assert.equal(SYNC_RETRY_MS, 60000);
  listHtml();
  assert.equal(timers.length, 1, 'rendering again does not arm another retry');
  timers[0][0]();
  assert.deepEqual(failedServices(), []);
 });
});

test('nothing connected shows the Bring your playlists in card that opens Settings at Accounts', () => {
 fixture('nothing');
 assert.deepEqual(connectedServices(), []);
 const html = listHtml();
 assert.match(html, /class="plconnectcard" role="status"/);
 assert.match(html, /<h3>Bring your playlists in<\/h3>/);
 assert.match(html, /Connect Apple Music, Spotify or SoundCloud and your playlists show up here\./);
 assert.match(html, /<button class="plconnectbtn" data-act="plConnect">Connect a service<\/button>/);
 assert.ok(!html.includes('class="plrow"'));
 const main = read('ui/js/main.js');
 assert.match(main, /case 'plConnect': setSettingsTab\('accounts'\); openSettings\(\); break;/);
 // The fixture switch never appears in the shipped sidebar or page chrome.
 assert.doesNotMatch(html, /Demo:|applyProviderFixture|fixture/i);
 assert.doesNotMatch(read('ui/index.html'), /Demo:|data-fixture|fixture-switch|fixture-select/i);
});

test('single-service and mixed playlist pages show the right chips, songs, footer and action', () => {
 fixture('all');
 let html = viewPlaylist('pl.golden-hour');
 assert.match(html, /<div class="chips"><span class="chip">Apple Music<\/span><span class="chip">9 songs<\/span><span class="chip">36 min<\/span><\/div>/);
 assert.match(html, /<div class="albfoot plfoot">From your Apple Music library · synced today<\/div>$/);
 assert.match(html, /data-act="libToggle"[^>]*>[\s\S]*?Add to library<\/button>/);
 assert.doesNotMatch(html, /class="tr-svc"/);
 assert.doesNotMatch(html, /data-act="addSongs"/);

 html = viewPlaylist('pl.everything-i-love');
 assert.match(html, /<div class="chips"><span class="chip">Mixed<\/span><span class="chip">8 songs<\/span><span class="chip">37 min<\/span><\/div>/);
 assert.match(html, /<div class="albfoot plfoot">Made in Banana · songs from Apple Music, Spotify and SoundCloud<\/div>$/);
 assert.match(html, /<button class="btn ghost" data-act="addSongs" data-id="pl\.everything-i-love">[\s\S]*?Add songs<\/button>/);
 assert.doesNotMatch(html, /libToggle|Add to library/);
 assert.equal((html.match(/class="tr-svc"/g) || []).length, 8);
 const rows = [...html.matchAll(/<tr tabindex="0" data-song="([^"]+)"[^]*?<\/tr>/g)];
 assert.equal(rows.length, 8);
 const services = rows.map(m => /class="svc-logo sm"/.exec(m[0]) && true);
 assert.ok(services.every(Boolean), 'every mixed song row has its 12px service mark before the artist');
 assert.doesNotMatch(html, /class="off"|Reconnect /);
 // A Spotify single-service page in the same fixture uses Spotify in its chip and footer.
 html = viewPlaylist('pl.car-singalongs');
 assert.match(html, /<div class="chips"><span class="chip">Spotify<\/span><span class="chip">22 songs<\/span>/);
 assert.match(html, /From your Spotify library · synced today/);
});

test('service liked songs feed Banana\'s Liked songs page and are not playlists', () => {
 fixture('all');
 const liked = providerLikedIds();
 assert.deepEqual(liked, ['fx.a.ivy', 'fx.a.lovers-rock', 'fx.a.heaven', 'fx.p.two-slow-dancers', 'fx.p.15-step', 'fx.s.elite', 'fx.s.futura-free']);
 const html = viewLiked();
 for (const title of ['Ivy', 'Lovers Rock', 'Heaven or Las Vegas', 'Two Slow Dancers', '15 Step', 'Elite', 'Futura Free']) assert.ok(html.includes(title), title);
 assert.ok(![...Lib.playlists.values()].some(p => /liked/i.test(p.title)));
});

test('Settings Accounts shows each service state and saves playlist controls as you go', () => {
 assert.ok(SECTIONS.some(([id, label]) => id === 'accounts' && label === 'Accounts'));
 assert.equal(DEFAULT_SETTINGS.showService, true);
 assert.equal(DEFAULT_SETTINGS.syncPlaylists, 'launch');
 fixture('all');
 let html = section('accounts');
 assert.match(html, /<section class="sgroup" aria-label="Music services"><h3>Music services<\/h3>/);
 assert.match(html, /<div class="lt">Apple Music<\/div><div class="ld">Connected as nate · 4 playlists<\/div><\/div><button class="btn ghost acctbtn" data-act="accountDisconnect" data-service="apple">Disconnect<\/button>/);
 assert.match(html, /<div class="lt">Spotify<\/div><div class="ld">Connected as nate · 6 playlists<\/div><\/div><button class="btn ghost acctbtn" data-act="accountDisconnect" data-service="spotify">Disconnect<\/button>/);
 assert.match(html, /<div class="lt">SoundCloud<\/div><div class="ld">Connected as insxnsive · 3 playlists<\/div><\/div><button class="btn ghost acctbtn" data-act="accountDisconnect" data-service="soundcloud">Disconnect<\/button>/);
 assert.equal((html.match(/data-act="accountDisconnect"/g) || []).length, 3);
 assert.match(html, /<section class="sgroup" aria-label="Playlists"><h3>Playlists<\/h3>/);
 assert.match(html, /id="lbl-syncPlaylists">Sync playlists<\/div><div class="ld" id="dsc-syncPlaylists">Edits you make in Banana go back to the service they came from\.<\/div>/);
 for (const label of ['On launch', 'Every hour', 'Only when I ask']) assert.ok(html.includes('>' + label + '</button>'), label);
 assert.match(html, /data-set="syncPlaylists" data-val="launch" aria-checked="true"/);
 assert.match(html, /id="lbl-showService">Show which service each playlist is from<\/div><div class="ld" id="dsc-showService">Only appears when two or more services are connected\.<\/div>/);
 assert.match(html, /class="switch" role="switch" data-set="showService" aria-checked="true"/);
 // Failed sync and disconnected rows use the other two states.
 fixture('spotify-failed');
 html = section('accounts');
 assert.match(html, /<div class="lt">Spotify<\/div><div class="ld">Couldn&#39;t sync\. Sign in again to bring your playlists back\.<\/div><\/div><button class="btn ghost acctbtn" data-act="accountSignIn" data-service="spotify">Sign in again<\/button>/);
 assert.match(html, /data-act="accountDisconnect" data-service="apple">Disconnect/);
 assert.match(html, /data-act="accountDisconnect" data-service="soundcloud">Disconnect/);
 fixture('nothing');
 html = section('accounts');
 assert.equal((html.match(/Not connected/g) || []).length, 3);
 assert.equal((html.match(/data-act="accountConnect"/g) || []).length, 3);
 for (const id of ['apple', 'spotify', 'soundcloud']) assert.match(html, new RegExp('data-act="accountConnect" data-service="' + id + '">Connect'));
 // Changes save at once and the controls reflect them.
 fixture('all');
 setSetting('syncPlaylists', 'hourly');
 setSetting('showService', false);
 const stored = JSON.parse(localStorage.getItem(KEY));
 assert.equal(stored.settings.syncPlaylists, 'hourly');
 assert.equal(stored.settings.showService, false);
 html = section('accounts');
 assert.match(html, /data-set="syncPlaylists" data-val="hourly" aria-checked="true"/);
 assert.match(html, /data-set="syncPlaylists" data-val="launch" aria-checked="false"/);
 assert.match(html, /data-set="showService" aria-checked="false"/);
 // Turning off "Show which service" removes row marks and service text, keeping the playlists.
 const hidden = listHtml();
 assert.ok(rowIds(hidden).length === 15);
 assert.doesNotMatch(hidden, /svc-logo|svc-stack|<span class="sr">/);
 // Disconnect and reconnect move a fixture account between states.
 assert.equal(applyProviderAction('apple', 'disconnect'), true);
 assert.match(section('accounts'), /data-act="accountConnect" data-service="apple">Connect/);
 assert.equal(applyProviderAction('apple', 'connect'), true);
 assert.match(section('accounts'), /Connected as nate · 4 playlists/);
 store.plService = 'all'; store.plGroup = false; store.plCollapsed = {}; store.plSort = 'recent';
});

test('provider account messages clean host input and keep future adapters feedable', () => {
 assert.equal(cleanProviderAccounts(null), null);
 assert.equal(cleanProviderAccounts({services: 'no'}), null);
 assert.equal(cleanProviderAccounts([{id: 'bogus', status: 'connected'}]), null);
 const cleaned = cleanProviderAccounts({services: [
  {id: 'apple', status: 'connected', account: 'nate', extra: '<img>'},
  {id: 'spotify', state: 'syncFailed'},
  {id: 'bogus', state: 'connected'},
  {id: 'soundcloud', state: 'somethingElse'}
 ]});
 assert.deepEqual(Object.keys(cleaned).sort(), ['apple', 'soundcloud', 'spotify']);
 assert.equal(cleaned.apple.status, 'connected');
 assert.equal(cleaned.apple.account, 'nate');
 assert.deepEqual(cleaned.apple.likedIds, []);
 assert.equal(cleaned.spotify.status, 'syncFailed');
 assert.equal(cleaned.soundcloud.status, 'disconnected');
 resetProviderState();
 assert.equal(applyProviderAccounts({services: [{id: 'apple', status: 'connected', account: 'nate'}, {id: 'spotify', status: 'connected', account: 'alex'}]}), true);
 assert.deepEqual(connectedServices(), ['apple', 'spotify']);
 assert.equal(P.fixture, null);
 // With two accounts and legacy playlists, the page enters multi-service layout even without fixtures.
 loadLibrary(DEMO);
 assert.equal(multiService(), true);
 assert.equal(servicePlaylistCount('apple'), 0);
 resetProviderState();
 loadLibrary(DEMO);
});

test('the multi-service UI files keep the page rules: no inline styles, no direct bridge, no extra assets', () => {
 for (const file of ['ui/js/logic/playlists.js', 'ui/js/fixtures.js', 'ui/js/providers.js', 'ui/js/views/sidebar.js', 'ui/js/views/playlist.js', 'ui/js/views/settings.js']) {
  const src = read(file);
  assert.doesNotMatch(src, /window\s*\.\s*banana|\bstyle\s*=|\son[a-z]+\s*=\s*["']|\beval\s*\(|new Function/i, file);
 }
 const html = read('ui/index.html');
 for (const mod of ['fixtures', 'providers', 'logic/playlists']) assert.match(html, new RegExp('<link rel="modulepreload" href="/js/' + mod + '\\.js">'));
 // Reduced motion is already handled globally in motion.css; the new UI adds no unguarded animation.
 assert.match(read('ui/styles/motion.css'), /\.reduce-motion \*,\.reduce-motion \*::before,\.reduce-motion \*::after\{animation:none!important;transition:none!important\}/);
 // Responsive layout hooks for the existing desktop widths remain in place.
 assert.match(read('ui/styles/responsive.css'), /@media \(max-width:1180px\)/);
 assert.match(read('ui/styles/responsive.css'), /@container main \(max-width:760px\)/);
});
