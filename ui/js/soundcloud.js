import {hasOp, live, send} from './host.js';
import {artPath} from './logic/clean.js';
import {setSidebarSoundCloud} from './providers.js';
import {route} from './router.js';
import {Lib, song} from './state.js';
import {$, esc} from './ui/dom.js';
import {SERVICE_PATHS} from './ui/icons.js';
import {renderView} from './views/index.js';
import {refreshSettings} from './views/settings.js';
import {renderPlaylists} from './views/sidebar.js';

/* ---------- SoundCloud links and credit ----------
   A pasted track link goes to the host, which reads its title, uploader and artwork from
   SoundCloud and queues it. Every SoundCloud item shows its uploader, the SoundCloud logo linked to the
   work and a link to the original page wherever it can be played: Up next, Now playing and the bar. */

// The one public link form the host accepts and returns: https://soundcloud.com/<owner>/<track> or
// https://soundcloud.com/<owner>/sets/<playlist>, no query, no fragment.
export const SC_LINK = /^https:\/\/soundcloud\.com\/[A-Za-z0-9_-]+\/(?:sets\/)?[A-Za-z0-9_-]+$/;
export const SC_HOME = 'https://soundcloud.com/';
const RESERVED_OWNERS = new Set(['discover', 'search', 'you', 'pages', 'settings', 'upload', 'stream', 'charts', 'stations']);
const RESERVED_TRACKS = new Set(['albums', 'tracks', 'sets', 'reposts', 'likes', 'followers', 'following', 'popular-tracks', 'comments']);
export const scLink = v => typeof v === 'string' && SC_LINK.test(v) ? v : null;

