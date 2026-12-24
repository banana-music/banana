/* The equalizer and loudness normalization, as the page shows them. The host owns the real state: it plays the
   audio, saves the choices and says whether they can apply right now. Nothing here is guessed or saved by the page. */
import {clamp} from './util.js';

/* One step is half a decibel; a band moves 24 steps either way. */
export const EQ_MAX = 24, EQ_BANDS = 10;
export const EQ_PRESETS = [['flat', 'Flat'], ['rock', 'Rock'], ['pop', 'Pop'], ['jazz', 'Jazz'], ['classical', 'Classical'], ['bassBoost', 'Bass boost'], ['trebleBoost', 'Treble boost'], ['vocal', 'Vocal'], ['custom', 'Custom']];
export const NORMALIZATION = [['off', 'Off'], ['track', 'Track'], ['album', 'Album']];
const IDS = list => list.map(x => x[0]);
export const PRESET_IDS = IDS(EQ_PRESETS), NORMALIZATION_IDS = IDS(NORMALIZATION);
/* The settings keys the sound controls use. eqBands is the row of ten sliders. */
export const SOUND_KEYS = ['eq', 'eqPreset', 'eqBands', 'appleEq', 'normalization', 'crossfade', 'crossfadeSec'];
/* Crossfade lasts 1 to 12 seconds and is off until the listener turns it on. */
export const CROSSFADE_MIN = 1, CROSSFADE_MAX = 12, CROSSFADE_DEFAULT = 6;
/* What the controls show when the host has not said anything: nothing is applied. */
export const SOUND_DEFAULTS = {eq: false, appleEq: false, eqPreset: 'flat', eqBands: new Array(EQ_BANDS).fill(0), normalization: 'off', crossfade: false, crossfadeSec: CROSSFADE_DEFAULT};
const SOURCES = ['idle', 'tags', 'soundCheck', 'measured', 'measuring', 'unavailable'];
const LOCKS = ['apple', 'soundCloud', 'addon'];
/* The listener's answer about Apple Music songs: not asked yet, yes or no. An older host sends none. */
const APPLE_EQ = ['ask', 'on', 'off'];
/* Apple's agreement for app developers does not let them change its music. */
export const APPLE_EQ_RISK = 'Apple\'s rules for apps don\'t allow changing the sound of its songs. Use it at your own risk.';

/* These count for the songs to come, so they can be changed while a streaming song plays; a row for songs from the PC only
   then says so. The equalizer is not one of them: it is set by ear. */
export const NEXT_SONG_KEYS = ['gapless', 'normalization', 'crossfade', 'crossfadeSec'];
export const NEXT_SONG_NOTE = 'Only for songs from your folders.';

/* Two songs blend when each has a player. Apple Music plays one song at a time, so from one of its songs to the next they fade
   out and then in. An add-on with a player of its own, such as Spotify, does neither. Apple Music is named only while Banana
   has it. */
export const crossfadeText = apple => apple ? 'Between two Apple Music songs, the first fades out before the next fades in.' : '';
export const CROSSFADE_ADDON_NOTE = 'Not used for songs from this add-on.';

/* Why the controls are locked. Each is one short sentence, shown on every locked control. */
export const SOUND_NOTES = {
 apple: 'Uses the Apple Music player.',
 appleOff: 'Off for Apple Music songs.',
 soundCloud: '',
 addon: 'Uses the add-on\'s player.',
 demo: 'Add a music folder to use sound settings.'
};
/* Crossfade is about the change between two songs rather than the sound of one, so it says its own reason. The host's `fades`
   opens it: SoundCloud songs blend without a music folder too. */
export const CROSSFADE_NOTES = {demo: 'Add a music folder to use crossfade.'};

const int = v => Number.isInteger(v) ? v : 0;
const secs = v => Number.isInteger(v) && v >= CROSSFADE_MIN && v <= CROSSFADE_MAX;
const steps = v => Array.isArray(v) && v.length === EQ_BANDS ? v.map(x => clamp(int(x), -EQ_MAX, EQ_MAX)) : null;

/* The host's sound state, or null when it sent none (an older host) or sent something malformed. */
export function cleanSound(p) {
 if (!p || typeof p !== 'object') return null;
 const lock = LOCKS.includes(p.lock) ? p.lock : null, st = steps(p.steps), custom = steps(p.custom);
 const bands = Array.isArray(p.bands) && p.bands.length === EQ_BANDS && p.bands.every(x => Number.isSafeInteger(x) && x > 0) ? p.bands.slice() : null;
 const l = p.loudness && typeof p.loudness === 'object' ? p.loudness : {};
 if (typeof p.available !== 'boolean' || typeof p.eqOn !== 'boolean' || !PRESET_IDS.includes(p.preset) || !NORMALIZATION_IDS.includes(p.normalization) || !st || !custom || !bands) return null;
 // An older host does not send crossfade: its rows stay locked while the equalizer works.
 const fade = typeof p.crossfade === 'boolean' && secs(p.crossfadeSecs) ? {crossfade: p.crossfade, crossfadeSecs: p.crossfadeSecs} : {crossfade: null, crossfadeSecs: null};
 return {available: p.available, fades: p.available || p.fades === true, lock, eqOn: p.eqOn, preset: p.preset, steps: st, custom, appleEq: APPLE_EQ.includes(p.appleEq) ? p.appleEq : null, normalization: p.normalization, ...fade, bands, loudness: {source: SOURCES.includes(l.source) ? l.source : 'idle', albumFallback: l.albumFallback === true}};
}

