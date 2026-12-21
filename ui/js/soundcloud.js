import {hasOp, live, send} from './host.js';
import {artPath} from './logic/clean.js';
import {route} from './router.js';
import {Lib, song} from './state.js';
import {esc} from './ui/dom.js';
import {SERVICE_PATHS} from './ui/icons.js';
import {renderView} from './views/index.js';

/* ---------- SoundCloud links and credit ----------
   A pasted track link goes to the host, which reads its title, uploader and artwork from
   SoundCloud and queues it. A pasted playlist link goes the same way: the host reads the songs of the
   playlist, settles each one's own uploader, and queues them as ordinary songs in playlist order. The ones
   it cannot credit or that do not play in full are left out, and the answer says which and why. Every
   SoundCloud item shows its uploader, the SoundCloud logo linked to the work and a link to the original
   page wherever it can be played: Up next, Now playing and the bar. */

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
 const link = 'https://soundcloud.com/' + parts.join('/');
 return SC_LINK.test(link) ? {link} : {error: 'notTrack'};
}
export const isPlaylistLink = link => typeof link === 'string' && link.includes('/sets/');

export const MESSAGES = {
 adding: 'Getting the details from SoundCloud.',
 addingPlaylist: 'Reading the playlist from SoundCloud. A long one takes a moment.',
 added: 'Added to Up next.',
 lookup: 'Couldn\'t open that link. Check that it is public, then try again.',
 busy: 'Another SoundCloud link is still loading. Try again in a moment.',
 timeout: 'SoundCloud didn\'t answer. Try again in a moment.',
 unavailable: 'SoundCloud isn\'t available right now.',
 desktop: 'SoundCloud links play in the Banana desktop app.',
 short: 'Short links don\'t work here. Open the link in your browser, then copy the full address.',
 private: 'Private links can\'t play here. Use a public track or playlist.',
 none: 'None of the songs in that playlist could be added.',
 notTrack: 'That isn\'t a SoundCloud track or playlist link. Open it on SoundCloud and copy its address.'
};
/* Why a playlist song was left out, as the host names it. */
export const SKIP_REASONS = {
 unavailable: 'private, removed, or not available here',
 preview: 'SoundCloud only plays a preview of it',
 credit: 'its uploader could not be confirmed'
};
export const LOOKUP_TIMEOUT_MS = 15000;
/* A playlist is read first and then settled song by song, so it is given longer. */
export const PLAYLIST_TIMEOUT_MS = 45000;
/* The most songs the host names when it leaves some out. */
export const MAX_SKIPPED_SHOWN = 8;

/* One link at a time: the host also refuses a second while one resolves. `result` is the host's answer for a
   playlist: how many songs joined Up next and which were left out. */
export const SC = {state: 'idle', link: null, error: null, timer: 0, result: null};
const rerender = () => { if (route.name === 'search') renderView({keepFocus: true}); };
function settle(state, error = null, result = null) { clearTimeout(SC.timer); SC.timer = 0; SC.state = state; SC.error = error; SC.result = result; rerender(); }
export const canAdd = () => live && hasOp('addSoundCloudLink');

export function addLink(text) {
 if (SC.state === 'adding') return;
 const parsed = parseLink(text);
 SC.link = parsed.link || null;
 SC.result = null;
 if (parsed.error) { settle('failed', parsed.error); return; }
 if (!canAdd()) { settle('failed', 'desktop'); return; }
 send('addSoundCloudLink', {permalink: parsed.link});
 clearTimeout(SC.timer);
 SC.state = 'adding'; SC.error = null;
 SC.timer = setTimeout(() => { if (SC.state === 'adding') settle('failed', 'timeout'); }, isPlaylistLink(parsed.link) ? PLAYLIST_TIMEOUT_MS : LOOKUP_TIMEOUT_MS);
 rerender();
}
/* A new query starts over. */
export function resetLink() { if (SC.state !== 'adding') { clearTimeout(SC.timer); SC.timer = 0; SC.state = 'idle'; SC.error = null; SC.link = null; SC.result = null; } }

