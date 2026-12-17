import {live, send} from './host.js';
import {artUrl, cleanStatus, cleanTracks, clipQuery, u32, WIRE} from './logic/appleWire.js';
import {APPLE_LOCK_NOTE, ERROR_TOASTS, LOCAL_ONLY_KEYS, SEARCH_LINES, describeStatus} from './logic/appleText.js';
import {cleanIdentity, str} from './logic/clean.js';
import {route} from './router.js';
import {Lib, curSong, isLocal, song, songFromMeta} from './state.js';
import {$, esc} from './ui/dom.js';
import {toast} from './ui/toast.js';
import {renderView} from './views/index.js';
import {trackTable} from './views/shared.js';
import {refreshSettings} from './views/settings.js';
import {looksLikeSoundCloud} from './soundcloud.js';

/* ---------- Apple Music in the page ----------
   Everything Apple is driven by appleStatus from the host. The host sends it only while the Apple route is on, so a page
   that never receives one shows nothing about Apple: no Settings card, no search section, no Apple styling anywhere.
   Helper text never reaches this file: statuses are closed enums mapped to sentences in logic/appleText.js, and track
   text goes through esc() when it is drawn. */

export const SEARCH_TIMEOUT_MS = 15000;
export const WAIT_MS = 8000;

/* status: the last appleStatus, or null while the page has never received one.
   sent: the sign-in click token last sent, so a token is used at most once and an older one never again.
   waiting: a Retry or Sign out is on its way; its button stays off until the next status, an error or WAIT_MS. */
export const AP = {
 status: null, sent: null, signing: false, waiting: null, waitTimer: 0,
 search: {state: 'idle', id: null, ids: [], error: null, timer: 0}
};
export const appleOn = () => AP.status !== null;
export const appleConnected = () => AP.status !== null && AP.status.state === 'connected';
export const isApple = id => !!(song(id) && song(id).apple);
export const appleCurrent = () => { const s = curSong(); return !!(s && s.apple); };
export const signInReady = () => !!AP.status && AP.status.state === 'signedOut' && u32(AP.status.click) && AP.sent !== AP.status.click;

/* Local-only settings (equalizer, crossfade, output format and the like) are locked while an Apple song is current. */
export const appleLocks = k => appleCurrent() && LOCAL_ONLY_KEYS.includes(k) ? APPLE_LOCK_NOTE : null;

const repaintCard = () => { if ($('#settings').open) refreshSettings(); };
const repaintSearch = () => { if (route.name === 'search') renderView({keepFocus: true}); };
function clearWait() { clearTimeout(AP.waitTimer); AP.waitTimer = 0; AP.waiting = null; }
function startWait(kind) {
 clearWait();
 AP.waiting = kind;
 AP.waitTimer = setTimeout(() => { AP.waitTimer = 0; AP.waiting = null; repaintCard(); }, WAIT_MS);
}

/* ---------- Status, Settings card and actions ---------- */
export function onAppleStatus(p) {
 const st = cleanStatus(p);
 if (!st) return;
 const was = appleConnected();
 AP.status = st; AP.signing = false;
 clearWait();
 if (st.state !== 'connected') dropSearch();
 repaintCard();
 if (route.name !== 'search') return;
 // A search typed before the account connected is sent now, so the section does not stay empty.
 if (!was && st.state === 'connected' && live && route.q && !looksLikeSoundCloud(route.q)) appleSearch(route.q);
 renderView({keepFocus: true});
}

export function appleCardHtml() {
 if (!appleOn()) return '';
 const st = AP.status, sent = st.state === 'signedOut' && u32(st.click) && AP.sent === st.click;
 const d = describeStatus(st, {signIn: signInReady(), sent, busy: AP.waiting !== null});
 const buttons = d.actions.map(a => '<button class="btn ' + (a.primary ? 'primary' : 'ghost') + '" data-act="' + a.act + '"' + (a.disabled ? ' disabled' : '') + '>' + esc(a.label) + '</button>').join('');
 return '<section class="sgroup" aria-label="Apple Music"><h3>Apple Music</h3><div class="scard"><div class="srow"><div class="l" role="status"><div class="lt">' + esc(d.line) + '</div>' + (d.note ? '<div class="ld">' + esc(d.note) + '</div>' : '') + '</div>' + buttons + '</div></div></section>';
}

/* Sign in goes out only from a real click (isTrusted), once per token, and only the latest token the host gave. */
export function appleSignIn(trusted) {
 if (trusted !== true || !signInReady()) return false;
 const click = AP.status.click;
 AP.sent = click; AP.signing = true;
 send(WIRE.in.signIn, {[WIRE.field.click]: click});
 repaintCard();
 return true;
}
export function appleSignOut() {
 if (!appleConnected() || AP.waiting !== null) return false;
 send(WIRE.in.signOut);
 startWait('signOut'); repaintCard();
 return true;
}
export function appleRetry() {
 if (!AP.status || !['cdmUnavailable', 'unavailable'].includes(AP.status.state) || AP.waiting !== null) return false;
 send(WIRE.in.retry);
 startWait('retry'); repaintCard();
 return true;
}

