import {plural} from '../logic/util.js';
import {SERVICES, SERVICE_NAMES, filterByService, groupPlaylists, playlistServices, playlistSource, playlistSongCount, rowSrLabel, searchPlaylists, sortPlaylists, visibleRowServices} from '../logic/playlists.js';
import {connectedServices, failedServices, isServiceConnected, multiService, providerActive, providerShowService, scheduleSyncRetries} from '../providers.js';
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
  {heading: 'Sort by'},
  {id: 'sort:recent', label: 'Recently played', checked: store.plSort === 'recent'},
  {id: 'sort:name', label: 'Name', checked: store.plSort === 'name'},
  {id: 'sort:songs', label: 'Most songs', checked: store.plSort === 'songs'}
 ];
 if (!multiService()) return items;
 const chosen = effectiveServiceFilter();
 items.push('-', {heading: 'Show'}, {id: 'show:all', label: 'All services', checked: chosen === 'all', blankIcon: true});
 for (const id of connectedServices()) items.push({id: 'show:' + id, label: SERVICE_NAMES[id], checked: chosen === id, icon: serviceIcon(id, 'lg muted')});
 items.push('-', {id: 'group:service', label: 'Group by service', checked: store.plGroup === true, checkbox: true});
 return items;
}
export function applyPlaylistMenuChoice(pick) {
 if (pick.startsWith('sort:')) store.plSort = pick.slice(5);
 else if (pick === 'show:all') store.plService = 'all';
 else if (pick.startsWith('show:')) store.plService = pick.slice(5);
 else if (pick === 'group:service') store.plGroup = !store.plGroup;
 else return false;
 save();
 renderPlaylists();
 return true;
}

function providerVisible(p) {
 if (!providerActive()) return true;
 const connected = connectedServices();
 if (!connected.length) return false;
 const source = playlistSource(p);
 const services = playlistServices(p, lookup);
 if (SERVICES.includes(source)) return isServiceConnected(source);
 if (services.length) return services.some(s => isServiceConnected(s));
 return true;
}

function playlistRow(p, opts) {
 const count = plural(playlistSongCount(p), 'song', 'songs');
 const sr = opts.multi && opts.showService && opts.showLogo ? rowSrLabel(p, {multi: opts.multi, showService: opts.showService, connected: opts.connected, lookup}) : '';
 const services = opts.showLogo && opts.multi && opts.showService ? visibleRowServices(p, {multi: opts.multi, showService: opts.showService, connected: opts.connected, lookup}) : [];
 let mark = '';
 if (services.length === 1) mark = serviceIcon(services[0], 'sm');
 else if (services.length > 1) mark = serviceStack(services, 'sm');
 const countHtml = sr
  ? '<span class="cnt"><span class="sr">' + esc(sr) + '</span><span aria-hidden="true">' + esc(count) + '</span></span>'
  : '<span class="cnt">' + esc(count) + '</span>';
 const current = route.name === 'playlist' && route.id === p.id;
 return '<button class="plrow" role="listitem" data-act="go" data-route="playlist" data-id="' + esc(p.id) + '"' + (current ? ' aria-current="page"' : '') + '>' + artHtml({cover: p.cover, art: p.art}) + '<span class="ellipsis"><span class="t ellipsis db">' + esc(p.title) + '</span><span class="s plsub">' + mark + countHtml + '</span></span></button>';
}

function syncFailedCard(service) {
 const name = SERVICE_NAMES[service];
 return '<div class="plsync" role="status"><div class="plsynchead">' + serviceIcon(service, 'lg muted') + '<span class="plsynctitle">' + esc(name + ' didn\'t sync') + '</span></div><p>' + esc('Showing your ' + name + ' playlists from the last sync. Banana retries in a minute.') + '</p><div class="plsyncacts"><button class="plsyncbtn primary" data-act="accountRetry" data-service="' + service + '">Retry</button><button class="plsyncbtn" data-act="accountSignIn" data-service="' + service + '">Sign in again</button></div></div>';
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
 let list = sortedPlaylists().filter(providerVisible);
 list = filterByService(list, chosen, lookup);
 list = searchPlaylists(list, PLS.filter);
 const hasQuery = !!PLS.filter.trim();
 let html = '';
 if (providerActive() && connected.length === 0) {
  html = emptyConnectCard();
 } else if (grouped) {
  const sections = groupPlaylists(list, {connected, lookup});
  html = sections.length ? sections.map(g => {
   const collapsed = store.plCollapsed[g.id] === true;
   const mark = g.id === 'mixed' ? serviceStack(g.services, 'lg') : serviceIcon(g.id, 'lg muted');
   let inner = '';
   if (!collapsed) {
    if (g.id !== 'mixed' && failed.includes(g.id)) inner += syncFailedCard(g.id);
    inner += g.playlists.map(p => playlistRow(p, {multi, showService, showLogo: g.id === 'mixed', connected})).join('');
   }
   return '<section class="plgroup" aria-label="' + esc(g.label) + '"><button class="plgroup-head" data-act="plToggleGroup" data-group="' + g.id + '" aria-expanded="' + (!collapsed) + '" aria-controls="plgroup-' + g.id + '">' + mark + '<span class="plgroup-name">' + esc(g.label) + '</span><span class="plgroup-count">' + g.playlists.length + '</span>' + icon(collapsed ? 'right' : 'down', 2) + '</button>' + (collapsed ? '' : '<div class="plgroup-rows" id="plgroup-' + g.id + '" role="list">' + inner + '</div>') + '</section>';
  }).join('') : '<div class="plempty">' + (hasQuery ? 'No playlists match.' : 'No playlists yet.') + '</div>';
 } else {
  if (failed.length) html += failed.map(syncFailedCard).join('');
  if (list.length) html += list.map(p => playlistRow(p, {multi, showService, showLogo: true, connected})).join('');
  else if (!failed.length || hasQuery) html += '<div class="plempty">' + (hasQuery ? 'No playlists match.' : 'No playlists yet.') + '</div>';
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
