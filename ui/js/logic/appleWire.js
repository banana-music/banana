import {APPLE_ID, cleanIdentity, str} from './clean.js';

/* ---------- Apple Music: the page side of the host contract ----------
   Every message name, field name and enum value the page uses for Apple Music is here, so the
   contract is aligned in one place. Nothing in this file touches the page or the bridge.

   Page to host (UI sender only, unknown fields refused by the host):
     appleSignIn {click}   appleSignOut {}   appleRetry {}   appleSearch {query}
   Host to page:
     appleStatus {state, reason?, click?}      closed enums, no free text
     appleSearchResults {query_id, tracks}     query_id is snake case, at most 25 tracks
     appleSearchArt {query_id, id, art_url}    the cover of one result, sent after appleSearchResults, one message each;
                                               id is the catalog id of the track, art_url a local art route path
     appleSearchFailed {query_id, code}        code is appleBusy or appleUnavailable; names the search that failed
     error {code}                              appleUnavailable, appleBusy for Apple transport refusals; bounds and
                                               notAllowed are shared with every request and stay on the normal error path
   There is no gate flag on the wire: the host sends appleStatus only while the Apple route is on.
   A page that never receives one shows nothing about Apple. */
export const WIRE = {
 in: {signIn: 'appleSignIn', signOut: 'appleSignOut', retry: 'appleRetry', search: 'appleSearch', artist: 'appleArtist'},
 out: {status: 'appleStatus', results: 'appleSearchResults', searchFailed: 'appleSearchFailed', searchArt: 'appleSearchArt', artistPage: 'appleArtistPage', artistArt: 'appleArtistArt', artistFailed: 'appleArtistFailed', trackArtists: 'appleTrackArtists'},
 field: {click: 'click', query: 'query', queryId: 'query_id', tracks: 'tracks', state: 'state', reason: 'reason', artUrl: 'artUrl', code: 'code', trackId: 'id', coverUrl: 'art_url', artist: 'artist', request: 'request'}
};
/* Artist pages (added to the contract above):
     appleArtist {artist}                      artist is the catalog id of an artist the host named in appleTrackArtists or on an
                                               artist page; the host refuses any other with notAllowed
     appleTrackArtists {tracks: [{id, artist}]}   the first artist of songs the page already has (id is the song's catalog id)
     appleArtistPage {request, artist, name, songs, albums}   request is the id of the appleArtist message; at most 20 songs
                                               (track metadata) and 24 albums ({id, name, year?, trackCount?})
     appleArtistArt {request, kind, id, art_url}  one picture after the page, kind artist|album|song, id the catalog id
     appleArtistFailed {request, code}         code appleUnavailable, appleBusy, notFound or notListed (the host no longer holds
                                               the artist) */
export const ARTIST_FAILURES = ['appleUnavailable', 'appleBusy', 'notFound', 'notListed'];
export const ARTIST_ART_KINDS = ['artist', 'album', 'song'];
export const MAX_ARTIST_SONGS = 20;
export const MAX_ARTIST_ALBUMS = 24;
export const STATES = ['notSetUp', 'notInstalled', 'starting', 'recovering', 'cdmUnavailable', 'unavailable', 'signedOut', 'connected'];
export const REASONS = ['dataDirUnusable', 'anotherInstance', 'configureFailed', 'tokenInvalid', 'tokenExpired', 'tokenExpiring', 'helperFailing', 'noComponents', 'cdmTimeout', 'cdmRejected', 'signInCancelled', 'signInDenied', 'signInUnsupported', 'signInFailed'];
export const ERRORS = ['appleUnavailable', 'appleBusy', 'bounds', 'notAllowed'];
/* The search query limit is the one the plain search uses. */
export const MAX_QUERY_BYTES = 256;
export const MAX_RESULTS = 25;
/* Queue availability reasons the host adds for Apple items. */
export const QUEUE_REASONS = ['notInStorefront', 'subscriptionInactive', 'authorizationExpired', 'restricted', 'connection'];
/* OPEN 1: the art of the current Apple item rides on the queue entry as "artUrl". Only the local art route form is read. */
export const ART_URL = /^\/art\/[0-9a-f]{32}\.(?:jpg|png)$/;
const own = (o, k) => Object.prototype.hasOwnProperty.call(o, k);
export const u32 = v => Number.isInteger(v) && v >= 0 && v <= 0xffffffff;
export const artUrl = v => typeof v === 'string' && ART_URL.test(v) ? v : undefined;

/* One status message, or null when it is not one. An unknown state is ignored whole; an unknown reason is dropped and the
   state stays. The click token only belongs to signedOut. */
