/* ---------- Spotify on Home ----------
   The Spotify section of Home (homeServices.js): a More from shelf for each of up to three artists of the Spotify songs played
   in this run, newest played first, filled from the artist's page through the add-on's existing browse. The pages are asked
   for one at a time, only while Spotify's pages can open, and none more for the session once Spotify refuses the sign-in or
   asks Banana to wait. An artist with no releases, or whose page failed, has no shelf. While the listener has not chosen
   "Show my Spotify library", the section also offers that button.
   Above them, while the listener lets Banana show the Spotify library and the add-on lists `home`: Recently played (the
   songs the account played lately, and the albums and playlists they were played from) and Most played, read from Spotify
   with the sign-in the add-on has. See "The account's own listening" below. */
import {SPOTIFY_BROWSE, browseStatus, providerArtistState, requestProviderArtist, spotifyBrowseRound} from '../addons.js';
import {send} from '../host.js';
import {SPOTIFY_LIKES_LINES as SP} from '../logic/appleText.js';
import {artPath} from '../logic/clean.js';
import {fallbackCover} from '../logic/color.js';
import {spotifyId} from '../logic/spotify.js';
import {route} from '../router.js';
import {spotifyLibraryAsk, spotifyLikesAddon} from '../spotifyLikes.js';
import {Lib, addonSong, song, songFromMeta, store} from '../state.js';
import {artHtml} from '../ui/art.js';
import {esc} from '../ui/dom.js';
import {icon} from '../ui/icons.js';
import {artistLinkHtml, spotifyCredits} from '../ui/links.js';
import {renderView} from './index.js';
import {HOME_SHELF_ITEMS, skeletonShelf} from './appleBrowse.js';
import {artistShelfHead, serviceLineHtml, serviceShelfHtml} from './homeServices.js';
import {ctxs, shelfCols} from './shared.js';
import {spotifyArtistFace, spotifyReleaseCard, spotifyReleases} from './spotify.js';

const MAX_ARTISTS = 3;
/* Problems after which no further page is asked for in this session. */
const STOPPING = new Set(['rateLimited', 'signedOut']);
/* One round per sign-in (spotifyBrowseRound in addons.js): another account, or the same one after a sign-out, Turn off or
   Uninstall, starts a new one; an account check does not. A refusal of any Spotify artist page in the round, noted as it
   arrives, also for a page the listener opened, stops the shelves asking until the next round. `asked` holds the pages
   asked for in this round: one an earlier round was refused is asked for again. */
export const SPH = {key: null, stopped: false, asked: new Set()};

const refOf = id => 'spotify:artist:' + id;
/* The first credited artist of each Spotify song played in this run, each once, newest played first. */
export function playedArtists() {
 const out = [], seen = new Set();
 for (const id of store.recent) {
  const s = song(id);
  if (!s || !addonSong(s) || s.identity?.addon?.source !== 'spotify') continue;
  const artist = spotifyCredits(s)[0];
  if (!artist || seen.has(artist.id)) continue;
  seen.add(artist.id);
  out.push(artist);
  if (out.length === MAX_ARTISTS) break;
 }
 return out;
}

/* Asks for the next artist page that is wanted, unless one is on its way already. */
function pump(artists) {
 if (SPOTIFY_BROWSE.refusedIn === SPH.key) SPH.stopped = true;
 if (SPH.stopped) return;
 const refs = artists.map(a => refOf(a.id));
 const states = refs.map(ref => providerArtistState('spotify', ref));
 const refusedBefore = (e, i) => e?.state === 'failed' && STOPPING.has(e.problem) && !SPH.asked.has(refs[i]);
 if (states.some(e => e?.state === 'loading')) return;
 const i = states.findIndex((e, n) => !e || refusedBefore(e, n));
 if (i < 0) return;
 SPH.asked.add(refs[i]);
 requestProviderArtist('spotify', refs[i], !!states[i]);
}

function shelfOf(artist, n) {
 const entry = providerArtistState('spotify', refOf(artist.id));
 if (entry?.state !== 'done') return '';
 const releases = spotifyReleases(entry).slice(0, HOME_SHELF_ITEMS);
 if (!releases.length) return '';
 const key = 'spm:' + artist.id, name = String(entry.artist?.name || artist.name);
 return serviceShelfHtml({
  id: 'spsh' + n, key, title: 'More from ' + name, cols: shelfCols, cards: releases.map(spotifyReleaseCard),
  head: artistShelfHead({route: 'spotifyArtist', id: artist.id, key, by: 'More from', name, face: spotifyArtistFace(entry, artist.id)})
 });
}

