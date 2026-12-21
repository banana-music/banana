// Multi-service playlists: the provider-aware model, merged and grouped sidebar, menu, filter pill,
// search, sync failure and empty states, playlist pages, and Settings Accounts.
import { componentStyles } from './componentStyles.mjs';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { installEnv } from './env.mjs';

const env = installEnv();
const { P, PROVIDER_ACCOUNTS_LIMITS, SYNC_RETRY_MS, applyProviderAccounts, applyProviderAction, applyProviderFixture, beginProviderAction, cleanProviderAccounts, connectedServices, failedServices, multiService, pauseSyncRetries, playlistRows, providerActionsAvailable, providerLikedIds, resetProviderState, resumeSyncRetries, scheduleSyncRetries, servicePlaylistCount } = await import('../../ui/js/providers.js');
const { Lib, store, save, flushSave, KEY, DEFAULT_SETTINGS, loadLibrary, metaOf } = await import('../../ui/js/state.js');
const model = await import('../../ui/js/logic/playlists.js');
const { cleanIdentity, cleanLibrary, identKey } = await import('../../ui/js/logic/clean.js');
const { DEMO } = await import('../../ui/js/demo.js');
const { A, onBridge } = await import('../../ui/js/host.js');
const { setRoute } = await import('../../ui/js/router.js');
const { viewPlaylist } = await import('../../ui/js/views/playlist.js');
const { viewLiked } = await import('../../ui/js/views/library.js');
const { renderView } = await import('../../ui/js/views/index.js');
const sidebar = await import('../../ui/js/views/sidebar.js');
const { renderPlaylists, renderPlSearch, playlistMenuItems, applyPlaylistMenuChoice, playlistSortIsActive, PLS, effectiveServiceFilter } = sidebar;
const { sectionHtml, setSetting, SECTIONS, sectionHtml: section, setSettingsTab, renderSettings, refreshSettings } = await import('../../ui/js/views/settings.js');
const { ctxs } = await import('../../ui/js/views/shared.js');
const { serviceIcon, serviceStack, SERVICE_PATHS } = await import('../../ui/js/ui/icons.js');
const { openMenu, closeMenu } = await import('../../ui/js/ui/menu.js');

