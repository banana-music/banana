/* ---------- Spotify on Home ----------
   The Spotify section of Home (homeServices.js), full right after connecting: the newest liked songs, the account's
   playlists where Banana reads them, and a More from shelf for each of up to three artists. Those are the artists of the
   Spotify songs played in this run, newest played first, and then the artists of the newest liked songs.
   Everything is asked for one after another, and only while Spotify's pages can open: the first page of the liked songs,
   which Liked songs shows too, and then the artist pages. When Spotify asks Banana to wait, nothing more is asked for
   until the wait has run out (WAIT_MS) or the listener presses Try again. Once it refuses the sign-in, nothing more is asked
   for in the session until Try again or a new sign-in. An artist with no releases, or whose page failed,
   has no shelf. Nothing is asked for on its own before the listener has chosen "Show my Spotify library", the artist pages
   included: these requests go with the listener's sign-in, and nobody who updated from a Banana without them was asked.
   Until then the section only offers that button. With a library to read, the section always says something: placeholders,
   shelves, or one line with a button. */
import {SPOTIFY_BROWSE, browseStatus, providerArtistState, requestProviderArtist, spotifyBrowseRound} from '../addons.js';
import {SPOTIFY_LIKES_LINES as SP} from '../logic/appleText.js';
import {SPL, ensureSpotifyLikes, retrySpotifyLikes, spotifyLibraryAsk, spotifyLibraryChosen, spotifyLikesOn} from '../spotifyLikes.js';
import {wantSpotifyCovers} from '../spotifyCovers.js';
import {spotifyPlaylists, spotifyPlaylistsAddon} from '../spotifyPlaylists.js';
import {fallbackCover} from '../logic/color.js';
import {plural} from '../logic/util.js';
import {route} from '../router.js';
import {addonSong, song, store} from '../state.js';
import {artHtml, songCover} from '../ui/art.js';
import {esc} from '../ui/dom.js';
import {icon} from '../ui/icons.js';
import {artistLinkHtml, spotifyCredits} from '../ui/links.js';
import {renderView} from './index.js';
import {spotifyLikesCtx} from './library.js';
import {HOME_SHELF_ITEMS, skeletonShelf} from './appleBrowse.js';
import {artistShelfHead, serviceLineHtml, serviceRows, serviceShelfHtml} from './homeServices.js';
import {ctxs, overflowBtn, shelfCols} from './shared.js';
import {spotifyArtistFace, spotifyReleaseCard, spotifyReleases} from './spotify.js';

const MAX_ARTISTS = 3;
/* How long the section waits when Spotify asks Banana to slow down. The add-on keeps to a longer time that Spotify names. */
export const WAIT_MS = 5 * 60 * 1000;
/* Problems after which no further page is asked for: until the wait is over, or in this session. */
const STOPPING = new Set(['rateLimited', 'signedOut']);
/* Problems of the liked songs after which the artist pages would only be refused too. */
const LIKES_STOPPING = new Set([...STOPPING, 'offline']);
/* One round per sign-in (spotifyBrowseRound in addons.js): another account, or the same one after a sign-out, Turn off or
   Uninstall, starts a new one; an account check does not. A refusal of any Spotify artist page in the round, noted as it
   arrives, also for a page the listener opened, stops the shelves asking until the next round. `asked` holds the pages
   asked for in this round: one an earlier round was refused is asked for again. `again` is set by Try again, after which
   every page that failed before is asked for once more. */
export const SPH = {key: null, stopped: false, asked: new Set(), again: false, timer: 0};

const refOf = id => 'spotify:artist:' + id;
/* The first credited artist of each Spotify song played in this run, newest played first, and then of the newest liked songs:
   each once, three at most. */
export function homeArtists() {
 const out = [], seen = new Set();
 for (const id of [...store.recent, ...(spotifyLikesOn() ? SPL.ids : [])]) {
  const s = song(id);
  if (!s || !addonSong(s) || s.identity?.addon?.source !== 'spotify') continue;
  // A song kept from an earlier day (logic/recentSongs.js) counts once it plays again, or as a liked song.
  if (s.playedBefore && !(spotifyLikesOn() && SPL.ids.includes(id))) continue;
  const artist = spotifyCredits(s)[0];
  if (!artist || seen.has(artist.id)) continue;
  seen.add(artist.id);
  out.push(artist);
  if (out.length === MAX_ARTISTS) break;
 }
 return out;
}

/* What the artist pages wait for: the liked songs come first, and say who is asked for. */
function likesFirst() {
 if (!spotifyLikesOn()) return false;
 ensureSpotifyLikes();
 return SPL.state === 'loading' && !SPL.pages.length;
}
/* A failure of the first page. A later one is Liked songs' own matter: the shelf has its songs by then. */
const likesFailed = () => spotifyLikesOn() && SPL.state === 'failed' && !SPL.pages.length;
/* Nothing more is asked for until Try again, or until Liked songs could be read there. */
const halted = () => SPH.stopped || (likesFailed() && LIKES_STOPPING.has(SPL.problem));

