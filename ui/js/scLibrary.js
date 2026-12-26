import {ADDONS, dropPages} from './addons.js';
import {hasServiceOp, send} from './host.js';
import {artPath, scLink} from './logic/clean.js';
import {fallbackCover} from './logic/color.js';
import {libState, likedState} from './logic/appleLibrary.js';
import {setSidebarSoundCloud} from './providers.js';
import {route} from './router.js';
import {runBus} from './scRunBus.js';
import {cancelAdds, cancelRun, scSetLink, scUserLink} from './soundcloud.js';
import {Lib} from './state.js';
import {artArrived} from './ui/art.js';
import {$$, esc} from './ui/dom.js';
import {renderView, watchCover} from './views/index.js';
import {renderPlaylists} from './views/sidebar.js';

/* ---------- The signed-in SoundCloud account's library ----------
   Liked songs, own playlists, liked playlists and followed artists, read a page at a time through an add-on that lists
   `library`. Read only: Banana's own likes and playlists are separate and never mixed with these.

   Everything here lives in memory and belongs to one sign-in. Signing out, another account or the add-on stopping drops all of
   it at once, and an answer that was still on its way is ignored. None of it may be saved: state.js keeps the sidebar rows
   (`scl:` ids) out of the saved order. */

export const SC_ROW_PREFIX = 'scl:';
/* One page is at most 30 entries. The sidebar shows playlists by itself, so those load on their own up to a limit; likes and
   artists wait for their page to be opened and for Show more. */
const MAX_PAGES = 40;
const MAX_PLAYLIST_PAGES = 10;
const MAX_ENTRIES = 50;
/* The host gives up after 15 s and says so; this only covers an answer that never comes. */
const TIMEOUT_MS = 17000;
const PLAYLIST_LISTS = ['playlists', 'likedPlaylists'];
const PROBLEMS = new Set(['offline', 'rateLimited', 'notFound', 'signedOut', 'timedOut', 'off']);

export const SCL = {key: null, leaving: false, lists: new Map(), queue: [], busy: null, artTimer: 0};

/* The running add-on that can list its account's library, or null. An older release never lists the capability, and then nothing
   about it shows anywhere. */
export function scLibraryAddon() {
 if (!hasServiceOp('providerLibrary', 'soundcloud')) return null;
 return ADDONS.list.find(a => a.state === 'on' && a.source === 'soundcloud' && a.account && a.capabilities.includes('library')) || null;
}
/* `off` (nothing to show), `checking`, `signedOut` or `ready`. */
export function scLibraryStatus() {
 const addon = scLibraryAddon();
 if (!addon) return 'off';
 if (SCL.key) return 'ready';
 return addon.account.state === 'checking' ? 'checking' : 'signedOut';
}

const idle = () => ({state: 'idle', pages: [], next: null, partial: false, problem: null});
export const scList = name => SCL.lists.get(name) || idle();
const pageLimit = name => PLAYLIST_LISTS.includes(name) ? MAX_PLAYLIST_PAGES : MAX_PAGES;
export const scListMore = name => { const l = scList(name); return !!l.next && l.pages.length < pageLimit(name); };
export const scListCapped = name => { const l = scList(name); return !!l.next && l.pages.length >= pageLimit(name); };

function clearLibrary() {
 if (SCL.busy) clearTimeout(SCL.busy.timer);
 if (SCL.artTimer) clearTimeout(SCL.artTimer);
 SCL.busy = null; SCL.artTimer = 0; SCL.queue = [];
 SCL.lists.clear();
}

