/* A song recently played on an earlier day comes back from listener.json with no answer of its service behind it (state.js
   restoreRecent marks it `kept`), and the host plays an add-on or Apple Music song only once that service named it since
   Banana started. When the listener presses one on its own, its service is asked for that one song, and the song plays
   when it comes back: a Spotify song through its add-on (`providerLookup`), an Apple Music song through one Apple search
   for its title and artist, which must give the same catalog song. A SoundCloud song needs none: it plays by its public
   link. Nothing is asked at start or while Home loads, a second press waits for the same answer, and once an answer of
   the service named the song it plays at once (songFromMeta drops the mark). */
import {appleConnected, findAppleSong} from './apple.js';
import {hasOp, send} from './host.js';
import {song, songFromMeta} from './state.js';
import {toast} from './ui/toast.js';

/* Why a kept Spotify song could not be looked up, by the answer's `problem`. */
const WHY = {
 off: 'Turn on the Spotify add-on in Settings to play this song.',
 signedOut: 'Sign in to Spotify in Settings to play this song.',
 notFound: 'This song can\'t play here.',
 rateLimited: 'Spotify asked Banana to slow down. Try again in a few minutes.',
 offline: 'Couldn\'t reach Spotify. Check your connection.'
};
const OTHER = 'Spotify didn\'t answer in time. Try again.';
const APPLE = {
 signedOut: 'Sign in to Apple Music in Settings to play this song.',
 notFound: 'This song can\'t play here.',
 failed: 'Apple Music didn\'t answer in time. Try again.'
};

/* Spotify lookups out, by the query id the host answers with, and Apple searches out, by song id: the kept song and what
   plays it once it is found. */
const waiting = new Map();
const appleWaiting = new Map();

/* The add-on reference of a kept Spotify song, or null. */
function keptRef(s) {
 const addon = s && s.kept && s.identity && s.identity.addon;
 return addon && typeof addon.source === 'string' && typeof addon.id === 'string' ? addon : null;
}

/* A kept Apple song: one Apple search, and the song plays if that search gave it. */
function lookUpApple(id, s, play) {
 if (appleWaiting.has(id)) { appleWaiting.set(id, play); return true; }
 if (!appleConnected()) { toast(APPLE.signedOut); return true; }
 const asked = findAppleSong(s, ids => {
  const then = appleWaiting.get(id);
  appleWaiting.delete(id);
  if (!then) return;
  if (ids === null) return toast(APPLE.failed);
  if (!ids.includes(id)) return toast(APPLE.notFound);
  delete s.kept;
  then(id);
 });
 if (!asked) return false;
 appleWaiting.set(id, play);
 return true;
}

/* Asks the service for kept song `id` before it plays. `play` gets the id to play once it is found. True when the press is
   taken care of here (the song waits for that answer, or a line said why it can't), false when it may play now. */
export function lookUpFirst(id, play) {
 const s = song(id);
 if (!s || !s.kept) return false;
 if (s.apple && s.identity && typeof s.identity.catalog === 'string') return lookUpApple(id, s, play);
 const ref = keptRef(s);
 if (!ref || !hasOp('providerLookup')) return false;
 for (const w of waiting.values()) {
  if (w.id === id) { w.play = play; return true; }
 }
 const queryId = send('providerLookup', {source: ref.source, ref: ref.id});
 if (!Number.isSafeInteger(queryId)) return false;
 waiting.set(queryId, {id, play});
 return true;
}

/* The answer to `providerLookup`. The song in it is the add-on's own, so it plays; else a calm line says why not. */
export function onProviderLookup(payload) {
 if (!payload || typeof payload !== 'object') return;
 const w = waiting.get(payload.query_id);
 if (!w) return;
 waiting.delete(payload.query_id);
 if (payload.track && typeof payload.track === 'object') {
  const found = songFromMeta(payload.track);
  const kept = song(w.id);
  if (kept) delete kept.kept;
  w.play(found);
  return;
 }
 toast(Object.hasOwn(WHY, payload.problem) ? WHY[payload.problem] : OTHER);
}

/* For tests: forget the lookups out. */
export function resetKeptLookups() {
 waiting.clear();
 appleWaiting.clear();
}
