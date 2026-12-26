import {hasOp, send} from '../host.js';
import {APPLE_ID, LOCAL_ID} from '../logic/clean.js';
import {isMacPlatform} from '../shortcuts.js';
import {S, curSong, position, scTrackLink} from '../state.js';

/* ---------- Lyrics timing ----------
   Synced lyrics can be shown earlier or later for one song, in steps of STEP_MS up to LIMIT_MS either way. A positive value
   shows them earlier, as an LRC file's [offset:] does. Every lyrics view reads its clock from lyricsTime().
   The desktop keeps the value in its preferences on this PC (requestLyricsOffset, setLyricsOffset and the lyricsOffset answer),
   so it is the same after a restart. The page keeps the answers it got, and asks only when synced lyrics of a song are on
   screen and its value is not known yet. Without those operations (the browser preview), and for a song with no lasting key,
   the value lasts until the page closes.

   The key must name the same song after a restart, so it comes from the song's identity, never from its page id, which is
   made up for this run for an Apple, Spotify or add-on song (x12) and for each queue entry of a SoundCloud song (sc.7):
   - local:<library id>: a file in the library. The id is a hash of the file's path, so it stays while the file does.
   - apple:<catalog id>: an Apple Music song, by its public catalog id. A song uploaded to the listener's own library has
     only a library id, which is kept out of the file, so its timing lasts until the page closes.
   - spotify:<track id>: the 22 letters and digits of the Spotify track, from any of the forms a Spotify song carries.
   - soundcloud:<link>: the sound's own page (never the set it plays in), or the id the library gave it.
   - addon:<add-on>:<id>: any other add-on song, by its add-on's own id.
   A key is at most KEY_BYTES of printable ASCII without spaces, quotes or backslashes, the rule the desktop keeps too. */
export const STEP_MS = 250, LIMIT_MS = 10000, KEY_BYTES = 256;
/* The page forgets the oldest answers past this many. */
const KEEP = 1024;
const SAVEABLE = new RegExp('^[\\x21\\x23-\\x5b\\x5d-\\x7e]{1,' + KEY_BYTES + '}$');
const SPOTIFY = /^(?:spotify:track:|https:\/\/open\.spotify\.com\/track\/)?([A-Za-z0-9]{22})$/;

export function lyricsKey(s) {
 if (!s || typeof s !== 'object') return '';
 const id = s.identity && typeof s.identity === 'object' ? s.identity : {};
 const addon = id.addon && typeof id.addon === 'object' ? id.addon : null;
 const text = v => typeof v === 'string' ? v.trim() : '';
 let key = '';
 if (s.sc) { const link = scTrackLink(s); key = link ? 'soundcloud:' + link : ''; }
 else if (LOCAL_ID.test(text(id.local))) key = 'local:' + text(id.local);
 else if (id.catalog !== undefined) key = APPLE_ID.test(text(id.catalog)) ? 'apple:' + text(id.catalog) : '';
 else {
  const spotify = [addon && addon.source === 'spotify' ? addon.id : '', id.spotify, s.service === 'spotify' ? s.serviceId : ''].map(v => SPOTIFY.exec(text(v))).find(Boolean);
  if (spotify) key = 'spotify:' + spotify[1];
  else if (text(id.soundcloud)) key = 'soundcloud:' + text(id.soundcloud);
  else if (addon && text(addon.source) && text(addon.id)) key = 'addon:' + text(addon.source) + ':' + text(addon.id);
 }
 return SAVEABLE.test(key) ? key : '';
}
/* The song playing: its lasting key, or one for this run only. */
const sessionKey = s => s ? 'run:' + s.id : '';
export const currentLyricsKey = () => { const s = curSong(); return lyricsKey(s) || sessionKey(s); };
const lasting = key => SAVEABLE.test(key) && !key.startsWith('run:') && hasOp('requestLyricsOffset') && hasOp('setLyricsOffset');

/* Rounded to the nearest step (halves away from 0) and within the limit, as the desktop saves it. */
export function cleanOffset(ms) {
 const n = Number(ms);
 if (!Number.isFinite(n)) return 0;
 const steps = Math.sign(n) * Math.round(Math.abs(Math.max(-LIMIT_MS, Math.min(LIMIT_MS, n))) / STEP_MS);
 return steps * STEP_MS || 0;
}

const known = new Map();
let asked = '';
function remember(key, ms) {
 known.delete(key);
 known.set(key, ms);
 if (known.size > KEEP) known.delete(known.keys().next().value);
}
export const lyricsOffset = () => known.get(currentLyricsKey()) || 0;
/* The clock lyrics follow: the song's place, moved by its timing. */
export const lyricsTime = () => position() + lyricsOffset();
/* Where a click on a line that starts at `atMs` moves the song, so that line is the one shown as sung. */
export const lyricSeekMs = atMs => Math.max(0, Math.round(atMs - lyricsOffset()));

