import {appleRowOpen, isSavedAppleId} from '../logic/appleLibrary.js';
import {playlistArtHtml} from '../appleHiRes.js';
import {SERVICES, SERVICE_NAMES, filterByService, groupPlaylists, joinWords, playlistServices, playlistSource, rowSrLabel, searchPlaylists, songCountLabel, sortPlaylists, visibleRowServices} from '../logic/playlists.js';
import {SIDEBAR, connectedServices, failedServices, isServiceConnected, liveAppleRows, multiService, providerActionsAvailable, providerActive, providerShowService, savedAppleRows, scheduleSyncRetries} from '../providers.js';
import {route} from '../router.js';
import {syncSling} from '../slingshot.js';
import {Lib, save, store} from '../state.js';
import {artHtml, markArtBroken} from '../ui/art.js';
import {$, $$, esc} from '../ui/dom.js';
import {icon, navIcon, serviceIcon, serviceStack} from '../ui/icons.js';
import {artFailed} from './index.js';

export function renderDemoNote() { const d = $('#demo'); d.hidden = !(Lib.data && Lib.data.demo === true); d.innerHTML = d.hidden ? '' : icon('info') + '<span>Silent demo, fictional songs</span>'; }
/* ---------- Rendering: sidebar ---------- */
let lastNavRoute = null;
export function renderNav() {
 const items = [['home', 'Home', 'home'], ['library', 'Library', 'library'], ['liked', 'Liked songs', 'heart']];
 // Leaving Library is the one state change that plays the supplied bookshelf animation: books tip off and
 // return once. Rendering the same page again (a late cover, a list refresh) never replays it.
 const leavingLibrary = lastNavRoute === 'library' && route.name !== 'library';
 lastNavRoute = route.name;
 $('#nav').innerHTML = items.map(([r, label, ic]) => {
  const on = route.name === r;
  return '<button class="navitem" data-act="go" data-route="' + r + '"' + (on ? ' aria-current="page"' : '') + '>' + navIcon(ic, on, leavingLibrary && r === 'library') + '<span>' + label + '</span></button>';
 }).join('');
 syncSling();
}
export const PLS = {filter: '', open: false};
export function sortedPlaylists() {
 return sortPlaylists([...Lib.playlists.values()], store.plSort, store.plPlayed);
}
/* The sidebar list: the library's playlists plus, while a real Apple Music account is connected, one row per playlist of
   that account's library. Apple rows are views of the live account only: they are never written to Lib.playlists, save()
   or localStorage, and their Recently played order lives in memory with the account (appleBrowse.js). */
function sidebarPlaylists() {
 const apple = liveAppleRows().concat(savedAppleRows());
 if (!apple.length) return sortPlaylists([...Lib.playlists.values()], store.plSort, store.plPlayed);
 const played = {...store.plPlayed};
 for (const r of apple) if (r.played) played[r.id] = r.played;
 return sortPlaylists([...Lib.playlists.values(), ...apple], store.plSort, played);
}
/* Apple's library playlists are still on their way and none from an earlier read can be shown yet. */
const appleLoading = () => {
 const a = SIDEBAR.apple;
 return a.on && a.connected && !!a.enabled && a.enabled.libraryPlaylists === true && (a.state === 'idle' || a.state === 'loading') && !a.rows.length;
};
const appleFailed = () => {
 const a = SIDEBAR.apple;
 return a.on && a.connected && !!a.enabled && a.enabled.libraryPlaylists === true && a.state === 'failed';
};
const lookup = id => Lib.songs.get(id);

export function effectiveServiceFilter() {
 if (!multiService()) return 'all';
 const chosen = store.plService;
 return SERVICES.includes(chosen) && connectedServices().includes(chosen) ? chosen : 'all';
}
export function playlistSortIsActive() {
 return store.plSort !== 'recent' || (multiService() && (store.plGroup === true || effectiveServiceFilter() !== 'all'));
}
export function playlistMenuItems() {
 const items = [
  {heading: 'Sort by', group: 'sort'},
  {id: 'sort:recent', label: 'Recently played', checked: store.plSort === 'recent', group: 'sort'},
  {id: 'sort:name', label: 'Name', checked: store.plSort === 'name', group: 'sort'},
  {id: 'sort:songs', label: 'Most songs', checked: store.plSort === 'songs', group: 'sort'}
 ];
 if (!multiService()) return items;
 const chosen = effectiveServiceFilter();
 items.push('-', {heading: 'Show', group: 'show'}, {id: 'show:all', label: 'All services', checked: chosen === 'all', blankIcon: true, group: 'show'});
 for (const id of connectedServices()) items.push({id: 'show:' + id, label: SERVICE_NAMES[id], checked: chosen === id, icon: serviceIcon(id, 'lg muted'), group: 'show'});
 items.push('-', {id: 'group:service', label: 'Group by service', checked: store.plGroup === true, checkbox: true});
 return items;
}
const PLAYLIST_SORTS = ['recent', 'name', 'songs'];
export function applyPlaylistMenuChoice(pick) {
 if (typeof pick !== 'string') return false;
 if (pick.startsWith('sort:')) {
  const sort = pick.slice(5);
  if (!PLAYLIST_SORTS.includes(sort)) return false;
  store.plSort = sort;
 } else if (pick === 'show:all') store.plService = 'all';
 else if (pick.startsWith('show:')) {
  const service = pick.slice(5);
  if (!SERVICES.includes(service) || !connectedServices().includes(service)) return false;
  store.plService = service;
 } else if (pick === 'group:service') store.plGroup = !store.plGroup;
 else return false;
 save();
 renderPlaylists();
 return true;
}