export function cleanStatus(p) {
 if (!p || typeof p !== 'object' || Array.isArray(p)) return null;
 const state = own(p, 'state') ? p.state : undefined;
 if (typeof state !== 'string' || !STATES.includes(state)) return null;
 const out = {state};
 if (typeof p.reason === 'string' && REASONS.includes(p.reason)) out.reason = p.reason;
 if (state === 'signedOut' && u32(p.click)) out.click = p.click;
 return out;
}

/* Search results as plain track metadata: a catalog identity and text, nothing else is kept. Bad entries are dropped. */
export function cleanTracks(list) {
 if (!Array.isArray(list)) return [];
 const seen = new Set(), out = [];
 for (const t of list.slice(0, MAX_RESULTS)) {
  if (!t || typeof t !== 'object') continue;
  const identity = cleanIdentity(t.identity);
  if (!identity || typeof identity.catalog !== 'string' || seen.has(identity.catalog)) continue;
  const title = str(t.title).trim();
  if (!title) continue;
  const ms = Number.isFinite(t.durationMs) ? Math.round(t.durationMs) : 0;
  seen.add(identity.catalog);
  out.push({identity, title, artist: str(t.artist), album: str(t.album) || null, durationMs: ms > 0 ? Math.min(ms, 86400000) : null, libraryId: null});
 }
 return out;
}

/* One cover for one result: the search it belongs to, the catalog id of the track and a local art route path. Null for
   anything else, so a message with a remote address or the wrong field names changes nothing. */
export function cleanSearchArt(p) {
 if (!p || typeof p !== 'object' || Array.isArray(p)) return null;
 const queryId = own(p, WIRE.field.queryId) ? p[WIRE.field.queryId] : undefined;
 const id = own(p, WIRE.field.trackId) ? p[WIRE.field.trackId] : undefined;
 const art = own(p, WIRE.field.coverUrl) ? artUrl(p[WIRE.field.coverUrl]) : undefined;
 if (!u32(queryId) || typeof id !== 'string' || !APPLE_ID.test(id) || art === undefined) return null;
 return {queryId, id, art};
}

const isAppleId = v => typeof v === 'string' && APPLE_ID.test(v);
const record = p => !!p && typeof p === 'object' && !Array.isArray(p);

/* The artists of songs the page has: [{id, artist}], both catalog ids. Anything else is dropped. */
export function cleanTrackArtists(p) {
 if (!record(p) || !Array.isArray(p.tracks)) return [];
 const out = [];
 for (const t of p.tracks.slice(0, MAX_RESULTS)) if (record(t) && isAppleId(t.id) && isAppleId(t.artist)) out.push({id: t.id, artist: t.artist});
 return out;
}

/* One artist page: the request it answers, the artist, plain track metadata for the songs and plain albums. Null when the
   message is not one. A bad song or album is dropped; the rest stays. */
export function cleanArtistPage(p) {
 if (!record(p) || !u32(p.request) || !isAppleId(p.artist)) return null;
 const name = str(p.name).trim();
 if (!name) return null;
 const albums = [], seen = new Set();
 for (const a of (Array.isArray(p.albums) ? p.albums : []).slice(0, MAX_ARTIST_ALBUMS)) {
  if (!record(a) || !isAppleId(a.id) || seen.has(a.id)) continue;
  const title = str(a.name).trim();
  if (!title) continue;
  seen.add(a.id);
  albums.push({id: a.id, name: title, year: Number.isInteger(a.year) && a.year > 0 && a.year < 10000 ? a.year : null, trackCount: Number.isInteger(a.trackCount) && a.trackCount > 0 && a.trackCount < 10000 ? a.trackCount : null, art: undefined});
 }
 return {request: p.request, artist: p.artist, name, songs: cleanTracks(p.songs).slice(0, MAX_ARTIST_SONGS), albums};
}

/* One picture on an artist page: the page request, what it is for, the catalog id and a local art route path. */
export function cleanArtistArt(p) {
 if (!record(p) || !u32(p.request) || !ARTIST_ART_KINDS.includes(p.kind) || !isAppleId(p.id)) return null;
 const art = own(p, WIRE.field.coverUrl) ? artUrl(p[WIRE.field.coverUrl]) : undefined;
 return art === undefined ? null : {request: p.request, kind: p.kind, id: p.id, art};
}

/* A failed artist page: the request it answers and a known code. An unknown code still ends the request, as unavailable. */
export function cleanArtistFailed(p) {
 if (!record(p) || !u32(p.request)) return null;
 return {request: p.request, code: ARTIST_FAILURES.includes(p.code) ? p.code : 'appleUnavailable'};
}

/* The query as the host takes it: at most MAX_QUERY_BYTES of UTF-8. */
export function clipQuery(text) {
 const enc = new TextEncoder();
 let q = String(text ?? '').trim();
 while (enc.encode(q).length > MAX_QUERY_BYTES) q = q.slice(0, -1);
 return q;
}
