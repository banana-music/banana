import {hasOp, live, send, songStarts} from './host.js';
import {SC_LINK, artPath, scLink} from './logic/clean.js';
import {route} from './router.js';
import {runBus} from './scRunBus.js';
import {Lib, S, scTrackLink, song} from './state.js';
import {esc} from './ui/dom.js';
import {SERVICE_PATHS} from './ui/icons.js';
import {toast} from './ui/toast.js';
import {renderView} from './views/index.js';

/* ---------- SoundCloud links and credit ----------
   A pasted track link goes to the host, which reads its title, uploader and artwork from
   SoundCloud and queues it. A pasted playlist link goes the same way: the host reads the songs of the
   playlist, settles each one's own uploader, and queues them as ordinary songs in playlist order. The ones
   it cannot credit or that do not play in full are left out, and the answer says which and why. Every
   SoundCloud item shows its uploader, the SoundCloud logo linked to the work and a link to the original
   page wherever it can be played: Up next, Now playing and the bar. */

export {SC_LINK, scLink};
export const SC_HOME = 'https://soundcloud.com/';
const RESERVED_OWNERS = new Set(['discover', 'search', 'you', 'pages', 'settings', 'upload', 'stream', 'charts', 'stations']);
const RESERVED_TRACKS = new Set(['albums', 'tracks', 'sets', 'reposts', 'likes', 'followers', 'following', 'popular-tracks', 'comments']);
const SC_SLUG = /^[A-Za-z0-9_-]+$/;

/* Canonical SoundCloud user permalink (`https://soundcloud.com/<owner>`), or null. */
export function scUserLink(raw) {
 const s = String(raw || '').trim();
 if (!s || s.length > 512) return null;
 let url;
 try { url = new URL(s); } catch { return null; }
 if (!['https:', 'http:'].includes(url.protocol) || url.port || url.username || url.password) return null;
 if (!['soundcloud.com', 'www.soundcloud.com', 'm.soundcloud.com'].includes(url.hostname.toLowerCase())) return null;
 const parts = url.pathname.replace(/\/+$/, '').split('/').slice(1);
 if (parts.length !== 1 || !SC_SLUG.test(parts[0]) || RESERVED_OWNERS.has(parts[0])) return null;
 return 'https://soundcloud.com/' + parts[0];
}

/* Canonical SoundCloud set (album/playlist) permalink (`https://soundcloud.com/<owner>/sets/<slug>`), or null. */
export function scSetLink(raw) {
 const s = String(raw || '').trim();
 if (!s || s.length > 512) return null;
 let url;
 try { url = new URL(s); } catch { return null; }
 if (!['https:', 'http:'].includes(url.protocol) || url.port || url.username || url.password) return null;
 if (!['soundcloud.com', 'www.soundcloud.com', 'm.soundcloud.com'].includes(url.hostname.toLowerCase())) return null;
 const parts = url.pathname.replace(/\/+$/, '').split('/').slice(1);
 if (parts.length !== 3 || parts[1] !== 'sets' || !SC_SLUG.test(parts[0]) || !SC_SLUG.test(parts[2]) || RESERVED_OWNERS.has(parts[0])) return null;
 return 'https://soundcloud.com/' + parts[0] + '/sets/' + parts[2];
}

/* Derives the canonical SoundCloud user permalink from a canonical track permalink, or null. */
export function scArtistFromTrack(link) {
 const canonical = scLink(link);
 if (!canonical) return null;
 const parts = canonical.slice('https://soundcloud.com/'.length).split('/');
 return parts.length === 2 ? scUserLink('https://soundcloud.com/' + parts[0]) : null;
}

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
 queued: 'Added to the end of the queue.',
 playing: 'Playing now.',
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

/* Where a link goes once the host has read it. The host reads the link first (a second or two), then puts the track
   next in line (the default, and what a pasted link does), at the end of the queue, or plays it at once. */
export const PLACEMENTS = {next: 'added', end: 'queued', now: 'playing'};
const DONE = new Set(Object.values(PLACEMENTS));

/* One link at a time: the host also refuses a second while one resolves. A request that arrives while one resolves waits
   its turn (the newest one wins), so a second click on a song is not lost. `state` is idle, adding, failed, or what
   the finished request did: added (next), queued (end) or playing (now), and MESSAGES has a line for each. `result` is
   the host's answer for a playlist: how many songs joined the queue and which were left out. */
