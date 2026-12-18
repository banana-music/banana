import {plural} from '../logic/util.js';
import {sidebarAppleRow} from '../logic/appleLibrary.js';
import {SERVICES, SERVICE_NAMES, filterByService, groupPlaylists, joinWords, playlistServices, playlistSource, playlistSongCount, rowSrLabel, searchPlaylists, sortPlaylists, visibleRowServices} from '../logic/playlists.js';
import {SIDEBAR, connectedServices, failedServices, isServiceConnected, multiService, providerActionsAvailable, providerActive, providerShowService, scheduleSyncRetries} from '../providers.js';
import {route} from '../router.js';
import {syncSling} from '../slingshot.js';
import {Lib, save, store} from '../state.js';
import {artHtml} from '../ui/art.js';
import {$, esc} from '../ui/dom.js';
import {icon, serviceIcon, serviceStack} from '../ui/icons.js';

export function renderDemoNote() { const d = $('#demo'); d.hidden = !(Lib.data && Lib.data.demo === true); d.innerHTML = d.hidden ? '' : icon('info') + '<span>Silent demo, fictional songs</span>'; }
/* ---------- Rendering: sidebar ---------- */
export function renderNav() {
 const items = [['home', 'Home', 'home'], ['library', 'Library', 'library'], ['liked', 'Liked songs', 'heart']];
 $('#nav').innerHTML = items.map(([r, label, ic]) => '<button class="navitem" data-act="go" data-route="' + r + '"' + (route.name === r ? ' aria-current="page"' : '') + '>' + (ic === 'heart' ? icon(ic).replace('<svg', '<svg class="ic-sm"') : icon(ic)) + '<span>' + label + '</span></button>').join('');
 syncSling();
}
export const PLS = {filter: '', open: false};
export function sortedPlaylists() {
 return sortPlaylists([...Lib.playlists.values()], store.plSort, store.plPlayed);
}
/* The sidebar list: the playlists above plus, while a real Apple Music account is connected, the one Apple Music
   playlists row. That row is a view of the live account state only: it is never written to Lib.playlists, save() or
   localStorage, and the provider's full playlist library stays in Library. */
function sidebarPlaylists() {
 const apple = sidebarAppleRow(SIDEBAR.apple);
 return sortPlaylists(apple ? [...Lib.playlists.values(), apple] : [...Lib.playlists.values()], store.plSort, store.plPlayed);
}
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
 if (p && p.shortcut) return true;
 const source = playlistSource(p);
 if (source === 'banana') return true;
 if (!providerActive()) return true;
 if (SERVICES.includes(source)) return isServiceConnected(source);
 return true;
}

function playlistRow(p, opts) {
 if (p.shortcut) {
  const current = route.name === 'library' && route.source === 'apple' && (route.section || 'songs') === 'playlists';
  const line = p.count !== null && p.count !== undefined ? plural(p.count, 'playlist', 'playlists') : SERVICE_NAMES.apple;
  return '<button class="plrow plshortcut" data-act="appleSidebarPlaylists" data-id="' + esc(p.id) + '" data-fk="pl:apple:shortcut"' + (current ? ' aria-current="page"' : '') + '>' +
   '<span class="art plappleart" aria-hidden="true">' + serviceIcon('apple') + '</span>' +
   '<span class="ellipsis"><span class="t ellipsis db">' + esc(p.title) + '</span><span class="s plsub"><span class="cnt">' + esc(line) + '</span></span></span></button>';
 }
 const count = plural(playlistSongCount(p), 'song', 'songs');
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
 const current = route.name === 'playlist' && route.id === p.id;
 return '<button class="plrow' + (unavailable ? ' off' : '') + '" data-act="go" data-route="playlist" data-id="' + esc(p.id) + '"' + (current ? ' aria-current="page"' : '') + '>' + artHtml({cover: p.cover, art: p.art}) + '<span class="ellipsis"><span class="t ellipsis db">' + esc(p.title) + '</span>' + body + '</span></button>';
}

