/* Runtime provider state: which services are connected, how healthy their sync is, and the fixture
   loader used in development and tests. The production page starts inactive and keeps today's single-service
   behaviour until real accounts or provider data arrive from the host. */
import {fixtureByName} from './fixtures.js';
import {hasOp} from './host.js';
import {SERVICES, cleanService, orderServices, playlistServices, playlistSource} from './logic/playlists.js';
import {isMacPlatform} from './shortcuts.js';
import {Lib, loadLibrary, store} from './state.js';

export const SYNC_RETRY_MS = 60000;
export const PROVIDER_ACCOUNTS_LIMITS = {services: 8, serviceIdChars: 32, accountChars: 64, likedIds: 500, likedIdChars: 128};
const STATUSES = ['connected', 'syncFailed', 'disconnected'];
const RETRY_IN_FLIGHT_MS = 30000;
const OWN_STATUS = s => typeof s === 'string' && STATUSES.includes(s);

/* No host sends providerAccounts or providerAction today; these fields stay false until one does. */
export const P = {active: false, fixture: null, accounts: {}, retryTimers: new Map(), retryDue: new Map(), retryInFlight: new Map(), retryPaused: false, remoteActions: false, retryHook: null, onChange: null};
/* Live Apple Music account state for the sidebar (real appleStatus + appleBrowseState + the library playlists read).
   appleBrowse.js keeps this small snapshot current, rows included; fixtures never touch it. rows are views of the live
   account, never library playlists: they are not in Lib.playlists and never saved. saved holds the Banana-owned saved
   catalog playlists the sidebar merges while an Apple account is connected. error is the failure code of the read,
   retrying is true while one quiet retry is scheduled, partial when rows loaded and only a further page failed. */
export const SIDEBAR = {apple: {on: false, connected: false, enabled: null, state: 'idle', error: null, partial: false, retrying: false, count: null, rows: [], saved: []},
 soundcloud: {on: false, state: 'idle', problem: null, rows: []}, spotify: {on: false, state: 'idle', problem: null, rows: []}};
/* The same for the signed-in SoundCloud account's playlists, kept current by scLibrary.js. */
export function setSidebarSoundCloud(snap) { SIDEBAR.soundcloud = snap; }
export const liveSoundCloudRows = () => SIDEBAR.soundcloud.on ? SIDEBAR.soundcloud.rows : [];
/* And the Spotify account's playlists, kept current by spotifyPlaylists.js. */
export function setSidebarSpotify(snap) { SIDEBAR.spotify = snap; }
export const liveSpotifyRows = () => SIDEBAR.spotify.on ? SIDEBAR.spotify.rows : [];
export function setSidebarApple(snap) {
 SIDEBAR.apple = {
  on: !!(snap && snap.on), connected: !!(snap && snap.connected), enabled: snap && snap.enabled ? snap.enabled : null,
  state: snap && snap.state || 'idle', error: snap && typeof snap.error === 'string' ? snap.error : null, partial: !!(snap && snap.partial), retrying: !!(snap && snap.retrying),
  count: snap && typeof snap.count === 'number' ? snap.count : null,
  rows: snap && Array.isArray(snap.rows) ? snap.rows.slice() : [],
  saved: snap && Array.isArray(snap.saved) ? snap.saved.slice() : []
 };
}
/* The Apple Music rows the sidebar may show right now: only for a connected account whose playlists read is on. */
export const liveAppleRows = () => SIDEBAR.apple.on && SIDEBAR.apple.connected && SIDEBAR.apple.enabled && SIDEBAR.apple.enabled.libraryPlaylists === true ? SIDEBAR.apple.rows : [];
/* Saved catalog playlists join the sidebar only while an Apple Music account is connected. */
export const savedAppleRows = () => SIDEBAR.apple.on && SIDEBAR.apple.connected ? SIDEBAR.apple.saved : [];
export const liveAppleConnected = () => SIDEBAR.apple.on && SIDEBAR.apple.connected && (!SIDEBAR.apple.enabled || SIDEBAR.apple.enabled.libraryPlaylists === true);

function defaultAccount(id) {
 return id === 'soundcloud' ? 'sam' : 'alex';
}
function inFlight(id) {
 const until = P.retryInFlight.get(id);
 if (until === undefined) return false;
 if (Date.now() >= until) { P.retryInFlight.delete(id); return false; }
 return true;
}
function markInFlight(id) { P.retryInFlight.set(id, Date.now() + RETRY_IN_FLIGHT_MS); }
function clearTimer(id) {
 const timer = P.retryTimers.get(id);
 if (timer !== undefined) { clearTimeout(timer); P.retryTimers.delete(id); }
}
function clearRetryTimers() {
 for (const timer of P.retryTimers.values()) clearTimeout(timer);
 P.retryTimers.clear();
}
function clearRetryState() {
 clearRetryTimers();
 P.retryDue.clear();
 P.retryInFlight.clear();
 P.retryPaused = false;
}
export function cancelSyncRetry(service) {
 const id = cleanService(service);
 if (!id) return;
 clearTimer(id);
 P.retryDue.delete(id);
}
export function pauseSyncRetries() {
 for (const id of [...P.retryTimers.keys()]) clearTimer(id);
 P.retryPaused = true;
}
export function resumeSyncRetries() {
 P.retryPaused = false;
 scheduleSyncRetries();
}