export const SC = {state: 'idle', link: null, error: null, timer: 0, placement: 'next', before: new Set(), beforeCurrent: null, later: null, batch: [], starts: 0, result: null, run: null, queue: {cur: null, ahead: 0, links: []}, random: Math.random};
const rerender = () => { if (route.name === 'search') renderView({keepFocus: true}); };
/* What a song row says when its song could not be had. The other words fit a row as they are. */
const ROW_MESSAGES = {...MESSAGES, lookup: 'Couldn\'t get that song from SoundCloud. It may be private or removed.'};
/* Whether the search box holds the link, so the link panel under it shows how the request went. */
const panelShows = link => {
 const q = typeof document !== 'undefined' && typeof document.getElementById === 'function' ? document.getElementById('q') : null;
 return !q || typeof q.value !== 'string' || parseLink(q.value).link === link;
};
function settle(state, error = null, result = null) {
 clearTimeout(SC.timer); SC.timer = 0; SC.state = state; SC.error = error; SC.result = result;
 const later = SC.later; SC.later = null;
 if (state === 'failed' && (error === 'desktop' || error === 'unavailable')) SC.batch.length = 0;
 const nextBatch = !later && SC.batch.length ? SC.batch.shift() : null;
 // A song row or menu asked: no panel shows the failure, so it is said once in a toast.
 if (state === 'failed' && error && !later && !nextBatch && !panelShows(SC.link)) toast(ROW_MESSAGES[error] || MESSAGES.lookup);
 rerender();
 // A Play now that waited is no longer the listener's latest word when they started another song since they asked.
 if (later) addLink(later.text, later.placement === 'now' && later.starts !== songStarts.n ? 'next' : later.placement);
 else if (nextBatch) addLink(nextBatch, 'end');
 else runSettled(state, error);
}
export const canAdd = () => live && hasOp('addSoundCloudLink');
/* The queue entries that already hold `link`, so a copy of the song that was in the queue before the request is not
   mistaken for its result. */
const entriesWith = link => new Set([S.cur, ...S.up].filter(e => e && song(e.song) && song(e.song).sc && song(e.song).sc.link === link).map(e => e.key));

export function addLink(text, placement = 'next') {
 if (!PLACEMENTS[placement]) placement = 'next';
 const parsed = parseLink(text);
 if (SC.state === 'adding') {
  // The same request again changes nothing; a different one waits for the answer to the first.
  if (parsed.link && !(parsed.link === SC.link && placement === SC.placement)) SC.later = {text, placement, starts: songStarts.n};
  return;
 }
 SC.link = parsed.link || null;
 SC.result = null;
 if (parsed.error) { settle('failed', parsed.error); return; }
 if (!canAdd()) { settle('failed', 'desktop'); return; }
 // The default placement keeps the message the host has always been sent.
 send('addSoundCloudLink', placement === 'next' ? {permalink: parsed.link} : {permalink: parsed.link, placement});
 clearTimeout(SC.timer);
 SC.state = 'adding'; SC.error = null; SC.placement = placement; SC.starts = songStarts.n; SC.before = entriesWith(parsed.link);
 // The song playing when Play now was pressed: only a different one counts as its result.
 SC.beforeCurrent = S.cur && SC.before.has(S.cur.key) ? S.cur.key : null;
 SC.timer = setTimeout(() => { if (SC.state === 'adding') settle('failed', 'timeout'); }, isPlaylistLink(parsed.link) ? PLAYLIST_TIMEOUT_MS : LOOKUP_TIMEOUT_MS);
 rerender();
}
/* The three things a page can do with a SoundCloud track link (a public https://soundcloud.com/<owner>/<track> address).
   Each reads the link through the host and answers through SC; none works outside the desktop app. */