function providerVisible(p) {
 const source = playlistSource(p);
 if (source === 'banana') return true;
 if (!providerActive()) return true;
 if (SERVICES.includes(source)) return isServiceConnected(source);
 return true;
}

/* One playlist row. A library playlist goes to its own page; an Apple Music library playlist (a live row, p.ref set) opens
   its Apple playlist page, the same page its Library card opens. Its count is Apple's own when Apple sent one, otherwise
   the line says Playlist: a count is never made up. */
function playlistRow(p, opts) {
 const apple = playlistSource(p) === 'apple' && (!!p.ref || isSavedAppleId(p.id));
 const count = songCountLabel(p);
 const fullServices = playlistServices(p, lookup);
 const visible = opts.multi && opts.showService ? visibleRowServices(p, {multi: opts.multi, showService: opts.showService, connected: opts.connected, lookup}) : [];
 const activeServices = fullServices.filter(s => opts.connected.includes(s));
 const unavailable = providerActive() && fullServices.length > 0 && activeServices.length === 0 && !SERVICES.includes(playlistSource(p));
 const sr = opts.multi && opts.showService && opts.showLogo && !unavailable ? rowSrLabel(p, {multi: opts.multi, showService: opts.showService, connected: opts.connected, lookup}) : '';
 const services = opts.showLogo && opts.multi && opts.showService ? visible : [];
 let mark = '';
 if (services.length === 1) mark = serviceIcon(services[0], 'sm');
 else if (services.length > 1) mark = serviceStack(services, 'sm');
 let body;
 if (unavailable) {
  const hint = 'Reconnect ' + joinWords(fullServices.map(s => SERVICE_NAMES[s])) + ' to play';
  body = '<span class="s plsub"><span class="reconnect">' + esc(hint) + '</span><span class="sr">' + esc(count) + '</span></span>';
 } else {
  const countHtml = sr
   ? '<span class="cnt"><span class="sr">' + esc(sr) + '</span><span aria-hidden="true">' + esc(count) + '</span></span>'
   : '<span class="cnt">' + esc(count) + '</span>';
  body = '<span class="s plsub">' + mark + countHtml + '</span>';
 }
 const current = apple ? appleRowOpen(route, p) : route.name === 'playlist' && route.id === p.id;
 const act = apple ? 'data-act="appleSidebarOpen"' : 'data-act="go" data-route="playlist"';
 return '<button class="plrow' + (unavailable ? ' off' : '') + '" ' + act + ' data-id="' + esc(p.id) + '" data-fk="pl:' + esc(p.id) + '"' + (current ? ' aria-current="page"' : '') + '>' + (apple ? playlistArtHtml({cover: p.cover, art: p.art}) : artHtml({cover: p.cover, art: p.art})) + '<span class="ellipsis"><span class="t ellipsis db">' + esc(p.title) + '</span>' + body + '</span></button>';
}

function syncFailedCard(service) {
 const name = SERVICE_NAMES[service];
 const canAct = providerActionsAvailable();
 const off = canAct ? '' : ' disabled title="Service recovery is not available in this build yet"';
 return '<div class="plsync" role="status"><div class="plsynchead">' + serviceIcon(service, 'lg muted') + '<span class="plsynctitle">' + esc(name + ' didn\'t sync') + '</span></div><p>' + esc('Showing your ' + name + ' playlists from the last sync. Banana retries in a minute.') + '</p><div class="plsyncacts"><button class="plsyncbtn primary" data-act="accountRetry" data-service="' + service + '"' + off + '>Retry</button><button class="plsyncbtn" data-act="accountSignIn" data-service="' + service + '"' + off + '>Sign in again</button></div></div>';
}
/* The live Apple Music read failed: the same card, saying only what is true. Rows from an earlier read, or the pages that
   loaded before a further one failed, stay below it; a
   quiet retry is promised only while one is really scheduled; an expired sign in offers Sign in again (Settings) only. */
