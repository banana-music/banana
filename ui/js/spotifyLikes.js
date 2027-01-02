/* ---------- The Spotify account's liked songs ----------
   Shared by Liked songs, Library and Home, one page at a time, from an add-on that lists `library`. Home shows the
   first page only. An older add-on never
   gets the request, and Liked songs keeps its line for it. Like SoundCloud's lists, they stay in the page's memory: nothing
   of them is saved, and they go when the account changes or the add-on stops. */
import {ADDONS} from './addons.js';
import {hasOp, send} from './host.js';
import {artPath} from './logic/clean.js';
import {cleanCredits} from './logic/spotify.js';
import {route} from './router.js';
import {H, Lib, songFromMeta} from './state.js';
import {artArrived} from './ui/art.js';
import {renderView} from './views/index.js';

/* 40 pages of about 30 make 1,200 songs, like SoundCloud's likes. */
const MAX_PAGES = 40;
const MAX_ENTRIES = 50;
/* The host gives up after 15 s and says so; this only covers an answer that never comes. */
const TIMEOUT_MS = 17000;
const PROBLEMS = new Set(['offline', 'rateLimited', 'notFound', 'signedOut', 'timedOut', 'off']);

const idle = () => ({state: 'idle', ids: [], pages: [], next: null, partial: false, problem: null, busy: null, artTimer: 0, artFirst: false, restarted: false, failedAt: 0});
// `round` counts the times the list started again from the top, so Play all on an earlier round adds nothing (spotifyRun.js).
export const SPL = {key: null, round: 0, ...idle()};

/* The running Spotify add-on that could list the signed-in account's library, whether or not the listener lets it. */
export function spotifyLibraryAddon() {
 if (!hasOp('providerLibrary')) return null;
 return ADDONS.list.find(a => a.state === 'on' && a.source === 'spotify' && a.capabilities.includes('library') && a.account?.state === 'signedIn') || null;
}
/* "Show my Spotify library": the host keeps the choice, and holds the requests back while it is off. */
export const spotifyLibraryChosen = () => H.settings?.spotifyLibrary === true;
export const spotifyLibraryAsk = () => !!spotifyLibraryAddon() && !spotifyLibraryChosen();
export function setSpotifyLibrary(on) { return send('setSetting', {key: 'spotifyLibrary', value: on === true}); }
/* The add-on that may list the likes now, or null. */
export const spotifyLikesAddon = () => spotifyLibraryChosen() ? spotifyLibraryAddon() : null;
export const spotifyLikesOn = () => !!spotifyLikesAddon();

function clear() {
 if (SPL.busy) clearTimeout(SPL.busy.timer);
 if (SPL.artTimer) clearTimeout(SPL.artTimer);
 Object.assign(SPL, idle(), {round: SPL.round + 1});
}
/* After every `addons` message: another account, or none, starts the list again. */
export function syncSpotifyLikes() {
 const addon = spotifyLikesAddon();
 const key = addon ? addon.id + '\u0000' + addon.account.display : null;
 if (key === SPL.key) return false;
 clear();
 SPL.key = key;
 return true;
}
export function resetSpotifyLikes() { clear(); SPL.key = null; }
/* After every `settings` message: turning the choice off drops the list at once. */
export function spotifyLibrarySettingChanged() {
 if (syncSpotifyLikes()) redraw(true, true);
}

export const spotifyLikesMore = () => !!SPL.next && SPL.pages.length < MAX_PAGES;
export const spotifyLikesCapped = () => !!SPL.next && SPL.pages.length >= MAX_PAGES;
export function ensureSpotifyLikes() { if (SPL.key && SPL.state === 'idle') moreSpotifyLikes(); }

/* Asks for the next page, or the first. One request is out at a time. */
export function moreSpotifyLikes() {
 if (!SPL.key || SPL.busy || (SPL.pages.length && !spotifyLikesMore())) return false;
 const request = send('providerLibrary', SPL.next ? {source: 'spotify', list: 'likes', cursor: SPL.next} : {source: 'spotify', list: 'likes'});
 if (request === null || request === undefined) { SPL.state = 'failed'; SPL.problem = 'off'; return false; }
 SPL.state = 'loading'; SPL.problem = null;
 const busy = SPL.busy = {request, cursor: SPL.next, timer: 0};
 busy.timer = setTimeout(() => { if (SPL.busy === busy) { SPL.busy = null; SPL.state = 'failed'; SPL.problem = 'timedOut'; redraw(); } }, TIMEOUT_MS);
 busy.timer.unref?.();
 return true;
}
/* Try again after a failure, from the page that failed. When the add-on no longer knew that place, the list starts again
   from the top, as sending the same handle would only fail again. */
