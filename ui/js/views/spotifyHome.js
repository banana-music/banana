/* ---------- Spotify on Home ----------
   The Spotify section of Home (homeServices.js): a More from shelf for each of up to three artists of the Spotify songs played
   in this run, newest played first, filled from the artist's page through the add-on's existing browse. The pages are asked
   for one at a time, only while Spotify's pages can open, and none more for the session once Spotify refuses the sign-in or
   asks Banana to wait. An artist with no releases, or whose page failed, has no shelf. While the listener has not chosen
   "Show my Spotify library", the section also offers that button. */
import {SPOTIFY_BROWSE, browseStatus, providerArtistState, requestProviderArtist, spotifyBrowseRound} from '../addons.js';
import {SPOTIFY_LIKES_LINES as SP} from '../logic/appleText.js';
import {spotifyLibraryAsk} from '../spotifyLikes.js';
import {addonSong, song, store} from '../state.js';
import {SWITCHES} from '../switches.js';
import {spotifyCredits} from '../ui/links.js';
import {HOME_SHELF_ITEMS, skeletonShelf} from './appleBrowse.js';
import {artistShelfHead, serviceLineHtml, serviceShelfHtml} from './homeServices.js';
import {shelfCols} from './shared.js';
import {spotifyArtistFace, spotifyReleaseCard, spotifyReleases} from './spotify.js';

const MAX_ARTISTS = 3;
/* Problems after which no further page is asked for in this session. */
const STOPPING = new Set(['rateLimited', 'signedOut']);
/* One round per sign-in (spotifyBrowseRound in addons.js): another account, or the same one after a sign-out, Turn off or
   Uninstall, starts a new one; an account check does not. A refusal of any Spotify artist page in the round, noted as it
   arrives, also for a page the listener opened, stops the shelves asking until the next round. `asked` holds the pages
   asked for in this round: one an earlier round was refused is asked for again. */
export const SPH = {key: null, stopped: false, asked: new Set()};

const refOf = id => 'spotify:artist:' + id;
/* The first credited artist of each Spotify song played in this run, each once, newest played first. */
export function playedArtists() {
 const out = [], seen = new Set();
 for (const id of store.recent) {
  const s = song(id);
  if (!s || !addonSong(s) || s.identity?.addon?.source !== 'spotify') continue;
  const artist = spotifyCredits(s)[0];
  if (!artist || seen.has(artist.id)) continue;
  seen.add(artist.id);
  out.push(artist);
  if (out.length === MAX_ARTISTS) break;
 }
 return out;
}

/* Asks for the next artist page that is wanted, unless one is on its way already. */
function pump(artists) {
 if (SPOTIFY_BROWSE.refusedIn === SPH.key) SPH.stopped = true;
 if (SPH.stopped) return;
 const refs = artists.map(a => refOf(a.id));
 const states = refs.map(ref => providerArtistState('spotify', ref));
 const refusedBefore = (e, i) => e?.state === 'failed' && STOPPING.has(e.problem) && !SPH.asked.has(refs[i]);
 if (states.some(e => e?.state === 'loading')) return;
 const i = states.findIndex((e, n) => !e || refusedBefore(e, n));
 if (i < 0) return;
 SPH.asked.add(refs[i]);
 requestProviderArtist('spotify', refs[i], !!states[i]);
}

function shelfOf(artist, n) {
 const entry = providerArtistState('spotify', refOf(artist.id));
 if (entry?.state !== 'done') return '';
 const releases = spotifyReleases(entry).slice(0, HOME_SHELF_ITEMS);
 if (!releases.length) return '';
 const key = 'spm:' + artist.id, name = String(entry.artist?.name || artist.name);
 return serviceShelfHtml({
  id: 'spsh' + n, key, title: 'More from ' + name, cols: shelfCols, cards: releases.map(spotifyReleaseCard),
  head: artistShelfHead({route: 'spotifyArtist', id: artist.id, key, by: 'More from', name, face: spotifyArtistFace(entry, artist.id)})
 });
}

export function spotifyHomeDraw() {
 if (browseStatus('spotify') !== 'ready') return null;
 const key = spotifyBrowseRound();
 if (key !== SPH.key) Object.assign(SPH, {key, stopped: false, asked: new Set()});
 const artists = playedArtists();
 pump(artists);
 const shelves = artists.map(shelfOf).filter(Boolean);
 const loading = !SPH.stopped && artists.some(a => providerArtistState('spotify', refOf(a.id))?.state === 'loading');
 let body = shelves.join('');
 // Until the first shelf is there, one placeholder holds its place.
 if (!body && loading) body = skeletonShelf('spshk', 'More from ' + artists[0].name);
 if (spotifyLibraryAsk()) body += serviceLineHtml(SWITCHES.spotifyPlaylists ? 'Your Spotify playlists and liked songs can show in Banana too.' : 'Your Spotify liked songs can show in Banana too.', 'showSpotifyLibrary', SP.show);
 return body ? {body, busy: loading} : null;
}