/* A wait that Spotify asked for has run out: what it held back is wanted again. Until then Home is drawn again at its end. */
function endWait() {
 const likes = likesFailed() && SPL.problem === 'rateLimited' ? SPL.failedAt : 0;
 const pages = SPOTIFY_BROWSE.refusedIn === SPH.key ? SPOTIFY_BROWSE.waitSince : 0;
 clearTimeout(SPH.timer); SPH.timer = 0;
 if (!likes && !pages) return;
 const left = Math.min(WAIT_MS, Math.max(likes, pages) + WAIT_MS - Date.now());
 if (left > 0) {
  SPH.timer = setTimeout(() => { SPH.timer = 0; if (route.name === 'home') renderView({keepFocus: true}); }, left);
  SPH.timer.unref?.();
  return;
 }
 if (likes) retrySpotifyLikes();
 if (pages) { SPOTIFY_BROWSE.refusedIn = null; Object.assign(SPH, {stopped: false, asked: new Set(), again: false}); }
}

/* Asks for the next artist page that is wanted, unless one is on its way already. Not while a Listen together session is
   followed: its songs come first, and they spend the same limit at Spotify. */
function pump(artists) {
 if (SPOTIFY_BROWSE.refusedIn === SPH.key) SPH.stopped = true;
 if (halted() || SPOTIFY_BROWSE.following) return;
 const refs = artists.map(a => refOf(a.id));
 const states = refs.map(ref => providerArtistState('spotify', ref));
 const refusedBefore = (e, i) => e?.state === 'failed' && (SPH.again || STOPPING.has(e.problem)) && !SPH.asked.has(refs[i]);
 if (states.some(e => e?.state === 'loading')) return;
 const i = states.findIndex((e, n) => !e || refusedBefore(e, n));
 if (i < 0) return;
 SPH.asked.add(refs[i]);
 // Home's own read waits out a slow-down in the host. A page Try again asks for once more goes to the add-on; one Home
 // asks for the first time stays Home's own, also after a Try again.
 requestProviderArtist('spotify', refs[i], !!states[i], !(SPH.again && states[i]?.state === 'failed'));
}

/* Try again: what failed is asked for once more, one after another as before. */
export function retrySpotifyHome() {
 if (likesFailed()) retrySpotifyLikes();
 SPOTIFY_BROWSE.refusedIn = null;
 Object.assign(SPH, {stopped: false, asked: new Set(), again: true});
 renderView({keepFocus: true});
}

/* ---------- Shelves ---------- */

const seeAllLikes = '<button class="linkbtn" data-act="likedFilter" data-filter="spotify" data-fk="see:sp:likes" aria-label="See all Liked songs on Spotify">See all</button>';
function likedCard(id) {
 const s = song(id);
 return s ? '<div class="card" data-song="' + esc(id) + '"><button class="open" data-act="playTop" data-ctx="' + spotifyLikesCtx().key + '" data-id="' + esc(id) + '" data-fk="spl:' + esc(id) + '" aria-label="Play ' + esc(s.title) + '">' + artHtml(songCover(id)) + '<span class="hoverplay" aria-hidden="true">' + icon('play') + '</span></button>' + overflowBtn(s.title, 'cardmore') + '<span class="t">' + esc(s.title) + '</span><span class="s">' + artistLinkHtml(s) + '</span></div>' : '';
}
/* The newest liked songs. A song plays on through all of them, as on Liked songs. */
function likedShelf() {
 if (!spotifyLikesOn() || !SPL.ids.length) return '';
 const ctx = spotifyLikesCtx();
 ctxs.set(ctx.key, ctx);
 return serviceShelfHtml({id: 'spshl', key: 'spl', title: 'Liked songs', cols: shelfCols, cards: SPL.ids.slice(0, HOME_SHELF_ITEMS).map(likedCard).filter(Boolean), extra: seeAllLikes});
}
/* The account's playlists, which the sidebar has read already. There are none while Banana doesn't read playlists. */
function playlistsShelf() {
 if (!spotifyPlaylistsAddon()) return '';
 const cards = spotifyPlaylists().slice(0, HOME_SHELF_ITEMS).map(({item, id, art, quad}) => {
  const title = String(item.title || ''), open = ' data-act="go" data-route="spotifyPlaylist" data-id="' + esc(id) + '"';
  const count = Number.isInteger(item.trackCount) && item.trackCount > 0 ? plural(item.trackCount, 'song', 'songs') : '';
  return '<div class="card"><button class="open"' + open + ' data-fk="spp:' + esc(id) + '" aria-label="Open ' + esc(title) + '">' + artHtml({cover: fallbackCover(id), art, quad}) + '</button><button class="t"' + open + ' tabindex="-1">' + esc(title) + '</button><span class="s">' + esc(count) + '</span></div>';
 });
 return cards.length ? serviceShelfHtml({id: 'spshp', key: 'spp', title: 'Your playlists', cols: shelfCols, cards}) : '';
}