export function retrySpotifyLikes() {
 if (SPL.state !== 'failed') return false;
 if (SPL.problem === 'notFound') {
  const key = SPL.key;
  clear();
  SPL.key = key;
  return moreSpotifyLikes();
 }
 SPL.state = SPL.pages.length ? 'ready' : 'idle';
 return moreSpotifyLikes();
}

/* Home shows only the first page, so it is not drawn again for the ones that follow, as when Play brings them all in. */
function redraw(first = SPL.pages.length < 2, sourcesChanged = false) {
 const library = route.name === 'library' && (sourcesChanged || route.source === 'spotify');
 if (library || route.name === 'liked' || (first && route.name === 'home')) renderView({keepFocus: true});
}

/* A `providerLibrary` answer. True when it was this list's. */
export function onSpotifyLikes(payload) {
 const busy = SPL.busy;
 if (!payload || typeof payload !== 'object' || payload.source !== 'spotify' || payload.list !== 'likes' || !busy || payload.query_id !== busy.request) return false;
 clearTimeout(busy.timer);
 SPL.busy = null;
 if (payload.failed !== false && payload.problem === 'notFound' && busy.cursor && !SPL.restarted) {
  // The add-on no longer knows that place in the list (it restarted, or many pages came since): start the list again, once.
  const key = SPL.key;
  clear();
  Object.assign(SPL, {key, restarted: true});
  moreSpotifyLikes();
 } else if (payload.failed !== false) {
  SPL.state = 'failed';
  SPL.problem = PROBLEMS.has(payload.problem) ? payload.problem : null;
  SPL.failedAt = Date.now();
 } else {
  const tracks = Array.isArray(payload.tracks) ? payload.tracks.slice(0, MAX_ENTRIES) : [];
  const seen = new Set(SPL.ids);
  // `byIndex` lines the pictures that come later up with their songs: index 1 is the first track of the answer.
  const credits = Array.isArray(payload.credits) ? payload.credits : [];
  const byIndex = tracks.map((track, i) => {
   if (track?.identity?.addon?.source !== 'spotify') return null;
   const id = songFromMeta(track), s = Lib.songs.get(id), artists = cleanCredits(credits[i]);
   s.artistName = String(track.artist || '');
   // The artists' ids, so Home's More from and the artist links follow the songs that were liked.
   if (artists.length) s.addonArtists = artists;
   if (!seen.has(id)) { seen.add(id); SPL.ids.push(id); }
   return id;
  });
  SPL.pages.push({answered: payload.query_id, byIndex});
  SPL.next = typeof payload.next === 'string' && payload.next ? payload.next : null;
  if (payload.partial === true) SPL.partial = true;
  // A later page that came back shows the handles work again, so a place lost after this may restart the list once more.
  // The first page alone does not count, or an add-on that always forgets would start the list over and over.
  if (busy.cursor) SPL.restarted = false;
  SPL.state = 'ready';
 }
 redraw();
 return true;
}

/* The pictures of a page of likes. True when the answer was one of them. */
export function onSpotifyLikesArt(payload) {
 if (payload.source !== 'spotify') return false;
 const page = SPL.pages.find(p => p.answered === payload.query_id);
 if (!page) return false;
 for (const cover of payload.covers.slice(0, MAX_ENTRIES)) {
  const path = artPath(cover?.art_url), index = cover?.index;
  const s = Number.isInteger(index) && index >= 1 ? Lib.songs.get(page.byIndex[index - 1]) : null;
  if (!path || !s) continue;
  s.art = path;
  artArrived(path);
 }
 // Covers come one by one: the page is drawn once for those that come together.
 if (page === SPL.pages[0]) SPL.artFirst = true;
 if (!SPL.artTimer) {
  SPL.artTimer = setTimeout(() => { const first = SPL.artFirst; SPL.artTimer = 0; SPL.artFirst = false; redraw(first); }, 120);
  SPL.artTimer.unref?.();
 }
 return true;
}
