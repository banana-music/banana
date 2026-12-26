import {A, hasOp, live, send, songStarts} from './host.js';
import {SC_LINK, artPath, scLink} from './logic/clean.js';
import {MAC_UNAVAILABLE_NOTE} from './logic/settingsModel.js';
import {onPlayerChange} from './player/nowplaying.js';
import {cancelAutoplay} from './radio.js';
import {cancelStation} from './appleStation.js';
import {route} from './router.js';
import {runBus} from './scRunBus.js';
import {isMacPlatform} from './shortcuts.js';
import {Lib, S, learnScLength, scTrackLink, song} from './state.js';
import {esc} from './ui/dom.js';
import {SERVICE_PATHS} from './ui/icons.js';
import {toast} from './ui/toast.js';
import {otherChoice} from './keptSongs.js';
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

/* The profile of the account that owns a set, read from the set's own address. */
export function scSetOwner(link) {
 const set = scSetLink(link);
 return set ? scUserLink('https://soundcloud.com/' + new URL(set).pathname.split('/')[1]) : null;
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
 mac: MAC_UNAVAILABLE_NOTE,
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

/* One link at a time: the host also refuses a second while one resolves. Requests that arrive while one resolves wait their
   turn in `later`, in the order they were made, so Play next on several songs ends as it does for any other songs: the last
   one pressed plays first. Of several Play now only the newest is kept, and it goes first; one that came too late keeps its place
   as a Play next. `state` is idle, adding, failed, or what
   the finished request did: added (next), queued (end) or playing (now), and MESSAGES has a line for each. `result` is
   the host's answer for a playlist: how many songs joined the queue and which were left out. */
export const SC = {state: 'idle', link: null, error: null, timer: 0, placement: 'next', before: new Set(), beforeCurrent: null, later: [], batch: [], starts: 0, result: null, run: null, random: Math.random};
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
 if (state === 'failed' && (error === 'desktop' || error === 'unavailable')) { SC.later.length = 0; SC.batch.length = 0; }
 // A Play now that waited is no longer the listener's latest word when they started another song since they asked.
 for (const r of SC.later) if (r.placement === 'now' && r.starts !== songStarts.n) r.placement = 'next';
 const [later] = SC.later.splice(Math.max(0, SC.later.findIndex(r => r.placement === 'now')), 1);
 const nextBatch = !later && SC.batch.length ? SC.batch.shift() : null;
 // A song row or menu asked: no panel shows the failure, so it is said once in a toast. A song given up for a newer Play now
 // needs no word.
 if (state === 'failed' && error && !nextBatch && later?.placement !== 'now' && !panelShows(SC.link)) toast(ROW_MESSAGES[error] || MESSAGES.lookup);
 rerender();
 if (later) addLink(later.link, later.placement);
 else if (nextBatch) addLink(nextBatch, 'end');
}
export const canAdd = () => live && hasOp('addSoundCloudLink');
/* Why this link cannot be added, or null. On a Mac no link can yet, so nothing in its text is worth putting right first. */
const problemWith = parsed => canAdd() ? parsed.error || null : isMacPlatform() ? 'mac' : parsed.error || 'desktop';
/* The queue entries that already hold `link`, so a copy of the song that was in the queue before the request is not
   mistaken for its result. */
const entriesWith = link => new Set([S.cur, ...S.up].filter(e => e && song(e.song) && song(e.song).sc && song(e.song).sc.link === link).map(e => e.key));

