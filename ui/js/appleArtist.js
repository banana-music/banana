import {appleConnected, appleTrackId, setThumb} from './apple.js';
import {A, live, send} from './host.js';
import {WIRE, cleanArtistArt, cleanArtistFailed, cleanArtistPage, cleanTrackArtists} from './logic/appleWire.js';
import {APPLE_ID, identKey} from './logic/clean.js';
import {onPlayerChange} from './player/nowplaying.js';
import {go, route} from './router.js';
import {Lib} from './state.js';
import {renderView} from './views/index.js';

/* ---------- Apple Music artist pages in the page ----------
   One entry per artist the page asked for, kept by catalog id: its state, name, songs, albums, latest release, similar artists,
   the release years of songs and the artist's picture. An entry belongs to
   the request it sent. AA.pending maps the message id of each request still waiting to its entry; an id is in there only until
   its page settles (page, failure or timeout), so a late answer for it has no entry to change. Pictures name the request they
   follow and the item they are for, and anything else is dropped, so a late picture for a replaced or pushed out page never
   lands on another page. Helper text never reaches this file: the host sends closed enums and plain metadata. */

export const ARTIST_CACHE_LIMIT = 8;
export const ARTIST_TIMEOUT_MS = 15000;
export const ARTIST_ART_REPAINT_MS = 150;

export const AA = {cache: new Map(), pending: new Map(), artTimer: 0};
export const appleArtistOf = id => AA.cache.get(id) || null;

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

/* Every page goes when the account is not connected: its songs and pictures belong to that account. */
export function dropAppleArtists() {
 for (const entry of AA.cache.values()) retire(entry);
 AA.cache.clear(); AA.pending.clear();
 clearTimeout(AA.artTimer); AA.artTimer = 0;
}
/* After a sign out or a new account generation the host forgets the artists it named, so the page stops linking them: the
   player and any page drawing those songs show their artists as plain text until the host names them again. */
export function forgetArtistLinks() {
 // The album and latest release references on a cached artist page belong to the same generation: a kept one would open
 // nothing, so those cards go back to plain, unopenable covers until the artist is read again.
 let any = false;
 for (const entry of AA.cache.values()) {
  for (const a of entry.albums || []) if (a.ref) { a.ref = null; any = true; }
  if (entry.latest && entry.latest.ref) { entry.latest.ref = null; any = true; }
 }
 for (const s of Lib.songs.values()) if (s.apple && s.appleArtists !== undefined) { delete s.appleArtists; any = true; }
 if (any) { onPlayerChange({repaintOnly: true}); repaintLinks(); }
 return any;
}

/* Sends one artist request and starts its entry. Asking again for the same artist starts it over. The caller draws the page.
   It never waits for ever: the entry ends with a message after ARTIST_TIMEOUT_MS. */
export function requestAppleArtist(id) {
 if (!live || !appleConnected() || typeof id !== 'string' || !APPLE_ID.test(id)) return;
 retire(AA.cache.get(id));
 const entry = {key: id, id: null, state: 'failed', error: 'unavailable', name: '', songs: [], albums: [], latest: null, similar: [], years: new Map(), art: undefined, banner: undefined, logo: undefined, timer: 0};
 remember(entry);
 const rid = send(WIRE.in.artist, {[WIRE.field.artist]: id});
 if (!Number.isSafeInteger(rid)) return;
 entry.id = rid; entry.state = 'loading'; entry.error = null;
 AA.pending.set(rid, entry);
 entry.timer = setTimeout(() => { if (AA.pending.get(rid) === entry) settle(entry, 'failed', 'timeout'); }, ARTIST_TIMEOUT_MS);
}
export const retryAppleArtist = requestAppleArtist;

/* The host no longer holds this artist (it forgot it after its cap): no song links to it any more, so no link sends a request
   that cannot work. Its name in a credit line becomes plain text; the song's other artists keep their links. Searching for a
   song of the artist names it again. */
function forgetArtistLink(artist) {
 let any = false;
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
   a failed one when the page got here by navigating, so Back never shows a stale failure. A page redrawn for any other reason
   leaves the entry as it is. */
export function ensureAppleArtist(id, navigated) {
 if (!live || !appleConnected()) return;
 const entry = AA.cache.get(id);
 if (!entry || (navigated && entry.state === 'failed' && entry.error !== 'notListed')) requestAppleArtist(id);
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
 entry.songs = a.songs.map(appleTrackId);
 entry.playSongs = a.playExcluded ? entry.songs.filter((_, i) => !a.playExcluded.has(a.songs[i].identity.catalog)) : entry.songs;
 entry.albums = a.albums;
 entry.latest = a.latest;
 entry.similar = a.similar;
 entry.years = a.years;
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

/* One picture, sent after the page. It belongs to the page that has this request in the cache and to an item that page named:
   the artist, one of its albums (or its latest release), one of its songs or one of its similar artists. A song keeps it as a
   thumbnail, like a search result. */
export function onAppleArtistArt(p) {
 if (!appleConnected()) return;
 const a = cleanArtistArt(p);
 if (!a) return;
 let entry = null;
 for (const e of AA.cache.values()) if (e.id === a.request) { entry = e; break; }
 if (!entry || entry.state !== 'done') return;
 let changed = false;
 if (a.kind === 'artist') { if (a.id === entry.key && entry.art !== a.art) { entry.art = a.art; changed = true; } }
 else if (a.kind === 'banner') { if (a.id === entry.key && entry.banner !== a.art) { entry.banner = a.art; changed = true; } }
 else if (a.kind === 'logo') { if (a.id === entry.key && entry.logo !== a.art) { entry.logo = a.art; changed = true; } }
 else if (a.kind === 'album') {
  // The latest release is often one of the albums too: one picture serves both.
  for (const al of [entry.latest, ...entry.albums]) if (al && al.id === a.id && al.art !== a.art) { al.art = a.art; changed = true; }
 }
 else if (a.kind === 'similar') { const o = entry.similar.find(x => x.id === a.id); if (o && o.art !== a.art) { o.art = a.art; changed = true; } }
 else {
  const s = entry.songs.map(id => Lib.songs.get(id)).find(x => x && x.apple && x.identity && x.identity.catalog === a.id);
  if (s && setThumb(s, a.art)) changed = true;
 }
 if (changed && !AA.artTimer) AA.artTimer = setTimeout(() => { AA.artTimer = 0; repaint(); }, ARTIST_ART_REPAINT_MS);
}

/* The credited artists of songs the page has. Only a song the page holds as an Apple song takes them; each credited name
   then links to its own artist page wherever the song is drawn (see creditSegments in logic/artistCredits.js). */
export function onAppleTrackArtists(p) {
 if (!appleConnected()) return;
 let changed = false;
 for (const {id, artists} of cleanTrackArtists(p)) {
  // An artist the host named again is open to ask for again: a page that ended as out of date starts over.
  for (const c of artists) {
   const held = AA.cache.get(c.id);
   if (held && held.state === 'failed' && held.error === 'notListed') { AA.cache.delete(c.id); changed = true; }
  }
  const sid = Lib.byIdent.get(identKey({catalog: id})), s = sid === undefined ? null : Lib.songs.get(sid);
  if (!s || !s.apple) continue;
  const key = artists.map(c => c.id + '=' + (c.name || '')).join('|');
  if (Array.isArray(s.appleArtists) && s.appleArtists.map(c => c.id + '=' + (c.name || '')).join('|') === key) continue;
  s.appleArtists = artists; changed = true;
 }
 if (changed) { onPlayerChange({repaintOnly: true}); repaintLinks(); }
}
