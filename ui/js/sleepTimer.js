import {S, position, seekMarker, song} from './state.js';

/* ---------- Sleep timer ----------
   A UI-owned timer with three fixed lengths and an end-of-track mode. Minute timers count wall-clock time and persist in
   localStorage only while active. The host is given the deadline and pauses then, because Chromium can run a minimised
   page's timers a minute late; this page only draws the countdown. Without such a host the page pauses itself, only if
   music is actually playing, so an expired timer can never toggle a paused or finished song back on. End-of-track follows the current queue entry:
   when that entry changes or ends, or playback stops after it was running, the timer clears and pauses the new track if one
   started. Settings changes come through callbacks bound by main.js, keeping this module free of host or view imports. */
export const SLEEP_KEY = 'banana.sleepTimer.v1';
export const SLEEP_CHOICES = [15, 30, 60];
export const SLEEP = {mode: null, endsAt: 0, trackKey: null, trackId: null, sawPlaying: false, seenCurrent: false, lastPos: 0, lastSeek: 0, initialized: false};
let pausePlayback = () => {};
let stateListener = () => {};
let tickListener = () => {};
let lastTickKey = '';
/* Hands the deadline to the host, which pauses on time even while this page is hidden. False without a host that can. */
let holdPause = () => false;
let held = false;
const hold = () => { held = !!holdPause(SLEEP.mode === 'minutes' ? SLEEP.endsAt : null) && SLEEP.mode === 'minutes'; };

export function formatSleepRemaining(ms) {
 const total = Math.max(0, Math.ceil(ms / 1000));
 const h = Math.floor(total / 3600), m = Math.floor((total % 3600) / 60), s = total % 60;
 const pad = n => String(n).padStart(2, '0');
 return h > 0 ? h + ':' + pad(m) + ':' + pad(s) : m + ':' + pad(s);
}

export function sleepStatus(now = Date.now()) {
 if (!SLEEP.mode) return {active: false, mode: null, remainingMs: 0, remainingText: '', buttonText: '', label: 'Sleep timer'};
 if (SLEEP.mode === 'track') return {active: true, mode: 'track', remainingMs: 0, remainingText: 'End of track', buttonText: 'End of track', label: 'End of track'};
 const remainingMs = Math.max(0, SLEEP.endsAt - now);
 const remainingText = formatSleepRemaining(remainingMs);
 return {active: true, mode: 'minutes', remainingMs, remainingText, buttonText: remainingText, label: remainingText + ' remaining'};
}

export function sleepButtonLabel(status = sleepStatus()) {
 if (!status.active) return 'Sleep timer';
 if (status.mode === 'track') return 'Sleep timer: pause at end of track. Open sleep timer options.';
 return 'Sleep timer: ' + status.remainingText + ' remaining. Open sleep timer options.';
}

export function sleepMenuItems(status = sleepStatus()) {
 const items = SLEEP_CHOICES.map(minutes => ({id: 'sleep:' + minutes, label: minutes + ' minutes'}));
 items.push({id: 'sleep:track', label: 'End of track'});
 if (status.active) items.push('-', {id: 'sleep:extend', label: 'Extend by 15 minutes'}, {id: 'sleep:cancel', label: 'Cancel sleep timer'});
 return items;
}

function stop() {
 SLEEP.mode = null; SLEEP.endsAt = 0; SLEEP.trackKey = null; SLEEP.trackId = null;
 SLEEP.sawPlaying = false; SLEEP.seenCurrent = false; SLEEP.lastPos = 0; SLEEP.lastSeek = 0;
 lastTickKey = '';
}
function persist() {
 try {
  if (typeof localStorage === 'undefined') return;
  if (!SLEEP.mode) { localStorage.removeItem(SLEEP_KEY); return; }
  const saved = SLEEP.mode === 'minutes' ? {mode: 'minutes', endsAt: SLEEP.endsAt} : {mode: 'track', trackKey: SLEEP.trackKey, trackId: SLEEP.trackId};
  localStorage.setItem(SLEEP_KEY, JSON.stringify(saved));
 } catch { /* storage blocked: the active timer still runs for this session */ }
}
function notify(reason = '') { stateListener(sleepStatus(), reason); }
function tickKey(status) { return status.mode === 'track' ? 'track' : status.remainingText || ''; }
function tickUpdate() {
 const status = sleepStatus();
 const key = tickKey(status);
 if (key !== lastTickKey) { lastTickKey = key; tickListener(status); }
}

/* Reloads the persisted active timer, dropping anything expired or malformed. Tracks restored for end-of-track wait for the
   first snapshot with a current entry and then stay armed while that entry is playing or paused, ending only when the entry
   changes or playback rests at its end, so a closed app never leaves a stale timer armed. */
export function restoreSleepTimer(now = Date.now()) {
 stop();
 try {
  if (typeof localStorage === 'undefined') return sleepStatus(now);
  const raw = localStorage.getItem(SLEEP_KEY);
  if (!raw) return sleepStatus(now);
  let saved = null;
  try { saved = JSON.parse(raw); } catch { saved = null; }
  if (saved && saved.mode === 'minutes' && Number.isFinite(saved.endsAt) && saved.endsAt > now) {
   SLEEP.mode = 'minutes'; SLEEP.endsAt = saved.endsAt;
  } else if (saved && saved.mode === 'track' && ((typeof saved.trackKey === 'number' && Number.isFinite(saved.trackKey)) || typeof saved.trackKey === 'string') && typeof saved.trackId === 'string' && saved.trackId) {
   SLEEP.mode = 'track'; SLEEP.trackKey = saved.trackKey; SLEEP.trackId = saved.trackId; SLEEP.sawPlaying = true;
  } else {
   localStorage.removeItem(SLEEP_KEY);
  }
 } catch { stop(); }
 const status = sleepStatus(now);
 lastTickKey = tickKey(status);
 return status;
}

