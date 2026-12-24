import {appleConnected, appleTrackId} from './apple.js';
import {A, live, send} from './host.js';
import {WIRE, cleanArtistFailed, cleanArtistPage, cleanTrackArtists} from './logic/appleWire.js';
import {APPLE_ID, identKey} from './logic/clean.js';
import {onPlayerChange} from './player/nowplaying.js';
import {go, route} from './router.js';
import {Lib} from './state.js';
import {linkRowArtists} from './views/appleBrowse.js';
import {renderView} from './views/index.js';

/* ---------- Apple Music artist pages in the page ----------
   One entry per artist the page asked for, kept by catalog id: its state, name, songs, albums, latest release, similar artists,
   the release years of songs and the artist's picture. An entry belongs to
   the request it sent. AA.pending maps the message id of each request still waiting to its entry; an id is in there only until
   its page settles (page, failure or timeout), so a late answer for it has no entry to change. Its pictures come by token
   (ui/artRegistry.js). Helper text never reaches this file: the host sends closed enums and plain metadata. */

export const ARTIST_CACHE_LIMIT = 8;
export const ARTIST_TIMEOUT_MS = 15000;

export const AA = {cache: new Map(), pending: new Map()};
export const appleArtistOf = id => AA.cache.get(id) || null;

/* The names artists were shown under, so a page that cannot open still says whose it is and can search for them. */
const names = new Map();
const NAMES_MAX = 4096;
export function noteArtistName(id, name) {
 if (!name) return;
 if (names.size >= NAMES_MAX) names.clear();
 names.set(id, name);
}
/* A song with one artist leaves that artist unnamed in its credit: the song's own artist line is the name. */
function artistNameOf(id) {
 if (names.has(id)) return names.get(id);
 for (const s of Lib.songs.values()) {
  const credit = s.apple && Array.isArray(s.appleArtists) ? s.appleArtists.find(c => c.id === id) : null;
  if (credit) return credit.name || (s.appleArtists.length === 1 && s.artistName) || '';
 }
 return '';
}

const repaint = () => { if (route.name === 'appleArtist' || route.name === 'search') renderView({keepFocus: true}); };
// Artist links also show on Apple Music list pages (Recently played, a playlist, an album): those redraw when links arrive.
const repaintLinks = () => { if (route.name === 'appleList') renderView({keepFocus: true}); else repaint(); };

function retire(entry) {
 if (!entry) return;
 clearTimeout(entry.timer); entry.timer = 0;
 if (entry.id !== null && AA.pending.get(entry.id) === entry) AA.pending.delete(entry.id);
}
function settle(entry, state, error = null) {
 retire(entry);
 entry.state = state; entry.error = error;
 if (entry.playFromSearch === route) {
  delete entry.playFromSearch;
  if (state === 'done' && entry.songs.length) A.playList(entry.songs,0,{kind:'appleArtist',id:entry.key,title:entry.name||''},false);
  else go({name:'appleArtist',id:entry.key});
 }
 repaint();
}
function remember(entry) {
 AA.cache.delete(entry.key);
 AA.cache.set(entry.key, entry);
 while (AA.cache.size > ARTIST_CACHE_LIMIT) {
  const [oldest] = AA.cache.keys();
  retire(AA.cache.get(oldest)); AA.cache.delete(oldest);
 }
}

/* The credits the host named, by the song's catalog id. They can arrive before the page holds the song, or before it knows
   the song is Apple's, and the song takes them when it gets here (appleTrackId). */
const credits = new Map(), albums = new Map();
const CREDITS_MAX = 4096;
export function applyAppleCredits(s) {
 const catalog = s && s.identity && s.identity.catalog;
 const known = catalog === undefined ? undefined : credits.get(catalog);
 if (known && s.appleArtists === undefined) s.appleArtists = known;
 if (albums.has(catalog) && s.appleAlbum === undefined) s.appleAlbum = albums.get(catalog);
}

/* Every page goes when the account is not connected: its songs and pictures belong to that account. */
export function dropAppleArtists() {
 for (const entry of AA.cache.values()) retire(entry);
 AA.cache.clear(); AA.pending.clear();
}
/* After a sign out or a new account generation the host forgets the artists it named, so the page stops linking them: the
   player and any page drawing those songs show their artists as plain text until the host names them again. */
export function forgetArtistLinks() {
 credits.clear(); albums.clear();
 // The album and latest release references on a cached artist page belong to the same generation: a kept one would open
 // nothing, so those cards go back to plain, unopenable covers until the artist is read again.
 let any = false;
 for (const entry of AA.cache.values()) {
  for (const a of entry.albums || []) if (a.ref) { a.ref = null; any = true; }
  if (entry.latest && entry.latest.ref) { entry.latest.ref = null; any = true; }
  entry.singles = null;
  entry.appearsOn = null;
 }
 for (const s of Lib.songs.values()) if (s.apple && (s.appleArtists !== undefined || s.appleAlbum !== undefined)) { delete s.appleArtists; delete s.appleAlbum; any = true; }
 if (any) { onPlayerChange({repaintOnly: true}); repaintLinks(); }
 return any;
}

/* Sends one artist request and starts its entry. Asking again for the same artist starts it over. The caller draws the page.
   It never waits for ever: the entry ends with a message after ARTIST_TIMEOUT_MS. */