export function addLink(text, placement = 'next') {
 if (!PLACEMENTS[placement]) placement = 'next';
 const parsed = parseLink(text);
 if (SC.state === 'adding') {
  // The same request again changes nothing; a different one waits for the answer to the first.
  const same = r => r.link === parsed.link && r.placement === placement;
  if (!parsed.link) return;
  if (placement === 'now') SC.later = SC.later.filter(r => r.placement !== 'now');
  if (!same(SC) && !SC.later.some(same)) SC.later.push({link: parsed.link, placement, starts: songStarts.n});
  return;
 }
 SC.link = parsed.link || null;
 SC.result = null;
 const problem = problemWith(parsed);
 if (problem) { settle('failed', problem); return; }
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
// Playing a song is a new choice: a Play, Shuffle or Add to queue that is still filling the queue stops.
export const playLink = text => { cancelAutoplay(); cancelRun(); cancelStation(); cancelAdds(); otherChoice(); addLink(text, 'now'); };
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
/* Clear Up next: what waits to join it is not added any more. A Play now is not part of Up next and still plays. */
export function cancelWaiting() { SC.later = SC.later.filter(r => r.placement === 'now'); SC.batch.length = 0; }
/* A new query starts over. */
export function resetLink() { if (SC.state !== 'adding') { clearTimeout(SC.timer); SC.timer = 0; SC.state = 'idle'; SC.error = null; SC.link = null; SC.result = null; SC.later.length = 0; SC.batch.length = 0; } }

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
 if (SC.state !== 'adding' || !SC.link) return;
 const holds = e => !!(e && e.track && e.track.identity && e.track.identity.soundCloud === SC.link);
 const now = entries[0];
 // A copy that was waiting up next and is now the song playing has an old id but a new place.
 if (SC.placement === 'now' && holds(now) && now.id !== SC.beforeCurrent) { settle('playing'); return; }
 if (entries.some(e => holds(e) && !SC.before.has(e.id))) settle(SC.placement === 'now' ? 'added' : PLACEMENTS[SC.placement]);
}
/* ---------- Play and Shuffle for a whole page ----------
   The songs the page holds go to the host in one step, as one list: the first plays and the others are Up next, so the queue
   is there at once and nothing is asked of SoundCloud for it. The host has their titles from the add-on already, and SoundCloud's
   player reads a song only when it is its turn. The list may be paged: while fewer than RUN_AHEAD of its songs wait, the next
   page is asked for, one at a time, and joins the list when it arrives. An artist with a few pages is there in full after a
   moment; a catalog of thousands grows as it plays. An album or playlist (`whole`) is read to its end instead, one page a second,
   so Shuffle mixes all of it: up to 40 pages of 50 songs, the same as a Spotify playlist (spotifyRun.js). `source(wantMore)` answers {tracks, state} with every song the page has so
   far, in order: state is wait (a page is on its way and wakes the run), more (there is more, asked for only with `wantMore`),
   failed, or end. */
export const RUN_AHEAD = 100;
/* How many pages without a new song are read on at once; after them a list waits a second for each one. */
const EMPTY_PAGES_AT_ONCE = 3;
const PAGE_PACE_MS = 1000;
const START_FAILED = 'Couldn\'t load the songs. Try again in a moment.';
const NONE_PLAY = 'No songs here can play.';
const PAGE_FAILED = 'Couldn\'t load the rest of the songs. The ones already added will still play.';
const linkOf = track => scLink(track && track.identity && track.identity.soundCloud);
const entryLink = e => (e && song(e.song) && song(e.song).sc && song(e.song).sc.link) || null;

/* A list can hold a song twice, and each song plays once. When a row was clicked its own copy counts, and of every other song the
   first one from that row on, so the songs between two copies don't come again. `place` is the row's number in the list. */