export const playLink = text => addLink(text, 'now');
export const playNextLink = text => addLink(text, 'next');
export const queueLink = text => addLink(text, 'end');
/* Queues an ordered list of SoundCloud track links one at a time, preserving collection order. */
export function queueLinks(links) {
 const valid = (Array.isArray(links) ? links : []).map(scLink).filter(Boolean);
 if (!valid.length) return false;
 if (SC.state === 'adding') {
  SC.batch.push(...valid);
  return true;
 }
 SC.batch.push(...valid.slice(1));
 addLink(valid[0], 'end');
 return SC.state !== 'failed';
}
/* A new query starts over. */
export function resetLink() { if (SC.state !== 'adding') { clearTimeout(SC.timer); SC.timer = 0; SC.state = 'idle'; SC.error = null; SC.link = null; SC.result = null; SC.later = null; SC.batch.length = 0; } }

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
 // A Play now is no longer the listener's latest word when they started another song while the playlist was read.
 const placement = SC.placement === 'now' && SC.starts !== songStarts.n ? 'next' : SC.placement;
 const result = {queued: count(o.queued), total: count(o.total), skipped, omitted: count(o.omitted), capped: o.capped === true, placement};
 if (result.queued > 0) settle(PLACEMENTS[placement], null, result); else settle('failed', 'none', result);
 return true;
}
const songs = n => n + (n === 1 ? ' song' : ' songs');
/* The line for a finished playlist: what was added, how many were left out, and a long playlist's limit. */
export function playlistMessage(r) {
 const left = r.skipped.length + r.omitted;
 const added = r.placement === 'now' ? 'Playing the playlist, ' + songs(r.queued) + '.' : 'Added ' + songs(r.queued) + (r.placement === 'end' ? ' to the end of the queue.' : ' to Up next.');
 let msg = r.queued ? added : MESSAGES.none;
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
/* `entries` are the queue entries of a snapshot, the one playing first. The request is done when an entry for its link
   shows up that was not there before it was sent. Play now ends as "playing" when that entry is the song playing, and as
   "added" when it is waiting in the queue: the host does that when the listener started another song while the link was
   being read, so the late link never takes over. */
export function onLinkQueued(entries) {
 const ahead = entries.slice(1).filter(Boolean);
 SC.queue = {cur: entryLink(entries[0]), ahead: ahead.length, links: ahead.map(entryLink)};
 // The listener started another song while a link is being read: the songs the run has not sent yet are dropped now, so
 // the end of that lookup does not send the next of them.
 runCheck();
 if (SC.state !== 'adding' || !SC.link) { runPump(); return; }
 const holds = e => !!(e && e.track && e.track.identity && e.track.identity.soundCloud === SC.link);
 const now = entries[0];
 // A copy that was waiting up next and is now the song playing has an old id but a new place.
 if (SC.placement === 'now' && holds(now) && now.id !== SC.beforeCurrent) { settle('playing'); return; }
 if (entries.some(e => holds(e) && !SC.before.has(e.id))) settle(SC.placement === 'now' ? 'added' : PLACEMENTS[SC.placement]);
}
/* ---------- Play and Shuffle for a whole page ----------
   The first song plays at once and the rest are added to the end of the queue a few at a time, so a long list never waits on
   SoundCloud before it starts and the host never holds hundreds of links it may not play. The list may be paged (an
   artist's songs): the run asks its source for more as its own list runs low, and keeps what was already queued if a page
   fails. It stops adding the moment something else is playing. `source()` answers {links, state} with every song the page
   has so far, in order: state is wait (a page is on its way and wakes the run), more (there is more, not asked for yet
   because the run still has songs waiting), failed, or end. It is given whether the run is short of songs. */
export const RUN_LOW = 4, RUN_WINDOW = 6, RUN_FAILS = 3;
const entryLink = e => (e && e.track && e.track.identity && scLink(e.track.identity.soundCloud)) || null;

function shuffled(list) {
 const out = list.slice();
 for (let i = out.length - 1; i > 0; i--) {
  const j = Math.floor(SC.random() * (i + 1));
  [out[i], out[j]] = [out[j], out[i]];
 }
 return out;
}
/* New songs join the songs still waiting. Shuffle puts each at a random place among them, so a page that arrives later is
   mixed into the rest of the list and not tacked on at its end. */
function takeLinks(run, links) {
 const fresh = [];
 for (const raw of links || []) {
  const link = scLink(raw);
  if (link && !run.all.has(link)) { run.all.add(link); fresh.push(link); }
 }
 if (!run.shuffle) run.pending.push(...fresh);
 else for (const link of shuffled(fresh)) run.pending.splice(Math.floor(SC.random() * (run.pending.length + 1)), 0, link);
}
function pullRun(run) {
 if (!run.source) return;
 let res = run.source(false) || {links: [], state: 'end'};
 takeLinks(run, res.links);
 // The songs the page holds come first; the next page is asked for only when they are not enough to go on with.
 if (res.state === 'more' && run.pending.length < RUN_WINDOW) {
  res = run.source(true) || {links: [], state: 'end'};
  takeLinks(run, res.links);
 }
 run.loading = res.state === 'wait';
 if (res.state === 'end') run.source = null;
 else if (res.state === 'failed') { run.source = null; toast('Couldn\'t load the rest of the songs. The ones already added will still play.'); }
}
function startRunSong(run) {
 const link = run.pending.shift();
 if (!link) return false;
 run.handed.add(link);
 run.starting = link;
 addLink(link, 'now');
 return true;
}
/* Whether the listener has moved on from the run: something that is not one of the run's songs is playing and the listener
   asked for it (a click, Next, a jump). A song that ended into whatever was queued before the run is not that. */
function runMovedOn(run) {
 const cur = SC.queue.cur;
 if (cur && run.handed.has(cur)) {
  // A new song of the run is the listener's choice or the run's own: either way it is the run's. A repeat of the same song
  // (a snapshot that came before the answer to a click) must not hide that click.
  if (cur !== run.at) { run.at = cur; run.starts = songStarts.n; }
  return false;
 }
 return songStarts.n !== run.starts;
}
function runCheck() {
 const run = SC.run;
 if (run && !run.starting && runMovedOn(run)) cancelRun();
}
export function cancelRun() {
 const run = SC.run;
 if (!run) return;
 SC.run = null;
 SC.batch = SC.batch.filter(link => !run.handed.has(link));
}
export function playRun(source, {shuffle = false} = {}) {
 cancelRun();
 const run = {source, shuffle, all: new Set(), pending: [], handed: new Set(), loading: false, starting: null, fails: 0, wantStart: false, starts: songStarts.n, at: null};
 pullRun(run);
 if (!run.pending.length) {
  // The first page is still on its way: the start waits for it, so the press is not lost.
  if (!run.loading) return false;
  run.wantStart = true;
  SC.run = run;
  return true;
 }
 SC.run = run;
 startRunSong(run);
 return true;
}
/* The answer to the song the run started: a first song that cannot be had hands over to the next one, and one the host did
   not let take over (the listener started something else meanwhile) ends the run. */
function runSettled(state, error) {
 const run = SC.run;
 if (!run) return;
 if (run.starting) {
  if (SC.link !== run.starting) return;
  run.starting = null;
  if (state === 'failed') {
   run.fails++;
   if (error !== 'desktop' && error !== 'unavailable' && run.fails < RUN_FAILS && startRunSong(run)) return;
   cancelRun();
   return;
  }
  if (state !== 'playing') { cancelRun(); return; }
  run.starts = songStarts.n; run.at = null;
 }
 runPump();
}
export function runPump() {
 const run = SC.run;
 if (!run || run.starting || run.wantStart || SC.state === 'adding' || SC.later || SC.batch.length) return;
 // The listener moved on, or nothing of the run is left to play: it ends. Songs the listener queued before it come first and
 // the run waits behind them, topping up as its own songs are used.
 const own = SC.queue.links.filter(l => l && run.handed.has(l)).length, cur = SC.queue.cur;
 if (runMovedOn(run) || !cur || (!run.handed.has(cur) && !own)) { cancelRun(); return; }
 if (run.source && !run.loading && run.pending.length < RUN_WINDOW) pullRun(run);
 if (own >= RUN_LOW) return;
 if (!run.pending.length) {
  if (!run.source) SC.run = null;
  return;
 }
 const batch = run.pending.splice(0, RUN_WINDOW);
 for (const link of batch) run.handed.add(link);
 queueLinks(batch);
}
/* A page of the list arrived or failed. */
export function runWake() {
 const run = SC.run;
 if (!run || !run.loading) return;
 run.loading = false;
 pullRun(run);
 if (run.wantStart) {
  // Play was pressed before any song was known: it starts with the first one that arrives, unless the listener chose
  // something else meanwhile or nothing playable came.
  if (songStarts.n !== run.starts) { cancelRun(); return; }
  if (!run.pending.length) { if (!run.loading) cancelRun(); return; }
  run.wantStart = false;
  startRunSong(run);
  return;
 }
 runPump();
}
runBus.wake = runWake;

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
 const mine = !adding && !problem && SC.link === parsed.link;
 const done = DONE.has(SC.state);
 const msg = adding ? (isPlaylistLink(parsed.link) ? MESSAGES.addingPlaylist : MESSAGES.adding) : problem ? MESSAGES[problem] : !mine ? '' : done ? (SC.result ? playlistMessage(SC.result) : MESSAGES[SC.state]) : SC.state === 'failed' && SC.error ? MESSAGES[SC.error] : '';
 const warn = !adding && !!msg && !(mine && done);
 return '<div class="pagehead"><div><h1>SoundCloud link</h1></div></div>' +
  '<section class="sec scadd" aria-labelledby="scaddh"><h2 class="sr" id="scaddh">Add from SoundCloud</h2>' +
  '<div class="scbox"><span class="scurl ellipsis">' + esc(shown) + '</span>' +
  '<button class="btn primary" data-act="scAdd"' + (adding || problem ? ' disabled' : '') + (adding ? ' aria-busy="true"' : '') + '>' + (adding ? 'Adding' : 'Add to queue') + '</button></div>' +
  '<p class="scmsg' + (warn ? ' warn' : '') + '" role="status">' + esc(msg) + '</p>' + (mine ? skippedList(SC.result) : '') +
  '<p class="scnote">' + scLogo(SC_HOME, 'Open SoundCloud') + '<span>Plays through SoundCloud\'s own player. Search inside SoundCloud isn\'t available, so paste a link to a public track or playlist.</span></p></section>';
}