/* "31", "62", ... "1k", "16k": the band centres as they are printed under the sliders. */
export const bandLabel = hz => hz >= 1000 ? (hz / 1000) + 'k' : String(hz);
export const bandWords = hz => hz >= 1000 ? (hz / 1000) + ' kilohertz' : hz + ' hertz';
/* A gain in steps as text: "+3.5", "-12", "0". */
export function gainText(step) {
 const db = clamp(int(step), -EQ_MAX, EQ_MAX) / 2;
 return (db > 0 ? '+' : db < 0 ? '-' : '') + Math.abs(db);
}
export const gainWords = step => gainText(step) + ' decibels';

/* One sentence about where the loudness of the song playing now comes from; empty when there is nothing to say. */
export function loudnessLine(sound) {
 if (!sound || sound.normalization === 'off') return '';
 const {source, albumFallback} = sound.loudness;
 const fallback = sound.normalization === 'album' && albumFallback ? ' No album tag, using track value.' : '';
 switch (source) {
  case 'tags': return 'Using ReplayGain tags.' + fallback;
  case 'soundCheck': return 'Using Sound Check tag.' + fallback;
  case 'measured': return 'Measured by Banana.' + fallback;
  case 'measuring': return 'Measuring now; playing at normal level.';
  case 'unavailable': return 'Could not measure; playing at normal level.';
  default: return '';
 }
}

/* The band centres in hertz, for labels while the host has not sent its own. */
export const DEFAULT_BAND_HZ = [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];

/* The ten values a slider row shows: the host's curve, or flat. */
export const bandSteps = sound => sound ? sound.steps.slice() : SOUND_DEFAULTS.eqBands.slice();

/* The value a control shows for a settings key. */
export function soundValue(sound, k) {
 if (!sound) return k === 'eqBands' ? SOUND_DEFAULTS.eqBands.slice() : SOUND_DEFAULTS[k];
 switch (k) {
  case 'eq': return sound.eqOn;
  case 'eqPreset': return sound.preset;
  case 'eqBands': return bandSteps(sound);
  case 'appleEq': return sound.appleEq === 'on';
  case 'crossfade': return sound.crossfade === true;
  case 'crossfadeSec': return sound.crossfadeSecs ?? CROSSFADE_DEFAULT;
  default: return sound.normalization;
 }
}

/* Why a sound control cannot be used right now, as {reason, note}, or null when it can.
   `streaming` is the page's own view of the song playing (apple, soundCloud, addon or null); the host's lock counts too. */
export function soundLock(sound, streaming, live) {
 const reason = (sound && sound.lock) || streaming;
 // Apple Music songs can go through the equalizer too, unless the listener said no.
 if (reason === 'apple' && sound && sound.available && sound.appleEq) return sound.appleEq === 'off' ? {reason, note: SOUND_NOTES.appleOff} : null;
 if (reason) return {reason, note: SOUND_NOTES[reason]};
 if (!sound) return live ? {reason: 'older', note: null} : {reason: 'demo', note: SOUND_NOTES.demo};
 if (!sound.available) return {reason: 'demo', note: SOUND_NOTES.demo};
 return null;
}

/* The equalizer would change an Apple Music song, and the listener has not said yet whether it may. */
export const wantsAppleEq = sound => !!sound && sound.available && sound.appleEq === 'ask' && sound.eqOn && sound.steps.some(Boolean);

/* The message a control sends for a change, or null when the change is not one the host takes. */
export function soundMessage(k, v) {
 if (k === 'eq') return typeof v === 'boolean' ? {eqOn: v} : null;
 if (k === 'appleEq') return typeof v === 'boolean' ? {appleEq: v} : null;
 if (k === 'eqPreset') return PRESET_IDS.includes(v) ? (v === 'flat' ? {preset: v} : {preset: v, eqOn: true}) : null;
 if (k === 'normalization') return NORMALIZATION_IDS.includes(v) ? {normalization: v} : null;
 if (k === 'crossfade') return typeof v === 'boolean' ? {crossfade: v} : null;
 if (k === 'crossfadeSec') return secs(v) ? {crossfadeSecs: v} : null;
 if (k === 'eqBands') { const s = steps(v); return s ? {preset: 'custom', custom: s, eqOn: true} : null; }
 return null;
}