export function requestAppleArtist(id) {
 if (!live || !appleConnected() || typeof id !== 'string' || !APPLE_ID.test(id)) return;
 const old = AA.cache.get(id), known = artistNameOf(id) || (old && (old.name || old.known)) || '';
 retire(old);
 const entry = {key: id, known, id: null, state: 'failed', error: 'unavailable', name: '', songs: [], albums: [], latest: null, singles: null, appearsOn: null, similar: [], years: new Map(), art: undefined, banner: undefined, logo: undefined, motion: false, hasBanner: false, timer: 0};
 remember(entry);
 const rid = send(WIRE.in.artist, {[WIRE.field.artist]: id});
 if (!Number.isSafeInteger(rid)) return;
 entry.id = rid; entry.state = 'loading'; entry.error = null;
 AA.pending.set(rid, entry);
 entry.timer = setTimeout(() => { if (AA.pending.get(rid) === entry) settle(entry, 'failed', 'timeout'); }, ARTIST_TIMEOUT_MS);
}
export const retryAppleArtist = requestAppleArtist;

/* The host no longer holds this artist (it forgot it after its cap): no song links to it any more, so no link sends a request
   that cannot work. Its name in a credit line becomes plain text; the song's other artists keep their links. Any later answer
   that names the artist, such as a search for the name, brings them back. */
function forgetArtistLink(artist) {
 let any = false;
 for (const [song, list] of credits) if (list.some(c => c.id === artist)) credits.delete(song);
 for (const s of Lib.songs.values()) {
  if (!s.apple || !Array.isArray(s.appleArtists) || !s.appleArtists.some(c => c.id === artist)) continue;
  // The credit stays, without its id, so an unnamed sole artist does not take over a line of several.
  s.appleArtists = s.appleArtists.map(c => c.id === artist ? {id: null, name: c.name} : c);
  if (!s.appleArtists.some(c => c.id)) delete s.appleArtists;
  any = true;
 }
 if (any) onPlayerChange({repaintOnly: true});
}

/* Called when an artist page is drawn. An artist with no entry (never asked, or pushed out of the cache) is asked now, and so is
   a failed one when the page got here by navigating, so Back never shows a stale failure: the host may have named the artist
   since. A page redrawn for any other reason leaves the entry as it is. */
export function ensureAppleArtist(id, navigated) {
 if (!live || !appleConnected()) return;
 const entry = AA.cache.get(id);
 if (!entry || (navigated && entry.state === 'failed')) requestAppleArtist(id);
}

const pendingFor = request => Number.isSafeInteger(request) && AA.pending.has(request) ? AA.pending.get(request) : null;

export function onAppleArtistPage(p) {
 if (!appleConnected()) return;
 const a = cleanArtistPage(p);
 const entry = a && pendingFor(a.request);
 if (!entry) return;
 // The page must be the artist that was asked for: another artist's page is no answer, so it never takes this route.
 if (a.artist !== entry.key) { settle(entry, 'failed', 'unavailable'); return; }
 entry.name = a.name;
 noteArtistName(a.artist, a.name);
 for (const o of a.similar) noteArtistName(o.id, o.name);
 entry.songs = a.songs.map(appleTrackId);
 entry.playSongs = a.playExcluded ? entry.songs.filter((_, i) => !a.playExcluded.has(a.songs[i].identity.catalog)) : entry.songs;
 entry.albums = a.albums;
 entry.latest = a.latest;
 entry.singles = a.singles || null;
 entry.appearsOn = a.appearsOn || null;
 entry.similar = a.similar;
 entry.years = a.years;
 entry.motion = a.motion === true;
 entry.hasBanner = a.banner === true;
 settle(entry, 'done');
}
export function onAppleArtistFailed(p) {
 if (!appleConnected()) return;
 const f = cleanArtistFailed(p);
 const entry = f && pendingFor(f.request);
 if (!entry) return;
 const error = f.code === 'appleBusy' ? 'busy' : f.code === 'notFound' ? 'notFound' : f.code === 'notListed' ? 'notListed' : 'unavailable';
 if (error === 'notListed') forgetArtistLink(entry.key);
 settle(entry, 'failed', error);
}

/* The credited artists of songs the page has. Only a song the page holds as an Apple song takes them; each credited name
   then links to its own artist page wherever the song is drawn (see creditSegments in logic/artistCredits.js). */
export function onAppleTrackArtists(p) {
 if (!appleConnected()) return;
 let changed = false;
 const linked = new Set();
 for (const {id, artists, album} of cleanTrackArtists(p)) {
  // An artist the host named again is open to ask for again: a page that ended as out of date starts over.
  for (const c of artists) {
   noteArtistName(c.id, c.name);
   const held = AA.cache.get(c.id);
   if (held && held.state === 'failed' && held.error === 'notListed') { AA.cache.delete(c.id); changed = true; }
  }
  if (credits.size >= CREDITS_MAX) { credits.clear(); albums.clear(); }
  credits.set(id, artists);
  if (album) albums.set(id, album);
  const sid = Lib.byIdent.get(identKey({catalog: id})), s = sid === undefined ? null : Lib.songs.get(sid);
  // A catalog song the queue named before the page heard Apple was on is Apple's all the same.
  if (s && s.transient) s.apple = true;
  if (!s || !s.apple) continue;
  if (album && s.appleAlbum?.id !== album.id) { s.appleAlbum = album; changed = true; linked.add(sid); }
  const key = artists.map(c => c.id + '=' + (c.name || '')).join('|');
  if (Array.isArray(s.appleArtists) && s.appleArtists.map(c => c.id + '=' + (c.name || '')).join('|') === key) continue;
  s.appleArtists = artists; changed = true; linked.add(sid);
 }
 if (!changed) return;
 onPlayerChange({repaintOnly: true});
 if (route.name === 'library' || route.name === 'liked') linkRowArtists(linked); else repaintLinks();
}
