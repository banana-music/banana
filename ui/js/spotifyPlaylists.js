/* ---------- The Spotify account's playlists ----------
   The account's own and followed playlists for the sidebar, read a page at a time while the listener lets Banana show the
   Spotify library ("Show my Spotify library"), from an add-on that can also list a playlist's songs (`browseTracks`). An older
   add-on is never asked. Read only and kept in the page's memory like the liked songs (spotifyLikes.js): nothing of it is
   saved, state.js keeps the rows (`spl:` ids) out of the saved order, and all of it goes when the choice is turned off, the
   account changes or the add-on stops. */
import {dropSpotifyPlaylistPages} from './addons.js';
import {send} from './host.js';
import {artPath} from './logic/clean.js';
import {fallbackCover} from './logic/color.js';
import {spotifyId} from './logic/spotify.js';
import {setSidebarSpotify} from './providers.js';
import {spotifyLikesAddon} from './spotifyLikes.js';
import {route} from './router.js';
import {artArrived} from './ui/art.js';
import {renderView} from './views/index.js';
import {renderPlaylists} from './views/sidebar.js';

export const SP_ROW_PREFIX = 'spl:';
/* 10 pages of about 30 make 300 playlists, as the privacy text says. */
const MAX_PAGES = 10;
const MAX_ENTRIES = 50;
/* The host gives up after 15 s and says so; this only covers an answer that never comes. */
const TIMEOUT_MS = 17000;
const PROBLEMS = new Set(['offline', 'rateLimited', 'notFound', 'signedOut', 'timedOut', 'off']);

const idle = () => ({state: 'idle', pages: [], next: null, partial: false, problem: null, busy: null, artTimer: 0, restarted: false, movedAt: 0});
/* What is known of covers. It outlives a list that starts over: `covers` holds, by playlist id, the picture of a playlist's own
   page, and the rest is the work of spotifyCovers.js: the playlists it asked for, the one it reads now, when the next may be
   read, and whether it stopped. */
const noCovers = () => ({quads: new Map(), covers: new Map(), coverAsked: new Set(), coverRead: null, coverNext: 0, coverStop: false});
/* `quads` holds, by playlist id, the covers of the first songs of a playlist that was opened and has no picture of its own. */
/* `round` goes up whenever the account or the choice to show the library changes, also back to the same name, so Play on
   a playlist of the account before adds nothing more (spotifyRun.js). The list starting over after `notFound` keeps it. */
export const SPP = {key: null, round: 0, ...idle(), ...noCovers()};

/* The add-on that may list the playlists now, or null. */
export function spotifyPlaylistsAddon() {
 const addon = spotifyLikesAddon();
 return addon && addon.capabilities.includes('browseTracks') ? addon : null;
}

function startOver() {
 if (SPP.busy) clearTimeout(SPP.busy.timer);
 if (SPP.artTimer) clearTimeout(SPP.artTimer);
 Object.assign(SPP, idle());
}
function clear() {
 startOver();
 Object.assign(SPP, noCovers());
}
/* After every `addons` and `settings` message: another account, or none, starts the list again, and the pages of the
   playlists of the account before are let go. */
export function syncSpotifyPlaylists() {
 const addon = spotifyPlaylistsAddon();
 const key = addon ? addon.id + '\u0000' + addon.account.display : null;
 if (key === SPP.key) return;
 clear();
 SPP.key = key;
 SPP.round++;
 // Pages read for the account before go, and so does a page that was held back while the choice was off.
 dropSpotifyPlaylistPages();
 if (key) more();
 publish(true);
}
export function resetSpotifyPlaylists() {
 const had = SPP.key !== null;
 clear();
 SPP.key = null;
 SPP.round++;
 if (had) dropSpotifyPlaylistPages();
 publish(true);
}

const canMore = () => !!SPP.next && SPP.pages.length < MAX_PAGES;
/* Asks for the next page, or the first. One request is out at a time. */
function more() {
 if (!SPP.key || SPP.busy || (SPP.pages.length && !canMore())) return false;
 const request = send('providerLibrary', SPP.next ? {source: 'spotify', list: 'playlists', cursor: SPP.next} : {source: 'spotify', list: 'playlists'});
 if (request === null || request === undefined) { SPP.state = 'failed'; SPP.problem = 'off'; return false; }
 SPP.state = 'loading'; SPP.problem = null;
 const busy = SPP.busy = {request, cursor: SPP.next, timer: 0};
 busy.timer = setTimeout(() => { if (SPP.busy === busy) { SPP.busy = null; SPP.state = 'failed'; SPP.problem = 'timedOut'; publish(); } }, TIMEOUT_MS);
 busy.timer.unref?.();
 return true;
}
/* Try again after a failure. When the add-on no longer knew the place in the list, the list starts again from the top. */
export function retrySpotifyPlaylists() {
 if (SPP.state !== 'failed') return false;
 if (SPP.problem === 'notFound') startOver();
 else SPP.state = SPP.pages.length ? 'ready' : 'idle';
 const asked = more();
 publish();
 return asked;
}