export function resetProviderState() {
 clearRetryState();
 P.active = false; P.fixture = null; P.accounts = {}; P.remoteActions = false;
}

export function cleanProviderAccounts(payload) {
 const list = Array.isArray(payload) ? payload : payload && typeof payload === 'object' && !Array.isArray(payload) && Array.isArray(payload.services) ? payload.services : null;
 if (!list || list.length > PROVIDER_ACCOUNTS_LIMITS.services) return null;
 const out = {};
 for (const item of list) {
  if (!item || typeof item !== 'object' || Array.isArray(item)) continue;
  const id = cleanService(item.id) || cleanService(item.service);
  const status = OWN_STATUS(item.status) ? item.status : OWN_STATUS(item.state) ? item.state : null;
  if (!id || !status || out[id]) continue;
  const account = typeof item.account === 'string' ? item.account.slice(0, PROVIDER_ACCOUNTS_LIMITS.accountChars) : '';
  const likedIds = Array.isArray(item.likedIds)
   ? item.likedIds.filter(x => typeof x === 'string' && x.length <= PROVIDER_ACCOUNTS_LIMITS.likedIdChars).slice(0, PROVIDER_ACCOUNTS_LIMITS.likedIds)
   : [];
  out[id] = {status, account, likedIds};
 }
 if (!Object.keys(out).length) return null;
 for (const id of SERVICES) if (!out[id]) out[id] = {status: 'disconnected', account: '', likedIds: []};
 return out;
}

/* A host message with real account states. Returns false for malformed input, leaving the page untouched.
   Account or connection changes end an in-flight retry. Other updates keep its deadline. */
export function applyProviderAccounts(payload) {
 const accounts = cleanProviderAccounts(payload);
 if (!accounts) return false;
 const hadFixture = P.fixture !== null;
 const previous = P.accounts;
 P.active = true; P.fixture = null; P.accounts = accounts;
 const failed = failedServices();
 for (const id of [...P.retryTimers.keys()]) if (!failed.includes(id)) clearTimer(id);
 for (const id of [...P.retryDue.keys()]) if (!failed.includes(id)) P.retryDue.delete(id);
 if (hadFixture) for (const id of failed) { clearTimer(id); P.retryDue.delete(id); }
 for (const id of SERVICES) {
  if (hadFixture || previous[id]?.status !== accounts[id].status || previous[id]?.account !== accounts[id].account) P.retryInFlight.delete(id);
 }
 // One reading of the clock sets the deadline and the timer's delay, so a tick between them cannot shorten the wait by a millisecond.
 const now = Date.now();
 for (const id of failed) if (!P.retryDue.has(id)) P.retryDue.set(id, now + SYNC_RETRY_MS);
 if (!P.retryPaused) scheduleSyncRetries(now);
 return true;
}

/* Load a named local fixture. Never called by the shipped sidebar; tests and local visual checks call it. */
export function applyProviderFixture(name) {
 const fx = fixtureByName(name);
 clearRetryState();
 P.active = true; P.fixture = name; P.accounts = fx.accounts; P.remoteActions = false;
 loadLibrary(fx.library);
 store.plPlayed = {...fx.played};
 store.recent = fx.recent.slice();
 store.plService = fx.prefs.plService || 'all';
 store.plGroup = fx.prefs.plGroup === true;
 store.plCollapsed = {...(fx.prefs.plCollapsed || {})};
 return fx;
}

export const providerActive = () => P.active;
export const providerAccount = id => P.accounts[id] || null;
export const providerActionsAvailable = () => P.active && (P.fixture !== null || P.remoteActions);
export const isServiceConnected = id => {
 if (!P.active) return false;
 const account = P.accounts[id];
 return !!account && (account.status === 'connected' || account.status === 'syncFailed');
};
export const failedServices = () => P.active ? SERVICES.filter(id => P.accounts[id] && P.accounts[id].status === 'syncFailed') : [];

/* In production without provider accounts, the services feeding the list can still be inferred from
   tagged playlists sent by the host. One source (or none) keeps the single-service layout. */
export function connectedServices() {
 if (P.active) return SERVICES.filter(isServiceConnected);
 const found = new Set();
 if (liveAppleConnected()) found.add('apple');
 if (SIDEBAR.soundcloud.on) found.add('soundcloud');
 if (SIDEBAR.spotify.on) found.add('spotify');
 for (const p of Lib.playlists.values()) {
  const source = playlistSource(p);
  if (SERVICES.includes(source)) found.add(source);
  else for (const s of playlistServices(p, id => Lib.songs.get(id))) found.add(s);
 }
 return orderServices([...found]);
}
export const multiService = () => connectedServices().length >= 2;