/* The host's answer to a pending link. True when the error was ours, so no generic toast shows. */
export function onLinkError(code) {
 if (SC.state !== 'adding') return false;
 settle('failed', code === 'soundCloudLookupBusy' ? 'busy' : code === 'notAllowed' ? 'unavailable' : 'lookup');
 return true;
}
/* The host's answer to a playlist link: what joined Up next and which songs were left out. Its numbers and text are
   bounded and read as plain data; nothing from it becomes markup but through esc(). */
const count = v => Number.isFinite(+v) && +v >= 0 ? Math.min(Math.round(+v), 100000) : 0;
export function onPlaylistResult(p) {
 if (SC.state !== 'adding' || !isPlaylistLink(SC.link)) return false;
 const o = p && typeof p === 'object' ? p : {};
 const skipped = (Array.isArray(o.skipped) ? o.skipped : []).slice(0, MAX_SKIPPED_SHOWN).map(s => {
  const x = s && typeof s === 'object' ? s : {};
  return {position: count(x.position), title: typeof x.title === 'string' ? x.title : '', reason: SKIP_REASONS[x.reason] ? x.reason : 'unavailable'};
 });
 const result = {queued: count(o.queued), total: count(o.total), skipped, omitted: count(o.omitted), capped: o.capped === true};
 if (result.queued > 0) settle('added', null, result); else settle('failed', 'none', result);
 return true;
}
const songs = n => n + (n === 1 ? ' song' : ' songs');
/* The line for a finished playlist: what was added, how many were left out, and a long playlist's limit. */
export function playlistMessage(r) {
 const left = r.skipped.length + r.omitted;
 let msg = r.queued ? 'Added ' + songs(r.queued) + ' to Up next.' : MESSAGES.none;
 if (r.queued && left) msg += ' ' + (left === 1 ? '1 song was' : songs(left) + ' were') + ' left out.';
 if (r.capped) msg += ' The playlist has ' + songs(r.total) + ', and only the first ' + (r.queued + left) + ' were taken.';
 return msg;
}
/* The songs that were left out, each with its place in the playlist and why. */
function skippedList(r) {
 if (!r || (!r.skipped.length && !r.omitted)) return '';
 const rows = r.skipped.map(s => '<li>Song ' + s.position + (s.title ? ', ' + esc(s.title) : '') + ': ' + esc(SKIP_REASONS[s.reason]) + '.</li>');
 if (r.omitted) rows.push('<li>' + (r.omitted === 1 ? '1 more song was' : songs(r.omitted) + ' more were') + ' left out for the same kinds of reasons.</li>');
 return '<ul class="scskips" aria-label="Songs left out">' + rows.join('') + '</ul>';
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
 const mine = !adding && !problem && SC.link === parsed.link;
 const msg = adding ? (isPlaylistLink(parsed.link) ? MESSAGES.addingPlaylist : MESSAGES.adding) : problem ? MESSAGES[problem] : !mine ? '' : SC.state === 'added' ? (SC.result ? playlistMessage(SC.result) : MESSAGES.added) : SC.state === 'failed' && SC.error ? MESSAGES[SC.error] : '';
 const warn = !adding && !!msg && !(mine && SC.state === 'added');
 return '<div class="pagehead"><div><h1>SoundCloud link</h1></div></div>' +
  '<section class="sec scadd" aria-labelledby="scaddh"><h2 class="sr" id="scaddh">Add from SoundCloud</h2>' +
  '<div class="scbox"><span class="scurl ellipsis">' + esc(shown) + '</span>' +
  '<button class="btn primary" data-act="scAdd"' + (adding || problem ? ' disabled' : '') + (adding ? ' aria-busy="true"' : '') + '>' + (adding ? 'Adding' : 'Add to queue') + '</button></div>' +
  '<p class="scmsg' + (warn ? ' warn' : '') + '" role="status">' + esc(msg) + '</p>' + (mine ? skippedList(SC.result) : '') +
  '<p class="scnote">' + scLogo(SC_HOME, 'Open SoundCloud') + '<span>Plays through SoundCloud\'s own player. Search inside SoundCloud isn\'t available, so paste a link to a public track or playlist.</span></p></section>';
}