export function initSleepTimer(opts = {}) {
 const pause = typeof opts.pause === 'function' ? opts.pause : () => {};
 const change = typeof opts.change === 'function' ? opts.change : () => {};
 const tick = typeof opts.tick === 'function' ? opts.tick : () => {};
 pausePlayback = pause; stateListener = change; tickListener = tick;
 holdPause = typeof opts.hold === 'function' ? opts.hold : () => false;
 if (!SLEEP.initialized) { SLEEP.initialized = true; restoreSleepTimer(); }
 // A restored timer is handed over again: the host forgets it when Banana closes.
 if (SLEEP.mode === 'minutes') hold();
 tickUpdate();
}

function arm(status) { lastTickKey = tickKey(status); hold(); notify('set'); persist(); }

export function setSleepMinutes(minutes, now = Date.now()) {
 if (!SLEEP_CHOICES.includes(minutes)) return false;
 stop();
 SLEEP.mode = 'minutes'; SLEEP.endsAt = now + minutes * 60000; SLEEP.seenCurrent = true;
 arm(sleepStatus(now));
 return true;
}

export function setSleepEndOfTrack() {
 if (!S.cur) return false;
 stop();
 SLEEP.mode = 'track'; SLEEP.trackKey = S.cur.key; SLEEP.trackId = S.cur.song; SLEEP.seenCurrent = true; SLEEP.sawPlaying = !!S.playing;
 SLEEP.lastPos = position(); SLEEP.lastSeek = seekMarker.count;
 arm(sleepStatus());
 return true;
}

export function extendSleep(minutes = 15, now = Date.now()) {
 if (!SLEEP.mode || !Number.isFinite(minutes) || minutes <= 0) return false;
 const base = SLEEP.mode === 'minutes' ? Math.max(now, SLEEP.endsAt) : now;
 stop();
 SLEEP.mode = 'minutes'; SLEEP.endsAt = base + minutes * 60000; SLEEP.seenCurrent = true;
 arm(sleepStatus(now));
 return true;
}

export function cancelSleep(reason = 'cancelled') {
 if (!SLEEP.mode) return false;
 stop(); hold(); persist(); notify(reason);
 return true;
}

export function pickSleepOption(pick, now = Date.now()) {
 if (typeof pick !== 'string' || !pick.startsWith('sleep:')) return false;
 const choice = pick.slice(6);
 if (choice === 'extend') return extendSleep(15, now);
 if (choice === 'cancel') return cancelSleep();
 if (choice === 'track') return setSleepEndOfTrack();
 const minutes = Number(choice);
 return SLEEP_CHOICES.includes(minutes) ? setSleepMinutes(minutes, now) : false;
}

function finish(pause, reason) {
 stop(); persist();
 // The host pauses a song that is still starting too: to the page it is not playing yet. It never starts music with this.
 if (pause && S.cur && !holdPause(0) && S.playing) pausePlayback();
 notify(reason);
}

/* Call every tick (main.js runs this four times a second). `now` is injectable for tests. Returns true when the timer ended. */
export function tickSleep(now = Date.now()) {
 if (!SLEEP.mode) return false;
 if (SLEEP.mode === 'minutes') {
  if (now < SLEEP.endsAt) { tickUpdate(); return false; }
  // Never cancel here: the host's own clock may be a moment behind, and it does the pausing.
  finish(!held, 'expired');
  return true;
 }
 const cur = S.cur;
 if (!cur) {
  if (S.locked || (SLEEP.seenCurrent && SLEEP.sawPlaying)) { finish(false, 'stopped'); return true; }
  tickUpdate();
  return false;
 }
 const pos = position();
 if (!SLEEP.seenCurrent) {
  SLEEP.seenCurrent = true;
  SLEEP.lastPos = pos; SLEEP.lastSeek = seekMarker.count;
  if (cur.key !== SLEEP.trackKey || cur.song !== SLEEP.trackId) { finish(true, 'track-changed'); return true; }
  if (S.playing) SLEEP.sawPlaying = true;
  tickUpdate();
  return false;
 }
 if (cur.key !== SLEEP.trackKey || cur.song !== SLEEP.trackId) { finish(true, 'track-changed'); return true; }
 const curSong = song(cur.song);
 const dur = Number(curSong?.durationMs) || 0;
 const manualSeek = seekMarker.count !== SLEEP.lastSeek;
 if (manualSeek) SLEEP.lastSeek = seekMarker.count;
 // Repeat one restarts the same entry at 0 while still playing, so the entry id never changes. A manual seek back carries
 // seekMarker, so it is not an end. The same jump without a seek while stopped is a host resetting an ended track.
 // Requiring the old position to be near the known end keeps a host-side Previous seek from reading as a track end.
 // A SoundCloud item with no duration still restarts at 0: its monotonic clock falling from above a second is the end.
 const nearEnd = dur > 0 ? SLEEP.lastPos >= dur - 2000 : !!(curSong && curSong.sc) && SLEEP.lastPos >= 1000;
 const wrapped = !manualSeek && nearEnd && pos + 1000 < SLEEP.lastPos;
 if (wrapped) { finish(true, 'track-ended'); return true; }
 if (S.playing) {
  SLEEP.sawPlaying = true;
  SLEEP.lastPos = pos;
  tickUpdate();
  return false;
 }
 // A user pause on the same entry stays armed; only an entry resting at its ended position clears quietly. A streamed song
 // rests there for a moment before the next one starts, so with more to play the timer waits for that one.
 if (dur > 0 && pos >= dur - 250 && !S.canNext) { finish(false, 'track-ended'); return true; }
 SLEEP.lastPos = pos;
 tickUpdate();
 return false;
}
