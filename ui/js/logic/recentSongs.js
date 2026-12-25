/* Recently played from every source: the songs behind Home's Jump back in, kept in listener.json under `recentSongs`.
   Local songs are kept by their Banana id, as `recent` keeps them. A song from Apple Music, SoundCloud or Spotify is kept
   by what plays it again (its catalog id, public link or Spotify track) with the words a card shows, so it is back on
   Home after a restart. No cover is kept. Nothing is asked of Apple Music or Spotify for it; a SoundCloud song's cover is
   asked of SoundCloud by its public link once its card is on screen, as for a liked SoundCloud song (scLikeCovers.js).
   No page state lives here.

   On since 0.2.0 (RECENT_SONGS). While off, the page saves and reads no `recentSongs`, and Jump back in is what it was. */
import {scLink} from './clean.js';

/* The switch, on in every build since 0.2.0. A test may turn it off before the page starts, to see the old Jump back in. */
export const RECENT_SONGS = {on: true};
/* Local songs and service songs each keep this many, so a long Spotify evening does not push the songs on this PC out. */
export const RECENT_KEEP = 50;
/* The question for someone who used an earlier version (state.js), in Jump back in on Home once it holds a service song. */
export const RECENT_ASK = 'Remember songs from Apple Music, SoundCloud and Spotify here too? The list stays on this PC.';
const SPOTIFY_TRACK = /^spotify:track:[A-Za-z0-9]{22}$/;
// Apple's own song ids are all digits; the demo's are words, and a song of the listener's Apple library has its own kind.
const APPLE_SONG = /^\d{1,32}$/;
const TEXT_MAX = 256;
const DAY_MS = 86400000;

const text = v => typeof v === 'string' ? v.slice(0, TEXT_MAX).trim() : '';
const length = v => Number.isFinite(v) && v > 0 ? Math.min(Math.round(v), DAY_MS) : 0;

/* What is kept of one service song, or null for a song that is not kept this way (a local song, a demo song, a song of an
   account's own list that only that account can name, or a song without a title). `s` is a page song with `artist` and
   `album` as its card shows them; `link` is its SoundCloud link. */
export function recentEntry(s, link = null) {
 if (!s || typeof s !== 'object') return null;
 const title = text(s.title), artist = text(s.artist), album = text(s.album), durationMs = length(s.durationMs);
 if (!title) return null;
 if (s.sc) return scLink(link) && !link.includes('/sets/') && artist ? {soundcloud: link, title, artist, durationMs} : null;
 const addon = s.identity?.addon;
 if (addon) return addon.source === 'spotify' && SPOTIFY_TRACK.test(addon.id) ? {spotify: addon.id, title, artist, album, durationMs} : null;
 const catalog = s.identity?.catalog;
 if (s.apple && typeof catalog === 'string' && APPLE_SONG.test(catalog)) return {apple: catalog, title, artist, album, durationMs};
 return null;
}

/* The saved list read back: newest first, each song once, at most RECENT_KEEP of each kind. A string is a local song id
   that `keepId` accepts; an object a service song as recentEntry wrote it. Anything else is left out. */
export function readRecentSongs(raw, keepId) {
 if (!Array.isArray(raw)) return null;
 const out = [], seen = new Set(), count = {local: 0, service: 0};
 for (const item of raw.slice(0, RECENT_KEEP * 4)) {
  let entry = null, key = '';
  if (typeof item === 'string') {
   if (keepId(item)) { entry = item; key = 'l:' + item; }
  } else if (item && typeof item === 'object' && !Array.isArray(item)) {
   const title = text(item.title), artist = text(item.artist), album = text(item.album), durationMs = length(item.durationMs);
   if (!title) continue;
   if (typeof item.apple === 'string' && APPLE_SONG.test(item.apple)) { entry = {apple: item.apple, title, artist, album, durationMs}; key = 'a:' + item.apple; }
   else if (scLink(item.soundcloud) && !item.soundcloud.includes('/sets/') && artist) { entry = {soundcloud: item.soundcloud, title, artist, durationMs}; key = 's:' + item.soundcloud; }
   else if (typeof item.spotify === 'string' && SPOTIFY_TRACK.test(item.spotify)) { entry = {spotify: item.spotify, title, artist, album, durationMs}; key = 'p:' + item.spotify; }
  }
  if (!entry || seen.has(key)) continue;
  const kind = typeof entry === 'string' ? 'local' : 'service';
  if (count[kind] >= RECENT_KEEP) continue;
  count[kind]++;
  seen.add(key);
  out.push(entry);
 }
 return out;
}
