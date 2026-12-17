/* Runtime provider state: which services are connected, how healthy their sync is, and the fixture
   loader used in development and tests. The production page starts inactive and keeps today's single-service
   behaviour until real accounts or provider data arrive from the host. */
import {fixtureByName} from './fixtures.js';
import {SERVICES, cleanService, orderServices, playlistServices, playlistSource} from './logic/playlists.js';
import {Lib, loadLibrary, store} from './state.js';

export const SYNC_RETRY_MS = 60000;
const STATUSES = ['connected', 'syncFailed', 'disconnected'];
const OWN_STATUS = s => typeof s === 'string' && STATUSES.includes(s);

export const P = {active: false, fixture: null, accounts: {}, retryTimers: new Map(), retryHook: null, onChange: null};

function defaultAccount(id) {
 return id === 'soundcloud' ? 'insxnsive' : 'nate';
}
function clearRetryTimers() {
 for (const timer of P.retryTimers.values()) clearTimeout(timer);
 P.retryTimers.clear();
}
function cancelRetry(id) {
 const timer = P.retryTimers.get(id);
 if (timer !== undefined) { clearTimeout(timer); P.retryTimers.delete(id); }
}

export function resetProviderState() {
 clearRetryTimers();
 P.active = false; P.fixture = null; P.accounts = {};
}

export function cleanProviderAccounts(payload) {
 const list = Array.isArray(payload) ? payload : payload && Array.isArray(payload.services) ? payload.services : null;
 if (!list) return null;
 const out = {};
 for (const item of list) {
  if (!item || typeof item !== 'object') continue;
  const id = cleanService(item.id) || cleanService(item.service);
  const status = OWN_STATUS(item.status) ? item.status : OWN_STATUS(item.state) ? item.state : null;
  if (!id || !status || out[id]) continue;
  const account = typeof item.account === 'string' ? item.account.slice(0, 64) : '';
  const likedIds = Array.isArray(item.likedIds) ? item.likedIds.filter(x => typeof x === 'string').slice(0, 500) : [];
  out[id] = {status, account, likedIds};
 }
 if (!Object.keys(out).length) return null;
 for (const id of SERVICES) if (!out[id]) out[id] = {status: 'disconnected', account: '', likedIds: []};
 return out;
}

/* A host message with real account states. Returns false for malformed input, leaving the page untouched. */
export function applyProviderAccounts(payload) {
 const accounts = cleanProviderAccounts(payload);
 if (!accounts) return false;
 clearRetryTimers();
 P.active = true; P.fixture = null; P.accounts = accounts;
 return true;
}

/* Load a named local fixture. Never called by the shipped sidebar; tests and local visual checks call it. */
export function applyProviderFixture(name) {
 const fx = fixtureByName(name);
 clearRetryTimers();
 P.active = true; P.fixture = name; P.accounts = fx.accounts;
 loadLibrary(fx.library);
 store.plPlayed = {...fx.played};
 store.recent = fx.recent.slice();
 store.plService = fx.prefs.plService || 'all';
 store.plGroup = fx.prefs.plGroup === true;
 store.plCollapsed = {...(fx.prefs.plCollapsed || {})};
 store.settings.showService = fx.prefs.showService !== false;
 store.settings.syncPlaylists = fx.prefs.syncPlaylists || 'launch';
 return fx;
}

export const providerActive = () => P.active;
export const providerAccount = id => P.accounts[id] || null;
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
 for (const p of Lib.playlists.values()) {
  const source = playlistSource(p);
  if (SERVICES.includes(source)) found.add(source);
  else for (const s of playlistServices(p, id => Lib.songs.get(id))) found.add(s);
 }
 return orderServices([...found]);
}
export const multiService = () => connectedServices().length >= 2;
export const providerShowService = () => multiService() && store.settings.showService !== false;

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
 return n;
}

/* Fixture actions only. A real host receives its own provider action message from main.js when adapters exist. */
export function applyProviderAction(service, action, opts = {}) {
 if (!P.active || !P.fixture) return false;
 const id = cleanService(service);
 const cur = id && P.accounts[id];
 if (!cur) return false;
 let next = null;
 if (action === 'disconnect') next = {...cur, status: 'disconnected'};
 else if (action === 'connect' || action === 'signIn' || action === 'retry') {
  next = {...cur, status: 'connected', account: cur.account || defaultAccount(id)};
 }
 if (!next) return false;
 P.accounts = {...P.accounts, [id]: next};
 cancelRetry(id);
 if (typeof P.onChange === 'function') P.onChange();
 return true;
}

/* A failed service gets one quiet retry after a minute. Only one timer per service is ever pending. */
export function scheduleSyncRetries() {
 const failed = failedServices();
 for (const [id, timer] of P.retryTimers) {
  if (!failed.includes(id)) { clearTimeout(timer); P.retryTimers.delete(id); }
 }
 for (const id of failed) {
  if (P.retryTimers.has(id)) continue;
  const timer = setTimeout(() => {
   P.retryTimers.delete(id);
   if (!failedServices().includes(id)) return;
   if (P.active && P.fixture) applyProviderAction(id, 'retry', {quiet: true});
   else if (typeof P.retryHook === 'function') P.retryHook(id);
  }, SYNC_RETRY_MS);
  if (timer && typeof timer.unref === 'function') timer.unref();
  P.retryTimers.set(id, timer);
 }
}