function fromRow(tracks, link, place) {
 const isIt = track => linkOf(track) === link;
 let at = tracks.findIndex((track, i) => i >= place && isIt(track));
 if (at < 0) at = tracks.findIndex(isIt);
 const after = new Set(tracks.slice(Math.max(at, 0)).map(linkOf));
 return tracks.filter((track, i) => i >= at || !after.has(linkOf(track)));
}
/* The songs of the source that `run` has not taken yet, each once. */
function freshSongs(run, wantMore) {
 if (!run.source) return [];
 const res = run.source(wantMore) || {tracks: [], state: 'end'};
 run.loading = res.state === 'wait';
 if (res.state === 'end' || res.state === 'failed') run.source = null;
 if (res.state === 'end' && run.wantStart && !res.tracks.length) toast(NONE_PLAY);
 if (res.state === 'failed') toast(run.wantStart && !res.tracks.length ? START_FAILED : PAGE_FAILED);
 const tracks = res.tracks || [];
 return (run.from && !run.list ? fromRow(tracks, run.from, run.place) : tracks).filter(track => {
  const link = linkOf(track);
  return link && !run.links.has(link) && !!run.links.add(link);
 });
}
/* What the page holds comes first; its next page is asked for only when that brings nothing new. */
function takeSongs(run, wantMore = true) {
 const tracks = freshSongs(run, false);
 return !tracks.length && wantMore && run.source && !run.loading ? freshSongs(run, true) : tracks;
}
const newRun = (source, rest) => ({source, links: new Set(), loading: false, wantStart: false, empty: 0, chosen: songStarts.chosen, ...rest});
function startRun(run, tracks) {
 const at = run.shuffle ? Math.floor(SC.random() * tracks.length) : 0;
 run.wantStart = false;
 run.list = run.from
  ? A.startTracks(tracks, run.src, false, tracks.findIndex(track => linkOf(track) === run.from))
  : A.startTracks(tracks.slice(at).concat(tracks.slice(0, at)), run.src, run.shuffle);
 run.chosen = songStarts.chosen;
 // Everything is there: nothing is left to wait for.
 SC.run = run.source ? run : null;
}
export function cancelRun() { clearTimeout(SC.run?.timer); SC.run = null; }
/* `src` names the page: {kind, id, title}. `from` is the link of the song the listener clicked, `place` its row: it plays, and the list goes on
   behind it. False when the page does not hold that song any more. */
export function playRun(source, src, {shuffle = false, from = null, place = 0, whole = false} = {}) {
 cancelRun();
 const run = newRun(source, {src, shuffle, from, place, whole, asked: Date.now(), timer: 0, list: null, seen: false, starts: songStarts.n});
 const tracks = takeSongs(run);
 if (from && !tracks.some(track => linkOf(track) === from)) return false;
 if (!tracks.length && !run.loading) return false;
 cancelAdds();
 // Outside the desktop app the first song says why nothing plays.
 if (!live) { if (tracks.length) addLink(from || linkOf(tracks[0]), 'now'); return tracks.length > 0; }
 if (tracks.length) { startRun(run, tracks); return true; }
 // The first page is still on its way: the start waits for it, so the press is not lost.
 run.wantStart = true;
 SC.run = run;
 return true;
}
/* A clicked song of a row that is there in full: it plays, and the rest of the row follows in order. */
export function playRowFrom(tracks, link, src, place = 0) {
 const seen = new Set();
 const row = fromRow(tracks, link, place).filter(track => { const l = linkOf(track); return l && !seen.has(l) && !!seen.add(l); });
 const at = row.findIndex(track => linkOf(track) === link);
 // A row that is gone meanwhile, or no desktop app to play it: the song by itself.
 if (at < 0 || !live) { playLink(link); return; }
 cancelRun(); cancelStation(); cancelAdds();
 A.startTracks(row, src, false, at);
}
/* Called with every queue the host shows, and when a page of the list arrived or failed (`woken`). */
export function runPump(woken = false) {
 const run = SC.run;
 if (!run) return;
 if (run.wantStart) {
  // Play was pressed before any song was known: it starts with the first page that brings one, unless the listener chose
  // something else meanwhile.
  if (songStarts.n !== run.starts) { cancelRun(); return; }
  if (run.loading && !woken) return;
  const tracks = takeSongs(run, mayAsk(run, true, woken));
  if (tracks.length) startRun(run, tracks);
  else if (!run.source) cancelRun();
  return;
 }
 // The listener started something else, or took this list back with Undo.
 const here = A.playsFrom(run.src);
 if (songStarts.chosen !== run.chosen || (run.seen && !here)) { cancelRun(); return; }
 if (!here) return;
 run.seen = true;
 if (run.loading && !woken) return;
 const waiting = S.up.filter(e => run.links.has(entryLink(e))).length;
 const tracks = takeSongs(run, mayAsk(run, waiting < RUN_AHEAD, woken));
 if (tracks.length) { run.empty = 0; A.extendTracks(run.list, tracks); }
 if (!run.source) cancelRun();
}
/* Whether the run may ask for its next page now. One that is `short` of songs asks at once, until a few pages in a row brought none
   (`woken` is a page that arrived): SoundCloud holds some artists' songs back, page after page. */