/* ---------- The account's own listening (the add-on's `home` shelves) ----------
   Recently played and Most played come from what Spotify keeps about the account, so they are asked for only while the
   listener lets Banana show the Spotify library, from an add-on that lists `home`, once per sign-in round, one shelf at a
   time. A shelf that fails (Spotify refused the sign-in's rights to it, asked Banana to wait, or did not answer) stays away
   for the round: nothing is asked again until the next sign-in or start. Hiding the library drops what came. A song on a
   row plays from there, and the rest of the row follows it, the songs before it in the next round, as with Top songs. */
const HISTORY = [['recent', 'Recently played'], ['top', 'Your most played']];
const HISTORY_TIMEOUT_MS = 17000;
const HISTORY_SONGS = 20;
const HISTORY_ROWS = 1;
export const SPX = {key: null, shelves: new Map(), busy: null, artTimer: 0};

const historyAddon = () => { const addon = spotifyLikesAddon(); return addon && addon.capabilities.includes('home') ? addon : null; };
const redraw = () => { if (route.name === 'home') renderView({keepFocus: true}); };

/* The round of the account's listening: the sign-in round while the library may show, or none. */
function historyRound(key) {
 const on = key && historyAddon() ? key : null;
 if (on === SPX.key) return on;
 if (SPX.busy) clearTimeout(SPX.busy.timer);
 if (SPX.artTimer) clearTimeout(SPX.artTimer);
 Object.assign(SPX, {key: on, shelves: new Map(), busy: null, artTimer: 0});
 return on;
}

/* After every `addons` and `settings` message: a sign-out, another account or hiding the library drops what came at once,
   also while Home is not open. */
export function syncSpotifyHome() {
 const was = SPX.key, asked = spotifyLibraryAsk();
 historyRound(browseStatus('spotify') === 'ready' ? spotifyBrowseRound() : null);
 // Show or Hide my Spotify library, pressed on Home or anywhere else: Home loses the button and gets the rows, or the reverse.
 if (SPX.key !== was || spotifyLibraryAsk() !== asked) redraw();
}

function askHistory() {
 if (!SPX.key || SPX.busy) return;
 const next = HISTORY.find(([name]) => !SPX.shelves.has(name));
 if (!next) return;
 const name = next[0];
 const entry = {state: 'loading', tracks: [], rows: [], art: [], answered: null};
 SPX.shelves.set(name, entry);
 const request = send('providerHome', {source: 'spotify', shelf: name});
 if (request === null || request === undefined) { entry.state = 'failed'; return; }
 const busy = SPX.busy = {name, request, timer: 0};
 busy.timer = setTimeout(() => {
  if (SPX.busy !== busy) return;
  SPX.busy = null;
  entry.state = 'failed';
  redraw();
 }, HISTORY_TIMEOUT_MS);
 busy.timer.unref?.();
}

/* A `providerHome` answer for Spotify. True when it was one of these shelves. */
export function onSpotifyHome(payload) {
 const busy = SPX.busy;
 if (!payload || typeof payload !== 'object' || payload.source !== 'spotify' || !busy || payload.query_id !== busy.request || payload.shelf !== busy.name) return false;
 clearTimeout(busy.timer);
 SPX.busy = null;
 const entry = SPX.shelves.get(busy.name);
 if (payload.failed !== false) entry.state = 'failed';
 else {
  entry.state = 'done';
  entry.answered = payload.query_id;
  entry.tracks = Array.isArray(payload.tracks) ? payload.tracks.slice(0, 50) : [];
  entry.rows = Array.isArray(payload.rows) ? payload.rows.slice(0, HISTORY_ROWS) : [];
 }
 redraw();
 return true;
}

/* Pictures of a shelf: `index` 1 is its first song, then its albums and playlists. True when it was one. */
export function onSpotifyHomeArt(payload) {
 const entry = payload?.source === 'spotify' && [...SPX.shelves.values()].find(e => e.answered !== null && e.answered === payload.query_id);
 if (!entry) return false;
 for (const cover of (Array.isArray(payload.covers) ? payload.covers : []).slice(0, 120)) {
  const path = artPath(cover?.art_url), index = cover?.index;
  if (path && Number.isInteger(index) && index >= 1) entry.art[index] = path;
 }
 if (!SPX.artTimer) {
  SPX.artTimer = setTimeout(() => { SPX.artTimer = 0; redraw(); }, 120);
  SPX.artTimer.unref?.();
 }
 return true;
}

