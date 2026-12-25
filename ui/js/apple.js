import {dropFavorites} from './appleFavorites.js';
import {applyAppleCredits, dropAppleArtists, forgetArtistLinks} from './appleArtist.js';
import {onAppleDisconnected, syncAppleSidebar} from './appleBrowse.js';
import {live, send} from './host.js';
import {artUrl, cleanStatus, cleanTracks, clipQuery, u32, WIRE} from './logic/appleWire.js';
import {APPLE_LOCK_NOTE, ERROR_TOASTS, LOCAL_ONLY_KEYS, SEARCH_LINES, STATE_LINES, describeStatus, reasonLine} from './logic/appleText.js';
import {cleanIdentity, str} from './logic/clean.js';
import {appleText} from './logic/searchDiscovery.js';
import {route} from './router.js';
import {onPlayerChange} from './player/nowplaying.js';
import {RECENT_SONGS} from './logic/recentSongs.js';
import {Lib, curSong, forgetRecentSongs, inPlayer, isLocal, save, song, songFromMeta, store} from './state.js';
import {artArrived, artBroken, settleArt} from './ui/art.js';
import {dropArtRegistry} from './ui/artRegistry.js';
import {setAppleStorefront} from './songInfo.js';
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
/* Covers arrive one by one; the search page is drawn again once for a burst of them. */

/* status: the last appleStatus, or null while the page has never received one.
   sent: the sign-in click token last sent, so a token is used at most once and an older one never again.
   waiting: a Retry or Sign out is on its way; its button stays off until the next status, an error or WAIT_MS. */
export const AP = {
 status: null, sent: null, waiting: null, waitTimer: 0,
 cache: new Map(), pending: new Map()
};
export const appleOn = () => AP.status !== null;
export const appleConnected = () => AP.status !== null && AP.status.state === 'connected';
/* Connect is only for a player that says nobody is signed in. Until then the line says where the player stands. */
export const appleStarting = () => !!AP.status && (AP.status.state === 'starting' || AP.status.state === 'recovering');
export const appleBusyLine = () => !AP.status || AP.status.state === 'signedOut' || AP.status.state === 'connected' ? null : STATE_LINES[AP.status.state];
/* The row beside Connect. On the backup token it says why a listener who was signed in has to do it again. */
export const appleSignInLine = () => AP.status && AP.status.reason === 'backupSignIn' ? reasonLine('backupSignIn') + '.' : 'Not connected';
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
const APPLE_ENDED = new Set(['signedOut', 'notSetUp', 'notInstalled']);
export function onAppleStatus(p) {
 const st = cleanStatus(p);
 if (!st) return;
 const was = AP.status && AP.status.state;
 AP.status = st;
 setAppleStorefront(st.storefront);
 clearWait();
 if (!store.appleUsed && (st.state === 'connected' || st.reason === 'backupSignIn')) { store.appleUsed = true; save(); }
 // With recently played from every source on, its Apple Music songs go, saved ones too, once Apple Music is signed out or
 // not set up. Starting, recovering or a passing failure keeps them, and so does the backup connection's request to sign in
 // once more, because the earlier sign-in is kept then. This comes first, so the songs go with the lists below.
 if (RECENT_SONGS.on && APPLE_ENDED.has(st.state) && st.reason !== 'backupSignIn') forgetRecentSongs(s => !!s?.apple);
 if (st.state !== 'connected') { dropFavorites(); dropSearches(); dropAppleArtists(); onAppleDisconnected(); }
 else syncAppleSidebar();
 if (st.state === 'signedOut') { forgetArtistLinks(); dropArtRegistry(); }
 repaintCard();
 // Home changes with the connection: its Apple section appears or goes, and a signed out Home offers the way to connect.
 if ((route.name === 'home' || route.name === 'appleGenres') && was !== st.state) renderView({keepFocus: true});
 // Library and Liked songs keep the local view and show the Apple source's connect or unavailable state instead.
 if ((route.name === 'library' || route.name === 'liked') && was !== st.state) renderView({keepFocus: true});
 // A search page or an artist page already open asks for its content when the account connects (renderView does it), so it
 // does not stay empty.
 repaintSearch();
 if (route.name === 'appleArtist') renderView({keepFocus: true});
}