function appleFailedCard() {
 const a = SIDEBAR.apple, name = SERVICE_NAMES.apple;
 const expired = a.error === 'expired' || a.error === 'forbidden';
 const kept = a.rows.length > 0;
 let line = expired ? (a.partial ? 'Sign in again to load the rest of your ' + name + ' playlists.' : 'Sign in again to bring your ' + name + ' playlists back.')
  : a.partial ? (a.error === 'offline' ? 'You\'re offline. ' : '') + 'Some of your ' + name + ' playlists couldn\'t load.'
  : a.error === 'offline' ? 'You\'re offline.' + (kept ? ' Showing your ' + name + ' playlists from the last sync.' : '')
  : kept ? 'Showing your ' + name + ' playlists from the last sync.' : 'Your ' + name + ' playlists couldn\'t load.';
 if (!expired && a.retrying) line += ' Banana retries in a minute.';
 const retry = expired ? '' : '<button class="plsyncbtn primary" data-act="appleSidebarRetry" data-fk="pl:apple:retry">Retry</button>';
 return '<div class="plsync" role="status"><div class="plsynchead">' + serviceIcon('apple', 'lg muted') + '<span class="plsynctitle">' + esc(name + ' didn\'t sync') + '</span></div><p>' + esc(line) + '</p><div class="plsyncacts">' + retry + '<button class="plsyncbtn' + (expired ? ' primary' : '') + '" data-act="appleSettings" data-fk="pl:apple:signin">Sign in again</button></div></div>';
}
/* Rows that hold the list's shape while Apple's playlists load: static, hidden from assistive tech. */
const appleSkeleton = (n = 4) => '<div class="plskelrows" aria-hidden="true">' + Array.from({length: n}, () => '<div class="plskelrow"><span class="art"></span><span class="ln"><span class="t"></span><span class="s"></span></span></div>').join('') + '</div>';

function emptyConnectCard() {
 return '<div class="plconnectcard" role="status"><h3>Bring your playlists in</h3><p>Connect Apple Music, Spotify or SoundCloud and your playlists show up here.</p><button class="plconnectbtn" data-act="plConnect">Connect a service</button></div>';
}

function filterPill(multi, chosen) {
 const d = $('#plFilterPill');
 if (!d) return;
 d.innerHTML = multi && chosen !== 'all'
  ? '<span class="plfilterpill">' + serviceIcon(chosen, 'lg muted') + '<span class="plfilter-t">' + esc('Only ' + SERVICE_NAMES[chosen]) + '</span><button class="plfilterx" data-act="plClearService" aria-label="' + esc('Show all services instead of only ' + SERVICE_NAMES[chosen]) + '">' + icon('x', 2.2) + '</button></span>'
  : '';
}

