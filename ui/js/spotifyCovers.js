/* ---------- Covers of Spotify playlists without a picture ----------
   A playlist's own page shows the cover of its first song when Spotify has no picture for it. Library, the sidebar and Home show the
   same one, so Banana asks for the cover of such a page in the background (`providerCollection` with `cover`: the picture
   comes, the songs don't) and keeps it in `SPP.covers`. Only playlists on Home or in the visible part of the sidebar or Library are
   read, also as it is scrolled: one after another with a pause between them, each once, and MAX_READS at most for a sign-in.
   They wait until everything else asked of Spotify has answered. Once Spotify asks Banana to slow down or refuses the
   sign-in, no more are read until the next sign-in. None are read while a Listen together session is followed. */
import {SPOTIFY_BROWSE, providerCollectionState, spotifyBrowseRound, spotifyPagesLoading} from './addons.js';
import {send} from './host.js';
import {artPath} from './logic/clean.js';
import {spotifyRef} from './logic/spotify.js';
import {route} from './router.js';
import {SPL} from './spotifyLikes.js';
import {SPP, noteSpotifyPlaylistCover, spotifyPlaylists} from './spotifyPlaylists.js';
import {artArrived} from './ui/art.js';
import {$, $$} from './ui/dom.js';
import {HOME_SHELF_ITEMS} from './views/appleBrowse.js';
import {shelfCols} from './views/shared.js';

const MAX_READS = 40;
const STEP_MS = 1000;
/* Between the end of one read and the next. */
const PAUSE_MS = 3000;
/* The list's own pictures come one by one, and nothing says which was the last: after this long without one, a playlist that
   still has none is taken to have none. */
const QUIET_MS = 4000;
/* The host gives up after 15 s and says so; this only covers an answer or a picture that never comes. */
const TIMEOUT_MS = 17000;
const STOPPING = new Set(['rateLimited', 'signedOut']);

let timer = 0;
/* Looks a moment later whether a cover is wanted, after drawing or scrolling. */
export function wantSpotifyCovers() {
 if (timer || !SPP.key || SPP.coverStop) return;
 timer = setTimeout(() => { timer = 0; if (step()) wantSpotifyCovers(); }, STEP_MS);
 timer.unref?.();
}

/* The Spotify playlists whose sidebar rows can be seen now. */
function sidebarIds() {
 const box = $('#pllist').getBoundingClientRect();
 return $$('#pllist .plr[data-id^="spl:"]:not(.gone)').filter(row => {
  const r = row.getBoundingClientRect();
  return r.height > 0 && r.bottom > box.top && r.top < box.bottom;
 }).map(row => row.dataset.id.slice(4));
}
/* Check again at the moment of the read, excluding cards behind the sticky search bar. */
function libraryIds() {
 if (route.name !== 'library' || route.source !== 'spotify' || route.section !== 'playlists' || document.hidden) return [];
 const box = $('#main').getBoundingClientRect(), top = Math.max(box.top, $('#topbar').getBoundingClientRect().bottom);
 return $$('#view .open[data-route="spotifyPlaylist"]').filter(card => {
  const r = card.getBoundingClientRect();
  return r.height > 0 && r.width > 0 && r.bottom > top && r.top < box.bottom && r.right > box.left && r.left < box.right;
 }).map(card => card.dataset.id);
}
/* All three places share one queue. A page the listener opened brings its picture itself. */
function nextId() {
 const all = spotifyPlaylists(), byId = new Map(all.map(p => [p.id, p]));
 const home = route.name === 'home' ? all.slice(0, HOME_SHELF_ITEMS).map(p => p.id) : [];
 return [...home.slice(0, shelfCols), ...sidebarIds(), ...libraryIds(), ...home].find(id => {
  const p = byId.get(id);
  return p && !p.art && !p.quad && p.item.trackCount !== 0 && !SPP.coverAsked.has(id) && !providerCollectionState('spotify', spotifyRef('playlist', id));
 });
}

/* One look. True when there is a reason to look again soon; otherwise the next call of wantSpotifyCovers decides. */
function step() {
 const round = spotifyBrowseRound();
 if (!SPP.key || !round || SPOTIFY_BROWSE.following) return false;
 const failures = [SPL, SPP].filter(list => list.state === 'failed').map(list => list.problem);
 if (SPOTIFY_BROWSE.refusedIn === round || failures.some(problem => STOPPING.has(problem))) { SPP.coverStop = true; return false; }
 if (failures.includes('offline')) return false;
 if (SPP.busy || SPL.busy || spotifyPagesLoading()) return true;
 const now = Date.now();
 if (SPP.coverRead && now >= SPP.coverRead.until) readOver();
 if (SPP.coverRead || now < SPP.coverNext || now < SPP.movedAt + QUIET_MS) return true;
 if (SPP.coverAsked.size >= MAX_READS) return false;
 const id = nextId();
 if (!id) return false;
 const request = send('providerCollection', {source: 'spotify', ref: spotifyRef('playlist', id), cover: true});
 if (request === null || request === undefined) return false;
 SPP.coverAsked.add(id);
 SPP.coverRead = {id, request, until: now + TIMEOUT_MS};
 return true;
}
function readOver() {
 SPP.coverRead = null;
 SPP.coverNext = Date.now() + PAUSE_MS;
}
const isRead = payload => payload.source === 'spotify' && !!SPP.coverRead && payload.query_id === SPP.coverRead.request;

/* The answer to a cover request: only a failure says something, the picture comes by itself. True when it was one. */
export function onSpotifyCover(payload) {
 if (!isRead(payload)) return false;
 if (payload.failed !== true) return true;
 readOver();
 if (STOPPING.has(payload.problem)) SPP.coverStop = true;
 // Without an answer from Spotify the next look waits longer; Home or the sidebar asks for one when they are drawn again.
 else if (payload.problem && payload.problem !== 'notFound') { clearTimeout(timer); timer = 0; }
 return true;
}
/* The picture of a cover request. True when it was one. */
export function onSpotifyCoverArt(payload) {
 if (!isRead(payload)) return false;
 const {id} = SPP.coverRead, path = artPath(payload.covers.find(cover => cover?.index === 0)?.art_url);
 if (!path) return true;
 readOver();
 artArrived(path);
 noteSpotifyPlaylistCover(id, path);
 return true;
}