/* Where Apple Music stands, in words, for its row in Settings > Accounts. */
export function appleSays() {
 // Signed out without a click token means that a sign in is under way.
 const st = AP.status, sent = st.state === 'signedOut' && (!u32(st.click) || AP.sent === st.click);
 return {state: st.state, sent, busy: AP.waiting !== null, ...describeStatus(st, {signIn: signInReady(), sent, busy: AP.waiting !== null})};
}
export function appleCardHtml() {
 if (!appleOn()) return '';
 const d = appleSays();
 const buttons = d.actions.map(a => '<button class="btn ' + (a.primary ? 'primary' : 'ghost') + '" data-act="' + a.act + '"' + (a.disabled ? ' disabled' : '') + '>' + esc(a.label) + '</button>').join('');
 return '<section class="sgroup" aria-label="Apple Music"><h3>Apple Music</h3><div class="scard"><div class="srow"><div class="l" role="status"><div class="lt">' + esc(d.line) + '</div>' + (d.note ? '<div class="ld">' + esc(d.note) + '</div>' : '') + '</div>' + buttons + '</div></div></section>';
}

/* Sign in goes out only from a real click (isTrusted), once per token, and only the latest token the host gave. */
export function appleSignIn(trusted) {
 if (trusted !== true || !signInReady()) return false;
 const click = AP.status.click;
 AP.sent = click;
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

/* ---------- Search ----------
   Every Apple search belongs to the query it was asked for. AP.cache holds the last few by query text: its entry has the state,
   the songs or the failure, and the section of the search page shows the entry of the query on screen, never another one.
   AP.pending maps the message id of each search still waiting to its entry. An id is in there only until its search settles
   (results, a failure or the timeout), so a later answer for it has no entry to change. Answers and failures name the search
   by that id, so one search can never settle another. */
export const CACHE_LIMIT = 8;
function retire(entry) {
 if (!entry) return;
 clearTimeout(entry.timer); entry.timer = 0;
 if (entry.id !== null && AP.pending.get(entry.id) === entry) AP.pending.delete(entry.id);
 // A search for a kept song that ends without its answer (a sign-out, the same words asked again, pushed out of the
 // cache) still tells the song, so it never waits for ever (findAppleSong).
 const then = entry.then;
 entry.then = null;
 if (then) then(null);
}
function dropSearches() {
 for (const entry of AP.cache.values()) retire(entry);
 AP.cache.clear(); AP.pending.clear();
}
function settle(entry, state, error = null) {
 // A search for a song kept from an earlier run hears how it ended (findAppleSong), not that it was retired.
 const then = entry.then;
 entry.then = null;
 retire(entry);
 entry.state = state; entry.error = error;
 repaintSearch();
 if (then) then(state === 'done' ? entry.ids : null);
}
function remember(entry) {
 AP.cache.delete(entry.key);
 AP.cache.set(entry.key, entry);
 while (AP.cache.size > CACHE_LIMIT) {
  const [oldest] = AP.cache.keys();
  retire(AP.cache.get(oldest)); AP.cache.delete(oldest);
 }
}
/* Apple is asked for the text and the name tags of a query (see appleText); `lyrics:` stays unavailable. */
const searchTerm = term => appleText(String(term ?? ''));
export const searchOf = q => AP.cache.get(clipQuery(searchTerm(q))) || null;

/* Sends one search for `term` and starts its entry. Asking again for the same text starts it over; other queries are left as
   they are. The caller draws the page, so this does not. It never waits for ever: the entry ends with a message after
   SEARCH_TIMEOUT_MS. */
export function appleSearch(term) {
 if (!live || !appleConnected()) return;
 const q = clipQuery(searchTerm(term));
 if (!q) return;
 retire(AP.cache.get(q));
 const entry = {key: q, id: null, state: 'failed', ids: [], error: 'unavailable', timer: 0};
 remember(entry);
 const id = send(WIRE.in.search, {[WIRE.field.query]: q});
 if (!Number.isSafeInteger(id)) return;
 entry.id = id; entry.state = 'searching'; entry.error = null;
 AP.pending.set(id, entry);
 entry.timer = setTimeout(() => { if (AP.pending.get(id) === entry) settle(entry, 'failed', 'timeout'); }, SEARCH_TIMEOUT_MS);
}

/* One Apple search for the title and artist of song `s`, kept in recently played from an earlier run (keptSongs.js): Apple
   search results are what lets the host play an Apple song. `done` gets the ids found, or null when the search failed.
   False when nothing was asked. */
export function findAppleSong(s, done) {
 if (!live || !appleConnected() || !s) return false;
 const q = clipQuery(searchTerm([s.title, s.artistName].filter(Boolean).join(' ')));
 if (!q) return false;
 appleSearch(q);
 const entry = AP.cache.get(q);
 if (!entry || entry.state !== 'searching') return false;
 entry.then = done;
 return true;
}

/* The search that looked up song `s` for its cover only (recentCovers.js) leaves the kept answers, so it takes no place from
   what the listener searched for. */
export function forgetFoundSong(s) {
 const entry = s && route.name !== 'search' ? searchOf([s.title, s.artistName].filter(Boolean).join(' ')) : null;
 if (!entry || entry.then) return;
 retire(entry); AP.cache.delete(entry.key);
}

/* Called when the search page is drawn. A query with no entry (never asked while the account was connected, or pushed out of
   the cache) is asked now, and so is a failed one when the page got here by navigating, so Back never shows a stale failure or
   rows of another query. A page redrawn for any other reason leaves entries as they are. */
export function ensureAppleSearch(q, navigated) {
 if (!live || !appleConnected()) return;
 const text = searchTerm(q);
 if (!text || looksLikeSoundCloud(text)) return;
 const entry = searchOf(text);
 if (!entry || (navigated && entry.state === 'failed')) appleSearch(text);
}

/* A catalog track from the host becomes a transient page song marked as Apple. The mark keeps it out of every local
   playlist and library write; a catalog track can still have a Banana-owned like on this PC in Liked songs. Queueing it
   sends the same track metadata back, which the host checks. */
export function appleTrackId(meta) {
 const id = songFromMeta(meta), s = Lib.songs.get(id);
 if (s && s.transient) s.apple = true;
 if (s && s.apple) applyAppleCredits(s);
 return id;
}
/* The entry a message names, or null: only a search still waiting has one. */
const pendingFor = p => {
 if (!p || typeof p !== 'object' || !appleConnected()) return null;
 const id = p[WIRE.field.queryId];
 return Number.isSafeInteger(id) && AP.pending.has(id) ? AP.pending.get(id) : null;
};
export function onAppleResults(p) {
 const entry = pendingFor(p);
 if (!entry) return;
 entry.ids = cleanTracks(p[WIRE.field.tracks]).map(appleTrackId);
 settle(entry, 'done');
}
/* The song keeps the cover a page was sent for it as `thumb`, apart from `queueArt`, the art of its queue entry; true when the
   thumbnail changed. What rows draw, `art`, is the queue art when the song has one, else the newest thumbnail. A cover that
   arrives late for a song the player already drew (the current song or one in Up next) is drawn there too at once, not only on
   the page that asked: the player bar, Now playing and the sidebar cover would otherwise keep the placeholder until the next
   song change. Search, artist and browse covers all come through here (ui/artRegistry.js). */
export function setThumb(s, art) {
 // A path the host sends again is held again, even when it once failed to load: that counts as a change, so the row that
 // drew the placeholder draws the picture again.
 const revived = !!art && artBroken(art);
 if (art) artArrived(art);
 if (s.thumb === art) { if (revived) refreshPlayerFor(s); return revived; }
 s.thumb = art;
 settleArt(s);
 refreshPlayerFor(s);
 return true;
}
/* The player's redraw keys carry each cover's drawable state (artKey), so a revived path redraws the bar and Now playing
   like a new one. Only a repaint: a pending Previous or Next hint stays for its playback change. */
function refreshPlayerFor(s) {
 if (inPlayer(s.id)) onPlayerChange({repaintOnly: true});
}
/* The host says one search failed. Only that search changes; a code it does not know still ends it, as unavailable. */
export function onAppleSearchFailed(p) {
 const entry = pendingFor(p);
 if (!entry) return;
 settle(entry, 'failed', p[WIRE.field.code] === 'appleBusy' ? 'busy' : 'unavailable');
}

/* Search section of the search page for the query on screen: nothing while Apple is off, one line while it is not connected,
   else what that query's own search has. A query nobody asked yet shows nothing. */
export function appleSearchHtml(q) {
 if (!appleOn()) return '';
 if (appleStarting()) return '<section class="sec" aria-label="Apple Music"><p class="scmsg" role="status">' + esc(appleBusyLine()) + '</p></section>';
 if (!appleConnected()) return '<section class="sec" aria-label="Apple Music"><p class="scmsg">' + esc(SEARCH_LINES.notConnected) + ' <button class="textlink" data-act="appleSettings">' + esc(SEARCH_LINES.openSettings) + '</button></p></section>';
 const s = searchOf(q);
 let body = '';
 if (s && s.state === 'searching') body = '<p class="scmsg" role="status">' + esc(SEARCH_LINES.searching) + '</p>';
 else if (s && s.state === 'failed') body = '<p class="scmsg warn" role="status">' + esc(SEARCH_LINES[s.error] || SEARCH_LINES.unavailable) + '</p>';
 else if (s && s.state === 'done') body = s.ids.length ? trackTable(s.ids, {key: 'apple', ids: s.ids, src: null}, {label: 'Apple Music songs'}) : '<p class="scmsg">' + esc(SEARCH_LINES.empty) + '</p>';
 if (!body) return '';
 return '<section class="sec" aria-label="Apple Music"><div class="sechead"><h2>Apple Music</h2></div>' + body + '</section>';
}

/* A transport refusal from the host that names Apple: the page says so calmly. It is never taken for the answer to a search
   (a search failure names its search, see onAppleSearchFailed) and the shared codes, bounds and notAllowed, are not looked at:
   they stay on the page's normal error path. True when handled, so no generic toast shows. */
export function onAppleError(code) {
 if (!appleOn() || (code !== 'appleUnavailable' && code !== 'appleBusy')) return false;
 clearWait();
 toast(ERROR_TOASTS[code]);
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
 if (s && s.apple) {
  const art = artUrl(v[WIRE.field.artUrl]);
  // Inside a snapshot, one song can have several entries (it plays and is queued again): the entry that brought art
  // decides, whatever the order. Outside a snapshot the art applies at once.
  if (QA.open) QA.arts.set(id, QA.arts.get(id) || art); else applyQueueArt(s, id, art);
 }
 return id;
}

/* Queue art belongs to the queue entry that brought it. A snapshot is read between beginQueueArt and endQueueArt, and the
   songs' covers are settled once at its end: a song that held queue art and has no entry in it any more goes back to its
   newest search thumbnail, so a path the host may drop later is not kept on screen. */
const QA = {open: false, arts: new Map(), held: new Set(), changed: false};
function applyQueueArt(s, id, art) {
 const before = s.art;
 s.queueArt = art; settleArt(s);
 if (art) QA.held.add(id); else QA.held.delete(id);
 if (s.art !== before) QA.changed = true;
}
export function beginQueueArt() { QA.open = true; QA.arts.clear(); QA.changed = false; }
/* True when the snapshot changed what any Apple song finally draws as its cover: the page then draws the search rows again,
   since a snapshot refreshes the player and not the search page. A song that ends where it began changes nothing. */
export function endQueueArt() {
 QA.open = false;
 const gone = [...QA.held].filter(id => !QA.arts.has(id));
 for (const [id, art] of QA.arts) { const s = Lib.songs.get(id); if (s) applyQueueArt(s, id, art); }
 for (const id of gone) { const s = Lib.songs.get(id); if (s) applyQueueArt(s, id, undefined); else QA.held.delete(id); }
 QA.arts.clear();
 return QA.changed;
}
export const refreshSearchArt = () => { repaintSearch(); if (route.name === 'appleArtist') renderView({keepFocus: true}); };
