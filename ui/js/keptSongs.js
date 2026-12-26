/* A song recently played on an earlier day comes back from listener.json with no answer of its service behind it (state.js
   restoreRecent marks it `kept`), and the host plays or queues an add-on or Apple Music song only once that service named
   it since Banana started. When the listener picks one on its own (Play, Play next, Add to queue), its service is asked for
   that one song first, and what was picked happens when it comes back: a Spotify song through its add-on
   (`providerLookup`, one at a time), an Apple Music song through one Apple search for its title and artist, which must give
   the same catalog song. A SoundCloud song needs none: it plays by its public link.
   Nothing is asked at start or while Home loads. The newest choice wins: a play waiting for its answer is dropped when the
   listener starts anything else, and a newer press of another kept song is asked for once the answer that is out is in.
   Once an answer of the service named the song itself it plays at once (songFromMeta drops the mark). */
import {appleConnected, findAppleSong} from './apple.js';
import {ADDONS} from './addons.js';
import {hasOp, hasServiceOp, send, songStarts} from './host.js';
import {S, song, songFromMeta} from './state.js';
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

/* What the listener picked and is waiting for, oldest first: the kept song, what to do with the song found, and for a play
   the choices counted when it was pressed (null for Play next and Add to queue, which no later choice replaces). */
let wants = [];
/* The Spotify lookup on its way, {queryId, id, cover}; Apple searches on their way, by song id. */
let out = null;
const appleOut = new Set();
let soundCloudList = null;
let soundCloudLookup = null;
/* Choices that do not go through the host's song starts (a SoundCloud link played now). */
let choices = 0;

const mark = () => songStarts.n + ':' + choices;
const stale = w => w.at !== null && w.at !== mark();

/* The add-on reference of a Spotify song, or null; `keptRef` only of a kept one. */
function addonRef(s) {
 const addon = s && s.identity && s.identity.addon;
 return addon && typeof addon.source === 'string' && typeof addon.id === 'string' ? addon : null;
}
const keptRef = s => s && s.kept ? addonRef(s) : null;
const isApple = s => !!(s && s.apple && s.identity && typeof s.identity.catalog === 'string');

/* The answer for kept song `id` is in: `found` is the page id to play or queue, or null with the line that says why not. */
function settle(id, found, why) {
 const mine = wants.filter(w => w.id === id && !stale(w));
 wants = wants.filter(w => w.id !== id && !stale(w));
 if (found) for (const w of mine) w.play(found);
 else if (mine.length) toast(why);
}

function ask(id, cover = null) {
 const ref = addonRef(song(id));
 const queryId = ref && send('providerLookup', {source: ref.source, ref: ref.id});
 if (!Number.isSafeInteger(queryId)) return false;
 out = {queryId, id, cover};
 return true;
}

/* After an answer: the next kept Spotify song the listener still waits for is asked for. */
function askNext() {
 wants = wants.filter(w => !stale(w));
 const next = wants.find(w => keptRef(song(w.id)));
 if (next && !ask(next.id)) settle(next.id, null, OTHER);
}

function appleDone(id, ids) {
 appleOut.delete(id);
 const s = song(id);
 if (ids === null) return settle(id, null, appleConnected() ? APPLE.failed : APPLE.signedOut);
 if (!ids.includes(id)) return settle(id, null, APPLE.notFound);
 if (s) delete s.kept;
 settle(id, id, null);
}

/* Asks the service for kept song `id` before what was picked happens. `play` gets the id of the song found. A play (the
   default) replaces any play still waiting; `queue` marks Play next and Add to queue, which stay. True when the choice is
   taken care of here (it waits for that answer, or a line said why it can't), false when it may go ahead now. */