function syncFailedCard(service) {
 const name = SERVICE_NAMES[service];
 const canAct = providerActionsAvailable();
 const off = canAct ? '' : ' disabled title="Service recovery is not available in this build yet"';
 return '<div class="plsync" role="status"><div class="plsynchead">' + serviceIcon(service, 'lg muted') + '<span class="plsynctitle">' + esc(name + ' didn\'t sync') + '</span></div><p>' + esc('Showing your ' + name + ' playlists from the last sync. Banana retries in a minute.') + '</p><div class="plsyncacts"><button class="plsyncbtn primary" data-act="accountRetry" data-service="' + service + '"' + off + '>Retry</button><button class="plsyncbtn" data-act="accountSignIn" data-service="' + service + '"' + off + '>Sign in again</button></div></div>';
}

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
 const chosen = effectiveServiceFilter(), grouped = multi && store.plGroup === true, failed = failedServices();
 let list = sidebarPlaylists().filter(providerVisible);
 list = filterByService(list, chosen, lookup);
 list = searchPlaylists(list, PLS.filter);
 const hasQuery = !!PLS.filter.trim();
 const nothingConnected = providerActive() && connected.length === 0;
 let html = '';
 if (nothingConnected) html = emptyConnectCard();
 else if (grouped) {
  const sections = groupPlaylists(list, {connected, lookup});
  const order = ['apple', 'spotify', 'soundcloud', 'banana', 'mixed'];
  for (const service of failed) {
   if (connected.includes(service) && !sections.some(g => g.id === service)) {
    sections.push({id: service, label: SERVICE_NAMES[service], services: [service], playlists: []});
   }
  }
  sections.sort((a, b) => order.indexOf(a.id) - order.indexOf(b.id));
  html += sections.length ? sections.map(g => {
   const collapsed = store.plCollapsed[g.id] === true;
   const mark = g.id === 'mixed' ? serviceStack(g.services, 'lg') : g.id === 'banana' ? '<span class="plgroup-ic">' + icon('library') + '</span>' : serviceIcon(g.id, 'lg muted');
   const fail = g.id !== 'mixed' && g.id !== 'banana' && failed.includes(g.id);
   const card = fail ? syncFailedCard(g.id) : '';
   const rows = g.playlists.map(p => playlistRow(p, {multi, showService, showLogo: g.id === 'mixed', connected})).join('');
   return '<section class="plgroup" aria-label="' + esc(g.label) + '"><button class="plgroup-head" data-act="plToggleGroup" data-group="' + g.id + '" aria-expanded="' + (!collapsed) + '"' + (collapsed ? '' : ' aria-controls="plgroup-' + g.id + '"') + '>' + mark + '<span class="plgroup-name">' + esc(g.label) + '</span><span class="plgroup-count">' + g.playlists.length + '</span>' + icon(collapsed ? 'right' : 'down', 2) + '</button>' + card + (collapsed ? '' : '<div class="plgroup-rows" id="plgroup-' + g.id + '" role="group" aria-label="' + esc(g.label) + '">' + rows + '</div>') + '</section>';
  }).join('') : '<div class="plempty">' + (hasQuery ? 'No playlists match.' : 'No playlists yet.') + '</div>';
 } else {
  if (failed.length) html += failed.map(syncFailedCard).join('');
  if (list.length) html += list.map(p => playlistRow(p, {multi, showService, showLogo: true, connected})).join('');
  else if (hasQuery || !failed.length) html += '<div class="plempty">' + (hasQuery ? 'No playlists match.' : 'No playlists yet.') + '</div>';
 }
 $('#pllist').innerHTML = html;
 filterPill(multi, chosen);
 const sb = $('#plSortBtn'); sb.classList.toggle('on', playlistSortIsActive());
 scheduleSyncRetries();
 syncSling();
}
export function renderPlSearch() {
 const btn = $('#plSearchBtn'); btn.setAttribute('aria-pressed', PLS.open);
 $('#plSearchRow').innerHTML = PLS.open ? '<div class="plsearch">' + icon('search') + '<input id="plq" type="text" placeholder="Find a playlist" aria-label="Find a playlist" autocomplete="off" spellcheck="false" value="' + esc(PLS.filter) + '"><button class="iconbtn" data-act="plSearchClose" aria-label="Close playlist search">' + icon('x', 2) + '</button></div>' : '';
 syncSling();
}