/* A `providerLibrary` answer. True when it was this list's. */
export function onSpotifyPlaylists(payload) {
 const busy = SPP.busy;
 if (!payload || typeof payload !== 'object' || payload.source !== 'spotify' || payload.list !== 'playlists' || !busy || payload.query_id !== busy.request) return false;
 clearTimeout(busy.timer);
 SPP.busy = null;
 if (payload.failed !== false && payload.problem === 'notFound' && busy.cursor && !SPP.restarted) {
  // The add-on no longer knows that place in the list: start the list again, once.
  startOver();
  SPP.restarted = true;
  more();
 } else if (payload.failed !== false) {
  SPP.state = 'failed';
  SPP.problem = PROBLEMS.has(payload.problem) ? payload.problem : null;
 } else {
  const items = Array.isArray(payload.collections) ? payload.collections.slice(0, MAX_ENTRIES) : [];
  SPP.pages.push({answered: payload.query_id, items, art: []});
  SPP.movedAt = Date.now();
  SPP.next = typeof payload.next === 'string' && payload.next ? payload.next : null;
  if (payload.partial === true) SPP.partial = true;
  // `restarted` stays: the pages here follow on their own, so a place that is lost again would start the list over and over.
  // Only Retry, a click, lets it start again.
  SPP.state = 'ready';
  // The sidebar shows every playlist, so the pages after this one come on their own, up to the limit.
  more();
 }
 publish();
 return true;
}

/* The pictures of a page of playlists: `index` 1 is its first entry. True when the answer was one of them. */
export function onSpotifyPlaylistsArt(payload) {
 if (payload.source !== 'spotify') return false;
 const page = SPP.pages.find(p => p.answered === payload.query_id);
 if (!page) return false;
 for (const cover of payload.covers.slice(0, MAX_ENTRIES)) {
  const path = artPath(cover?.art_url), index = cover?.index;
  if (!path || !Number.isInteger(index) || index < 1) continue;
  page.art[index] = path;
  artArrived(path);
 }
 SPP.movedAt = Date.now();
 // Covers come one by one: the sidebar is drawn once for those that come together.
 if (!SPP.artTimer) {
  SPP.artTimer = setTimeout(() => { SPP.artTimer = 0; publish(); }, 120);
  SPP.artTimer.unref?.();
 }
 return true;
}

/* The playlist page found the covers of its first songs (a playlist without a picture of its own): the sidebar row shows
   them too, until the list or the account changes. */
export function noteSpotifyPlaylistCovers(id, paths) {
 if (!SPP.key || !spotifyId('spotify:playlist:' + id, 'playlist')) return;
 const quad = paths.map(artPath).filter(Boolean).slice(0, 4);
 const was = SPP.quads.get(id);
 if (quad.length < 4 || (was && was.join('\u0000') === quad.join('\u0000'))) return;
 SPP.quads.set(id, quad);
 publish();
}

/* The picture of a playlist's own page came: its own, or else its first song's cover. The sidebar row and Home show it when
   the list brought none. */
export function noteSpotifyPlaylistCover(id, path) {
 if (!SPP.key || SPP.covers.get(id) === path) return;
 SPP.covers.set(id, path);
 publish();
}

/* The playlists, each once, in the account's order, with their pictures. */
export function spotifyPlaylists() {
 const out = [], seen = new Set();
 for (const page of SPP.pages) {
  page.items.forEach((item, i) => {
   const id = spotifyId(item?.id, 'playlist');
   if (!id || seen.has(id) || item.kind !== 'playlist') return;
   seen.add(id);
   const art = page.art[1 + i] || SPP.covers.get(id) || null;
   out.push({item, id, art, quad: art ? undefined : SPP.quads.get(id)});
  });
 }
 return out;
}

/* ---------- Sidebar ----------
   One row for each playlist. A row opens the Spotify playlist page. */
function sidebarRows() {
 return spotifyPlaylists().map(({item, id, art, quad}, i) => ({
  id: SP_ROW_PREFIX + id, title: String(item.title || ''), sub: String(item.artist || ''), source: 'spotify', ref: id,
  // After the playlists of a service that was there first, when neither was played.
  order: 6000 + i,
  trackCount: Number.isInteger(item.trackCount) && item.trackCount >= 0 ? item.trackCount : null,
  cover: fallbackCover(id), art: art || undefined, quad
 }));
}
function publish(sourceChanged = false) {
 setSidebarSpotify({
  on: !!SPP.key,
  state: SPP.state === 'failed' ? 'failed' : SPP.state === 'idle' || SPP.state === 'loading' || SPP.busy ? 'loading' : 'done',
  problem: SPP.state === 'failed' ? SPP.problem : null,
  // Read to the end of what Banana reads, yet not all there: past the last page Banana reads, or names the add-on couldn't
  // match. A failure says so itself.
  missing: !SPP.key || SPP.state === 'failed' ? null : SPP.next && SPP.pages.length >= MAX_PAGES ? 'capped' : SPP.partial ? 'partial' : null,
  rows: SPP.key ? sidebarRows() : []
 });
 renderPlaylists();
 const library = route.name === 'library' && route.source === 'spotify' && (sourceChanged || route.section === 'playlists');
 if (library || (SPP.key && route.name === 'home')) renderView({keepFocus: true});
}