const listeners = new Set();
/* f(said) runs after the timing of the song playing changed: said is true when the listener changed it. */
export const whenLyricsOffsetChanges = f => { listeners.add(f); };
const changed = said => { for (const f of listeners) f(said); for (const c of controls) c.refresh(said); };

/* Each operation gets one answer, in order. Per key, how many are still on their way: only the answer to the last one says
   what is saved now, so an older one never undoes a newer press. */
const inFlight = new Map();
function ask(key, op, payload) {
 inFlight.set(key, (inFlight.get(key) || 0) + 1);
 send(op, payload);
}
/* Presses made before the saved value of their song came: a value to start from (a reset or a set), or none, and the steps
   after it. They are put on the saved value when it comes, so a press never overwrites a timing it has not seen. */
const held = new Map();

/* A question with no answer after ASK_MS is taken as lost (the desktop drops messages past its limit), so the song is asked
   again the next time its lyrics show, and its held presses wait for that answer. */
const ASK_MS = 5000;
const asking = new Map();
let asks = 0;

/* Apple can give a song another catalog id while it waits in the queue. Its entry then names the id it was queued with, and a
   timing saved under that one goes over to the new id, unless the new id has a timing of its own. */
const oldKey = () => S.cur && S.cur.movedFrom ? lyricsKey({identity: S.cur.movedFrom}) : '';
/* New key to old key, until the saved value of the new one comes. */
const movedKeys = new Map();

/* Called while synced lyrics of the song playing are on screen. */
export function wantLyricsOffset() {
 const key = currentLyricsKey();
 if (!key || known.has(key) || asked === key || inFlight.has(key) || !lasting(key)) return;
 asked = key;
 const old = oldKey();
 if (old && old !== key) {
  movedKeys.set(key, old);
  // Asked first: answers come in order, so the old value is here when the new id's answer comes.
  if (!known.has(old) && !inFlight.has(old)) askSaved(old);
 }
 askSaved(key);
}
function askSaved(key) {
 const n = ++asks;
 asking.set(key, n);
 ask(key, 'requestLyricsOffset', {key});
 setTimeout(() => {
  if (asking.get(key) !== n || known.has(key)) return;
  asking.delete(key);
  inFlight.delete(key);
  if (asked === key) asked = '';
 }, ASK_MS);
}
/* The desktop's answer to either operation: the saved value. */
export function onLyricsOffset(p) {
 if (!p || typeof p !== 'object' || typeof p.key !== 'string' || !SAVEABLE.test(p.key) || !Number.isInteger(p.ms)) return;
 const left = Math.max(0, (inFlight.get(p.key) || 0) - 1);
 if (left) { inFlight.set(p.key, left); return; }
 inFlight.delete(p.key);
 asking.delete(p.key);
 if (asked === p.key) asked = '';
 const mine = p.key === currentLyricsKey(), before = mine ? lyricsOffset() : 0, saved = cleanOffset(p.ms);
 const old = movedKeys.get(p.key), carried = old && known.get(old) || 0, from = saved || carried;
 movedKeys.delete(p.key);
 const presses = held.get(p.key);
 held.delete(p.key);
 const ms = presses ? cleanOffset((presses.from ?? from) + presses.steps) : from;
 remember(p.key, ms);
 if (ms !== saved) ask(p.key, 'setLyricsOffset', {key: p.key, ms});
 // The old id lets go of it, or a later reset would be undone by it the next time.
 if (carried) { remember(old, 0); ask(old, 'setLyricsOffset', {key: old, ms: 0}); }
 if (mine && ms !== before) changed(!!presses);
}

/* Whether the saved value of `key` is still on its way, so a press has to wait for it. */
const waiting = key => !known.has(key) && inFlight.has(key) && lasting(key);
// Nothing moves until the saved value comes; the control then shows and says the result.
function hold(key, from, steps) {
 const was = held.get(key) || {from: null, steps: 0};
 held.set(key, from === null ? {from: was.from, steps: was.steps + steps} : {from, steps: 0});
 return true;
}
/* Sets the timing of the song playing. Returns whether it changed, or waits for the saved value. */
export function setLyricsOffset(ms, said = true) {
 const key = currentLyricsKey(), next = cleanOffset(ms);
 if (key && waiting(key)) return hold(key, next, 0);
 if (!key || next === lyricsOffset()) return false;
 remember(key, next);
 if (lasting(key)) ask(key, 'setLyricsOffset', {key, ms: next});
 changed(said);
 return true;
}
/* 'earlier' or 'later' by one step. */
export function nudgeLyrics(way, said = true) {
 const step = way === 'earlier' ? STEP_MS : -STEP_MS, key = currentLyricsKey();
 if (key && waiting(key)) return hold(key, null, step);
 return setLyricsOffset(lyricsOffset() + step, said);
}
export const resetLyricsOffset = (said = true) => setLyricsOffset(0, said);