/* ---------- Search ---------- */
function dropSearch() {
 const s = AP.search;
 clearTimeout(s.timer);
 Object.assign(s, {state: 'idle', id: null, ids: [], error: null, timer: 0});
}
function settleSearch(state, error = null) {
 const s = AP.search;
 clearTimeout(s.timer); s.timer = 0; s.state = state; s.error = error;
 repaintSearch();
}

/* One search is current at a time: asking again drops the older one, and an answer for any other query id is ignored. The
   caller draws the page, so this does not. Never waits for ever: the section ends with a message after SEARCH_TIMEOUT_MS. */
export function appleSearch(term) {
 dropSearch();
 if (!live || !appleConnected()) return;
 const q = clipQuery(term), s = AP.search;
 if (!q) return;
 const id = send(WIRE.in.search, {[WIRE.field.query]: q});
 if (!Number.isSafeInteger(id)) { s.state = 'failed'; s.error = 'unavailable'; return; }
 s.id = id; s.state = 'searching';
 s.timer = setTimeout(() => { if (s.id === id && s.state === 'searching') settleSearch('failed', 'timeout'); }, SEARCH_TIMEOUT_MS);
}

/* A catalog track from the host becomes a transient page song marked as Apple. The mark keeps it out of every library
   action: no like, no song menu, no playlist. Queueing it sends the same track metadata back, which the host checks. */
function appleTrackId(meta) {
 const id = songFromMeta(meta), s = Lib.songs.get(id);
 if (s && s.transient) s.apple = true;
 return id;
}
export function onAppleResults(p) {
 const s = AP.search;
 if (!p || typeof p !== 'object' || s.id === null || !appleConnected()) return;
 const qid = p[WIRE.field.queryId];
 if (!Number.isSafeInteger(qid) || qid !== s.id) return;
 s.ids = cleanTracks(p[WIRE.field.tracks]).map(appleTrackId);
 settleSearch('done');
}

/* Search section of the search page: nothing while Apple is off, one line while it is not connected, else the results. */
export function appleSearchHtml() {
 if (!appleOn()) return '';
 if (!appleConnected()) return '<section class="sec" aria-label="Apple Music"><p class="scmsg">' + esc(SEARCH_LINES.notConnected) + ' <button class="textlink" data-act="appleSettings">' + esc(SEARCH_LINES.openSettings) + '</button></p></section>';
 const s = AP.search;
 let body = '';
 if (s.state === 'searching') body = '<p class="scmsg" role="status">' + esc(SEARCH_LINES.searching) + '</p>';
 else if (s.state === 'failed') body = '<p class="scmsg warn" role="status">' + esc(SEARCH_LINES[s.error] || SEARCH_LINES.unavailable) + '</p>';
 else if (s.state === 'done') body = s.ids.length ? trackTable(s.ids, {key: 'apple', ids: s.ids, src: null}, {label: 'Apple Music songs', likes: false}) : '<p class="scmsg">' + esc(SEARCH_LINES.empty) + '</p>';
 if (!body) return '';
 return '<section class="sec" aria-label="Apple Music"><div class="sechead"><h2>Apple Music</h2></div>' + body + '</section>';
}

/* A host error that answers an Apple request. The two Apple codes always belong to Apple. The shared codes (bounds, notAllowed)
   are taken only while an Apple search or sign in is waiting. True when handled, so no generic toast shows. */
export function onAppleError(code) {
 if (!appleOn() || !Object.prototype.hasOwnProperty.call(ERROR_TOASTS, code)) return false;
 const ours = code === 'appleUnavailable' || code === 'appleBusy', s = AP.search;
 if (!ours && s.state !== 'searching' && !AP.signing) return false;
 clearWait();
 if (s.state === 'searching') settleSearch('failed', code === 'appleBusy' ? 'busy' : code === 'appleUnavailable' ? 'unavailable' : 'refused');
 else toast(ERROR_TOASTS[code]);
 AP.signing = false;
 repaintCard();
 return true;
}

/* ---------- Queue and Now playing ---------- */
/* A queue entry whose track has a catalog identity, while Apple is on and the library is the host's own, is an Apple song.
   The current entry may carry artUrl (OPEN 1): only a local art path is kept. */
export function appleEntrySong(v) {
 const tr = v && v.entry && v.entry.track;
 if (!tr || !appleOn() || !isLocal()) return null;
 const identity = cleanIdentity(tr.identity);
 if (!identity || identity.catalog === undefined) return null;
 const ms = +(tr.durationMs ?? tr.duration_ms);
 const id = appleTrackId({identity, title: str(tr.title), artist: str(tr.artist), album: str(tr.album) || null, durationMs: Number.isFinite(ms) && ms > 0 ? Math.min(Math.round(ms), 86400000) : null, libraryId: null});
 const s = Lib.songs.get(id);
 if (s && s.apple) s.art = artUrl(v[WIRE.field.artUrl]);
 return id;
}