/* Follows the account after every `addons` message. Rows of the account before are gone before anything is drawn again. */
export function syncScLibrary(clicked = false) {
 const addon = scLibraryAddon(), account = addon && addon.account;
 // Disconnect hides the library at the click. It comes back only when the host says the sign-out did not work. At the click
 // itself the account can still carry the problem of an earlier try.
 if (!clicked && SCL.leaving && (!account || account.state !== 'signedIn' || account.problem)) SCL.leaving = false;
 const key = account && account.state === 'signedIn' && !SCL.leaving ? addon.id + '\u0000' + account.display : null;
 const status = scLibraryStatus();
 if (key === SCL.key) { if (status !== SCL.status) { SCL.status = status; redraw(); } return; }
 clearLibrary();
 // A page of the old account's private playlist may be open or kept: SoundCloud's pages are read again.
 if (SCL.key) {
  // A Play or Add to queue still taking songs from the old account's lists stops. What it already queued stays.
  cancelRun(); cancelAdds();
  dropPages('soundcloud');
  // The songs of its likes and private playlists go as well. Only SoundCloud's own pages use these, and an open one is drawn again.
  for (const id of [...Lib.songs.keys()]) if (id.startsWith('sc.browse.')) Lib.songs.delete(id);
 }
 SCL.key = key;
 SCL.status = scLibraryStatus();
 if (key) for (const name of PLAYLIST_LISTS) moreOf(name);
 redraw();
 runBus.wake();
}
export function leaveScLibrary() { SCL.leaving = true; syncScLibrary(true); }
export function resetScLibrary() { clearLibrary(); SCL.key = null; SCL.leaving = false; SCL.status = 'off'; syncSidebar(); }

function redraw() {
 syncSidebar();
 renderPlaylists();
 if (['library', 'liked', 'scCollection', 'scArtist'].includes(route.name)) renderView({keepFocus: true});
}

/* Whether the list is on the page that is open. */
function onPage(name) {
 if (name === 'likes') return route.name === 'liked' && likedState(route).filter !== 'pc' && likedState(route).filter !== 'apple';
 const lib = libState(route);
 return lib.source === 'soundcloud' && (name === 'following') === (lib.section === 'artists');
}

/* Asks for the next page of a list (the first when it holds none). One request is out at a time, so a library never crowds out
   the page the user opens. */
export function moreOf(name) {
 if (!SCL.key) return false;
 let list = SCL.lists.get(name);
 if (!list) SCL.lists.set(name, list = idle());
 if (list.state === 'loading' || (list.pages.length && !scListMore(name))) return false;
 list.state = 'loading'; list.problem = null;
 SCL.queue.push(name);
 pump();
 return true;
}
export const ensureScList = name => { if (scList(name).state === 'idle') moreOf(name); };

function pump() {
 if (SCL.busy || !SCL.queue.length) return;
 const name = SCL.queue.shift(), list = SCL.lists.get(name);
 const request = send('providerLibrary', list.next ? {source: 'soundcloud', list: name, cursor: list.next} : {source: 'soundcloud', list: name});
 if (request === null || request === undefined) { failed(list, 'off'); pump(); return; }
 const busy = SCL.busy = {name, request, timer: 0};
 busy.timer = setTimeout(() => { if (SCL.busy === busy) finish(name, () => failed(list, 'timedOut')); }, TIMEOUT_MS);
}
function failed(list, problem) {
 list.state = 'failed';
 list.problem = PROBLEMS.has(problem) ? problem : null;
}
function finish(name, apply) {
 clearTimeout(SCL.busy.timer);
 SCL.busy = null;
 apply();
 // The sidebar needs every playlist, not only the first page.
 if (PLAYLIST_LISTS.includes(name) && scList(name).state === 'ready') moreOf(name);
 pump();
 if (PLAYLIST_LISTS.includes(name)) { syncSidebar(); renderPlaylists(); }
 if (onPage(name)) renderView({keepFocus: true});
 if (name === 'likes') runBus.wake();
}

