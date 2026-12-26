/* ---------- Covers in Jump back in ----------
   Recently played keeps no cover (logic/recentSongs.js), and a song that came through a Mash had no page of its own to bring
   one. So the songs of the row that have none are looked up while Home is on screen: an Apple Music song through one search
   for its title and artist, a Spotify song through its add-on (keptSongs.js), one song of each service at a time. SoundCloud
   songs have a request of their own (scLikeCovers.js). A song is asked for twice at most while Banana runs. Nothing is asked
   of Spotify while a Mash is followed, which needs those lookups itself. Everything is memory only. */
import {SPOTIFY_BROWSE, browseAddonFor, spotifyBrowseRound} from './addons.js';
import {appleConnected, forgetFoundSong} from './apple.js';
import {lookUpCover} from './keptSongs.js';
import {artPath} from './logic/clean.js';
import {route} from './router.js';
import {song, store} from './state.js';
import {artArrived, artBroken, artHtml, songCover, tokenArt} from './ui/art.js';
import {demandHooks, patchCover} from './ui/artRegistry.js';
import {$$} from './ui/dom.js';
import {artNamed} from './views/index.js';
import {shelfCols} from './views/shared.js';

export const TRIES = 2;
export const RETRY_MS = 30000;
/* How long one song's cover may take before the next song is asked for. */
export const WAIT_MS = 6000;
const STOPPING = new Set(['rateLimited', 'signedOut', 'off']);

/* song id -> {n: asks so far, at: when the last one went out}. */
const asked = new Map();
/* The song each service is asked for now: {id, until, query?, like?}. */
const out = {apple: null, spotify: null};
/* The Spotify sign-in that asked Banana to slow down or was refused: nothing more is asked of it. */
let stopped = null;

export function resetRecentCovers() { asked.clear(); out.apple = out.spotify = null; stopped = null; clearTimeout(timer); timer = 0; }

const has = s => !!((s.art && !artBroken(s.art)) || (s.artToken && tokenArt.has(s.artToken) && !artBroken(tokenArt.get(s.artToken))));
const kindOf = s => s.apple && s.identity?.catalog ? 'apple' : s.identity?.addon?.source === 'spotify' ? 'spotify' : null;

/* The songs of the row as views/home.js draws it, those without a cover. */
function wanted() {
 if (route.name !== 'home') return [];
 return store.recent.filter(id => song(id) && !song(id).unplayable).slice(0, shelfCols).filter(id => !has(song(id)));
}

function draw(id) {
 for (const card of $$('#view .card[data-song="' + CSS.escape(id) + '"]')) {
  const art = card.querySelector?.('.art');
  if (art) patchCover(art, artHtml(songCover(id)));
 }
}

const sameWords = (a, b) => a.title.toLowerCase() === b.title.toLowerCase() && (a.artistName || '').toLowerCase() === (b.artistName || '').toLowerCase();

/* The Apple search ended. Its cover comes a moment later by the song's token (ui/artRegistry.js). When Apple lists the song
   under another id now, the cover of that one is taken. */
function appleFound(turn, ids) {
 if (out.apple !== turn) return;
 if (!ids) { over('apple'); return; }
 const s = song(turn.id);
 if (s && !ids.includes(turn.id)) turn.like = ids.find(id => song(id) && sameWords(song(id), s)) || null;
 if (!s || (!ids.includes(turn.id) && !turn.like)) over('apple');
}
function spotifyFound(turn, found, problem, query) {
 if (out.spotify !== turn) return;
 if (found) { turn.query = query; return; }
 if (STOPPING.has(problem)) stopped = spotifyBrowseRound();
 over('spotify');
}
function over(kind) {
 const turn = out[kind];
 out[kind] = null;
 if (turn && kind === 'apple') forgetFoundSong(song(turn.id));
 look();
}

/* The cover of a Spotify lookup. True when it was one. */
export function onRecentCoverArt(payload) {
 const turn = out.spotify;
 if (!turn || payload?.source !== 'spotify' || payload.query_id !== turn.query) return false;
 const path = artPath(payload.covers?.find(cover => cover?.index === 1)?.art_url), s = song(turn.id);
 if (path && s) { artArrived(path); s.art = path; draw(turn.id); }
 over('spotify');
 return true;
}

const free = {
 apple: () => appleConnected(),
 spotify: () => browseAddonFor('spotify')?.account?.state === 'signedIn' && stopped !== spotifyBrowseRound() && !SPOTIFY_BROWSE.following
};

export function syncRecentCovers(now = Date.now()) {
 for (const kind of ['apple', 'spotify']) {
  const turn = out[kind];
  if (!turn) continue;
  const s = song(turn.id), like = turn.like && song(turn.like);
  if (s && like?.artToken && s.artToken !== like.artToken) { s.artToken = like.artToken; artNamed(); }
  if (!s || has(s) || now >= turn.until) { out[kind] = null; if (kind === 'apple' && s) forgetFoundSong(s); }
 }
 const without = wanted();
 for (const kind of ['apple', 'spotify']) {
  if (out[kind] || !free[kind]()) continue;
  for (const id of without) {
   if (kindOf(song(id)) !== kind) continue;
   const before = asked.get(id);
   if (before && (before.n >= TRIES || now - before.at < RETRY_MS)) continue;
   const turn = {id, until: now + WAIT_MS};
   out[kind] = turn;
   const went = lookUpCover(id, kind === 'apple' ? ids => appleFound(turn, ids) : (found, problem, query) => spotifyFound(turn, found, problem, query));
   // Not sent: another lookup of the service is out. This song is looked at again with the next change.
   if (!went) { out[kind] = null; break; }
   asked.set(id, {n: (before?.n || 0) + 1, at: now});
   break;
  }
 }
 // What is out is looked at again when its time is up, also when nothing on the page changes.
 if (out.apple || out.spotify) look(1000);
}

let timer = 0;
function look(ms = 150) {
 if (timer) return;
 timer = setTimeout(() => { timer = 0; syncRecentCovers(); }, ms);
 timer?.unref?.();
}
demandHooks.add(() => { if (route.name === 'home' && wanted().length) look(); });