export function lookUpFirst(id, play, {queue = false} = {}) {
 const s = song(id);
 if (!s || !s.kept) return false;
 const apple = isApple(s);
 if (!apple && (!keptRef(s) || !hasOp('providerLookup'))) return false;
 if (apple && !appleConnected()) { toast(APPLE.signedOut); return true; }
 if (!queue) wants = wants.filter(w => w.at === null);
 const w = {id, play, at: queue ? null : mark()};
 wants.push(w);
 if (apple) {
  if (appleOut.has(id)) return true;
  // The search's own end, also when it is retired unanswered, settles the song (apple.js retire).
  appleOut.add(id);
  if (findAppleSong(s, ids => appleDone(id, ids))) return true;
  appleOut.delete(id);
 } else {
  if (out) return true;
  if (ask(id)) return true;
 }
 wants = wants.filter(x => x !== w);
 return false;
}

/* Looks song `id` up for its cover only (recentCovers.js), in the same place as a press, so neither takes the other's answer:
   a press of the same song meanwhile gets this one. `done` gets the ids an Apple search found or null, or the Spotify song
   found or null, why there is none and the id its cover comes with. A kept song stays marked: a press later asks again, because
   the host may have let the song go by then. False when nothing was asked. */
export function lookUpCover(id, done) {
 const s = song(id);
 if (!s) return false;
 if (!isApple(s)) return !out && hasOp('providerLookup') && ask(id, done);
 if (appleOut.has(id)) return false;
 const kept = s.kept;
 appleOut.add(id);
 if (findAppleSong(s, ids => { const pressed = wants.some(w => w.id === id); appleDone(id, ids); if (kept && !pressed) s.kept = true; done(ids); })) return true;
 appleOut.delete(id);
 return false;
}

/* The listener picked something else, outside the host's song starts (a SoundCloud link played now): a kept song's play
   that is still waiting gives way to it. */
export function otherChoice() {
 choices++;
 cancelSoundCloudList();
}

const SOUND_CLOUD_WAIT_MS = 4000;
// The host may still be looking up the skipped link until its own 15-second deadline.
const SOUND_CLOUD_HOST_WAIT_MS = 15000;
const SOUND_CLOUD_RETRY_MS = 500;
let soundCloudBusyUntil = 0;

/* Commit each ordered part as soon as it is ready. Only one link is out at once, so a later answer cannot overtake it. */
export function prepareSoundCloudList(rows, part, done, pickedFallback) {
 otherChoice();
 soundCloudList = {rows, part, done, pickedFallback, index: 0, results: new Map(), skipped: 0, skippedTitle: '', started: false,
  at: mark(), chosen: songStarts.chosen, retry: 0, hideLoading: null};
 resolveSoundCloudList();
}

export function cancelSoundCloudList() {
 if (!soundCloudList) return;
 clearTimeout(soundCloudList.retry);
 soundCloudList.hideLoading?.();
 soundCloudList = null;
}

function soundCloudListIsCurrent(job) {
 return job && (job.started ? job.chosen === songStarts.chosen : job.at === mark());
}

function announceSoundCloudLookup(job, row) {
 if (!job.started && !job.hideLoading) {
  job.hideLoading = toast('Looking up ' + row.title + ' on SoundCloud…', null, null, '', SOUND_CLOUD_HOST_WAIT_MS);
 }
}

function finishSoundCloudLookup(lookup, track, problem) {
 if (soundCloudLookup !== lookup) return;
 clearTimeout(lookup.timer);
 soundCloudLookup = null;
 const {job, link, sentAt} = lookup;
 if (problem === 'noAnswer') soundCloudBusyUntil = sentAt + SOUND_CLOUD_HOST_WAIT_MS;
 if (problem === 'timedOut' && soundCloudList === job && Date.now() < soundCloudBusyUntil) {
  // The host refuses overlapping resolve requests. Retry this row while its prior slot clears.
  job.retry = setTimeout(() => { job.retry = 0; resolveSoundCloudList(); }, SOUND_CLOUD_RETRY_MS);
  return;
 }
 if (problem !== 'noAnswer') soundCloudBusyUntil = 0;
 job.results.set(link, track?.identity?.soundCloud === link ? track : null);
 job.hideLoading?.();
 job.hideLoading = null;
 resolveSoundCloudList();
}

