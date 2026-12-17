'use strict';
// Network, navigation, popup and permission policy for the helper. Pure: no Electron.
//
// Every host below has a `status`:
//   recorded-p0  seen in the P0 spike (apple-spike/REPORT.md): js-cdn.music.apple.com, 4 requests, script loading.
//   confirm-p1   a candidate. Enabled so the first real run can work, but NOT yet recorded. P1 (real token,
//                real sign-in, real playback) must record the hosts actually used and narrow or remove these.
// Anything not listed is cancelled by the main process, and the host name is reported once as
// error{code:"request-blocked"} so P1 can see exactly what is missing.

const SCHEME = 'banana-apple';
const PLAYER_HOST = 'player';
const PLAYER_ORIGIN = `${SCHEME}://${PLAYER_HOST}`;
const PARTITION = 'persist:apple';

// Local player files served by the scheme handler. Explicit map: no path walking.
const PLAYER_FILES = Object.freeze({
  '/index.html': { name: 'index.html', type: 'text/html; charset=utf-8', html: true },
  '/controller.js': { name: 'controller.js', type: 'text/javascript; charset=utf-8', html: false },
  '/player.js': { name: 'player.js', type: 'text/javascript; charset=utf-8', html: false },
});

const PAGE_TYPES = ['script', 'stylesheet', 'image', 'font', 'xhr', 'media', 'other', 'ping', 'cspReport'];
const FRAME_TYPES = ['mainFrame', 'subFrame'];

const HOSTS = Object.freeze([
  { host: 'js-cdn.music.apple.com', role: 'musickit', types: ['script', 'xhr', 'other'], pathPrefix: '/musickit/', status: 'recorded-p0' },
  // Sign-in popup and the frames it embeds. Hosts from Apple's documented MusicKit auth flow, not yet recorded.
  { host: 'authorize.music.apple.com', role: 'auth', types: [...FRAME_TYPES, ...PAGE_TYPES], status: 'confirm-p1' },
  { host: 'idmsa.apple.com', role: 'auth', types: [...FRAME_TYPES, ...PAGE_TYPES], status: 'confirm-p1' },
  { host: 'appleid.apple.com', role: 'auth', types: [...FRAME_TYPES, ...PAGE_TYPES], status: 'confirm-p1' },
  { host: 'appleid.cdn-apple.com', role: 'auth', types: ['script', 'stylesheet', 'image', 'font'], status: 'confirm-p1' },
  // Catalog and library API used by music.api.music(...).
  { host: 'amp-api.music.apple.com', role: 'api', types: ['xhr'], status: 'confirm-p1' },
  { host: 'api.music.apple.com', role: 'api', types: ['xhr'], status: 'confirm-p1' },
  // Licence and media. Wildcard on purpose for the first real run, to be narrowed to the recorded hosts in P1.
  { host: '*.itunes.apple.com', role: 'license-media', types: ['xhr', 'media', 'other'], status: 'confirm-p1' },
  // Artwork.
  { host: '*.mzstatic.com', role: 'image', types: ['image'], status: 'confirm-p1' },
]);

// Widevine CDM component updater (Google). These requests come from the browser process, not a page,
// so they are allowed only when the request has no web contents. Hosts from castLabs/Parachord notes: confirm in P1.
const COMPONENT_UPDATER_HOSTS = Object.freeze([
  { host: 'update.googleapis.com', status: 'confirm-p1' },
  { host: 'clients2.google.com', status: 'confirm-p1' },
  { host: '*.gvt1.com', status: 'confirm-p1' },
  { host: 'dl.google.com', status: 'confirm-p1' },
]);

function hostMatches(host, pattern) {
  if (pattern.startsWith('*.')) {
    const base = pattern.slice(2);
    return host.length > base.length + 1 && host.endsWith('.' + base);
  }
  return host === pattern;
}

function parseUrl(raw) {
  try {
    return new URL(raw);
  } catch (_) {
    return null;
  }
}

function plainHttps(u) {
  return u && u.protocol === 'https:' && !u.username && !u.password && u.port === '';
}

function authHost(u) {
  return plainHttps(u) && HOSTS.some((h) => h.role === 'auth' && hostMatches(u.hostname, h.host));
}

function isPlayerUrl(raw) {
  const u = parseUrl(raw);
  return !!u && u.protocol === SCHEME + ':' && u.hostname === PLAYER_HOST && !u.username && !u.password && u.port === '';
}