function shelfOf(artist, n) {
 const entry = providerArtistState('spotify', refOf(artist.id)), key = 'spm:' + artist.id;
 const head = (name, face) => artistShelfHead({route: 'spotifyArtist', id: artist.id, key, by: 'More from', name, face});
 // A page that is still to come has its place held, so nothing moves when it is there. One that isn't asked for has none.
 if (!entry || entry.state === 'loading') return halted() || (!entry && SPOTIFY_BROWSE.following) ? '' : skeletonShelf('spshk' + n, 'More from ' + artist.name, false, head(artist.name, spotifyArtistFace({art: []}, artist.id)));
 if (entry.state !== 'done') return '';
 const releases = spotifyReleases(entry).slice(0, HOME_SHELF_ITEMS);
 if (!releases.length) return '';
 const name = String(entry.artist?.name || artist.name);
 return serviceShelfHtml({
  id: 'spsh' + n, key, title: 'More from ' + name, cols: shelfCols, cards: releases.map(spotifyReleaseCard),
  head: head(name, spotifyArtistFace(entry, artist.id))
 });
}

/* One line under the shelves when something is missing from them, with what the listener can do about it. */
function failedLine(some, artists) {
 const refused = artists.map(a => providerArtistState('spotify', refOf(a.id))).filter(e => e?.state === 'failed').map(e => e.problem);
 const problem = likesFailed() ? SPL.problem : SPH.stopped ? refused.find(p => STOPPING.has(p)) : null;
 // An artist page that failed on its own only counts when there is nothing else to show.
 if (!likesFailed() && !SPH.stopped && (some || !refused.some(p => p !== 'notFound'))) return '';
 if (problem === 'signedOut') return serviceLineHtml(SP.signedOut, 'appleSettings', 'Open Settings', 'spsh:settings', '<button class="btn ghost" data-act="spotifyHomeRetry" data-fk="spsh:retry">Try again</button>');
 const why = Object.hasOwn(SP, problem || '') ? SP[problem] : likesFailed() ? SP.failed : some ? 'Couldn\'t load the rest of Spotify.' : 'Couldn\'t load Spotify.';
 return serviceLineHtml(why, 'spotifyHomeRetry', 'Try again', 'spsh:retry');
}

export function spotifyHomeDraw() {
 const status = browseStatus('spotify');
 // The add-on starts, or checks its account: what was let in before is on its way.
 if (status === 'checking' && spotifyLibraryChosen()) return {body: skeletonShelf('spshl', 'Liked songs'), busy: true};
 if (status !== 'ready') return null;
 // An add-on from before the library has nothing to choose, so it gets no section.
 if (!spotifyLibraryChosen()) {
  SPOTIFY_BROWSE.home = [];
  return spotifyLibraryAsk() ? {body: serviceLineHtml('Your Spotify playlists and liked songs can show in Banana too.', 'showSpotifyLibrary', SP.show), busy: false} : null;
 }
 const key = spotifyBrowseRound();
 if (key !== SPH.key) Object.assign(SPH, {key, stopped: false, asked: new Set(), again: false});
 endWait();
 const waiting = likesFirst(), artists = homeArtists();
 // Before the next page is asked for, which may drop an old one (dropPages in addons.js).
 SPOTIFY_BROWSE.home = artists.map(a => refOf(a.id));
 if (!waiting) pump(artists);
 wantSpotifyCovers();
 // The artists change with what is played, so their shelves keep their places by number and not by artist.
 const shelves = [{key: 'likes', title: 'Liked songs', html: waiting ? skeletonShelf('spshl', 'Liked songs') : likedShelf()}, {key: 'playlists', title: 'Your playlists', html: playlistsShelf()},
  ...artists.map((a, n) => ({key: 'more' + n, title: 'More from ' + a.name, html: shelfOf(a, n)}))].filter(s => s.html);
 const drawn = serviceRows('spotify', shelves, {tail: failedLine(shelves.length > 0, artists)});
 let body = drawn.body;
 // An add-on that lists no library: Home's own line points to Search then (home.js).
 // The same while a followed session holds the shelves back and nothing else is there.
 if (!body && (!spotifyLikesOn() || (SPOTIFY_BROWSE.following && artists.length))) return null;
 // Nothing liked and nothing played: the way in is Search.
 if (!body) body = serviceLineHtml('Nothing from Spotify here yet. Play a song and its artist shows here.', 'focusSearch', 'Search', 'spsh:search');
 return {...drawn, body, busy: waiting || (!halted() && artists.some(a => providerArtistState('spotify', refOf(a.id))?.state === 'loading'))};
}