/* [ shows the lyrics earlier and ] later, while focus is in a view that shows synced lyrics. Returns whether it used the key. */
export function lyricsTimingKey(e) {
 if (!e || e.defaultPrevented || e.isComposing) return false;
 // Some keyboards type the brackets with AltGr, which reports Ctrl and Alt as well. On a Mac they need Option, which is Alt here.
 const altGr = typeof e.getModifierState === 'function' && e.getModifierState('AltGraph');
 if (!altGr && (e.ctrlKey || e.metaKey || (e.altKey && !isMacPlatform()))) return false;
 const way = e.key === '[' ? 'earlier' : e.key === ']' ? 'later' : '';
 if (!way || !currentLyricsKey()) return false;
 e.preventDefault();
 nudgeLyrics(way);
 return true;
}

/* ---------- The control ----------
   Three small buttons: earlier, the value (it resets), later. The value shows how the lyrics moved on the song's timeline, so
   "−0.5 s" is half a second earlier and matches the − button. */
const secs = ms => String(Math.abs(ms) / 1000);
const unit = ms => Math.abs(ms) === 1000 ? ' second' : ' seconds';
export const timingText = ms => ms ? (ms > 0 ? '\u2212' : '+') + secs(ms) + ' s' : '0 s';
export const timingWords = ms => ms ? 'Lyrics ' + secs(ms) + unit(ms) + (ms > 0 ? ' earlier' : ' later') : 'Lyrics timing reset';
export const timingLabel = ms => ms ? 'Reset lyrics timing, now ' + secs(ms) + unit(ms) + (ms > 0 ? ' earlier' : ' later') : 'Lyrics timing not changed';
export function timingHtml(ms) {
 return '<button type="button" class="lyr-tbtn" data-lt="earlier" aria-label="Show lyrics 0.25 seconds earlier" title="Earlier ([)"' + (ms >= LIMIT_MS ? ' aria-disabled="true"' : '') + '>\u2212</button>' +
  '<button type="button" class="lyr-tbtn lyr-tval" data-lt="reset" aria-label="' + timingLabel(ms) + '"' + (ms ? ' title="Reset"' : '') + '>' + timingText(ms) + '</button>' +
  '<button type="button" class="lyr-tbtn" data-lt="later" aria-label="Show lyrics 0.25 seconds later" title="Later (])"' + (ms <= -LIMIT_MS ? ' aria-disabled="true"' : '') + '>+</button>' +
  '<span class="sr" aria-live="polite" data-lt="said"></span>';
}

const controls = new Set();
/* A control for one view. update(shown) shows or hides it and brings its value up to date; it is cheap when nothing changed. */
export function createLyricsTiming(className = '') {
 const box = document.createElement('div');
 box.className = 'lyr-timing' + (className ? ' ' + className : '');
 box.setAttribute('role', 'group');
 box.setAttribute('aria-label', 'Lyrics timing');
 box.hidden = true;
 const q = sel => typeof box.querySelector === 'function' ? box.querySelector(sel) : null;
 let shown = false, drawn = null, key = '';
 box.innerHTML = timingHtml(0);
 drawn = 0;
 function draw(said) {
  const ms = lyricsOffset(), now = currentLyricsKey();
  // A new song's value is shown, not said.
  const say = q('[data-lt="said"]');
  if (say) say.textContent = said && now === key ? timingWords(ms) : '';
  key = now;
  if (ms === drawn) return;
  drawn = ms;
  const value = q('[data-lt="reset"]'), earlier = q('[data-lt="earlier"]'), later = q('[data-lt="later"]');
  if (value) {
   value.textContent = timingText(ms);
   value.setAttribute('aria-label', timingLabel(ms));
   if (ms) value.setAttribute('title', 'Reset'); else value.removeAttribute('title');
  }
  const limit = (b, at) => { if (b) { if (at) b.setAttribute('aria-disabled', 'true'); else b.removeAttribute('aria-disabled'); } };
  limit(earlier, ms >= LIMIT_MS); limit(later, ms <= -LIMIT_MS);
 }
 box.addEventListener('click', e => {
  const b = e.target && typeof e.target.closest === 'function' ? e.target.closest('[data-lt]') : null;
  if (!b) return;
  if (b.dataset.lt === 'earlier' || b.dataset.lt === 'later') nudgeLyrics(b.dataset.lt);
  else if (b.dataset.lt === 'reset') resetLyricsOffset();
 });
 box.addEventListener('keydown', lyricsTimingKey);
 const control = {
  element: box,
  get shown() { return shown; },
  update(on) {
   on = !!on;
   if (on) wantLyricsOffset();
   if (on !== shown) { shown = on; box.hidden = !on; }
   if (on && (currentLyricsKey() !== key || lyricsOffset() !== drawn)) draw(false);
  },
  refresh(said) { if (shown) draw(said); else drawn = null; },
  focused: () => typeof box.contains === 'function' && typeof document !== 'undefined' && box.contains(document.activeElement)
 };
 controls.add(control);
 return control;
}
