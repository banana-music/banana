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
export const SOUND_KEYS = ['eq', 'eqPreset', 'eqBands', 'normalization', 'crossfade', 'crossfadeSec'];
/* Crossfade lasts 1 to 12 seconds and is off until the listener turns it on. */
export const CROSSFADE_MIN = 1, CROSSFADE_MAX = 12, CROSSFADE_DEFAULT = 6;
/* What the controls show when the host has not said anything: nothing is applied. */
export const SOUND_DEFAULTS = {eq: false, eqPreset: 'flat', eqBands: new Array(EQ_BANDS).fill(0), normalization: 'off', crossfade: false, crossfadeSec: CROSSFADE_DEFAULT};
const SOURCES = ['idle', 'tags', 'soundCheck', 'measured', 'measuring', 'unavailable'];
const LOCKS = ['apple', 'soundCloud', 'addon'];

/* Why the controls are locked. Each is one plain sentence, shown on every locked control. */
export const SOUND_NOTES = {
 apple: 'Apple Music plays through its own player, so the equalizer and loudness settings do not apply to it.',
 soundCloud: 'SoundCloud plays through its own player, so the equalizer and loudness settings do not apply to it.',
 addon: 'This song plays through its add-on, so the equalizer and loudness settings do not apply to it.',
 demo: 'The demo plays no sound, so there is nothing to change. Add a music folder to use the equalizer and loudness settings.'
};
/* The same three reasons for crossfade, which is about the change between two songs rather than the sound of one. */
export const CROSSFADE_NOTES = {
 apple: 'Apple Music plays through its own player, so Banana cannot fade its songs into each other.',
 soundCloud: 'SoundCloud plays through its own player, so Banana cannot fade its songs into each other.',
 addon: 'This song plays through its add-on, so Banana cannot fade it into the next one.',
 demo: 'The demo plays no sound, so there is nothing to change. Add a music folder to use crossfade.'
};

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
 return {available: p.available, lock, eqOn: p.eqOn, preset: p.preset, steps: st, custom, normalization: p.normalization, ...fade, bands, loudness: {source: SOURCES.includes(l.source) ? l.source : 'idle', albumFallback: l.albumFallback === true}};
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
 const fallback = sound.normalization === 'album' && albumFallback ? ' It has no album value, so its track value is used.' : '';
 switch (source) {
  case 'tags': return 'This song has ReplayGain tags.' + fallback;
  case 'soundCheck': return 'This song has an iTunes Sound Check tag.' + fallback;
  case 'measured': return 'This song has no loudness tags, so Banana measured it.' + fallback;
  case 'measuring': return 'This song has no loudness tags. Banana is measuring it and plays it at its own level until it is done.';
  case 'unavailable': return 'This song has no loudness tags and could not be measured, so it plays at its own level.';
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
  case 'crossfade': return sound.crossfade === true;
  case 'crossfadeSec': return sound.crossfadeSecs ?? CROSSFADE_DEFAULT;
  default: return sound.normalization;
 }
}

/* Why a sound control cannot be used right now, as {reason, note}, or null when it can.
   `streaming` is the page's own view of the song playing (apple, soundCloud, addon or null); the host's lock counts too. */
export function soundLock(sound, streaming, live) {
 const reason = (sound && sound.lock) || streaming;
 if (reason) return {reason, note: SOUND_NOTES[reason]};
 if (!sound) return live ? {reason: 'older', note: null} : {reason: 'demo', note: SOUND_NOTES.demo};
 if (!sound.available) return {reason: 'demo', note: SOUND_NOTES.demo};
 return null;
}

/* The message a control sends for a change, or null when the change is not one the host takes. */
export function soundMessage(k, v) {
 if (k === 'eq') return typeof v === 'boolean' ? {eqOn: v} : null;
 if (k === 'eqPreset') return PRESET_IDS.includes(v) ? (v === 'flat' ? {preset: v} : {preset: v, eqOn: true}) : null;
 if (k === 'normalization') return NORMALIZATION_IDS.includes(v) ? {normalization: v} : null;
 if (k === 'crossfade') return typeof v === 'boolean' ? {crossfade: v} : null;
 if (k === 'crossfadeSec') return secs(v) ? {crossfadeSecs: v} : null;
 if (k === 'eqBands') { const s = steps(v); return s ? {preset: 'custom', custom: s, eqOn: true} : null; }
 return null;
}