export function renderPlaylists() {
 const multi = multiService(), connected = connectedServices(), showService = providerShowService();
 const chosen = effectiveServiceFilter(), grouped = multi && store.plGroup === true;
 // The live Apple Music read has its own card; a provider account state for Apple would only say the same thing twice.
 const appleFail = appleFailed() && (chosen === 'all' || chosen === 'apple');
 const failed = failedServices().filter(s => !(s === 'apple' && appleFail));
 let list = sidebarPlaylists().filter(providerVisible);
 list = filterByService(list, chosen, lookup);
 list = searchPlaylists(list, PLS.filter);
 const hasQuery = !!PLS.filter.trim();
 const nothingConnected = providerActive() && connected.length === 0;
 // While Apple's playlists load the list keeps the local rows and holds the Apple rows' place with static rows.
 const appleWait = !hasQuery && appleLoading() && (chosen === 'all' || chosen === 'apple');
 let html = '';
 if (nothingConnected) html = emptyConnectCard();
 else if (grouped) {
  const sections = groupPlaylists(list, {connected, lookup});
  const order = ['apple', 'spotify', 'soundcloud', 'banana', 'mixed'];
  for (const service of [...failed, ...(appleFail || appleWait ? ['apple'] : [])]) {
   if (connected.includes(service) && !sections.some(g => g.id === service)) {
    sections.push({id: service, label: SERVICE_NAMES[service], services: [service], playlists: []});
   }
  }
  sections.sort((a, b) => order.indexOf(a.id) - order.indexOf(b.id));
  html += sections.length ? sections.map(g => {
   const collapsed = store.plCollapsed[g.id] === true;
   const mark = g.id === 'mixed' ? serviceStack(g.services, 'lg') : g.id === 'banana' ? '<span class="plgroup-ic">' + icon('library') + '</span>' : serviceIcon(g.id, 'lg muted');
   const fail = g.id !== 'mixed' && g.id !== 'banana' && failed.includes(g.id);
   const card = g.id === 'apple' && appleFail ? appleFailedCard() : fail ? syncFailedCard(g.id) : '';
   const wait = g.id === 'apple' && appleWait;
   const rows = g.playlists.map(p => playlistRow(p, {multi, showService, showLogo: g.id === 'mixed', connected})).join('') + (wait ? appleSkeleton(3) : '');
   return '<section class="plgroup" aria-label="' + esc(g.label) + '"' + (wait ? ' aria-busy="true"' : '') + '><button class="plgroup-head" data-act="plToggleGroup" data-group="' + g.id + '" data-fk="plg:' + g.id + '" aria-expanded="' + (!collapsed) + '"' + (collapsed ? '' : ' aria-controls="plgroup-' + g.id + '"') + '>' + mark + '<span class="plgroup-name">' + esc(g.label) + '</span><span class="plgroup-count">' + (wait && !g.playlists.length ? '' : g.playlists.length) + '</span>' + icon(collapsed ? 'right' : 'down', 2) + '</button>' + card + (collapsed ? '' : '<div class="plgroup-rows" id="plgroup-' + g.id + '" role="group" aria-label="' + esc(g.label) + '">' + rows + '</div>') + '</section>';
  }).join('') : '<div class="plempty">' + (hasQuery ? 'No playlists match.' : 'No playlists yet.') + '</div>';
 } else {
  if (appleFail) html += appleFailedCard();
  if (failed.length) html += failed.map(syncFailedCard).join('');
  if (list.length) html += list.map(p => playlistRow(p, {multi, showService, showLogo: true, connected})).join('');
  if (appleWait) html += appleSkeleton(list.length ? 2 : 4);
  else if (!list.length && (hasQuery || (!failed.length && !appleFail))) html += '<div class="plempty">' + (hasQuery ? 'No playlists match.' : 'No playlists yet.') + '</div>';
 }
 drawList(html, appleWait);
 markListEdges();
 filterPill(multi, chosen);
 const sb = $('#plSortBtn'); sb.classList.toggle('on', playlistSortIsActive());
 scheduleSyncRetries();
 syncSling();
}
/* Whether the list goes on above or below what shows, for the fade at that edge (components.css). Run after each draw, on
   scroll and when the list's own box changes (window size, the sidebar cover, the search field). */
export function markListEdges() {
 const el = $('#pllist'), below = el.scrollHeight - el.clientHeight - el.scrollTop;
 el.classList.toggle('more-up', el.scrollTop > 1);
 el.classList.toggle('more-dn', below > 1);
}
export function watchListEdges() {
 const el = $('#pllist');
 el.addEventListener('scroll', markListEdges, {passive: true});
 if (typeof ResizeObserver === 'function') new ResizeObserver(markListEdges).observe(el);
}
/* Draws the list only when its markup changed, and keeps the list's scroll position and a focused row or button across
   the redraw (a late cover or an Apple page must never move the keyboard or the list). A cover that fails to load is
   drawn again as its placeholder, never as a broken image. */
function drawList(html, busy) {
 const el = $('#pllist');
 if (el._plHtml === html && el.innerHTML === el._plSet) return;
 const a = document.activeElement;
 const had = a && typeof el.contains === 'function' && el.contains(a) && a.dataset ? a.dataset.fk || null : null;
 const top = el.scrollTop;
 el.innerHTML = html;
 el._plHtml = html; el._plSet = el.innerHTML;
 if (busy) el.setAttribute('aria-busy', 'true'); else el.removeAttribute('aria-busy');
 if (typeof top === 'number' && el.scrollTop !== top) el.scrollTop = top;
 if (had) {
  const again = el.querySelector('[data-fk="' + CSS.escape(had) + '"]');
  if (again && typeof again.focus === 'function') again.focus({preventScroll: true});
 }
 $$('img[data-tint-src]', el).forEach(img => {
  const failed = () => { if (markArtBroken(img.getAttribute('src'))) artFailed(); };
  if (img.complete) { if (img.naturalWidth === 0) failed(); return; }
  img.addEventListener('error', failed, {once: true});
 });
}
export function renderPlSearch() {
 const btn = $('#plSearchBtn'); btn.setAttribute('aria-pressed', PLS.open);
 $('#plSearchRow').innerHTML = PLS.open ? '<div class="plsearch">' + icon('search') + '<input id="plq" type="text" placeholder="Find a playlist" aria-label="Find a playlist" autocomplete="off" spellcheck="false" value="' + esc(PLS.filter) + '"><button class="iconbtn" data-act="plSearchClose" aria-label="Close playlist search">' + icon('x', 2) + '</button></div>' : '';
 syncSling();
}