/* The page's songs for the tracks of a shelf, each once, in the shelf's order. */
function historySongs(entry) {
 const seen = new Set();
 return entry.tracks.flatMap((track, i) => {
  if (track?.identity?.addon?.source !== 'spotify') return [];
  const id = songFromMeta(track), s = Lib.songs.get(id);
  s.artistName = String(track.artist || '');
  if (entry.art[1 + i]) s.art = entry.art[1 + i];
  if (seen.has(id)) return [];
  seen.add(id);
  return [id];
 });
}
function historySongCard(id, name) {
 const s = song(id);
 return '<div class="card" data-song="' + esc(id) + '"><button class="open" data-act="playTop" data-ctx="spx:' + name + '" data-id="' + esc(id) + '" data-fk="spx:' + name + ':' + esc(id) + '" aria-label="Play ' + esc(s.title) + '">' + artHtml({cover: fallbackCover(s.title || id), art: s.art}) + '<span class="hoverplay" aria-hidden="true">' + icon('play') + '</span></button><span class="t">' + esc(s.title) + '</span><span class="s">' + artistLinkHtml(s) + '</span></div>';
}
function historySongShelf(name, title) {
 const entry = SPX.shelves.get(name);
 if (entry?.state !== 'done') return '';
 const ids = historySongs(entry).slice(0, HISTORY_SONGS);
 if (!ids.length) return '';
 const key = 'spx:' + name;
 ctxs.set(key, {key, ids, src: {kind: 'spotifyHome', id: 'spotify-home-' + name, title}});
 // The play context rides on each song's button, not on a wrapper: a wrapper would make the shelf a first child and take
 // its top margin away.
 return serviceShelfHtml({id: 'spx' + name, key, title, cols: shelfCols, cards: ids.map(id => historySongCard(id, name))});
}
/* The albums and playlists the recent songs were played from, under the add-on's own title. */
function historyRowShelf() {
 const entry = SPX.shelves.get('recent');
 if (entry?.state !== 'done' || !entry.rows.length) return '';
 const row = entry.rows[0], first = 1 + entry.tracks.length;
 const cards = (Array.isArray(row?.collections) ? row.collections : []).slice(0, HOME_SHELF_ITEMS).flatMap((col, i) => {
  const playlist = col?.kind === 'playlist', key = spotifyId(col?.id, playlist ? 'playlist' : 'album');
  return key ? [spotifyReleaseCard({...col, key, route: playlist ? 'spotifyPlaylist' : 'spotifyAlbum', at: first + i, art: entry.art[first + i]})] : [];
 });
 const title = String(row?.title || '').trim();
 return cards.length && title ? serviceShelfHtml({id: 'spxrows', key: 'spx:rows', title, cols: shelfCols, cards}) : '';
}
function historyHtml() {
 askHistory();
 const recent = historySongShelf('recent', HISTORY[0][1]);
 return recent + historyRowShelf() + historySongShelf('top', HISTORY[1][1]);
}
const historyLoading = () => [...SPX.shelves.values()].some(e => e.state === 'loading');

export function spotifyHomeDraw() {
 if (browseStatus('spotify') !== 'ready') { historyRound(null); return null; }
 const key = spotifyBrowseRound();
 if (key !== SPH.key) Object.assign(SPH, {key, stopped: false, asked: new Set()});
 historyRound(key);
 const history = historyHtml();
 const artists = playedArtists();
 pump(artists);
 const shelves = artists.map(shelfOf).filter(Boolean);
 const loading = (!SPH.stopped && artists.some(a => providerArtistState('spotify', refOf(a.id))?.state === 'loading')) || historyLoading();
 let body = history + shelves.join('');
 // Until the first shelf is there, one placeholder holds its place.
 if (!body && loading) body = skeletonShelf('spshk', artists.length ? 'More from ' + artists[0].name : HISTORY[0][1]);
 if (spotifyLibraryAsk()) body += serviceLineHtml('Your Spotify playlists and liked songs can show in Banana too.', 'showSpotifyLibrary', SP.show);
 return body ? {body, busy: loading} : null;
}