export function onProviderLibrary(payload) {
 const busy = SCL.busy;
 if (!payload || typeof payload !== 'object' || !busy || payload.source !== 'soundcloud' || payload.query_id !== busy.request || payload.list !== busy.name) return;
 const list = SCL.lists.get(busy.name);
 finish(busy.name, () => {
  if (payload.failed !== false) { failed(list, payload.problem); return; }
  const kind = busy.name === 'likes' ? 'tracks' : busy.name === 'following' ? 'artists' : 'collections';
  const items = Array.isArray(payload[kind]) ? payload[kind].slice(0, MAX_ENTRIES) : [];
  list.pages.push({answered: payload.query_id, items, art: []});
  list.next = typeof payload.next === 'string' && payload.next ? payload.next : null;
  if (payload.partial === true) list.partial = true;
  list.state = 'ready';
 });
}

const linkOf = (name, item) => name === 'likes' ? scLink(item?.identity?.soundCloud) : name === 'following' ? scUserLink(item?.permalink) : scSetLink(item?.permalink);
/* The entries of a list, each once, with its link, its picture and the name of its place for a picture that comes later. */
export function scItems(name) {
 const out = [], seen = new Set();
 for (const page of scList(name).pages) {
  page.items.forEach((item, i) => {
   const link = linkOf(name, item);
   if (!link || seen.has(link)) return;
   seen.add(link);
   out.push({item, link, art: page.art[1 + i] || null, at: 'l' + page.answered + '.' + (1 + i)});
  });
 }
 return out;
}

/* Pictures of a library page: `index` 1 is its first entry. True when the answer was one of the library's. */
export function onScLibraryArt(payload) {
 for (const [name, list] of SCL.lists) {
  const page = list.pages.find(p => p.answered === payload.query_id);
  if (!page || payload.source !== 'soundcloud') continue;
  for (const cover of payload.covers.slice(0, MAX_ENTRIES)) {
   const path = artPath(cover?.art_url), index = cover?.index;
   if (!path || !Number.isInteger(index) || index < 1) continue;
   page.art[index] = path;
   artArrived(path);
   const song = name === 'likes' && Lib.songs.get('sc.browse.' + scLink(page.items[index - 1]?.identity?.soundCloud));
   if (song) song.art = path;
   if (!onPage(name)) continue;
   for (const art of $$('#view [data-scart="l' + page.answered + '.' + index + '"] > .art')) {
    art.innerHTML = '<img alt="" src="' + esc(path) + '" data-tint-src>';
    watchCover(art.querySelector('img'));
   }
  }
  // Covers come one by one: the sidebar is drawn once for those that come together.
  if (PLAYLIST_LISTS.includes(name) && !SCL.artTimer) {
   SCL.artTimer = setTimeout(() => { SCL.artTimer = 0; syncSidebar(); renderPlaylists(); }, 120);
   SCL.artTimer.unref?.();
  }
  return true;
 }
 return false;
}

/* ---------- Sidebar ----------
   One row for each playlist, the account's own first. A row opens the SoundCloud playlist page. */
function sidebarRows() {
 const own = scItems('playlists'), mine = new Set(own.map(p => p.link));
 return [...own, ...scItems('likedPlaylists').filter(p => !mine.has(p.link))].map(({item, link, art}, i) => ({
  id: SC_ROW_PREFIX + link, title: String(item.title || ''), sub: String(item.artist || ''), source: 'soundcloud', ref: link,
  // After the playlists of a service that was there first, when neither was played.
  order: 5000 + i,
  trackCount: Number.isInteger(item.trackCount) && item.trackCount >= 0 ? item.trackCount : null,
  cover: fallbackCover(item.id || link), art: art || undefined
 }));
}
function syncSidebar() {
 const lists = PLAYLIST_LISTS.map(scList), bad = lists.find(l => l.state === 'failed');
 setSidebarSoundCloud({
  on: !!SCL.key,
  state: bad ? 'failed' : lists.some(l => l.state === 'idle' || l.state === 'loading') ? 'loading' : 'done',
  problem: bad ? bad.problem : null,
  rows: SCL.key ? sidebarRows() : []
 });
}
/* Tries again every playlist list that failed. */
export function retryScPlaylists() {
 for (const name of PLAYLIST_LISTS) if (scList(name).state === 'failed') moreOf(name);
 syncSidebar();
 renderPlaylists();
}