/**
 * Decide one network request. Returns { allow, reason, host, status? }.
 * `fromPage` is true when the request belongs to a web contents (a window), false for browser-process requests.
 */
function decideRequest({ url, resourceType = 'other', fromPage = true }) {
  const u = parseUrl(url);
  if (!u) return { allow: false, reason: 'bad-url', host: '' };
  const host = u.hostname;

  if (u.protocol === SCHEME + ':') {
    return isPlayerUrl(url)
      ? { allow: true, reason: 'player-origin', host }
      : { allow: false, reason: 'wrong-scheme-host', host };
  }
  if (u.protocol === 'data:') {
    return resourceType === 'image' || resourceType === 'media' || resourceType === 'font'
      ? { allow: true, reason: 'data-url', host: '' }
      : { allow: false, reason: 'data-url-type', host: '' };
  }
  if (u.protocol === 'blob:') {
    // blob:banana-apple://player/<uuid> only; an opaque blob:null/... origin is not accepted.
    return u.pathname.startsWith(PLAYER_ORIGIN + '/')
      ? { allow: true, reason: 'blob-url', host: '' }
      : { allow: false, reason: 'blob-origin', host: '' };
  }
  if (u.protocol !== 'https:') return { allow: false, reason: 'scheme', host };
  if (u.username || u.password || u.port !== '') return { allow: false, reason: 'userinfo-or-port', host };

  if (!fromPage) {
    const c = COMPONENT_UPDATER_HOSTS.find((e) => hostMatches(host, e.host));
    if (c) return { allow: true, reason: 'component-updater', host, status: c.status };
  }
  for (const entry of HOSTS) {
    if (!hostMatches(host, entry.host)) continue;
    if (!entry.types.includes(resourceType)) continue;
    if (entry.pathPrefix && !u.pathname.startsWith(entry.pathPrefix)) continue;
    return { allow: true, reason: entry.role, host, status: entry.status };
  }
  return { allow: false, reason: 'not-allowlisted', host };
}

/** window.open from the hidden player page: only an Apple auth host, once at a time. */
function decideWindowOpen({ url, openerUrl, popupOpen = false }) {
  if (!isPlayerUrl(openerUrl)) return { allow: false, reason: 'opener-not-player' };
  if (popupOpen) return { allow: false, reason: 'popup-already-open' };
  const u = parseUrl(url);
  if (!authHost(u)) return { allow: false, reason: 'not-auth-host' };
  return { allow: true, reason: 'auth-popup' };
}

/** will-navigate / will-redirect / will-frame-navigate. `role` is 'player' or 'popup'. */
function decideNavigation({ url, role }) {
  if (role === 'player') {
    const u = parseUrl(url);
    const ok = isPlayerUrl(url) && u && !!PLAYER_FILES[u.pathname === '/' ? '/index.html' : u.pathname];
    return { allow: !!ok, reason: ok ? 'player-page' : 'player-locked' };
  }
  const ok = authHost(parseUrl(url));
  return { allow: ok, reason: ok ? 'auth-host' : 'popup-locked' };
}

/** Only what EME needs, only for the player page. P0 saw no permission request during playback. */
function decidePermission({ permission, requestingUrl }) {
  const ok = permission === 'mediaKeySystem' && isPlayerUrl(requestingUrl);
  return { allow: ok, reason: ok ? 'eme' : 'denied' };
}

/** CSP for the player page, derived from the same table so the two cannot drift apart. */
function buildCsp() {
  const withType = (type) => HOSTS.filter((h) => h.role !== 'auth' && h.types.includes(type)).map((h) => `https://${h.host}`);
  const unique = (list) => [...new Set(list)];
  return [
    "default-src 'none'",
    `script-src 'self' https://js-cdn.music.apple.com`,
    `connect-src 'self' ${unique(withType('xhr')).join(' ')}`.trim(),
    `img-src 'self' data: ${unique(withType('image')).join(' ')}`.trim(),
    "media-src 'self' blob:",
    "worker-src 'self' blob:",
    "style-src 'self'",
    "font-src 'self'",
    "frame-src 'none'",
    "object-src 'none'",
    "base-uri 'none'",
    "form-action 'none'",
    "frame-ancestors 'none'",
  ].join('; ');
}

module.exports = {
  SCHEME, PLAYER_HOST, PLAYER_ORIGIN, PARTITION, PLAYER_FILES, HOSTS, COMPONENT_UPDATER_HOSTS,
  hostMatches, isPlayerUrl, decideRequest, decideWindowOpen, decideNavigation, decidePermission, buildCsp,
};