const DOT = String.fromCharCode(0xb7);
const read = rel => readFileSync(new URL('../../' + rel, import.meta.url), 'utf8');
const fixture = name => { PLS.open = false; PLS.filter = ''; store.plSort = 'custom'; store.plOrder = []; return applyProviderFixture(name); };
const listHtml = () => { renderPlaylists(); return env.el('#pllist').innerHTML; };
// Rows and groups a search folds away stay in the list with class gone (they fold, see sidebar-motion.css), so these helpers
// list what shows; allRowIds lists everything in the list.
const allRowIds = html => [...html.matchAll(/class="plrow[^"]*"[^>]*data-id="([^"]+)"/g)].map(m => m[1]);
const unfolded = html => html.replace(/<div class="plr (?:plg )?gone"[^]*?<\/(?:section|button)><\/div><\/div>/g, '');
const rowIds = html => allRowIds(unfolded(html));
const groupIds = html => [...unfolded(html).matchAll(/class="plgroup"[^>]*aria-label="([^"]+)"/g)].map(m => m[1]);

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
 assert.equal(model.MIDDLE_DOT, DOT);
 assert.equal(DOT.codePointAt(0), 0xb7);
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
 assert.equal(model.playlistFooter(mixed, lookup), 'Made in Banana ' + DOT + ' songs from Apple Music, Spotify and SoundCloud');
 assert.ok([...model.playlistFooter(mixed, lookup)].every(ch => ch.codePointAt(0) <= 0x7f || ch === DOT), 'only the real middle dot is non-ASCII');
 // A streaming playlist can only ever carry that service, even if a stray field says otherwise.
 const spotify = {id: 'pl.sp', title: 'Road', source: 'spotify', services: ['apple', 'soundcloud'], songIds: ['s.apple']};
 assert.deepEqual(model.playlistServices(spotify, lookup), ['spotify']);
 assert.equal(model.isMixedPlaylist(spotify, lookup), false);
 assert.equal(model.playlistTag(spotify, lookup), 'Spotify');
 assert.equal(model.playlistFooter(spotify, lookup), 'From your Spotify library', 'no sync evidence means no synced today claim');
 assert.equal(model.playlistFooter({...spotify, syncedAt: new Date().toISOString()}, lookup), 'From your Spotify library ' + DOT + ' synced today');
 assert.equal(model.playlistFooter({...spotify, syncedAt: '2020-01-02T12:00:00Z'}, lookup), 'From your Spotify library ' + DOT + ' synced 2 January 2020');
 // Banana-owned playlists derive services from their songs, never from a declared array, and never
 // pretend to be a synced library playlist.
 const singleBanana = {id: 'pl.b', title: 'Mine', source: 'banana', services: ['soundcloud', 'apple'], songIds: ['s.spot']};
 assert.deepEqual(model.playlistServices(singleBanana, lookup), ['spotify']);
 assert.equal(model.isMixedPlaylist(singleBanana, lookup), false);
 assert.equal(model.playlistFooter(singleBanana, lookup), 'Made in Banana ' + DOT + ' songs from Spotify');
 const emptyBanana = {id: 'pl.e', title: 'Empty', source: 'banana', services: ['spotify', 'soundcloud'], songIds: []};
 assert.deepEqual(model.playlistServices(emptyBanana, lookup), []);
 assert.equal(model.isMixedPlaylist(emptyBanana, lookup), false);
 assert.equal(model.playlistTag(emptyBanana, lookup), null);
 assert.equal(model.playlistFooter(emptyBanana, lookup), null);
 assert.deepEqual(model.groupPlaylists([emptyBanana, singleBanana, spotify], {connected: ['apple', 'spotify', 'soundcloud'], lookup}).map(g => [g.id, g.playlists.map(p => p.id)]), [['spotify', ['pl.b', 'pl.sp']], ['banana', ['pl.e']]]);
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

test('host library cleaning preserves provider-qualified ids without Apple and Spotify collisions', () => {
 const now = new Date().toISOString();
 const raw = {
  albums: [{id: 'al.one', title: 'Album', songIds: ['same', 'spotify:same', 'sp-only']}],
  songs: [
   {id: 'same', title: 'Apple Same', identity: {catalog: 'same'}, service: 'apple', serviceId: 'apple-same'},
   {id: 'same', title: 'Spotify Same', identity: {spotify: 'sp-same'}, service: 'spotify', serviceId: 'sp-same'},
   {id: 'fx.two', title: 'Two', identity: {catalog: 'fx.two'}, service: 'bogus', serviceId: 'bad id'},
   {id: 'fx.three', title: 'Three', identity: {catalog: 'fx.three'}, service: 'apple', serviceId: 'a3'},
   {id: 'sp-only', title: 'Spotify Only', identity: {spotify: 'sp-only-id'}},
   {id: 'sc-only', title: 'Cloud Only', identity: {soundcloud: 'sc-only-id'}},
   {id: 'conflict', title: 'Mismatch', identity: {spotify: 'sp-conflict'}, service: 'apple'},
   {id: 'spotify:bad', title: 'Wrong prefix', identity: {catalog: 'wrong'}, service: 'apple'}
  ],
  playlists: [
   {id: 'pl.same', title: 'Apple list', source: 'apple', songIds: ['same', 'fx.three'], services: ['spotify'], syncedAt: now},
   {id: 'pl.same', title: 'Spotify list', source: 'spotify', songIds: ['same', 'sp-only'], syncedAt: now},
   {id: 'pl.mix', title: 'Mix', source: 'banana', services: ['soundcloud', 'apple'], songIds: ['same', 'sp-only', 'sc-only']},
   {id: 'bad:id', title: 'Bad base', source: 'spotify', songIds: ['same']}
  ]
 };
 assert.deepEqual(cleanIdentity({spotify: 'sp-1'}), {spotify: 'sp-1'});
 assert.deepEqual(cleanIdentity({soundcloud: 'sc-1'}), {soundcloud: 'sc-1'});
 assert.deepEqual(cleanIdentity({soundCloud: 'sc-2'}), {soundcloud: 'sc-2'});
 assert.equal(cleanIdentity({spotify: 'bad id'}), null);
 assert.equal(cleanIdentity({soundcloud: ''}), null);
 assert.equal(identKey({spotify: 'sp-1'}), 'sp:sp-1');
 assert.equal(identKey({soundcloud: 'sc-1'}), 'sc:sc-1');
 const lib = cleanLibrary(raw);
 assert.deepEqual(lib.songs.map(s => s.id).sort(), ['fx.three', 'fx.two', 'same', 'soundcloud:sc-only', 'spotify:same', 'spotify:sp-only']);
 const appleSame = lib.songs.find(s => s.id === 'same'), spotifySame = lib.songs.find(s => s.id === 'spotify:same');
 assert.equal(appleSame.title, 'Apple Same');
 assert.deepEqual(appleSame.identity, {catalog: 'same'});
 assert.equal(spotifySame.title, 'Spotify Same');
 assert.deepEqual(spotifySame.identity, {spotify: 'sp-same'});
 assert.equal(spotifySame.service, 'spotify');
 assert.equal(spotifySame.serviceId, 'sp-same');
 const only = lib.songs.find(s => s.id === 'spotify:sp-only');
 assert.equal(only.service, 'spotify');
 assert.equal(only.serviceId, 'sp-only-id');
 const cloud = lib.songs.find(s => s.id === 'soundcloud:sc-only');
 assert.equal(cloud.service, 'soundcloud');
 assert.equal(cloud.serviceId, 'sc-only-id');
 const two = lib.songs.find(s => s.id === 'fx.two');
 assert.equal(two.service, undefined);
 assert.equal(two.serviceId, undefined);
 assert.equal(lib.songs.find(s => s.title === 'Mismatch'), undefined);
 assert.equal(lib.songs.find(s => s.title === 'Wrong prefix'), undefined);
 assert.deepEqual(lib.albums[0].songIds, ['same', 'spotify:same', 'spotify:sp-only']);
 const appleList = lib.playlists.find(p => p.id === 'pl.same');
 assert.equal(appleList.title, 'Apple list');
 assert.equal(appleList.source, 'apple');
 assert.deepEqual(appleList.songIds, ['same', 'fx.three']);
 assert.deepEqual(appleList.services, ['apple'], 'declared services are ignored in favour of the songs');
 assert.equal(appleList.syncedAt, now);
 const spotifyList = lib.playlists.find(p => p.id === 'spotify:pl.same');
 assert.equal(spotifyList.title, 'Spotify list');
 assert.equal(spotifyList.source, 'spotify');
 assert.deepEqual(spotifyList.songIds, ['spotify:same', 'spotify:sp-only']);
 assert.deepEqual(spotifyList.services, ['spotify']);
 const mix = lib.playlists.find(p => p.id === 'pl.mix');
 assert.equal(mix.source, 'banana');
 assert.deepEqual(mix.songIds, ['same', 'spotify:sp-only', 'soundcloud:sc-only']);
 assert.deepEqual(mix.services, ['apple', 'spotify', 'soundcloud']);
 assert.equal(lib.playlists.find(p => p.id === 'bad:id'), undefined);
 assert.equal(lib.playlists.find(p => p.id === 'spotify:bad:id'), undefined);
});

test('provider playback identity uses the service id and qualified ids keep routes, likes and recents apart', () => {
 const now = new Date().toISOString();
 const lib = cleanLibrary({
  songs: [
   {id: 'same', title: 'Apple Same', identity: {catalog: 'same'}, service: 'apple'},
   {id: 'same', title: 'Spotify Same', identity: {spotify: 'sp-same'}, service: 'spotify', serviceId: 'sp-same'}
  ],
  playlists: [
   {id: 'pl.same', title: 'Apple list', source: 'apple', songIds: ['same']},
   {id: 'pl.same', title: 'Spotify list', source: 'spotify', songIds: ['same'], syncedAt: now}
  ]
 });
 loadLibrary(lib);
 assert.ok(Lib.playlists.has('pl.same') && Lib.playlists.has('spotify:pl.same'));
 assert.equal(Lib.playlists.get('pl.same').title, 'Apple list');
 assert.equal(Lib.playlists.get('spotify:pl.same').title, 'Spotify list');
 assert.equal(metaOf('same').identity.catalog, 'same');
 assert.equal(metaOf('spotify:same').identity.spotify, 'sp-same', 'playback uses serviceId instead of the old identity key');
 store.recent = ['same', 'spotify:same'];
 store.likes = new Set(['same', 'spotify:same']);
 assert.equal(store.recent.length, 2);
 assert.ok(store.likes.has('same') && store.likes.has('spotify:same'));
 // Host commands carry the qualified collection id and the provider identity with its service id.
 env.take();
 A.playList(['spotify:same'], 0, {kind: 'playlist', id: 'spotify:pl.same', title: 'Spotify list'});
 assert.deepEqual(env.take(), [['startCollection', {source: {kind: 'playlist', id: 'spotify:pl.same', title: 'Spotify list'}, startAt: 0}]]);
 env.take();
 A.playSong('spotify:same');
 const command = env.take();
 assert.equal(command[0][0], 'playNow');
 assert.deepEqual(command[0][1].track.identity, {spotify: 'sp-same'});
 resetProviderState(); fixture('all');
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
 assert.equal((html.match(/<svg class="svc-logo sm"/g) || []).length, 5, 'each provider row keeps the tiny grey logo with one service');
 assert.doesNotMatch(html, /svc-stack/);
 assert.match(html, /Golden Hour[\s\S]*?<span class="sr">Apple Music, 9 songs<\/span>/);
 const items = playlistMenuItems();
 assert.deepEqual(items.map(i => i.id || i.heading), ['Sort by', 'sort:custom', 'sort:recent', 'sort:name', 'sort:songs']);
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
 const css = componentStyles;
 assert.match(css, /\.svc-logo\{[^}]*width:12px;height:12px;color:#8E8778/);
 assert.match(css, /\.svc-logo\.lg\{[^}]*width:14px;height:14px;color:#A39C8A/);
 assert.match(css, /\.svc-stack \.svc-dot\{[^}]*width:16px;height:16px;border-radius:50%;background:var\(--side-bg\)/);
 assert.match(css, /\.svc-stack \.svc-dot\+\.svc-dot\{margin-left:-6px\}/);
 assert.match(css, /\.svc-stack \.svc-dot:nth-child\(2\)\{z-index:1\}/);
 assert.match(css, /\.plrow:hover \.svc-stack \.svc-dot\{background:linear-gradient\(var\(--row-hover\),var\(--row-hover\)\),var\(--side-bg\)\}/);
 assert.match(css, /\.plrow\[aria-current="page"\] \.svc-stack \.svc-dot\{background:var\(--nav-on\)\}/);
 // Rows sit 54px apart as in the references: 52px rows with 2px gaps, in the merged list and inside service groups.
 assert.match(css, /\.plrow\{[^}]*height:52px;padding:0 8px;border-radius:10px/);
 // The rows' 2px gaps now sit inside each row wrapper (a margin on the row), so a folded row takes its gap with it.
 assert.match(css, /\.pllist\{[^}]*gap:0/);
 assert.match(read('ui/styles/sidebar-motion.css'), /\.plr-in\{min-height:0;overflow:hidden\}[^]*\.plr-in>\.plrow\{width:100%;margin-bottom:2px\}/);
 assert.match(css, /\.svc-stack\.lg \.svc-dot \.svc-logo\{width:14px;height:14px;color:#A39C8A\}/);
 // The playlist list scrolls inside the fixed sidebar with a visible 4px cue so lower rows and a
 // short-window sync card stay reachable above the player.
 assert.match(css, /\.pllist\{[^}]*overflow-y:auto[^}]*scrollbar-gutter:stable/);
 assert.match(css, /\.pllist\{[^}]*margin-right:-4px/);
 assert.match(css, /\.pllist\{[^}]*padding-bottom:6px/);
 assert.match(css, /\.pllist::-webkit-scrollbar\{width:4px\}/);
 assert.match(css, /\.pllist::-webkit-scrollbar-thumb\{background:var\(--b3\);border-radius:4px\}/);
 assert.match(css, /@supports not selector\(::-webkit-scrollbar\)\{\.pllist\{scrollbar-width:thin;scrollbar-color:var\(--b3\) transparent\}\}/);
 // A cut list fades at the edge it goes on past; the 4px scrollbar column stays solid.
 assert.match(css, /\.pllist\.more-up,\.pllist\.more-dn\{[^}]*mask-image:linear-gradient\(transparent,#000 var\(--fu\),#000 calc\(100% - var\(--fd\)\),transparent\),linear-gradient\(#000,#000\);mask-size:calc\(100% - 4px\) 100%,4px 100%/);
 // Group headers as in reference 27: 44px apart collapsed (2px list gap + 8 + 34), 19px from centre to the first row.
 assert.match(css, /\.plgroup\{[^}]*padding-top:8px\}/);
 assert.match(css, /\.plgroup-head\{[^}]*gap:12px;width:100%;height:34px;padding:0 8px 0 14px/);
 assert.match(css, /\.plgroup-head\[aria-expanded="true"\]\{margin-bottom:2px\}/);
 // Short windows compact the fixed sidebar chrome so the card and rows keep their scroll area above the player.
 const responsive = read('ui/styles/responsive.css');
 assert.match(responsive, /@media \(max-height:840px\)\{[^]*?\.side\{padding-top:12px;padding-bottom:12px\}[^]*?\.pllist\{margin-top:4px\}/);
 // At <=760px of main width the hero stacks copy above art and its actions wrap before the cover.
 assert.match(responsive, /@container main \(max-width:760px\)\{[^]*?\.hero\{grid-template-columns:minmax\(0,1fr\);height:auto\}/);
 assert.match(responsive, /\.hero \.acts\{flex-wrap:wrap\}/);
 assert.match(responsive, /\.hero \.art\{height:auto;aspect-ratio:16\/9\}/);
 // Wider layouts keep their two-column hero.
 assert.match(css, /\.hero\{display:grid;grid-template-columns:minmax\(0,554fr\) minmax\(0,706fr\);height:240px/);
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

test('the playlist list says when it goes on above or below what shows', async () => {
 const {markListEdges} = await import('../../ui/js/views/sidebar.js');
 const list = env.el('#pllist'), real = list.classList, on = new Set();
 list.classList = {toggle: (c, v) => { if (v) on.add(c); else on.delete(c); }};
 const at = (scrollTop, clientHeight, scrollHeight) => { Object.assign(list, {scrollTop, clientHeight, scrollHeight}); markListEdges(); return [...on].sort(); };
 try {
  assert.deepEqual(at(0, 500, 500), [], 'everything shows');
  assert.deepEqual(at(0, 500, 800), ['more-dn']);
  assert.deepEqual(at(100, 500, 800), ['more-dn', 'more-up']);
  assert.deepEqual(at(299.5, 500, 800), ['more-up'], 'the end, at a fractional scroll position');
 } finally { list.classList = real; for (const k of ['clientHeight', 'scrollHeight']) delete list[k]; list.scrollTop = 0; }
});

test('sort, filter and group menu items, active sort state, filter pill and clearing', () => {
 fixture('all');
 let items = playlistMenuItems();
 assert.deepEqual(items.map(i => typeof i === 'string' ? i : i.heading || i.id), ['Sort by', 'sort:custom', 'sort:recent', 'sort:name', 'sort:songs', '-', 'Show', 'show:all', 'show:apple', 'show:spotify', 'show:soundcloud', '-', 'group:service']);
 assert.equal(items.find(i => i.id === 'sort:custom').checked, true, 'Custom order is the default');
 assert.equal(items.find(i => i.id === 'sort:recent').checked, false);
 assert.equal(items.find(i => i.id === 'show:all').checked, true);
 assert.equal(items.find(i => i.id === 'group:service').checkbox, true);
 assert.equal(items.find(i => i.id === 'group:service').checked, false);
 for (const id of ['apple', 'spotify', 'soundcloud']) assert.match(items.find(i => i.id === 'show:' + id).icon, /class="svc-logo lg muted"/);
 // Render the real menu markup once for its roles, headings and icons.
 const button = {getBoundingClientRect: () => ({left: 0, right: 0, top: 0, bottom: 0}), setAttribute() {}, focus() {}};
 env.el('#menu').offsetWidth = 208; env.el('#menu').offsetHeight = 320;
 globalThis.innerWidth = 1920; globalThis.innerHeight = 1080;
 openMenu(button, items, {align: 'side', onPick() {}});
 // Reference 18: flush with the window's left edge, 7px under the button; the width belongs to this menu's own style.
 assert.equal(env.el('#menu').style.left, '0px');
 assert.equal(env.el('#menu').style.top, '7px');
 assert.equal(env.el('#menu').dataset.kind, 'side');
 assert.match(read('ui/styles/playlists.css'), /\.menu\[data-kind="side"\]\{width:223px;max-width:100vw;border-left:0;background:var\(--s5\)\}/);
 const menu = env.el('#menu').innerHTML;
 assert.match(menu, /<div role="group" aria-labelledby="menu-g-sort"><div class="mh mh-sub" id="menu-g-sort">Sort by<\/div>/);
 assert.match(menu, /<button role="menuitemradio" aria-checked="true" tabindex="-1" data-mi="sort:custom">/);
 assert.match(menu, /<\/div><div class="sep" role="separator"><\/div><div role="group" aria-labelledby="menu-g-show"><div class="mh mh-sub" id="menu-g-show">Show<\/div>/);
 assert.match(menu, /data-mi="show:spotify">[^]*?<span class="mi-ic"><svg class="svc-logo lg muted"/);
 assert.match(menu, /<button role="menuitemcheckbox" aria-checked="false" tabindex="-1" data-mi="group:service">/);
 assert.equal((menu.match(/role="group"/g) || []).length, 2, 'Sort and Show are named radio groups');
 closeMenu();
 // Every other menu keeps its 8px distance from the window edge and its own width.
 openMenu(button, [{id: 'next', label: 'Play next'}], {onPick() {}});
 assert.equal(env.el('#menu').style.left, '8px');
 assert.equal('kind' in env.el('#menu').dataset, false);
 closeMenu();
 // In a 720x560 window, a tall side menu stays on the roomier side of its button and caps its height so it never covers the opener.
 globalThis.innerWidth = 720; globalThis.innerHeight = 560;
 env.el('#menu').offsetWidth = 223; env.el('#menu').offsetHeight = 380;
 const midBtn = {getBoundingClientRect: () => ({left: 162, right: 188, top: 180, bottom: 208}), setAttribute() {}, focus() {}};
 openMenu(midBtn, items, {align: 'side', onPick() {}});
 assert.equal(env.el('#menu').style.top, '215px', 'opens below the button when below has more room');
 assert.equal(env.el('#menu').style.maxHeight, '337px', 'caps height to the remaining viewport space');
 assert.equal(env.el('#menu').style.transformOrigin, '175px 0px');
 closeMenu();
 const lowBtn = {getBoundingClientRect: () => ({left: 162, right: 188, top: 440, bottom: 468}), setAttribute() {}, focus() {}};
 openMenu(lowBtn, items, {align: 'side', onPick() {}});
 assert.equal(env.el('#menu').style.top, '54px', 'flips above the button when above has more room');
 assert.equal(env.el('#menu').style.maxHeight, '', 'no height cap needed when it fits above');
 assert.equal(env.el('#menu').style.transformOrigin, '175px 100%');
 closeMenu();
 // Clear the side menu's closing state so later keydown tests see a closed menu immediately.
 env.el('#menu').hidden = true;
 delete env.el('#menu').dataset.kind;
 globalThis.innerWidth = 1920; globalThis.innerHeight = 1080;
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
 // Back to all clears the pill; back to Custom order is the default state (Recently played is a choice).
 applyPlaylistMenuChoice('show:all');
 assert.equal(env.el('#plFilterPill').innerHTML, '');
 applyPlaylistMenuChoice('sort:recent');
 assert.equal(playlistSortIsActive(), true);
 applyPlaylistMenuChoice('sort:custom');
 assert.equal(playlistSortIsActive(), false);
 // Group by service also turns the sort control active.
 applyPlaylistMenuChoice('group:service');
 assert.equal(store.plGroup, true);
 assert.equal(playlistSortIsActive(), true);
 applyPlaylistMenuChoice('group:service');
 assert.equal(store.plGroup, false);
 assert.equal(applyPlaylistMenuChoice('unknown'), false);
 // Stored choices are checked against explicit allowlists before they reach the store.
 assert.equal(applyPlaylistMenuChoice('sort:bogus'), false);
 assert.equal(store.plSort, 'custom');
 assert.equal(applyPlaylistMenuChoice('sort:name '), false);
 assert.equal(applyPlaylistMenuChoice('show:bogus'), false);
 assert.equal(applyPlaylistMenuChoice('show:spotify:extra'), false);
 assert.equal(store.plService, 'all');
 applyPlaylistMenuChoice('show:apple');
 assert.equal(store.plService, 'apple');
 assert.equal(applyProviderAction('soundcloud', 'disconnect'), true);
 assert.equal(applyPlaylistMenuChoice('show:soundcloud'), false, 'a disconnected service is not a valid stored filter');
 assert.equal(store.plService, 'apple');
 assert.equal(applyPlaylistMenuChoice('show:spotify'), true);
 assert.equal(store.plService, 'spotify');
 applyPlaylistMenuChoice('show:all');
 store.plService = 'all';
 // Clearing the pill returns focus to the filter control after the list redraws.
 assert.match(read('ui/js/main.js'), /case 'plClearService':[\s\S]*?const back = \$\('#plSortBtn'\); if \(back\) back\.focus\(\);/);
 // No inline listitem role overrides the button's native role.
 assert.doesNotMatch(listHtml(), /role="listitem"/);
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
 assert.match(apple, /<div class="plgroup-rows" id="plgroup-apple" role="group" aria-label="Apple Music" data-mk="r">/);
 assert.match(apple, /<svg class="svc-logo lg muted"/);
 assert.doesNotMatch(apple, /class="svc-stack/);
 assert.equal((apple.slice(apple.indexOf('plgroup-rows')).match(/<svg class="svc-logo sm"/g) || []).length, 4, 'grouped rows keep the provider mark');
 assert.equal((apple.match(/class="plrow"/g) || []).length, 4);
 assert.match(apple, /<span class="sr">Apple Music, /);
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
 assert.doesNotMatch(collapsedApple, /aria-controls=/, 'collapsed header does not point at a node removed from the DOM');
 assert.doesNotMatch(collapsedApple, /id="plgroup-apple"/);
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
 // The field is always in the page (index.html); renderPlSearch only opens it and keeps its text.
 assert.equal(env.el('#plq').value, 'ro');
 assert.match(read('ui/index.html'), /<input class=sf-input id=plq type=search placeholder="Find a playlist" aria-label="Find a playlist"/);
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
 assert.ok(!unfolded(html).includes('>Mixed<'), 'the Mixed group has no match and folds away with its rows');
 assert.match(html, /<div class="plr plg gone" data-mk="g:mixed" inert>/);
 // A search with no matches shows the empty line (the folded rows stay in the list).
 PLS.filter = 'zzzz-no-playlist';
 html = listHtml();
 assert.deepEqual(rowIds(html), []);
 assert.match(html, /<p class="plempty plnomatch show" data-mk="nomatch" role="status">No playlist matches \u201czzzz-no-playlist\u201d\.<\/p>/);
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
 // A failed initial sync with zero cached rows still shows the recovery card in merged and grouped views.
 resetProviderState();
 loadLibrary({artists: [], albums: [], songs: [], playlists: []});
 assert.equal(applyProviderAccounts({services: [{id: 'apple', status: 'connected', account: 'alex'}, {id: 'spotify', status: 'syncFailed', account: 'alex'}]}), true);
 store.plGroup = false;
 let empty = listHtml();
 assert.equal(rowIds(empty).length, 0);
 assert.match(empty, /Spotify didn&#39;t sync/);
 assert.equal(empty.indexOf('class="plsync"') >= 0, true);
 store.plGroup = true;
 empty = listHtml();
 assert.deepEqual(groupIds(empty), ['Spotify']);
 assert.match(empty, /class="plgroup-count">0</);
 assert.match(empty, /Spotify didn&#39;t sync/);
 assert.match(empty, /data-act="accountRetry" data-service="spotify"/);
 store.plGroup = false;
 // The recovery card stays visible while grouped search hides its rows, and while its group is collapsed.
 fixture('spotify-failed-grouped');
 PLS.filter = 'nothing-matches-this';
 let filtered = listHtml();
 assert.deepEqual(groupIds(filtered), ['Spotify']);
 assert.match(filtered, /Spotify didn&#39;t sync/);
 assert.match(filtered, /class="plgroup-count">0</);
 PLS.filter = '';
 store.plCollapsed = {spotify: true};
 const folded = listHtml();
 const spFolded = /<section class="plgroup" aria-label="Spotify"[^]*?<\/section>/.exec(folded)[0];
 assert.match(spFolded, /Spotify didn&#39;t sync/);
 assert.doesNotMatch(spFolded, /class="plrow"/);
 assert.doesNotMatch(spFolded, /aria-controls=/);
 store.plCollapsed = {};
});

test('nothing connected shows only the connect card even with cached playlists and a search', () => {
 fixture('nothing');
 assert.deepEqual(connectedServices(), []);
 const html = listHtml();
 assert.match(html, /class="plconnectcard" role="status"/);
 assert.match(html, /<h3>Bring your playlists in<\/h3>/);
 assert.match(html, /Connect Apple Music, Spotify or SoundCloud and your playlists show up here\./);
 assert.match(html, /<button class="plconnectbtn" data-act="plConnect">Connect a service<\/button>/);
 assert.deepEqual(rowIds(html), []);
 assert.doesNotMatch(html, /Reconnect|svc-stack|svc-logo|plempty/);
 assert.ok(Lib.playlists.has('pl.late-night-mix'), 'cached playlists are kept for reconnection');
 store.plGroup = true;
 PLS.open = true;
 PLS.filter = 'not found';
 assert.equal(listHtml(), html);
 applyProviderAction('spotify', 'connect');
 PLS.open = false;
 PLS.filter = '';
 assert.ok(rowIds(listHtml()).includes('pl.late-night-mix'));
 const main = read('ui/js/main.js');
 assert.match(main, /case 'plConnect': setSettingsTab\('accounts'\); openSettings\(\); break;/);
 // The fixture switch never appears in the shipped sidebar or page chrome.
 assert.doesNotMatch(html, /Demo:|applyProviderFixture|fixture/i);
 assert.doesNotMatch(read('ui/index.html'), /Demo:|data-fixture|fixture-switch|fixture-select/i);
});

test('single-service and mixed playlist pages show the right chips, songs, footer and honest action', () => {
 fixture('all');
 let html = viewPlaylist('pl.golden-hour');
 assert.match(html, /<div class="chips"><span class="chip">Apple Music<\/span><span class="chip">9 songs<\/span><span class="chip">36 min<\/span><\/div>/);
 assert.match(html, /<div class="albfoot plfoot">From your Apple Music library \u00b7 synced today<\/div>$/);
 assert.ok(html.endsWith('<div class="albfoot plfoot">From your Apple Music library ' + DOT + ' synced today</div>'));
 const footerText = /<div class="albfoot plfoot">([^<]+)<\/div>$/.exec(html)[1];
 assert.ok([...footerText].every(ch => ch.codePointAt(0) <= 0x7f || ch === DOT), 'footer uses only the real middle dot');
 assert.match(html, /data-act="libToggle"[^>]*>[\s\S]*?Add to library<\/button>/);
 assert.doesNotMatch(html, /class="tr-svc"/);
 assert.doesNotMatch(html, /data-act="addSongs"/);

 html = viewPlaylist('pl.everything-i-love');
 assert.match(html, /<div class="chips"><span class="chip">Mixed<\/span><span class="chip">8 songs<\/span><span class="chip">37 min<\/span><\/div>/);
 assert.ok(html.endsWith('<div class="albfoot plfoot">Made in Banana ' + DOT + ' songs from Apple Music, Spotify and SoundCloud</div>'));
 assert.match(html, /<p class="plnote">Adding songs to mixed playlists is coming in a later update\.<\/p>/);
 assert.doesNotMatch(html, /data-act="addSongs"|addSongsNote/);
 assert.doesNotMatch(html, /libToggle|Add to library/);
 assert.equal((html.match(/class="tr-svc"/g) || []).length, 8);
 const rows = [...html.matchAll(/<tr tabindex="0" data-song="([^"]+)"[^]*?<\/tr>/g)];
 assert.equal(rows.length, 8);
 const services = rows.map(m => /class="svc-logo sm"/.exec(m[0]) && true);
 assert.ok(services.every(Boolean), 'every mixed song row has its 12px service mark before the artist');
 assert.ok(services.every((_, i) => /class="tr-svc"><svg [^>]*aria-hidden="true">[^]*?<\/svg><span class="sr">(Apple Music|Spotify|SoundCloud)<\/span><\/span>/.test(rows[i][0])), 'mixed row marks carry an accessible service name');
 assert.doesNotMatch(html, /class="off"|Reconnect /);
 // A Spotify single-service page in the same fixture uses Spotify in its chip and footer.
 html = viewPlaylist('pl.car-singalongs');
 assert.match(html, /<div class="chips"><span class="chip">Spotify<\/span><span class="chip">22 songs<\/span>/);
 assert.ok(html.includes('From your Spotify library ' + DOT + ' synced today'));
 // Without real sync evidence, a provider footer does not claim synced today.
 delete Lib.playlists.get('pl.car-singalongs').syncedAt;
 const noEvidence = viewPlaylist('pl.car-singalongs');
 assert.ok(noEvidence.endsWith('<div class="albfoot plfoot">From your Spotify library</div>'));
 assert.ok(!noEvidence.includes('synced today'));
 assert.doesNotMatch(read('ui/js/main.js'), /case 'addSongs'/);
 // A Banana playlist with Spotify-only songs is made in Banana, not a synced Spotify library.
 fixture('all');
 const libPl = Lib.playlists.get('pl.everything-i-love');
 const mixedSongs = libPl.songIds.map(id => Lib.songs.get(id));
 libPl.songIds = mixedSongs.filter(s => s.service === 'spotify').map(s => s.id);
 const bananaOne = viewPlaylist('pl.everything-i-love');
 assert.match(bananaOne, /<span class="chip">Spotify<\/span>/);
 assert.ok(bananaOne.includes('Made in Banana ' + DOT + ' songs from Spotify'));
 assert.ok(!bananaOne.includes('From your Spotify library'));
 assert.ok(!bananaOne.includes('synced today'));
});

test('service liked songs feed Banana\'s Liked songs page and are not playlists', () => {
 fixture('all');
 const liked = providerLikedIds();
 assert.deepEqual(liked, ['fx.a.ivy', 'fx.a.lovers-rock', 'fx.a.heaven', 'fx.p.two-slow-dancers', 'fx.p.15-step', 'fx.s.elite', 'fx.s.futura-free']);
 const html = viewLiked();
 for (const title of ['Ivy', 'Lovers Rock', 'Heaven or Las Vegas', 'Two Slow Dancers', '15 Step', 'Elite', 'Futura Free']) assert.ok(html.includes(title), title);
 assert.ok(![...Lib.playlists.values()].some(p => /liked/i.test(p.title)));
});

test('Settings Accounts shows service states and keeps playlist sync unavailable', () => {
 assert.ok(SECTIONS.some(([id, label]) => id === 'accounts' && label === 'Accounts'));
 assert.equal(Object.prototype.hasOwnProperty.call(DEFAULT_SETTINGS, 'showService'), false, 'provider rows always show their mark, so there is no toggle');
 assert.equal(DEFAULT_SETTINGS.syncPlaylists, 'launch');
 fixture('all');
 setSettingsTab('accounts');
 renderSettings(true);
 assert.match(env.el('#settings').innerHTML, /id="setPanel" role="tabpanel" tabindex="0" aria-labelledby="tab-accounts"/);
 const css = read('ui/styles/settings.css');
 assert.match(css, /\.sbody\{[^}]*overflow-y:auto[^}]*scrollbar-gutter:stable/);
 assert.match(css, /\.sbody::-webkit-scrollbar-thumb\{background:var\(--text2\)/);
 assert.match(css, /\.sbody:focus-visible\{outline:/);
 let html = section('accounts');
 assert.match(html, /<section class="sgroup" aria-label="Music services"><h3>Music services<\/h3>/);
 assert.ok(html.includes('<div class="lt">Apple Music</div><div class="ld">Connected as alex ' + DOT + ' 4 playlists</div></div><button class="btn ghost acctbtn" data-act="accountDisconnect" data-service="apple">Disconnect</button>'));
 assert.ok(html.includes('<div class="lt">Spotify</div><div class="ld">Connected as alex ' + DOT + ' 6 playlists</div></div><button class="btn ghost acctbtn" data-act="accountDisconnect" data-service="spotify">Disconnect</button>'));
 assert.ok(html.includes('<div class="lt">SoundCloud</div><div class="ld">Connected as sam ' + DOT + ' 3 playlists</div></div><button class="btn ghost acctbtn" data-act="accountDisconnect" data-service="soundcloud">Disconnect</button>'));
 assert.equal((html.match(/data-act="accountDisconnect"/g) || []).length, 3);
 assert.match(html, /<section class="sgroup" aria-label="Playlists"><h3>Playlists<\/h3>/);
 assert.match(html, /id="lbl-syncPlaylists">Sync playlists<\/div><div class="ld" id="dsc-syncPlaylists">Coming in a later update\.<\/div>/);
 for (const label of ['On launch', 'Every hour', 'Only when I ask']) assert.ok(html.includes('>' + label + '</button>'), label);
 assert.equal((html.match(/data-set="syncPlaylists"[^>]+aria-checked="false"[^>]+disabled data-locked="true"/g) || []).length, 3);
 assert.doesNotMatch(html, /showService|Show which service each playlist is from/, 'the dead provider-name toggle is gone');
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
 // An unavailable choice cannot change the saved value.
 fixture('all');
 setSetting('syncPlaylists', 'hourly');
 assert.equal(store.settings.syncPlaylists, 'launch');
 // Provider rows always keep their logo mark and accessible service name, whatever was saved earlier.
 const current = listHtml();
 assert.ok(rowIds(current).length === 15);
 assert.match(current, /svc-logo sm/, 'the provider logo stays on provider rows');
 assert.match(current, /svc-stack sm/, 'mixed rows keep their stack');
 // Disconnect and reconnect move a fixture account between states.
 assert.equal(applyProviderAction('apple', 'disconnect'), true);
 assert.match(section('accounts'), /data-act="accountConnect" data-service="apple">Connect/);
 assert.equal(applyProviderAction('apple', 'connect'), true);
 assert.ok(section('accounts').includes('Connected as alex ' + DOT + ' 4 playlists'));
 // Production without a provider host gates unfinished service actions honestly.
 resetProviderState();
 const bridge = globalThis.window.banana;
 bridge.providerAction = undefined;
 const prod = section('accounts');
 delete bridge.providerAction;
 assert.match(prod, /Connecting this service is coming in a later update\./);
 assert.equal((prod.match(/disabled title="Service actions are coming in a later update">Connect<\/button>/g) || []).length, 1);
 assert.equal((prod.match(/disabled title="Not available yet">Connect<\/button>/g) || []).length, 1);
 resetProviderState(); loadLibrary(DEMO);
 store.plService = 'all'; store.plGroup = false; store.plCollapsed = {}; store.plSort = 'custom'; store.plOrder = [];
});

test('SoundCloud account row and sidebar reflect host account status honestly', async () => {
 const {onAccountStatus, resetSoundCloudAccount, linkPanel} = await import('../../ui/js/soundcloud.js');
 resetProviderState();
 resetSoundCloudAccount();
 loadLibrary(DEMO);
 const bridge = globalThis.window.banana;
 const hadSignIn = Object.prototype.hasOwnProperty.call(bridge, 'soundCloudSignIn');
 const hadSignOut = Object.prototype.hasOwnProperty.call(bridge, 'soundCloudSignOut');
 const hadAdd = Object.prototype.hasOwnProperty.call(bridge, 'addSoundCloudLink');
 const prevSignIn = bridge.soundCloudSignIn;
 const prevSignOut = bridge.soundCloudSignOut;
 const prevAdd = bridge.addSoundCloudLink;
 bridge.soundCloudSignIn = () => 1;
 bridge.soundCloudSignOut = () => 2;
 bridge.addSoundCloudLink = () => 3;
 try {
  // With no SoundCloud key on the broker, sign-in says not available yet and paste-a-link stays usable.
  onAccountStatus({state: 'unavailable', available: false, reason: 'notAvailable'});
  const unavail = section('accounts');
  assert.match(unavail, /SoundCloud sign-in is not available yet\./);
  assert.match(unavail, /data-act="accountConnect" data-service="soundcloud" disabled title="Not available yet">Connect<\/button>/);
  assert.doesNotMatch(listHtml(), /Signed in/);
  const paste = linkPanel('https://soundcloud.com/artist/track');
  assert.match(paste, /data-act="scAdd">Add to queue<\/button>/);

  // When the broker is available and disconnected, Connect is enabled.
  onAccountStatus({state: 'disconnected', available: true});
  const ready = section('accounts');
  assert.match(ready, /<div class="lt">SoundCloud<\/div><div class="ld">Not connected<\/div><\/div><button class="btn ghost acctbtn" data-act="accountConnect" data-service="soundcloud">Connect<\/button>/);

  // Signing in disables the button while waiting for the browser callback.
  onAccountStatus({state: 'signingIn', available: true});
  assert.match(section('accounts'), /Finish signing in in your browser\./);

  // Connected shows the username in Settings > Accounts and reflects the connection in the sidebar.
  onAccountStatus({state: 'connected', available: true, account: 'NeonListener'});
  const conn = section('accounts');
  assert.match(conn, /Connected as NeonListener/);
  assert.match(conn, /data-act="accountDisconnect" data-service="soundcloud">Disconnect<\/button>/);
  assert.match(listHtml(), /Signed in as NeonListener\./);
 } finally {
  resetSoundCloudAccount();
  if (hadSignIn) bridge.soundCloudSignIn = prevSignIn; else delete bridge.soundCloudSignIn;
  if (hadSignOut) bridge.soundCloudSignOut = prevSignOut; else delete bridge.soundCloudSignOut;
  if (hadAdd) bridge.addSoundCloudLink = prevAdd; else delete bridge.addSoundCloudLink;
  resetProviderState();
  loadLibrary(DEMO);
 }
});

test('refreshing Settings restores panel or control focus without scrolling or stealing focus', t => {
 const outside = {};
 let panel, control;
 const focusable = (dataset, closest) => ({
  dataset, closest, scrollTop: 0,
  focus(options) { this.focusOptions = options; document.activeElement = this; }
 });
 const dialog = {
  querySelector: selector => selector === '.sbody' ? panel : null,
  set innerHTML(html) {
   assert.match(html, /id="setPanel" role="tabpanel" tabindex="0"/);
   assert.match(html, /data-set="syncPlaylists"/);
   document.activeElement = outside;
   panel = focusable({}, () => panel);
   control = focusable({set: 'syncPlaylists'}, () => panel);
  }
 };
 const querySelector = document.querySelector;
 t.mock.method(document, 'querySelector', selector => {
  if (selector === '#settings') return dialog;
  if (selector === '#setPanel') return panel;
  if (selector === '#settings .sbody [data-set="syncPlaylists"]') return control;
  return querySelector(selector);
 });
 const oldFocus = document.activeElement;
 try {
  setSettingsTab('accounts');
  renderSettings();
  for (const focused of [() => panel, () => control]) {
   const previous = focused();
   previous.focus();
   panel.scrollTop = 37;
   refreshSettings();
   assert.notEqual(focused(), previous);
   assert.equal(document.activeElement, focused());
   assert.deepEqual(focused().focusOptions, {preventScroll: true});
   assert.equal(panel.scrollTop, 37);
  }
  document.activeElement = outside;
  refreshSettings();
  assert.equal(document.activeElement, outside);
 } finally {
  document.activeElement = oldFocus;
 }
});

test('provider account messages clean host input and keep future adapters feedable', () => {
 assert.equal(cleanProviderAccounts(null), null);
 assert.equal(cleanProviderAccounts({services: 'no'}), null);
 assert.equal(cleanProviderAccounts([{id: 'bogus', status: 'connected'}]), null);
 const cleaned = cleanProviderAccounts({services: [
  {id: 'apple', status: 'connected', account: 'alex', extra: '<img>'},
  {id: 'spotify', state: 'syncFailed'},
  {id: 'bogus', state: 'connected'},
  {id: 'soundcloud', state: 'somethingElse'}
 ]});
 assert.deepEqual(Object.keys(cleaned).sort(), ['apple', 'soundcloud', 'spotify']);
 assert.equal(cleaned.apple.status, 'connected');
 assert.equal(cleaned.apple.account, 'alex');
 assert.deepEqual(cleaned.apple.likedIds, []);
 assert.equal(cleaned.spotify.status, 'syncFailed');
 assert.equal(cleaned.soundcloud.status, 'disconnected');
 resetProviderState();
 assert.equal(applyProviderAccounts({services: [{id: 'apple', status: 'connected', account: 'alex'}, {id: 'spotify', status: 'connected', account: 'jordan'}]}), true);
 assert.deepEqual(connectedServices(), ['apple', 'spotify']);
 assert.equal(P.fixture, null);
 // With two accounts and legacy playlists, the page enters multi-service layout even without fixtures.
 loadLibrary(DEMO);
 assert.equal(multiService(), true);
 assert.equal(servicePlaylistCount('apple'), 0);
 resetProviderState();
 loadLibrary(DEMO);
});

test('the bridge bounds providerAccounts and leaves open Liked songs fresh after account changes', () => {
 fixture('all');
 store.likes = new Set();
 PLS.open = false; PLS.filter = '';
 setRoute({name: 'liked'});
 renderView({keepFocus: true});
 assert.ok(env.el('#view').innerHTML.includes('Ivy'));
 assert.ok(env.el('#view').innerHTML.includes('Lovers Rock'));
 // An open Liked songs view refreshes when an account snapshot changes its liked ids.
 const bridge = globalThis.window.banana;
 bridge.providerAction = undefined;
 onBridge({op: 'providerAccounts', payload: {services: [{id: 'apple', status: 'connected', account: 'alex', likedIds: ['fx.a.heaven']}]}});
 delete bridge.providerAction;
 assert.equal(P.active, true);
 assert.equal(P.remoteActions, false, 'no host advertises providerAction in this build');
 assert.deepEqual(providerLikedIds(), ['fx.a.heaven']);
 assert.ok(env.el('#view').innerHTML.includes('Heaven or Las Vegas'));
 assert.ok(!env.el('#view').innerHTML.includes('Lovers Rock'));
 setRoute({name: 'home'});
 resetProviderState();
 const tooMany = Array.from({length: PROVIDER_ACCOUNTS_LIMITS.services + 1}, () => ({id: 'apple', status: 'connected'}));
 onBridge({op: 'providerAccounts', payload: {services: tooMany}});
 assert.equal(P.active, false, 'too many service entries are dropped at the bridge');
 onBridge({op: 'providerAccounts', payload: {services: [{id: 'apple', status: 'connected', account: 'x'.repeat(PROVIDER_ACCOUNTS_LIMITS.accountChars + 1)}]}});
 assert.equal(P.active, false, 'oversize account display names are dropped at the bridge');
 onBridge({op: 'providerAccounts', payload: {services: [{id: 'apple', status: 'connected', likedIds: Array.from({length: PROVIDER_ACCOUNTS_LIMITS.likedIds + 1}, () => 'fx.a.ivy')}]}});
 assert.equal(P.active, false, 'oversize liked id lists are dropped at the bridge');
 onBridge({op: 'providerAccounts', payload: [{id: 'apple', status: 'connected'}]});
 assert.equal(P.active, false, 'the bridge requires the services envelope');
 // A real host snapshot without providerAction disables recovery controls instead of leaving dead buttons.
 resetProviderState();
 PLS.open = false; PLS.filter = ''; store.plService = 'all'; store.plGroup = false; store.plCollapsed = {};
 bridge.providerAction = undefined;
 onBridge({op: 'providerAccounts', payload: {services: [{id: 'apple', status: 'connected', account: 'alex'}, {id: 'spotify', status: 'syncFailed', account: 'alex'}]}});
 delete bridge.providerAction;
 assert.equal(P.remoteActions, false);
 assert.match(listHtml(), /data-act="accountRetry" data-service="spotify" disabled title="Service recovery is not available in this build yet">Retry/);
 resetProviderState();
 onBridge({op: 'providerAccounts', payload: {services: [{id: 'apple', status: 'connected', account: 'alex'}, {id: 'spotify', status: 'connected', account: 'jordan'}]}});
 assert.equal(P.active, true);
 assert.deepEqual(connectedServices(), ['apple', 'spotify']);
 resetProviderState();
 loadLibrary(DEMO);
});

test('quiet retry deadlines survive identical snapshots, manual retry cancels and dedupes, and pause resumes', () => {
 resetProviderState();
 const accounts = {services: [{id: 'apple', status: 'connected', account: 'alex'}, {id: 'spotify', status: 'syncFailed', account: 'alex'}]};
 withTimers(timers => {
  assert.equal(applyProviderAccounts(accounts), true);
  assert.equal(timers.length, 1);
  assert.equal(timers[0][1], SYNC_RETRY_MS);
  const due = P.retryDue.get('spotify');
  assert.ok(due > 0);
  assert.equal(applyProviderAccounts(accounts), true, 'identical snapshot is accepted');
  assert.equal(timers.length, 1, 'identical snapshot does not arm a second timer');
  assert.equal(P.retryDue.get('spotify'), due, 'identical snapshot keeps the original deadline');
  // Manual retry cancels the timer and overlapping retries are deduplicated.
  let hooks = 0;
  P.retryHook = () => { hooks++; };
  assert.equal(beginProviderAction('spotify', 'retry'), true);
  assert.equal(P.retryTimers.has('spotify'), false);
  assert.equal(P.retryDue.has('spotify'), false);
  assert.equal(beginProviderAction('spotify', 'retry'), false, 'a second retry while one is in flight is ignored');
  const manualPending = P.retryInFlight.get('spotify');
  applyProviderAccounts(accounts);
  assert.equal(P.retryInFlight.get('spotify'), manualPending);
  assert.equal(beginProviderAction('spotify', 'retry'), false, 'an identical snapshot keeps the manual retry pending');
  // A new failure arms a fresh timer; pausing clears the handle and resuming uses the remaining deadline.
  resetProviderState();
  applyProviderAccounts(accounts);
  const resumeDue = P.retryDue.get('spotify');
  const countBefore = timers.length;
  pauseSyncRetries();
  assert.equal(P.retryTimers.size, 0);
  assert.equal(P.retryDue.get('spotify'), resumeDue, 'paused deadline is kept for resume');
  resumeSyncRetries();
  assert.equal(P.retryTimers.size, 1);
  assert.equal(timers.length, countBefore + 1);
  assert.ok(timers.at(-1)[1] <= SYNC_RETRY_MS && timers.at(-1)[1] > 0);
  assert.equal(P.retryDue.get('spotify'), resumeDue);
  // The quiet retry uses the hook once and arms the next minute while in flight.
  resetProviderState();
  P.retryHook = () => { hooks++; };
  applyProviderAccounts(accounts);
  const quiet = timers.at(-1);
  const beforeQuiet = timers.length;
  quiet[0]();
  assert.equal(hooks, 1);
  assert.equal(P.retryDue.has('spotify'), true);
  assert.equal(timers.length, beforeQuiet + 1);
  assert.equal(beginProviderAction('spotify', 'retry'), false, 'manual retry is ignored while the quiet retry is in flight');
  assert.equal(hooks, 1);
  const pending = P.retryInFlight.get('spotify');
  applyProviderAccounts({services: accounts.services.slice().reverse()});
  assert.equal(P.retryInFlight.get('spotify'), pending, 'identical snapshots keep the pending retry');
  assert.equal(beginProviderAction('spotify', 'retry'), false);
  applyProviderAccounts([{id: 'spotify', status: 'connected', account: 'alex'}]);
  assert.equal(P.retryInFlight.has('spotify'), false, 'a status change clears the pending retry');
 });
 P.retryHook = null;
 resetProviderState();
 loadLibrary(DEMO);
 // Leaving or hiding the page clears timer handles and resumes from the preserved deadline.
 const main = read('ui/js/main.js');
 assert.match(main, /addEventListener\('pagehide', flushSave\);/);
 assert.match(main, /addEventListener\('pagehide', pauseSyncRetries\);/);
 assert.match(main, /addEventListener\('pageshow', resumeSyncRetries\);/);
 assert.match(main, /if \(document\.visibilityState === 'hidden'\) \{ flushSave\(\); pauseSyncRetries\(\); \} else resumeSyncRetries\(\);/);
});

test('rendered playlist controls play only connected songs at their displayed positions', async () => {
 const listeners = new Map();
 const register = document.addEventListener;
 const query = document.querySelector;
 const globals = {ResizeObserver: globalThis.ResizeObserver, addEventListener: globalThis.addEventListener,
  setInterval: globalThis.setInterval, setTimeout: globalThis.setTimeout, innerWidth: globalThis.innerWidth, innerHeight: globalThis.innerHeight};
 document.addEventListener = (type, fn) => listeners.set(type, [...(listeners.get(type) || []), fn]);
 document.querySelector = selector => selector === '.side' ? null : query(selector);
 Object.assign(globalThis, {ResizeObserver: class { observe() {} }, addEventListener() {},
  setInterval() {}, setTimeout() {}, innerWidth: 1280, innerHeight: 900});
 try { await import('../../ui/js/main.js'); }
 finally {
  document.addEventListener = register;
  document.querySelector = query;
  Object.assign(globalThis, globals);
 }
 const node = (tag, dataset = {}, selectors = {}) => ({
  ...env.el('#mockPlaylistControl'), dataset, disabled: /\sdisabled(?:\s|>)/.test(tag),
  matches: selector => selector === '.tt tbody tr' && tag.startsWith('<tr '),
  closest(selector) { return selectors[selector] || (this.matches(selector) ? this : null); }
 });
 const fire = (type, target, key) => {
  for (const fn of listeners.get(type)) fn({target, key, preventDefault() {}});
  return env.take();
 };
 const control = (page, act) => {
  const tag = page.match(new RegExp('<button[^>]+data-act="' + act + '"[^>]*>'))[0];
  const b = node(tag, {act, id: /data-id="([^"]+)"/.exec(tag)?.[1], kind: /data-kind="([^"]+)"/.exec(tag)?.[1]});
  b.closest = selector => selector === '[data-act]' ? b
   : selector === '[data-ctx]' && /data-ctx="([^"]+)"/.test(tag) ? {dataset: {ctx: /data-ctx="([^"]+)"/.exec(tag)[1]}} : null;
  return b;
 };
 const row = (page, id, occurrence = 0) => {
  const table = {dataset: {ctx: /<table[^>]+data-ctx="([^"]+)"/.exec(page)[1]}};
  const tag = [...page.matchAll(/<tr[^>]+>/g)].filter(([tag]) => tag.includes('data-song="' + id + '"'))[occurrence][0];
  return node(tag, {song: id, i: /data-i="(\d+)"/.exec(tag)[1], unavailable: /data-unavailable="true"/.test(tag) ? 'true' : undefined}, {'[data-ctx]': table});
 };
 const playlistId = 'pl.everything-i-love';
 fixture('all');
 applyProviderAction('soundcloud', 'disconnect');
 const page = viewPlaylist(playlistId);
 const playable = ['fx.a.ivy', 'fx.a.korea', 'fx.a.lovers-rock', 'fx.p.two-slow-dancers', 'fx.a.heaven', 'fx.p.15-step'];
 const heaven = row(page, 'fx.a.heaven');
 assert.equal(+heaven.dataset.i, Lib.playlists.get(playlistId).songIds.indexOf('fx.a.heaven'));
 const picked = node('<button>', {act: 'playRow'}, {tr: heaven, '[data-ctx]': heaven.closest('[data-ctx]')});
 picked.closest = selector => selector === '[data-act]' ? picked : selector === 'tr' ? heaven : heaven.closest(selector);
 const off = row(page, 'fx.s.elite');
 assert.equal(off.dataset.unavailable, 'true');
 env.take();
 for (const [type, target, key] of [['click', picked], ['keydown', heaven, 'Enter'], ['dblclick', heaven]]) {
  const calls = fire(type, target, key);
  assert.deepEqual(calls.map(([op, p]) => [op, p.track?.identity]), [
   ['playNow', metaOf('fx.a.heaven').identity], ['playNext', metaOf('fx.p.15-step').identity]
  ], type);
 }
 assert.deepEqual(fire('keydown', off, 'Enter'), []);
 assert.deepEqual(fire('dblclick', off), []);
 const identities = calls => calls.filter(([op]) => op === 'playNow' || op === 'playNext').map(([, p]) => p.track.identity);
 const expected = playable.map(id => metaOf(id).identity);
 const play = fire('click', control(page, 'playCtx'));
 assert.deepEqual(play.map(([op]) => op), ['playNow', ...Array(5).fill('playNext')]);
 assert.deepEqual(identities(play), [expected[0], ...expected.slice(1).reverse()]);
 const shuffle = fire('click', control(page, 'shuffleCtx'));
 assert.equal(shuffle[0][0], 'setShuffle');
 assert.equal(shuffle[1][0], 'playNow');
 assert.equal(shuffle.length, 7);
 assert.deepEqual(new Set(identities(shuffle).map(identKey)), new Set(expected.map(identKey)));
 const playNext = page => {
  fire('click', control(page, 'more'));
  const menu = env.el('#menu').innerHTML;
  assert.match(menu, /data-mi="next"[^>]*>.*Play next/);
  return fire('click', node('<button>', {mi: 'next'}, {'#menu [data-mi]': {dataset: {mi: 'next'}}}));
 };
 assert.deepEqual(playNext(page).map(([op, p]) => [op, p.track.identity]), expected.slice().reverse().map(identity => ['playNext', identity]));

 applyProviderAction('spotify', 'disconnect');
 const single = viewPlaylist('pl.car-singalongs');
 assert.match(single, /data-act="playCtx"[^>]+disabled>/);
 assert.match(single, /data-act="shuffleCtx"[^>]+disabled>/);
 assert.equal((single.match(/Reconnect Spotify to play/g) || []).length, 22);
 assert.deepEqual(fire('click', control(single, 'playCtx')), []);
 assert.deepEqual(fire('click', control(single, 'shuffleCtx')), []);
 assert.deepEqual(playNext(single), []);

 const playlist = Lib.playlists.get(playlistId);
 playlist.songIds = ['fx.a.heaven', 'fx.a.ivy', 'fx.a.heaven'];
 const duplicate = row(viewPlaylist(playlistId), 'fx.a.heaven', 1);
 assert.deepEqual(fire('keydown', duplicate, 'Enter'), [['startCollection', {
  source: {kind: 'playlist', id: playlistId, title: playlist.title}, startAt: 2
 }]]);
 resetProviderState();
});

test('grouped sidebar keeps a Banana playlist whose only provider is disconnected', () => {
 fixture('all');
 const id = 'pl.cloud-only';
 Lib.playlists.set(id, {id, title: 'Cloud queue', source: 'banana', songIds: ['fx.s.elite']});
 store.plGroup = true;
 assert.equal(applyProviderAction('soundcloud', 'disconnect'), true);
 assert.deepEqual(connectedServices(), ['apple', 'spotify']);
 const html = listHtml();
 assert.match(html, /id="plgroup-banana"[^]*?data-id="pl\.cloud-only"[^]*?Reconnect SoundCloud to play/);
 assert.match(viewPlaylist(id), /data-song="fx\.s\.elite"[^>]+data-unavailable="true"/);
 resetProviderState();
});

test('playlist cleaning respects explicit providers and keeps repeated track positions', () => {
 const lib = cleanLibrary({
  songs: [
   {id: 'same', identity: {catalog: 'a1'}},
   {id: 'same', identity: {spotify: 's1'}},
   {id: 'spotify:same', identity: {spotify: 's2'}},
   {id: 'only', identity: {spotify: 's3'}},
   {id: 'apple:wrong', identity: {spotify: 's4'}},
   {id: 'spotify:wrong', identity: {catalog: 'a2'}},
   {id: 'wrong', service: 'soundcloud', identity: {catalog: 'a3'}},
   {id: 'wrong2', service: 'apple', identity: {local: 'l.' + '0'.repeat(32)}}
  ],
  playlists: [
   {id: 'apple:pl.apple', songIds: ['only', 'same', 'apple:same', 'spotify:same']},
   {id: 'pl.sp', source: 'spotify', songIds: ['same', 'apple:same', 'only']},
   {id: 'pl.cloud', source: 'soundcloud', songIds: ['only', 'spotify:only']},
   {id: 'pl.mix', source: 'banana', songIds: ['soundcloud:only', 'apple:only', 'same', 'spotify:same', 'spotify:same']},
   {id: 'apple:pl.bad', source: 'spotify', songIds: ['only']}
  ]
 });
 assert.deepEqual(lib.songs.map(s => [s.id, s.identity]), [
  ['same', {catalog: 'a1'}], ['spotify:same', {spotify: 's1'}], ['spotify:only', {spotify: 's3'}]
 ]);
 assert.deepEqual(lib.playlists.map(p => [p.id, p.songIds]), [
  ['pl.apple', ['same', 'same']], ['spotify:pl.sp', ['spotify:same', 'spotify:only']],
  ['soundcloud:pl.cloud', []], ['pl.mix', ['same', 'spotify:same', 'spotify:same']]
 ]);
});

test('library cleaning drops timestamps outside the valid date range', () => {
 const lib = cleanLibrary({playlists: [8640000000000000, 8640000000000001, Infinity, NaN]
  .map((syncedAt, i) => ({id: 'pl.ts' + i, syncedAt}))});
 assert.deepEqual(lib.playlists.map(p => p.syncedAt), ['+275760-09-13T00:00:00.000Z', undefined, undefined, undefined]);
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
