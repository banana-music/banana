import {A, hasOp, live, quiet, send} from './host.js';
import {SC_LINK, artPath, scLink} from './logic/clean.js';
import {route} from './router.js';
import {Lib, S, scTrackLink, song} from './state.js';
import {esc} from './ui/dom.js';
import {SERVICE_PATHS} from './ui/icons.js';
import {toast} from './ui/toast.js';
import {renderView} from './views/index.js';

/* ---------- SoundCloud links and credit ----------
   A pasted track link goes to the host, which reads its title, uploader and artwork from
   SoundCloud and queues it. Every SoundCloud item shows its uploader, the SoundCloud logo linked to the
   work and a link to the original page wherever it can be played: Up next, Now playing and the bar. */

export {SC_LINK, scLink};
export const SC_HOME = 'https://soundcloud.com/';
const RESERVED_OWNERS = new Set(['discover', 'search', 'you', 'pages', 'settings', 'upload', 'stream', 'charts', 'stations']);
const RESERVED_TRACKS = new Set(['albums', 'tracks', 'sets', 'reposts', 'likes', 'followers', 'following', 'popular-tracks', 'comments']);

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

/* What a song row says when its song could not be had. The other words fit a row as they are. */
const ROW_MESSAGES = {...MESSAGES, lookup: 'Couldn\'t get that song from SoundCloud. It may be private or removed.'};

/* One link at a time: the host also refuses a second while one resolves. `row` is set when a song row asked rather than the
   panel for a pasted link: 'play' plays the song as soon as it is in the queue, 'next' leaves it next in Up next. `before`
   holds the queue entries that were there already, so an older entry of the same song is not taken for the new one. */
export const SC = {state: 'idle', link: null, error: null, timer: 0, row: null, before: new Set()};
const rerender = () => { if (route.name === 'search') renderView({keepFocus: true}); };
function settle(state, error = null) {
 clearTimeout(SC.timer); SC.timer = 0;
 if (SC.row) {
  if (state === 'failed') toast(ROW_MESSAGES[error]);
  SC.row = null; SC.state = 'idle'; SC.error = null; SC.link = null;
 } else { SC.state = state; SC.error = error; }
 rerender();
}
export const canAdd = () => live && hasOp('addSoundCloudLink');

export function addLink(text, row = null) {
 if (SC.state === 'adding') { if (row && SC.link !== text) toast(MESSAGES.busy); return; }
 const parsed = parseLink(text);
 SC.link = parsed.link || null;
 SC.row = row;
 SC.before = new Set([S.cur, ...S.up].filter(Boolean).map(e => e.key));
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
 const added = entries.find(e => e && !SC.before.has(e.id) && e.track && e.track.identity && e.track.identity.soundCloud === SC.link);
 if (!added) return;
 const play = SC.row === 'play';
 settle('added');
 if (!play) return;
 // The host puts a link next in the queue and never starts it itself. One click is one action, so neither step is announced.
 quiet(1, 'added', '');
 quiet(1, 'jumped', '');
 A.jump(added.id);
}
/* A song row waits here while its link is read, so it can say so. */
export const scBusy = s => SC.state === 'adding' && !!SC.link && SC.link === scTrackLink(s);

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
export function scLogoStatic(label = 'SoundCloud', cls = '', mark = false) {
 const art = mark ? '<svg class="scmark" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">' + SERVICE_PATHS.soundcloud + '</svg>' : '<img class="logo-dark" alt="" src="/img/soundcloud-logo-white.png" width="200" height="24"><img class="logo-light" alt="" src="/img/soundcloud-logo-black.png" width="200" height="24">';
 return '<span class="sclogo sclogo-static' + (cls ? ' ' + cls : '') + '" role="img" aria-label="' + esc(label) + '">' + art + '</span>';
}
/* Where a credit points: the sound playing now when the widget named a public page, else the item. */
export const workLink = s => s && s.sc ? s.sc.sound || s.sc.link : null;
export const logoLabel = s => 'Open ' + s.title + ' by ' + s.artistName + ' on SoundCloud';

/* Player credit: plain, non-interactive SoundCloud logo (no link; opening SoundCloud lives in the context menu). */
export function scCredit() {
 return '<div class="sccredit"><span class="sclinks">' + scLogoStatic('SoundCloud') + '</span></div>';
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