export function providerLikedIds() {
 if (!P.active) return [];
 const out = [], seen = new Set();
 for (const id of SERVICES) {
  const a = P.accounts[id];
  if (!a || !isServiceConnected(id)) continue;
  for (const songId of a.likedIds || []) if (typeof songId === 'string' && !seen.has(songId)) { seen.add(songId); out.push(songId); }
 }
 return out;
}
export function servicePlaylistCount(id) {
 let n = 0;
 for (const p of Lib.playlists.values()) if (playlistSource(p) === id) n++;
 if (id === 'apple' && liveAppleConnected() && typeof SIDEBAR.apple.count === 'number') n += SIDEBAR.apple.count;
 return n;
}

/* Playback and row availability. A song plays when its own service is connected, or when its
   streaming playlist's service is connected for legacy songs without a service field. */
export function songServiceFor(playlist, song) {
 const own = cleanService(song && song.service);
 if (own) return own;
 const source = playlistSource(playlist);
 return playlist && SERVICES.includes(source) ? source : null;
}
/* An Apple Music song in a Mac build without the Apple Music helper. Its like is kept like any other, and nothing there plays it. */
export const appleNotHere = song => !!(song && song.apple) && isMacPlatform() && !hasOp('appleSearch');
export function isSongPlayable(playlist, song) {
 if (!song || song.unplayable || appleNotHere(song)) return false;
 if (!P.active || song.identity?.addon) return true;
 const service = songServiceFor(playlist, song);
 return !service || isServiceConnected(service);
}
export function playlistRows(p, lookup) {
 const rows = [];
 const ids = p && Array.isArray(p.songIds) ? p.songIds : [];
 for (let index = 0; index < ids.length; index++) {
  const id = ids[index], s = lookup(id);
  if (!s) continue;
  const service = songServiceFor(p, s);
  rows.push({id, song: s, index, service, available: isSongPlayable(p, s)});
 }
 return {
  rows,
  playableIds: rows.filter(r => r.available).map(r => r.id),
  unavailableIds: rows.filter(r => !r.available).map(r => r.id),
  unavailableServices: orderServices(rows.filter(r => !r.available).map(r => r.service).filter(Boolean))
 };
}

/* Fixture actions only. A real host receives its own provider action message from main.js when adapters exist. */
export function applyProviderAction(service, action, opts = {}) {
 if (!P.active || !P.fixture) return false;
 const id = cleanService(service);
 const cur = id && P.accounts[id];
 if (!cur) return false;
 if (action === 'retry' && inFlight(id)) return false;
 let next = null;
 if (action === 'disconnect') next = {...cur, status: 'disconnected'};
 else if (action === 'connect' || action === 'signIn' || action === 'retry') {
  next = {...cur, status: 'connected', account: cur.account || defaultAccount(id)};
 }
 if (!next) return false;
 cancelSyncRetry(id);
 P.retryInFlight.delete(id);
 P.accounts = {...P.accounts, [id]: next};
 if (typeof P.onChange === 'function') P.onChange();
 return true;
}

/* Cancel the quiet retry on a manual action and deduplicate retries that overlap. Fixture changes are
   applied immediately here; a live host receives providerAction from main.js only when it advertises it. */
export function beginProviderAction(service, action) {
 const id = cleanService(service);
 if (!id) return false;
 if (P.active && P.fixture) return applyProviderAction(id, action);
 if (action === 'retry') {
  if (inFlight(id)) return false;
  cancelSyncRetry(id);
  markInFlight(id);
  return true;
 }
 cancelSyncRetry(id);
 return true;
}

function runQuietRetry(id) {
 if (P.retryPaused || !failedServices().includes(id) || inFlight(id)) return;
 P.retryDue.delete(id);
 if (P.active && P.fixture) { applyProviderAction(id, 'retry', {quiet: true}); return; }
 markInFlight(id);
 P.retryDue.set(id, Date.now() + SYNC_RETRY_MS);
 if (typeof P.retryHook === 'function') { P.retryHook(id); scheduleSyncRetries(); }
}

/* A failed service gets one quiet retry a minute after the failure is first seen. Identical account
   snapshots keep the deadline, pausing clears only timer handles and keeps deadlines for resume. */
export function scheduleSyncRetries(now = Date.now()) {
 const failed = failedServices();
 for (const id of [...P.retryTimers.keys()]) if (!failed.includes(id)) clearTimer(id);
 for (const id of [...P.retryDue.keys()]) if (!failed.includes(id)) P.retryDue.delete(id);
 if (P.retryPaused) return;
 for (const id of failed) {
  if (P.retryTimers.has(id)) continue;
  let due = P.retryDue.get(id);
  if (due === undefined) { due = now + SYNC_RETRY_MS; P.retryDue.set(id, due); }
  const timer = setTimeout(() => {
   if (P.retryTimers.get(id) === timer) P.retryTimers.delete(id);
   runQuietRetry(id);
  }, Math.max(0, due - now));
  if (timer && typeof timer.unref === 'function') timer.unref();
  P.retryTimers.set(id, timer);
 }
}
