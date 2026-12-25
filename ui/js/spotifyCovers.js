/* ---------- Covers of Spotify playlists without a picture ----------
   A playlist's own page shows the cover of its first song when Spotify has no picture for it. The sidebar and Home show the
   same one, so Banana opens such a playlist's page in the background, as a click would, and keeps its picture (`SPP.covers`).
   Only the playlists on Home and in the visible part of the sidebar are read, one after another, each once, and MAX_READS at
   most for a sign-in. They wait until everything else asked of Spotify has answered. Once Spotify asks Banana to slow down
   or refuses the sign-in, no more are read until the next sign-in. */
import {SPOTIFY_BROWSE, forgetSpotifyPlaylistPage, providerCollectionState, requestSpotifyPlaylistCover, spotifyBrowseRound, spotifyPagesLoading} from './addons.js';
import {spotifyRef} from './logic/spotify.js';
import {route} from './router.js';
import {SPL} from './spotifyLikes.js';
import {SPP, spotifyPlaylists} from './spotifyPlaylists.js';
import {$, $$} from './ui/dom.js';
import {HOME_SHELF_ITEMS} from './views/appleBrowse.js';
import {shelfCols} from './views/shared.js';

const MAX_READS = 8;
const STEP_MS = 1000;
/* The list's own pictures come one by one, and nothing says which was the last: after this long without one, a playlist that
   still has none is taken to have none. A page that was read gets as long for its picture. */
const QUIET_MS = 4000;
const STOPPING = new Set(['rateLimited', 'signedOut']);

let timer = 0;
/* Looks a moment later whether a cover is wanted. Called whenever the sidebar or Home may show other playlists. */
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
/* The next playlist to read: the first ones of Home's shelf, then the sidebar's, then the rest of the shelf. */
function nextId() {
 const all = spotifyPlaylists(), byId = new Map(all.map(p => [p.id, p]));
 const home = route.name === 'home' ? all.slice(0, HOME_SHELF_ITEMS).map(p => p.id) : [];
 return [...home.slice(0, shelfCols), ...sidebarIds(), ...home].find(id => {
  const p = byId.get(id);
  return p && !p.art && !p.quad && p.item.trackCount !== 0 && !SPP.coverAsked.has(id) && !providerCollectionState('spotify', spotifyRef('playlist', id));
 });
}

/* One look. True when there is a reason to look again soon; otherwise the next call of wantSpotifyCovers decides. */
function step() {
 const round = spotifyBrowseRound();
 if (!SPP.key || !round) return false;
 const failures = [SPL, SPP].filter(list => list.state === 'failed').map(list => list.problem);
 if (SPOTIFY_BROWSE.refusedIn === round || failures.some(problem => STOPPING.has(problem))) { SPP.coverStop = true; return false; }
 if (failures.includes('offline')) return false;
 if (SPP.busy || SPL.busy || spotifyPagesLoading()) return true;
 const read = SPP.coverRead;
 if (read) {
  const entry = providerCollectionState('spotify', spotifyRef('playlist', read.id));
  if (entry?.state === 'done' && entry.tracks.length && !SPP.covers.has(read.id) && Date.now() < (read.until ||= Date.now() + QUIET_MS)) return true;
  SPP.coverRead = null;
  if (entry?.state === 'failed') {
   // A click on the playlist asks again, instead of showing a failure the listener never saw.
   forgetSpotifyPlaylistPage(read.id);
   if (STOPPING.has(entry.problem)) SPP.coverStop = true;
   if (SPP.coverStop || (entry.problem && entry.problem !== 'notFound')) return false;
  }
 }
 if (Date.now() < SPP.movedAt + QUIET_MS) return true;
 if (SPP.coverAsked.size >= MAX_READS) return false;
 const id = nextId();
 if (!id) return false;
 SPP.coverAsked.add(id);
 SPP.coverRead = {id, until: 0};
 requestSpotifyPlaylistCover(id);
 return true;
}