function mayAsk(run, short, woken) {
 if (woken) run.empty++;
 if (short && run.empty <= EMPTY_PAGES_AT_ONCE) { run.asked = Date.now(); return true; }
 return (short || run.whole) && nextPageDue(run);
}
/* Whether a list that is read one page a second may ask for its next one. When not, the run looks again a second later. */
function nextPageDue(run) {
 if (run.timer) return false;
 if (Date.now() - run.asked >= PAGE_PACE_MS) { run.asked = Date.now(); return true; }
 run.timer = setTimeout(() => { run.timer = 0; if (SC.run === run) runPump(); }, PAGE_PACE_MS);
 run.timer.unref?.();
 return false;
}

/* ---------- Add to queue for a whole page ----------
   The songs the page holds are added in one step and the rest as its pages arrive, in order. Moving about the queue does not
   stop it; starting something else does (a Play or Shuffle, another song or list). A second Add to queue waits for the
   first, so each release stays together. A page that fails keeps what was already added. */
const adds = [];
export const cancelAdds = () => { adds.length = 0; };
function addsPump() {
 while (adds.length) {
  const add = adds[0];
  if (add.chosen !== songStarts.chosen) { adds.shift(); continue; }
  if (add.loading) return;
  const tracks = takeSongs(add);
  if (tracks.length) { A.addTracks(tracks, add.added); add.added = true; }
  if (!add.source) adds.shift();
 }
}
export function queueRun(source) {
 adds.push(newRun(source, {added: false}));
 addsPump();
}
runBus.wake = () => {
 runPump(true);
 if (adds.length) { adds[0].loading = false; addsPump(); }
};

/* A song row waits here while its link is read, so it can say so. */
export const scBusy = s => SC.state === 'adding' && !!SC.link && SC.link === scTrackLink(s);

/* A song that plays gets a bigger cover a moment after it started. The one shown stays until the new one can be drawn, so the
   cover is never empty in between; one that does not load changes nothing. */
function coverFor(s, art) {
 if (!s.art || !art || s.art === art || typeof Image !== 'function') { s.waitingArt = null; return art; }
 if (s.waitingArt?.src !== art) {
  const waiting = s.waitingArt = {src: art, img: new Image()};
  waiting.img.src = art;
  waiting.img.decode().then(() => { if (s.waitingArt === waiting) { s.art = art; onPlayerChange({repaintOnly: true}); } }, () => {});
 }
 return s.art;
}
/* Each queue entry is its own song, so a playlist's current sound never renames another entry. A pasted link brings its cover
   with it; for a song of a list the host gives it as `art` once it is there. */
export function scSong(e, art) {
 const tr = e.track || {}, link = scLink(tr.identity && tr.identity.soundCloud);
 if (!link) return null;
 const o = e.origin && typeof e.origin === 'object' && e.origin.soundCloud && typeof e.origin.soundCloud === 'object' ? e.origin.soundCloud : {};
 const id = 'sc.' + e.id, ms = +(tr.durationMs ?? tr.duration_ms);
 const s = Lib.songs.get(id) || {id, transient: true};
 Object.assign(s, {title: String(tr.title ?? ''), artistName: String(tr.artist ?? ''), albumName: String(tr.album ?? ''), durationMs: Number.isFinite(ms) && ms > 0 ? Math.min(Math.round(ms), 604800000) : 0, identity: {soundCloud: link}, art: coverFor(s, artPath(o.thumbnailUrl) || artPath(art)), sc: {link, sound: scLink(o.soundUrl)}});
 Lib.songs.set(id, s);
 // The host learns the length when the song plays. A liked row that lacks it takes it, once the message is applied.
 if (learnScLength(link, s.durationMs)) queueMicrotask(() => { if (route.name === 'liked') renderView({keepFocus: true}); });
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
 const problem = problemWith(parsed);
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
  '<p class="scnote">' + scLogo(SC_HOME, 'Open SoundCloud') + '</p></section>';
}
