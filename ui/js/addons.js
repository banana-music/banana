import {hasOp, send} from './host.js';
import {sources} from './logic/searchSources.js';
import {route} from './router.js';
import {MESSAGES, SC, scLink, scLogo} from './soundcloud.js';
import {songFromMeta} from './state.js';
import {$, esc} from './ui/dom.js';
import {renderView} from './views/index.js';
import {eqDragging, holdRefresh, refreshSettings} from './views/settings.js';
import {overflowBtn} from './views/shared.js';

const STATES = new Set(['available', 'installing', 'off', 'starting', 'on', 'failed', 'changed', 'invalid']);
const OFFICIAL_SOURCES = new Set(['apple', 'local']);
const PROBLEMS = new Set([
 'manifest', 'executable', 'tooMany', 'newerSchema', 'didNotStart', 'stopped', 'sourceTaken',
 'notPublished', 'downloadFailed', 'badSignature', 'badPackage'
]);
const NOTICES = new Set(['upToDate']);
const CAPABILITIES = new Set(['search', 'resolve', 'play', 'account']);
const MAX_ADDONS = 32;
const MAX_RESULTS = 50;
const MAX_QUERY_BYTES = 120;
const SEARCH_DEBOUNCE_MS = 250;
const SEARCH_TIMEOUT_MS = 15000;
const SAFE_HTTPS = /^https:\/\/[^\s<>"]{1,192}$/;
const ACCOUNT_STATES = new Set(['checking', 'signedOut', 'signingIn', 'signedIn']);
const ACCOUNT_ACTS = ['addonOpenSignIn', 'addonSignIn', 'addonSignOut'];
// The same rule as the host's: HTTPS, a plain host name and URL characters only, at most 500 long.
const SIGN_IN_URL = /^https:\/\/[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)+([/?#][A-Za-z0-9\-._~:/?#=&%+]*)?$/;
const USER_CODE = /^[A-Za-z0-9 -]{1,32}$/;

const PROBLEM_TEXT = {
 manifest: 'This add-on has an invalid manifest file.',
 executable: 'This add-on is missing a valid executable.',
 tooMany: 'Banana already loaded the maximum number of add-ons.',
 newerSchema: 'This add-on needs a newer version of Banana.',
 didNotStart: 'This add-on did not start.',
 stopped: 'This add-on stopped unexpectedly. Turn it off and on again to restart it.',
 sourceTaken: 'Another add-on already serves this source.',
 notPublished: 'Not published yet.',
 downloadFailed: 'Download failed. Check your connection and try again.',
 badSignature: 'Download could not be verified. Nothing was installed.',
 badPackage: 'The download was incomplete or invalid. Nothing was installed.'
};

const NOTICE_TEXT = {
 upToDate: 'Already up to date.'
};

const ACCOUNT_PROBLEM_TEXT = {
 signInFailed: 'Sign-in did not work. Try again.',
 signOutFailed: 'Sign-out did not work. Try again.'
};

export const ADDONS = {list: []};
const searchState = {source: '', term: '', request: null, tracks: [], state: '', timer: 0};
let pendingUninstall = null;
let installingFocusId = null;
let postUninstallFocusId = null;
const addonNotices = new Map();

function cleanText(value, max) {
 return typeof value === 'string' ? value.trim().slice(0, max) : '';
}

function cleanHomepage(value) {
 if (typeof value !== 'string') return '';
 const url = value.trim();
 return url.length <= 200 && SAFE_HTTPS.test(url) ? url : '';
}

function cleanAccount(raw) {
 if (!raw || typeof raw !== 'object' || !ACCOUNT_STATES.has(raw.state)) return null;
 const signingIn = raw.state === 'signingIn';
 const url = signingIn && typeof raw.url === 'string' && raw.url.length <= 500 && SIGN_IN_URL.test(raw.url) ? raw.url : '';
 const code = url && typeof raw.code === 'string' && USER_CODE.test(raw.code) ? raw.code : '';
 return {
  state: raw.state,
  display: cleanText(raw.display, 80),
  needsPremium: raw.needs === 'premium',
  url,
  code,
  problem: Object.hasOwn(ACCOUNT_PROBLEM_TEXT, raw.problem) ? raw.problem : null
 };
}

function cleanAddon(raw) {
 if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null;
 const id = cleanText(raw.id, 64);
 const state = STATES.has(raw.state) ? raw.state : null;
 if (!id || !state) return null;
 const name = cleanText(raw.name, 80) || id;
 const version = cleanText(raw.version, 32);
 const kind = cleanText(raw.kind, 24);
 const source = cleanText(raw.source, 32);
 const capabilities = Array.isArray(raw.capabilities)
  ? raw.capabilities.filter(c => typeof c === 'string' && CAPABILITIES.has(c))
  : [];
 const description = cleanText(raw.description, 300);
 const disclaimer = cleanText(raw.disclaimer, 600);
 const homepage = cleanHomepage(raw.homepage);
 const problem = PROBLEMS.has(raw.problem) ? raw.problem : null;
 const notice = NOTICES.has(raw.notice) ? raw.notice : null;
 const official = typeof raw.official === 'boolean' ? raw.official : null;
 const enabled = typeof raw.enabled === 'boolean' ? raw.enabled : null;
 const account = state === 'on' ? cleanAccount(raw.account) : null;
 return {id, name, version, kind, source, capabilities, description, disclaimer, homepage, state, problem, notice, official, enabled, account};
}

export function resetAddons() {
 ADDONS.list = [];
 pendingUninstall = null;
 installingFocusId = null;
 postUninstallFocusId = null;
 addonNotices.clear();
 resetProviderSearch();
}

export function clearUninstallConfirm() {
 pendingUninstall = null;
 postUninstallFocusId = null;
}

export function clearAddonNotices() {
 installingFocusId = null;
 postUninstallFocusId = null;
 addonNotices.clear();
}

export function addonNoticeText(addon) {
 if (!addon) return '';
 const code = addonNotices.get(addon.id);
 return (code && NOTICE_TEXT[code]) || '';
}

export function pendingUninstallId() {
 return pendingUninstall;
}

function refreshSettingsSafe() {
 const dlg = $('#settings');
 if (dlg && dlg.open) {
  if (eqDragging()) holdRefresh();
  else refreshSettings();
 }
}

function escAddonAttr(id) {
 return typeof CSS !== 'undefined' && typeof CSS.escape === 'function' ? CSS.escape(id) : id.replace(/["\\]/g, '\\$&');
}

function focusAddonAction(act, id) {
 if (typeof id !== 'string' || !id) return false;
 const el = $('#settings .sbody [data-act="' + act + '"][data-addon="' + escAddonAttr(id) + '"]');
 if (el && !el.disabled && typeof el.focus === 'function') { el.focus({preventScroll: true}); return true; }
 return false;
}

function focusAddonRow(id) {
 if (typeof id !== 'string' || !id) return false;
 const el = $('#settings .sbody [data-addon-row="' + escAddonAttr(id) + '"]');
 if (el && typeof el.focus === 'function') { el.focus({preventScroll: true}); return true; }
 return false;
}

function isFocusOnAddon(el, id) {
 if (!el || !id) return false;
 if (el.dataset?.addon === id || el.dataset?.addonRow === id) return true;
 const row = typeof el.closest === 'function' ? el.closest('[data-addon-row]') : null;
 return row?.dataset?.addonRow === id;
}

function focusMovedElsewhere(active, id) {
 if (!active) return false;
 if (typeof document !== 'undefined' && (active === document.body || active === document.documentElement)) return false;
 return !isFocusOnAddon(active, id);
}

function restoreAddonFocus(id) {
 return focusAddonAction('installAddon', id)
  || focusAddonAction('uninstallAddon', id)
  || focusAddonAction('toggleAddon', id)
  || focusAddonRow(id);
}

export function onAddons(payload) {
 if (!payload || typeof payload !== 'object' || !Array.isArray(payload.addons)) return;
 const clearedId = pendingUninstall;
 const uninstalledId = postUninstallFocusId;
 const active = typeof document !== 'undefined' ? document.activeElement : null;
 const activeAddon = active && typeof active.closest === 'function' && active.closest('#settings .sbody') && active.dataset?.addon
  ? active.dataset.addon
  : null;
 const activeAccountAct = activeAddon && ACCOUNT_ACTS.includes(active.dataset.act) ? active.dataset.act : null;
 ADDONS.list = payload.addons.slice(0, MAX_ADDONS).map(cleanAddon).filter(Boolean);
 pendingUninstall = null;
 postUninstallFocusId = null;
 addonNotices.clear();
 for (const addon of ADDONS.list) {
  if (addon.notice) addonNotices.set(addon.id, addon.notice);
 }
 const trackedInstallId = installingFocusId
  || (activeAddon && ADDONS.list.some(a => a.id === activeAddon && a.state === 'installing') ? activeAddon : null);
 refreshSettingsSafe();
 if (trackedInstallId) {
  if (focusMovedElsewhere(active, trackedInstallId)) {
   installingFocusId = null;
  } else {
   const tracked = ADDONS.list.find(a => a.id === trackedInstallId);
   if (tracked && tracked.state === 'installing') {
    installingFocusId = tracked.id;
    focusAddonRow(tracked.id);
   } else {
    installingFocusId = null;
    if (tracked) restoreAddonFocus(tracked.id);
   }
  }
 } else if (uninstalledId) {
  if (!focusMovedElsewhere(active, uninstalledId)) {
   const stillThere = ADDONS.list.find(a => a.id === uninstalledId);
   if (stillThere) {
    focusAddonRow(stillThere.id);
   } else {
    const panel = $('#setPanel');
    if (panel && typeof panel.focus === 'function') panel.focus({preventScroll: true});
   }
  }
 } else if (clearedId && !focusMovedElsewhere(active, clearedId)) {
  focusAddonAction('uninstallAddon', clearedId);
 } else if (activeAccountAct && !eqDragging()) {
  // A sign-in step replaces its buttons, so focus moves to the one that took their place.
  if (!focusAddonAction(activeAccountAct, activeAddon) && !ACCOUNT_ACTS.some(act => focusAddonAction(act, activeAddon))) {
   focusAddonRow(activeAddon);
  }
 }
 if (route.name === 'search') renderView({keepFocus: true});
}

export const hasAddons = () => ADDONS.list.length > 0;

export function searchAddonFor(source) {
 if (typeof source !== 'string' || !source || OFFICIAL_SOURCES.has(source)) return null;
 return ADDONS.list.find(a => a.state === 'on' && a.source === source && a.capabilities.includes('search')) || null;
}

export const canProviderSearch = source => hasOp('providerSearch') && !!searchAddonFor(source);

export function addonStateText(addon) {
 if (!addon) return '';
 if (addon.state === 'installing') return 'Installing...';
 if (addon.state === 'available') return (addon.problem && PROBLEM_TEXT[addon.problem]) || 'Not installed';
 if (addon.state === 'changed') return 'This add-on changed since you turned it on. Turn it on again to use the new version.';
 if (addon.state === 'invalid') return (addon.problem && PROBLEM_TEXT[addon.problem]) || 'This add-on could not be loaded.';
 if (addon.state === 'failed') return (addon.problem && PROBLEM_TEXT[addon.problem]) || 'This add-on stopped unexpectedly. Turn it off and on again to restart it.';
 if (addon.state === 'starting') return 'Starting...';
 if (addon.state === 'on') return 'On';
 return 'Off';
}

export function isAddonSwitchOn(addon) {
 if (!addon) return false;
 if (addon.state === 'invalid') return addon.enabled === true;
 return addon.state === 'on' || addon.state === 'starting' || addon.state === 'failed';
}

export function toggleAddon(id, enabled) {
 if (!hasOp('setAddonEnabled') || typeof id !== 'string' || !id) return false;
 const addon = ADDONS.list.find(a => a.id === id);
 if (!addon || addon.state === 'available' || addon.state === 'installing') return false;
 if (addon.state === 'invalid' && enabled !== false) return false;
 installingFocusId = null;
 postUninstallFocusId = null;
 addonNotices.clear();
 send('setAddonEnabled', {id: addon.id, enabled: enabled === true});
 return true;
}

// Signing in and opening the link happen only for a click the user made, never for a script-made event.
export function addonSignIn(id, trusted) {
 if (trusted !== true || !hasOp('addonAccount')) return false;
 const addon = ADDONS.list.find(a => a.id === id);
 if (addon?.account?.state !== 'signedOut') return false;
 send('addonAccount', {id: addon.id, action: 'signIn'});
 return true;
}

// Also cancels a sign-in that is waiting for the user.
export function addonSignOut(id) {
 if (!hasOp('addonAccount')) return false;
 const addon = ADDONS.list.find(a => a.id === id);
 const state = addon?.account?.state;
 if (state !== 'signingIn' && state !== 'signedIn') return false;
 send('addonAccount', {id: addon.id, action: 'signOut'});
 return true;
}

export function openAddonSignIn(id, trusted) {
 if (trusted !== true || !hasOp('openAddonSignIn')) return false;
 const addon = ADDONS.list.find(a => a.id === id);
 if (!addon?.account?.url) return false;
 send('openAddonSignIn', {id: addon.id});
 return true;
}

export function installAddon(id) {
 if (!hasOp('installAddon') || typeof id !== 'string' || !id) return false;
 const addon = ADDONS.list.find(a => a.id === id);
 if (!addon || addon.official !== true || addon.state === 'installing') return false;
 installingFocusId = addon.id;
 postUninstallFocusId = null;
 addonNotices.clear();
 send('installAddon', {id: addon.id});
 return true;
}

export function requestUninstallAddon(id) {
 if (!hasOp('uninstallAddon') || typeof id !== 'string' || !id) return false;
 const addon = ADDONS.list.find(a => a.id === id);
 if (!addon || addon.state === 'available' || addon.state === 'installing') return false;
 installingFocusId = null;
 postUninstallFocusId = null;
 addonNotices.clear();
 pendingUninstall = addon.id;
 refreshSettingsSafe();
 focusAddonAction('cancelUninstallAddon', addon.id);
 return true;
}

export function cancelUninstallAddon() {
 if (pendingUninstall === null) return false;
 const id = pendingUninstall;
 pendingUninstall = null;
 refreshSettingsSafe();
 focusAddonAction('uninstallAddon', id);
 return true;
}

export function confirmUninstallAddon(id) {
 if (!hasOp('uninstallAddon') || typeof id !== 'string' || !id || pendingUninstall !== id) return false;
 const addon = ADDONS.list.find(a => a.id === id);
 pendingUninstall = null;
 if (!addon || addon.state === 'available' || addon.state === 'installing') {
  refreshSettingsSafe();
  focusAddonRow(id);
  return false;
 }
 postUninstallFocusId = addon.id;
 send('uninstallAddon', {id: addon.id});
 refreshSettingsSafe();
 focusAddonRow(addon.id);
 return true;
}

function sourceInfo(sourceId) {
 const known = sources.find(s => s.id === sourceId);
 if (known) {
  const mark = '<svg class="addonsrc-ic" viewBox="0 0 24 24" width="13" height="13" fill="currentColor" aria-hidden="true"><path d="' + known.logo + '"/></svg>';
  return {label: known.name, html: '<span class="addonsrc">' + mark + '<span>' + esc(known.name) + '</span></span>'};
 }
 if (!sourceId) return {label: '', html: ''};
 return {label: sourceId, html: '<span class="addonsrc"><span>' + esc(sourceId) + '</span></span>'};
}

function accountHtml(addon) {
 const account = addon.account;
 if (!account) return '';
 const canAct = hasOp('addonAccount');
 const button = (act, label) => '<button class="btn ghost" data-act="' + act + '" data-addon="' + esc(addon.id) + '">' + label + '</button>';
 const problem = account.problem ? '<div role="status">' + esc(ACCOUNT_PROBLEM_TEXT[account.problem]) + '</div>' : '';
 let text;
 let buttons = '';
 if (account.state === 'checking') {
  text = '<div>Checking your account...</div>';
 } else if (account.state === 'signedIn') {
  text = '<div>' + (account.display ? 'Signed in as ' + esc(account.display) : 'Signed in') + '</div>';
  if (canAct) buttons = button('addonSignOut', 'Sign out');
 } else if (account.state === 'signingIn') {
  text = '<div role="status">Finish signing in in your browser.</div>'
   + (account.url ? '<div class="addonurl">' + esc(account.url) + '</div>' : '')
   + (account.code ? '<div>Your code: <strong class="addoncode">' + esc(account.code) + '</strong></div>' : '');
  if (account.url && hasOp('openAddonSignIn')) buttons = button('addonOpenSignIn', 'Open link');
  if (canAct) buttons += button('addonSignOut', 'Cancel');
 } else {
  text = '<div>Not signed in.' + (account.needsPremium ? ' A Premium account is needed.' : '') + '</div>';
  if (canAct) buttons = button('addonSignIn', 'Sign in');
 }
 return '<div class="ld addonacct">' + text + problem + (buttons ? '<div class="addonacctacts">' + buttons + '</div>' : '') + '</div>';
}

export function addonsGroupHtml() {
 if (!hasAddons()) return '';
 const canToggle = hasOp('setAddonEnabled');
 const canInstall = hasOp('installAddon');
 const canUninstall = hasOp('uninstallAddon');
 const rows = ADDONS.list.map(addon => {
  const src = sourceInfo(addon.source);
  const manualTag = addon.official === false ? ' <span class="addonver">Not from Banana</span>' : '';
  const title = esc(addon.name)
   + (addon.version ? ' <span class="addonver">' + esc(addon.version) + '</span>' : '')
   + (src.html ? ' ' + src.html : '')
   + manualTag;
  const desc = addon.description ? '<div class="ld">' + esc(addon.description) + '</div>' : '';
  const stateLine = '<div class="ld addonstate">' + esc(addonStateText(addon)) + '</div>';
  const noticeText = addonNoticeText(addon);
  const noticeLine = noticeText ? '<div class="ld addonnotice" role="status">' + esc(noticeText) + '</div>' : '';
  const disclaimer = addon.disclaimer ? '<div class="ld addondisc">' + esc(addon.disclaimer) + '</div>' : '';
  const homepage = addon.homepage
   ? '<div class="ld addonhome">' + esc(addon.homepage) + '</div>'
   : '';
  let controls;
  if (addon.state === 'available' || addon.state === 'installing') {
   const busy = addon.state === 'installing';
   controls = canInstall
    ? '<div class="addonacts"><button class="btn ghost" data-act="installAddon" data-addon="' + esc(addon.id) + '"' + (busy ? ' disabled aria-busy="true"' : '') + '>' + (busy ? 'Installing...' : 'Install') + '</button></div>'
    : '';
  } else {
   const checked = isAddonSwitchOn(addon);
   const disabled = (addon.state === 'invalid' && !checked) || !canToggle;
   const switchBtn = '<button class="switch" role="switch" data-act="toggleAddon" data-addon="' + esc(addon.id) + '" aria-checked="' + checked + '" aria-label="' + esc('Enable ' + addon.name) + '"' + (disabled ? ' disabled' : '') + '></button>';
   const updateBtn = canInstall && addon.official === true && pendingUninstall !== addon.id
    ? '<button class="btn ghost" data-act="installAddon" data-addon="' + esc(addon.id) + '">Check for update</button>'
    : '';
   const uninstallBtn = !canUninstall
    ? ''
    : pendingUninstall === addon.id
     ? '<button class="btn ghost" data-act="cancelUninstallAddon" data-addon="' + esc(addon.id) + '">Keep</button><button class="btn ghost" data-act="confirmUninstallAddon" data-addon="' + esc(addon.id) + '" title="Deletes this add-on and its saved data">Confirm uninstall</button>'
     : '<button class="btn ghost" data-act="uninstallAddon" data-addon="' + esc(addon.id) + '" title="Removes this add-on and its saved data">Uninstall</button>';
   controls = '<div class="addonacts">' + updateBtn + uninstallBtn + switchBtn + '</div>';
  }
  return '<div class="srow addonrow" data-addon-row="' + esc(addon.id) + '" tabindex="-1"><div class="l"><div class="lt">' + title + '</div>' + desc + stateLine + accountHtml(addon) + noticeLine + disclaimer + homepage + '</div>' + controls + '</div>';
 });
 return '<section class="sgroup" aria-label="Add-ons"><h3>Add-ons</h3><div class="scard">' + rows.join('') + '</div></section>';
}

export function resetProviderSearch() {
 clearTimeout(searchState.timer);
 Object.assign(searchState, {source: '', term: '', request: null, tracks: [], state: '', timer: 0});
}

function startProviderSearch(source, term) {
 resetProviderSearch();
 searchState.source = source;
 searchState.term = term;
 searchState.state = 'loading';
 searchState.timer = setTimeout(() => {
  searchState.request = send('providerSearch', {source, query: term});
  if (searchState.request === null) {
   searchState.state = 'failed';
   if (route.name === 'search') renderView({keepFocus: true});
   return;
  }
  searchState.timer = setTimeout(() => {
   searchState.request = null;
   searchState.state = 'failed';
   if (route.name === 'search') renderView({keepFocus: true});
  }, SEARCH_TIMEOUT_MS);
 }, SEARCH_DEBOUNCE_MS);
}

export function retryProviderSearch() {
 if (!searchState.source || !searchState.term || !canProviderSearch(searchState.source)) return;
 startProviderSearch(searchState.source, searchState.term);
 if (route.name === 'search') renderView({keepFocus: true});
}

export function onProviderSearchResults(payload) {
 if (!payload || typeof payload !== 'object') return;
 if (searchState.request === null || payload.source !== searchState.source || payload.query_id !== searchState.request) return;
 clearTimeout(searchState.timer);
 searchState.timer = 0;
 searchState.request = null;
 searchState.tracks = Array.isArray(payload.tracks) ? payload.tracks.slice(0, MAX_RESULTS) : [];
 searchState.state = payload.failed === true ? 'failed' : 'done';
 if (route.name === 'search') renderView({keepFocus: true});
}

export function providerSearchPanel(source, raw) {
 if (!canProviderSearch(source)) return '';
 const term = String(raw || '').trim();
 const label = sourceInfo(source).label || source;
 const heading = '<h1>' + esc(label) + ' results for ' + esc(term) + '</h1>';
 if (new TextEncoder().encode(term).length > MAX_QUERY_BYTES) {
  resetProviderSearch();
  return '<div class="find">' + heading + '<p>Shorten your search and try again.</p></div>';
 }
 if (source !== searchState.source || term !== searchState.term) {
  startProviderSearch(source, term);
 }
 let body;
 if (searchState.state === 'loading') {
  body = '<p role="status">Searching ' + esc(label) + '...</p>';
 } else if (searchState.state === 'failed') {
  body = '<p role="status">Could not reach ' + esc(label) + '. <button class="btn ghost" data-act="providerSearchRetry">Try again</button></p>';
 } else if (source === 'soundcloud') {
  const pending = SC.state === 'adding';
  const rows = searchState.tracks.flatMap(track => {
   const link = scLink(track?.identity?.soundCloud);
   if (!link || typeof track.title !== 'string' || !track.title.trim() || typeof track.artist !== 'string' || !track.artist.trim()) return [];
   const feedback = SC.link === link && SC.state !== 'idle'
    ? '<p role="status">' + esc(MESSAGES[SC.error || SC.state]) + '</p>'
    : '';
   return '<div class="srow"><div><strong>' + esc(track.title) + '</strong><p>Uploaded by ' + esc(track.artist)
    + '</p>' + scLogo(link, 'Open ' + track.title + ' on SoundCloud', '', true) + ' '
    + '<a class="textlink" href="' + esc(link) + '" target="_blank" rel="noopener noreferrer">Open on SoundCloud</a>'
    + feedback + '</div><button class="btn ghost" data-act="scSearchAdd" data-link="' + esc(link) + '"'
    + (pending ? ' disabled' : '') + '>Add to queue</button></div>';
  });
  body = rows.length ? rows.join('') : '<p>No SoundCloud tracks found.</p>';
 } else {
  const plays = !!searchAddonFor(source)?.capabilities.includes('play');
  const rows = searchState.tracks.flatMap(track => {
   if (!track || typeof track.title !== 'string' || !track.title.trim() || typeof track.artist !== 'string' || !track.artist.trim()) return [];
   const text = '<div><strong>' + esc(track.title) + '</strong><p>' + esc(track.artist) + '</p></div>';
   const named = track.identity?.addon;
   if (!plays || named?.source !== source || typeof named.id !== 'string') return '<div class="srow">' + text + '</div>';
   const id = songFromMeta(track);
   return '<div class="srow" data-song="' + esc(id) + '">' + text + '<div class="addonacts">'
    + '<button class="btn ghost" data-act="playSong" data-id="' + esc(id) + '" aria-label="Play ' + esc(track.title) + '">Play</button>'
    + overflowBtn(track.title) + '</div></div>';
  });
  body = rows.length ? rows.join('') : '<p>No ' + esc(label) + ' tracks found.</p>';
 }
 return '<div class="find">' + heading + body + '</div>';
}