/* Text that is meant as a SoundCloud address, so the search box offers to add it instead of searching. */
export const looksLikeSoundCloud = text => /^(?:https?:\/\/)?(?:www\.|m\.|on\.)?soundcloud\.com(?:[/?#]|$)/i.test(String(text || '').trim());

/* Turns pasted text into the canonical link, or names what is wrong with it. Share links carry
   tracking parameters (?si=, utm_) that are dropped; a private link's secret is never sent. */
export function parseLink(text) {
 const raw = String(text || '').trim();
 if (!looksLikeSoundCloud(raw)) return {error: 'notTrack'};
 let url;
 try { url = new URL(/^https?:\/\//i.test(raw) ? raw : 'https://' + raw); } catch { return {error: 'notTrack'}; }
 const host = url.hostname.toLowerCase();
 if (host === 'on.soundcloud.com') return {error: 'short'};
 if (url.username || url.password || url.port || !['soundcloud.com', 'www.soundcloud.com', 'm.soundcloud.com'].includes(host)) return {error: 'notTrack'};
 const parts = url.pathname.replace(/\/+$/, '').split('/').slice(1);
 // A private share link adds a secret segment (/owner/track/s-..., /owner/sets/name/s-...) or parameter.
 const secret = parts.length === (parts[1] === 'sets' ? 4 : 3) && /^s-[A-Za-z0-9]+$/.test(parts[parts.length - 1]);
 if (secret || url.searchParams.has('secret_token')) return {error: 'private'};
 const shape = parts.length === 2 ? !RESERVED_TRACKS.has(parts[1]) : parts.length === 3 && parts[1] === 'sets';
 if (!shape || RESERVED_OWNERS.has(parts[0])) return {error: 'notTrack'};
 // A playlist's own credit would show while its tracks play, so only single tracks are added for now.
 // The host refuses playlist links as well.
 if (parts[1] === 'sets') return {error: 'playlist'};
 const link = 'https://soundcloud.com/' + parts.join('/');
 return SC_LINK.test(link) ? {link} : {error: 'notTrack'};
}

export const MESSAGES = {
 adding: 'Getting the details from SoundCloud.',
 added: 'Added to Up next.',
 lookup: 'Couldn\'t open that link. Check that the track is public, then try again.',
 busy: 'Another SoundCloud link is still loading. Try again in a moment.',
 timeout: 'SoundCloud didn\'t answer. Try again in a moment.',
 unavailable: 'SoundCloud isn\'t available right now.',
 desktop: 'SoundCloud links play in the Banana desktop app.',
 short: 'Short links don\'t work here. Open the link in your browser, then copy the full address.',
 private: 'Private links can\'t play here. Use a public track.',
 playlist: 'Playlists can\'t be added yet. Open a track from the playlist on SoundCloud and paste its link.',
 notTrack: 'That isn\'t a SoundCloud track link. Open the track on SoundCloud and copy its address.'
};
export const LOOKUP_TIMEOUT_MS = 15000;

/* One link at a time: the host also refuses a second while one resolves. */
export const SC = {state: 'idle', link: null, error: null, timer: 0};
const rerender = () => { if (route.name === 'search') renderView({keepFocus: true}); };
const catalog = {available: false, term: '', request: null, tracks: [], state: '', timer: 0};

const ACCOUNT_STATES = new Set(['unavailable', 'disconnected', 'signingIn', 'connected']);
const ACCOUNT_REASONS = new Set(['notAvailable', 'cancelled', 'expired', 'failed']);
export const SC_ACCOUNT = {state: 'unavailable', available: false, account: '', reason: 'notAvailable', received: false};

export const soundCloudAccountSupported = () => hasOp('soundCloudSignIn');

export function resetSoundCloudAccount() {
 Object.assign(SC_ACCOUNT, {state: 'unavailable', available: false, account: '', reason: 'notAvailable', received: false});
 setSidebarSoundCloud({connected: false, account: ''});
}

export function onAccountStatus(payload) {
 if (!payload || typeof payload !== 'object' || !ACCOUNT_STATES.has(payload.state)) return;
 const available = payload.available === true;
 const account = typeof payload.account === 'string' ? payload.account.trim().slice(0, 64) : '';
 const reason = ACCOUNT_REASONS.has(payload.reason) ? payload.reason : null;
 Object.assign(SC_ACCOUNT, {state: payload.state, available, account, reason, received: true});
 setSidebarSoundCloud({connected: payload.state === 'connected', account});
 renderPlaylists();
 const dlg = $('#settings');
 if (dlg && dlg.open) refreshSettings();
}

export function soundCloudAccountRow() {
 if (!SC_ACCOUNT.received || SC_ACCOUNT.state === 'unavailable') {
  return {
   line: 'SoundCloud sign-in is not available yet. You can still paste public track links in Search.',
   act: 'accountConnect',
   label: 'Connect',
   disabled: true,
   title: 'Not available yet'
  };
 }
 if (SC_ACCOUNT.state === 'signingIn') {
  return {
   line: 'Finish signing in in your browser.',
   act: 'accountConnect',
   label: 'Signing in...',
   disabled: true,
   title: ''
  };
 }
 if (SC_ACCOUNT.state === 'connected') {
  return {
   line: SC_ACCOUNT.account ? 'Connected as ' + SC_ACCOUNT.account : 'Connected',
   act: 'accountDisconnect',
   label: 'Disconnect',
   disabled: false,
   title: ''
  };
 }
 const line = SC_ACCOUNT.reason === 'cancelled' ? 'Sign-in was cancelled. Try again when you are ready.'
  : SC_ACCOUNT.reason === 'expired' ? 'Session expired. Sign in again to reconnect.'
  : SC_ACCOUNT.reason === 'failed' ? 'Could not sign in to SoundCloud. Try again.'
  : 'Not connected';
 return {line, act: 'accountConnect', label: 'Connect', disabled: false, title: ''};
}

export function soundCloudSignIn(trusted) {
 if (!trusted || !hasOp('soundCloudSignIn') || !SC_ACCOUNT.available) return;
 if (SC_ACCOUNT.state === 'signingIn') return;
 send('soundCloudSignIn');
 SC_ACCOUNT.state = 'signingIn';
 SC_ACCOUNT.reason = null;
 const dlg = $('#settings');
 if (dlg && dlg.open) refreshSettings();
}

export function soundCloudSignOut(trusted) {
 if (!trusted || !hasOp('soundCloudSignOut')) return;
 send('soundCloudSignOut');
}

export function onCatalogStatus(payload) {
 const available = payload?.available === true && hasOp('soundCloudSearch');
 if (available === catalog.available) return;
 catalog.available = available;
 resetCatalogSearch();
 rerender();
}

export function resetCatalogSearch() {
 clearTimeout(catalog.timer);
 Object.assign(catalog, {term: '', request: null, tracks: [], state: '', timer: 0});
}

export function onCatalogResults(payload) {
 if (catalog.request === null || payload?.query_id !== catalog.request) return;
 clearTimeout(catalog.timer);
 catalog.request = null;
 catalog.tracks = Array.isArray(payload.tracks) ? payload.tracks.slice(0, 25) : [];
 catalog.state = payload.failed === true ? 'failed' : 'done';
 rerender();
}

export function catalogPanel(raw) {
 if (!catalog.available) return '';
 const term = raw.trim();
 const heading = '<h1>SoundCloud results for ' + esc(term) + '</h1>';
 const retry = '<button class="btn ghost" data-act="scSearchRetry">Try again</button>';
 if (new TextEncoder().encode(term).length > 120) {
  resetCatalogSearch();
  return '<div class="find">' + heading + '<p>Shorten your search and try again.</p></div>';
 }
 if (term !== catalog.term) {
  resetCatalogSearch();
  catalog.term = term;
  catalog.state = 'loading';
  catalog.timer = setTimeout(() => {
   catalog.request = send('soundCloudSearch', {query: term});
   catalog.timer = setTimeout(() => {
    catalog.request = null;
    catalog.state = 'failed';
    rerender();
   }, 25000);
  }, 350);
 }
 let body;
 if (catalog.state === 'loading') body = '<p role="status">Searching SoundCloud...</p>';
 else if (catalog.state === 'failed') body = '<p role="status">Could not reach SoundCloud. ' + retry + '</p>';
 else {
  const rows = catalog.tracks.flatMap(track => {
   const link = scLink(track?.identity?.soundCloud);
   if (!link || typeof track.title !== 'string' || typeof track.artist !== 'string' || !track.artist) return [];
   const pending = SC.state === 'adding';
   const feedback = SC.link === link && SC.state !== 'idle'
    ? '<p role="status">' + esc(MESSAGES[SC.error || SC.state]) + '</p>' : '';
   return '<div class="srow"><div><strong>' + esc(track.title) + '</strong><p>Uploaded by ' + esc(track.artist)
    + '</p>' + scLogo(link, 'Open ' + track.title + ' on SoundCloud', '', true) + ' '
    + '<a class="textlink" href="' + esc(link) + '" target="_blank" rel="noopener noreferrer">Open on SoundCloud</a>'
    + feedback + '</div><button class="btn ghost" data-act="scSearchAdd" data-link="' + esc(link) + '"'
    + (pending ? ' disabled' : '') + '>Add to queue</button></div>';
  });
  body = rows.length ? rows.join('') : '<p>No SoundCloud tracks found.</p>';
 }
 return '<div class="find">' + heading + body + '</div>';
}

function settle(state, error = null) { clearTimeout(SC.timer); SC.timer = 0; SC.state = state; SC.error = error; rerender(); }
export const canAdd = () => live && hasOp('addSoundCloudLink');

export function addLink(text) {
 if (SC.state === 'adding') return;
 const parsed = parseLink(text);
 SC.link = parsed.link || null;
 if (parsed.error) { settle('failed', parsed.error); return; }
 if (!canAdd()) { settle('failed', 'desktop'); return; }
 send('addSoundCloudLink', {permalink: parsed.link});
 clearTimeout(SC.timer);
 SC.state = 'adding'; SC.error = null;
 SC.timer = setTimeout(() => { if (SC.state === 'adding') settle('failed', 'timeout'); }, LOOKUP_TIMEOUT_MS);
 rerender();
}
/* A new query starts over. */
export function resetLink() { if (SC.state !== 'adding') { clearTimeout(SC.timer); SC.timer = 0; SC.state = 'idle'; SC.error = null; SC.link = null; } }

/* The host's answer to a pending link. True when the error was ours, so no generic toast shows. */
export function onLinkError(code) {
 if (SC.state !== 'adding') return false;
 settle('failed', code === 'soundCloudLookupBusy' ? 'busy' : code === 'notAllowed' ? 'unavailable' : 'lookup');
 return true;
}
export function onLinkQueued(entries) {
 if (SC.state !== 'adding' || !SC.link) return;
 if (entries.some(e => e && e.track && e.track.identity && e.track.identity.soundCloud === SC.link)) settle('added');
}

/* Each queue entry is its own song, so a playlist's current sound never renames another entry. */
export function scSong(e) {
 const tr = e.track || {}, link = scLink(tr.identity && tr.identity.soundCloud);
 if (!link) return null;
 const o = e.origin && typeof e.origin === 'object' && e.origin.soundCloud && typeof e.origin.soundCloud === 'object' ? e.origin.soundCloud : {};
 const id = 'sc.' + e.id, ms = +(tr.durationMs ?? tr.duration_ms);
 const s = Lib.songs.get(id) || {id, transient: true};
 Object.assign(s, {title: String(tr.title ?? ''), artistName: String(tr.artist ?? ''), albumName: String(tr.album ?? ''), durationMs: Number.isFinite(ms) && ms > 0 ? Math.min(Math.round(ms), 604800000) : 0, identity: {soundCloud: link}, art: artPath(o.thumbnailUrl), sc: {link, sound: scLink(o.soundUrl)}});
 Lib.songs.set(id, s);
 return id;
}
export const isSc = id => !!(song(id) && song(id).sc);

/* The SoundCloud logo, linked. It opens in the browser: the desktop turns a new-window request for a
   SoundCloud page into the default browser and never opens it in Banana. A queue row has no room for the
   wordmark, so it passes mark and gets the small cloud with the same link and label. */
export function scLogo(href, label, cls = '', mark = false) {
 const to = href === SC_HOME ? SC_HOME : scLink(href) || SC_HOME;
 const art = mark ? '<svg class="scmark" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">' + SERVICE_PATHS.soundcloud + '</svg>' : '<img class="logo-dark" alt="" src="/img/soundcloud-logo-white.png" width="200" height="24"><img class="logo-light" alt="" src="/img/soundcloud-logo-black.png" width="200" height="24">';
 return '<a class="sclogo' + (cls ? ' ' + cls : '') + '" href="' + esc(to) + '" target="_blank" rel="noopener noreferrer" aria-label="' + esc(label) + '">' + art + '</a>';
}
/* Where a credit points: the sound playing now when the widget named a public page, else the item. */
export const workLink = s => s && s.sc ? s.sc.sound || s.sc.link : null;
export const logoLabel = s => 'Open ' + s.title + ' by ' + s.artistName + ' on SoundCloud';

/* Now playing: who made it, the linked logo, and a plain link to the original page. */
export function scCredit(s) {
 const to = workLink(s);
 // The sentence wraps instead of truncating, so the uploader's full name always shows.
 return '<div class="sccredit"><span class="scby">From SoundCloud, uploaded by ' + esc(s.artistName) + '</span><span class="sclinks">' + scLogo(to, logoLabel(s)) + '<a class="textlink" href="' + esc(to) + '" target="_blank" rel="noopener noreferrer">Open on SoundCloud</a></span></div>';
}

/* The search page for a pasted link. */
export function linkPanel(q) {
 const parsed = parseLink(q), adding = SC.state === 'adding';
 const shown = parsed.link || String(q).trim();
 const problem = parsed.error || (!canAdd() ? 'desktop' : null);
 // What is wrong with the text itself comes first; a host answer only shows for the link it was about.
 const msg = adding ? MESSAGES.adding : problem ? MESSAGES[problem] : SC.link !== parsed.link ? '' : SC.state === 'added' ? MESSAGES.added : SC.state === 'failed' && SC.error ? MESSAGES[SC.error] : '';
 const warn = !adding && !!msg && msg !== MESSAGES.added;
 return '<div class="pagehead"><div><h1>SoundCloud link</h1></div></div>' +
  '<section class="sec scadd" aria-labelledby="scaddh"><h2 class="sr" id="scaddh">Add from SoundCloud</h2>' +
  '<div class="scbox"><span class="scurl ellipsis">' + esc(shown) + '</span>' +
  '<button class="btn primary" data-act="scAdd"' + (adding || problem ? ' disabled' : '') + (adding ? ' aria-busy="true"' : '') + '>' + (adding ? 'Adding' : 'Add to queue') + '</button></div>' +
  '<p class="scmsg' + (warn ? ' warn' : '') + '" role="status">' + esc(msg) + '</p>' +
  '<p class="scnote">' + scLogo(SC_HOME, 'Open SoundCloud') + '<span>Plays through SoundCloud\'s own player. Search inside SoundCloud isn\'t available, so paste a link to a public track.</span></p></section>';
}