function requestSoundCloudRow(job, row) {
 announceSoundCloudLookup(job, row);
 if (soundCloudLookup) return true;
 const queryId = send('providerLookup', {source: 'soundcloud', ref: row.link});
 if (!Number.isSafeInteger(queryId)) return false;
 const lookup = soundCloudLookup = {queryId, link: row.link, job, sentAt: Date.now(), timer: 0};
 lookup.timer = setTimeout(() => finishSoundCloudLookup(lookup, null, 'noAnswer'), SOUND_CLOUD_WAIT_MS);
 return true;
}

function emitSoundCloudPart(job, batch) {
 if (!batch.length) return;
 job.hideLoading?.();
 job.hideLoading = null;
 job.part(batch.map(row => row.track), batch[0].earlier, batch[0].picked);
 job.started = true;
 job.chosen = songStarts.chosen;
}

function resolveSoundCloudList() {
 const job = soundCloudList;
 if (!soundCloudListIsCurrent(job)) { cancelSoundCloudList(); return; }
 const canResolve = hasServiceOp('providerLookup', 'soundcloud') && ADDONS.list.some(a => a.source === 'soundcloud' && a.state === 'on' && a.capabilities.includes('resolve'));
 let batch = [];
 for (; job.index < job.rows.length; job.index++) {
  const row = job.rows[job.index];
  if (batch.length && batch[0].earlier !== row.earlier) { emitSoundCloudPart(job, batch); batch = []; }
  // Earlier rows are for Repeat all, so they cannot start an otherwise unplayable list.
  if (row.earlier && !job.started) break;
  if (canResolve && row.link && !row.track && !job.results.has(row.link)) {
   emitSoundCloudPart(job, batch);
   batch = [];
   if (requestSoundCloudRow(job, row)) return;
  }
  const track = row.track || job.results.get(row.link);
  if (track) batch.push({...row, track});
  else if (row.picked && row.link) {
   // A failed lookup must never replace the clicked song with the next one.
   cancelSoundCloudList();
   return job.pickedFallback();
  } else if (row.title && (!row.earlier || S.repeat === 'all')) {
   job.skipped++;
   job.skippedTitle = row.title;
  }
 }
 emitSoundCloudPart(job, batch);
 cancelSoundCloudList();
 if (job.skipped) {
  const label = job.skipped === 1 ? job.skippedTitle : job.skipped + ' songs';
  job.done('Could not play ' + label + ' on SoundCloud.');
 }
}

/* The answer to `providerLookup`. The song in it is the add-on's own, so it may play. The pressed song keeps its mark
   unless the add-on named that very song: the host allowed only the one it gave. */
export function onProviderLookup(payload) {
 if (!payload || typeof payload !== 'object') return;
 if (payload.source === 'soundcloud' && soundCloudLookup?.queryId === payload.query_id) {
  finishSoundCloudLookup(soundCloudLookup, payload.track, payload.problem);
  return;
 }
 if (!out || payload.query_id !== out.queryId) return;
 const {id, cover, queryId} = out, kept = song(id)?.kept, pressed = wants.some(w => w.id === id);
 out = null;
 if (payload.track && typeof payload.track === 'object') {
  const found = songFromMeta(payload.track);
  if (found === id && song(id)) delete song(id).kept;
  settle(id, found, null);
  if (cover) { if (kept && !pressed && song(id)) song(id).kept = true; cover(found, null, queryId); }
 } else {
  if (cover) cover(null, payload.problem, queryId);
  settle(id, null, Object.hasOwn(WHY, payload.problem) ? WHY[payload.problem] : OTHER);
 }
 askNext();
}

/* For tests: forget what waits. */
export function resetKeptLookups() {
 wants = [];
 out = null;
 appleOut.clear();
 cancelSoundCloudList();
 clearTimeout(soundCloudLookup?.timer);
 soundCloudLookup = null;
 soundCloudBusyUntil = 0;
}
