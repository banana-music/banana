import {appleCardHtml, appleConnected, appleLocks, appleOn} from '../apple.js';
import {applySettings} from '../appearance.js';
import {hasOp, live, send} from '../host.js';
import {MIDDLE_DOT, SERVICES, SERVICE_NAMES} from '../logic/playlists.js';
import {ALWAYS_ON_NOTE, BIT_DEPTHS, ENGINE_LOCKS, LATER_NOTE, RESAMPLERS, SAMPLE_RATES, scanLines} from '../logic/settingsModel.js';
import {CROSSFADE_MAX, CROSSFADE_MIN, CROSSFADE_NOTES, DEFAULT_BAND_HZ, EQ_MAX, EQ_PRESETS, NORMALIZATION, SOUND_KEYS, bandLabel, bandSteps, bandWords, gainText, gainWords, loudnessLine, soundLock, soundMessage, soundValue} from '../logic/sound.js';
import {clamp, plural} from '../logic/util.js';
import {P, providerActionsAvailable, servicePlaylistCount} from '../providers.js';
import {soundCloudAccountRow, soundCloudAccountSupported} from '../soundcloud.js';
import {ZOOM, cleanZoom} from '../shellZoom.js';
import {isMacPlatform, keysHtml, shortcutGroups} from '../shortcuts.js';
import {H, HOST_KEYS, Lib, PLAY_FROM, curSong, flushSave, save, store} from '../state.js';
import {sources} from '../logic/searchSources.js';
import {$, $$, esc} from '../ui/dom.js';
import {icon} from '../ui/icons.js';
import {closeMenu} from '../ui/menu.js';

/* ---------- Settings ---------- */
export const SECTIONS = [
 ['accounts', 'Accounts'], ['playback', 'Playback'], ['audio', 'Audio quality'], ['library', 'Library'], ['appearance', 'Appearance'], ['shortcuts', 'Shortcuts'], ['system', 'System']
];
export let settingsTab = 'playback';
let openedOnce = false;
// A host that owns settings makes keepInTray and mediaKeys live and keeps the other three off for now.
// An older host takes none of them, so each shows what the app really does and cannot be changed.
export const LOCKED = {keepInTray: true, mediaKeys: true, openAtStartup: false, discord: false, autoUpdate: false};
export const LOCK_NOTE = 'Not adjustable in the demo yet.';
export const UNAVAILABLE_NOTE = 'Not available on this PC.';
const own = (o, k) => Object.prototype.hasOwnProperty.call(o, k);
// Banana does not do this yet, so it shows what it really does and cannot be changed.
export const FIXED = {syncPlaylists: {value: null, note: LATER_NOTE}};
// The artwork choice is the host's. A host that does not send it (an older one) or no host at all (the demo) keeps the cover
// inside the file first, and the control says so instead of pretending to change it.
const artworkLock = () => H.settings && typeof H.settings.preferEmbedded === 'boolean' ? null : {value: true, note: ALWAYS_ON_NOTE};
/* The equalizer and loudness normalization belong to the host, which plays the audio and saves the choices. They are locked
   while a song from Apple Music or SoundCloud is current, because that audio never passes through Banana, and in the demo,
   which plays no sound. Each lock says why; a locked control still shows the saved choice, and nothing is sent while it is locked. */
const soundOf = () => (H.settings && H.settings.sound) || null;
const streamingNow = () => { const s = curSong(); return s && s.apple ? 'apple' : s && s.sc ? 'soundCloud' : null; };
export function soundLockOf(k) {
 const lock = soundLock(soundOf(), streamingNow(), live);
 // A host that plays sound but does not send the crossfade choice cannot fade, so those two rows stay locked off.
 const sound = soundOf();
 if (!lock && (k === 'crossfade' || k === 'crossfadeSec') && sound && sound.crossfade === null) return {value: soundValue(sound, k), note: k === 'crossfade' ? LATER_NOTE : ''};
 if (!lock) return null;
 // The preset and the bands sit under the equalizer switch, which already says why.
 const note = lock.reason === 'older' ? LATER_NOTE : lock.note;
 if (k === 'crossfade' || k === 'crossfadeSec') return crossfadeLock(k, lock);
 return {value: soundValue(soundOf(), k), note: k === 'eq' || k === 'normalization' ? note : ''};
}
/* Crossfade says its own reason. The length row is not locked while the switch is off; it is just not needed yet. */
function crossfadeLock(k, lock) {
 const note = lock.reason === 'older' ? LATER_NOTE : CROSSFADE_NOTES[lock.reason] || '';
 return {value: soundValue(soundOf(), k), note: k === 'crossfade' ? note : ''};
}
/* Exclusive mode, rate, bit depth and resampler: the host's, for local files. They can be changed only when the host sends
   them (an older host keeps them locked as "coming later"), not while an Apple Music or SoundCloud song is current (that audio
   never passes through Banana), and bit depth only in exclusive mode, because in shared mode the Windows mixer decides it. */
export const QUALITY_KEYS = ['exclusive', 'sampleRate', 'bitDepth', 'resampler'];
export const SOUNDCLOUD_LOCK_NOTE = 'Not used for SoundCloud.';
export const SHARED_DEPTH_NOTE = 'Used in exclusive mode. In shared mode the Windows mixer works in 32-bit float and does not say what it sends to the device.';
const qualityOf = () => (H.settings?.audioOutput?.quality && hasOp('setSetting')) ? H.settings.audioOutput.quality : null;
function qualityLock(k, q) {
 const apple = appleLocks(k);
 if (apple) return {value: q[k], note: apple};
 if (streamingNow() === 'soundCloud') return {value: q[k], note: SOUNDCLOUD_LOCK_NOTE};
 if (k === 'bitDepth' && !q.exclusive) return {value: q[k], note: SHARED_DEPTH_NOTE};
 return null;
}
export const lockOf = k => {
 if (SOUND_KEYS.includes(k)) return soundLockOf(k);
 if (QUALITY_KEYS.includes(k) && qualityOf()) return qualityLock(k, qualityOf());
 // While an Apple Music song is current, the local-only settings are locked for it and say why.
 if (k === 'outputDevice' && H.settings?.audioOutput && hasOp('setSetting')) return null;
 const apple = appleLocks(k);
 if (apple) return {value: own(ENGINE_LOCKS, k) ? ENGINE_LOCKS[k].value : store.settings[k], note: apple};
 if (k === 'sampleRate' && H.settings?.audioOutput) return {value: 'source', note: 'Manual rate selection is coming in a later update.'};
 if (k === 'preferEmbedded') return artworkLock();
 if (k === 'watchFolders') return typeof H.settings?.watchFolders === 'boolean' ? null : {value: false, note: UNAVAILABLE_NOTE};
 if (k === 'discord') {
  if (Array.isArray(H.settings?.locked) && H.settings.locked.includes('discord')) return {value: false, note: 'Not available in this build.'};
  return typeof H.settings?.discord === 'boolean' ? null : {value: false, note: UNAVAILABLE_NOTE};
 }
 if (own(FIXED, k)) return FIXED[k];
 if (own(ENGINE_LOCKS, k)) return ENGINE_LOCKS[k];
 if (k === 'resume' && live && (H.settings?.mode !== 'local' || typeof H.settings.resume !== 'boolean')) return {value: false, note: LATER_NOTE};
 if (!own(LOCKED, k)) return null;
 if (H.settings) {
  if (!HOST_KEYS.includes(k)) return {value: false, note: LATER_NOTE};
  // The host lists a key it cannot change on this PC; an older host does not send the startup state at all.
  const cannot = (Array.isArray(H.settings.locked) && H.settings.locked.includes(k)) || (k === 'openAtStartup' && typeof H.settings.openAtStartup !== 'boolean');
  return cannot ? {value: false, note: UNAVAILABLE_NOTE} : null;
 }
 return {value: LOCKED[k], note: LOCK_NOTE};
};
export const isLocked = k => lockOf(k) !== null;
export const hostOwned = k => !!H.settings && HOST_KEYS.includes(k);
// What a control shows: the fixed truth when locked, the host's value for host-owned keys, else the saved one.
export const valueOf = k => { const lock = lockOf(k); return lock ? lock.value : k === 'outputDevice' ? H.settings.audioOutput.selected : QUALITY_KEYS.includes(k) && qualityOf() ? qualityOf()[k] : SOUND_KEYS.includes(k) ? soundValue(soundOf(), k) : hostOwned(k) ? H.settings[k] : store.settings[k]; };
const describe = (k, desc) => { const lock = lockOf(k); return lock ? [desc, lock.note].filter(Boolean).join(' ') : desc; };
const lockAttrs = (k, d, disabled) => (d ? ' aria-describedby="dsc-' + k + '"' : '') + (disabled || isLocked(k) ? ' disabled' : '') + (isLocked(k) ? ' data-locked="true"' : '');
export const sw = (k, label, desc, disabled) => {
 const d = describe(k, desc);
 return row(k, label, d, '<button class="switch" role="switch" data-set="' + k + '" aria-checked="' + !!valueOf(k) + '" aria-labelledby="lbl-' + k + '"' + lockAttrs(k, d, disabled) + '></button>');
};
export const seg = (k, label, desc, opts, disabled) => {
 const d = describe(k, desc), cur = valueOf(k), off = disabled || isLocked(k);
 return row(k, label, d, '<div class="seg" role="radiogroup" aria-labelledby="lbl-' + k + '"' + (d ? ' aria-describedby="dsc-' + k + '"' : '') + '>' + opts.map(([v, t]) => '<button role="radio" data-set="' + k + '" data-val="' + v + '" aria-checked="' + (String(cur) === v) + '" tabindex="' + (String(cur) === v ? 0 : -1) + '"' + (off ? ' disabled' : '') + (isLocked(k) ? ' data-locked="true"' : '') + '>' + t + '</button>').join('') + '</div>');
};
export const pick = (k, label, desc, opts, disabled) => {
 const d = describe(k, desc), cur = String(valueOf(k)), off = disabled || isLocked(k);
 return row(k, label, d, '<span class="select"><select data-set="' + k + '" aria-labelledby="lbl-' + k + '"' + (d ? ' aria-describedby="dsc-' + k + '"' : '') + (off ? ' disabled' : '') + (isLocked(k) ? ' data-locked="true"' : '') + '>' + opts.map(([v, t]) => '<option value="' + esc(v) + '"' + (cur === v ? ' selected' : '') + '>' + esc(t) + '</option>').join('') + '</select>' + icon('down', 2) + '</span>', off ? 'off' : '');
};
export const row = (k, label, desc, control, cls = '') => '<div class="srow ' + cls + '"><div class="l"><div class="lt" id="lbl-' + k + '">' + label + '</div>' + (desc ? '<div class="ld" id="dsc-' + k + '">' + desc + '</div>' : '') + '</div>' + control + '</div>';
export const group = (title, rows) => '<section class="sgroup" aria-label="' + title + '"><h3>' + title + '</h3><div class="scard">' + rows.join('') + '</div></section>';
export const keys = ks => keysHtml([ks]);
const accountRow = (id, line, act, label, disabled = false, title = 'Service actions are coming in a later update') => '<div class="srow acctrow"><div class="l"><div class="lt">' + esc(SERVICE_NAMES[id]) + '</div><div class="ld">' + esc(line) + '</div></div><button class="btn ghost acctbtn" data-act="' + act + '" data-service="' + id + '"' + (disabled ? ' disabled' + (title ? ' title="' + esc(title) + '"' : '') : '') + '>' + label + '</button></div>';
function accountRowsHtml() {
 if (P.active) {
  return SERVICES.map(id => {
   const a = P.accounts[id] || {status: 'disconnected', account: ''};
   const canAct = providerActionsAvailable() || (id === 'apple' && appleOn());
   const off = !canAct;
   if (a.status === 'connected') return accountRow(id, 'Connected as ' + (a.account || 'your account') + ' ' + MIDDLE_DOT + ' ' + plural(servicePlaylistCount(id), 'playlist', 'playlists'), 'accountDisconnect', 'Disconnect', off);
   if (a.status === 'syncFailed') return accountRow(id, 'Couldn\'t sync. Sign in again to bring your playlists back.', 'accountSignIn', 'Sign in again', off);
   return accountRow(id, off ? 'Not connected. Connecting this service is coming in a later update.' : 'Not connected', 'accountConnect', 'Connect', off);
  }).join('');
 }
 const rows = [];
 const providerHost = hasOp('providerAction');
 if (appleOn()) {
  if (appleConnected()) {
   const count = servicePlaylistCount('apple');
   rows.push(accountRow('apple', 'Connected' + (count ? ' ' + MIDDLE_DOT + ' ' + plural(count, 'playlist', 'playlists') : ''), 'accountDisconnect', 'Disconnect'));
  } else {
   rows.push(accountRow('apple', 'Not connected', 'accountConnect', 'Connect'));
  }
 }
 rows.push(accountRow('spotify', providerHost ? 'Not connected' : 'Not connected. Connecting this service is coming in a later update.', 'accountConnect', 'Connect', !providerHost));
 if (soundCloudAccountSupported()) {
  const sc = soundCloudAccountRow();
  rows.push(accountRow('soundcloud', sc.line, sc.act, sc.label, sc.disabled, sc.title));
 } else {
  rows.push(accountRow('soundcloud', providerHost ? 'Not connected' : 'Not connected. Connecting this service is coming in a later update.', 'accountConnect', 'Connect', !providerHost));
 }
 return rows.join('');
}
function crossfadeLengthRow() {
 const locked = isLocked('crossfadeSec'), idle = !locked && !valueOf('crossfade'), v = valueOf('crossfadeSec');
 const attrs = (locked || idle ? ' disabled' : '') + (locked ? ' data-locked="true"' : '');
 return row('crossfadeSec', 'Crossfade length', '', '<div class="rng"><input type="range" min="' + CROSSFADE_MIN + '" max="' + CROSSFADE_MAX + '" step="1" data-set="crossfadeSec" value="' + v + '" aria-labelledby="lbl-crossfadeSec"' + attrs + '><output id="xfOut">' + v + ' s</output></div>', locked || idle ? 'off' : '');
}
export const PLAY_FROM_NOTE = 'When a song is on more than one service, Banana plays it from this one. If the song isn\'t on it, Banana goes down this list.';
/* One choice of service for songs that search finds on more than one: a radio list with each service's logo and a check on
   the chosen one. It is the page's own setting, saved with the others, and search follows it at once. */
function playFromHtml() {
 // Apple Music is listed only while Banana has it, as everywhere else. Without it the check sits on the service songs
 // really play from: the next one down the list.
 const shown = PLAY_FROM.filter(id => id !== 'apple' || appleOn());
 const saved = PLAY_FROM.includes(store.settings.playFrom) ? store.settings.playFrom : PLAY_FROM[0];
 const cur = [saved, ...PLAY_FROM].find(id => shown.includes(id));
 const rows = shown.map(id => {
  const s = sources.find(x => x.id === id), on = id === cur;
  return '<button role="radio" class="pfrow" data-set="playFrom" data-val="' + id + '" aria-checked="' + on + '" tabindex="' + (on ? 0 : -1) + '" aria-labelledby="pf-' + id + '"><svg class="pflogo" viewBox="0 0 24 24" width="16" height="16" fill="currentColor" aria-hidden="true"><path d="' + s.logo + '"/></svg><span id="pf-' + id + '">' + esc(s.name) + '</span>' + icon('check', 2.2).replace('<svg', '<svg class="tick"') + '</button>';
 }).join('');
 return '<section class="sgroup" aria-labelledby="lbl-playFrom"><div class="scard playfrom"><div class="pfhead"><div class="lt" id="lbl-playFrom">Play songs from</div><div class="ld" id="dsc-playFrom">' + esc(PLAY_FROM_NOTE) + '</div></div><div role="radiogroup" class="pflist" aria-labelledby="lbl-playFrom" aria-describedby="dsc-playFrom">' + rows + '</div></div></section>';
}
function appVersionLabel() {
 const version = document.documentElement.getAttribute?.('data-app-version');
 return version ? 'Banana ' + version : 'Browser preview';
}

const NORMALIZATION_NOTE = 'Evens out loudness between songs with the ReplayGain or Sound Check tags in your files, and by measuring files that have none. Track puts every song at the same level. Album keeps the differences inside an album.';
function normalizationRow() {
 // Where the loudness of the song playing comes from is only said while the setting can apply.
 const line = isLocked('normalization') ? '' : loudnessLine(soundOf());
 return seg('normalization', 'Volume normalization', esc(NORMALIZATION_NOTE + (line ? ' ' + line : '')), NORMALIZATION);
}
// Ten sliders, one per band, each from -12 to +12 decibels in half-decibel steps. A slider that moves switches to Custom.
function eqBandsRow() {
 const sound = soundOf(), off = isLocked('eqBands'), values = valueOf('eqBands'), hz = sound ? sound.bands : DEFAULT_BAND_HZ;
 const d = describe('eqBands', 'Drag a band up or down. Moving a band switches the preset to Custom.');
 const cols = hz.map((f, i) => '<div class="eqband"><output id="eqo-' + i + '" for="eqb-' + i + '">' + gainText(values[i]) + '</output><input type="range" class="eqrange" id="eqb-' + i + '" min="-' + EQ_MAX + '" max="' + EQ_MAX + '" step="1" value="' + values[i] + '" data-set="eqBands" data-band="' + i + '" aria-label="' + bandWords(f) + '" aria-valuetext="' + gainWords(values[i]) + '"' + (off ? ' disabled data-locked="true"' : '') + '><label class="hz" for="eqb-' + i + '">' + bandLabel(f) + '</label></div>').join('');
 return '<div class="srow eqrow' + (off ? ' off' : '') + '"><div class="l"><div class="lt" id="lbl-eqBands">Bands</div><div class="ld" id="dsc-eqBands">' + d + '</div></div><div class="eqgrid" role="group" aria-labelledby="lbl-eqBands" aria-describedby="dsc-eqBands">' + cols + '</div></div>';
}
export function sectionHtml(id) {
 const st = store.settings;
 switch (id) {
  case 'accounts': return group('Music services', [accountRowsHtml()]) + playFromHtml() + group('Playlists', [
   seg('syncPlaylists', 'Sync playlists', '', [['launch', 'On launch'], ['hourly', 'Every hour'], ['manual', 'Only when I ask']])
  ]);
  case 'playback': return group('Between songs', [
   sw('gapless', 'Gapless playback', 'No silence between tracks, for live albums and DJ mixes.'),
   sw('autoplay', 'Autoplay', 'When the last song in the queue starts, adds similar songs to Up next. SoundCloud links have no autoplay source.'),
   sw('crossfade', 'Crossfade', 'Fades the end of one song into the next, for songs from your folders. Off by default.'),
   crossfadeLengthRow()
  ]) + group('Volume', [
   normalizationRow(),
   sw('resume', 'Resume where you left off', 'Reopen Banana with the local song you were playing, paused at the same second, and your local Up next. ' + (appleOn() ? 'Apple Music and SoundCloud songs are' : 'SoundCloud songs are') + ' not saved, so they do not come back.')
  ]);
  case 'audio': return group('Output', [
   pick('outputDevice', 'Output device', H.settings?.audioOutput ? 'For local files. Switches devices while you listen. If paused, it switches when you resume.' : '', outputDevices()),
   sw('exclusive', 'Exclusive mode', qualityOf() ? EXCLUSIVE_NOTE : ''),
   audioPathRow()
  ]) + group('Format', [
   seg('sampleRate', 'Sample rate', qualityOf() ? 'Match source opens the device at each file\'s own rate when the device takes it, and otherwise at the device\'s rate. A fixed rate makes Banana resample every file that differs.' : 'Local playback matches the source rate when the device can open a stream at that rate.', [['source', 'Match source'], ['44100', '44.1 kHz'], ['48000', '48 kHz'], ['96000', '96 kHz'], ['192000', '192 kHz']]),
   seg('bitDepth', 'Bit depth', qualityOf() ? 'Match source uses the file\'s own depth, or a wider one, which loses nothing. If the device does not take a choice, Banana uses the closest one it does and says so above.' : '', [['source', 'Match source'], ['16', '16-bit'], ['24', '24-bit'], ['32f', '32-bit float']]),
   seg('resampler', 'Resampler quality', 'Used only when the file and the device rates differ.' + (qualityOf() ? ' Best uses more processor time. A change applies at once.' : ''), [['fast', 'Fast'], ['balanced', 'Balanced'], ['best', 'Best']])
  ]) + group('Sound', [
   sw('eq', 'Equalizer', 'Ten bands from 31 Hz to 16 kHz, for the music in your library.'),
   pick('eqPreset', 'Preset', '', EQ_PRESETS),
   eqBandsRow()
  ]);
  case 'library': {
   const hs = H.settings, scanning = !!(hs && hs.scan && hs.scan.state === 'scanning');
   const demo = hs ? hs.mode === 'demo' : !(Lib.data && Lib.data.demo === false);
   const canRemove = !!hs && hasOp('removeFolder');
   const folders = hs ? hs.folders.map(path => ({path})) : st.folders;
   const formats = 'Banana plays FLAC, ALAC, WAV, AIFF, MP3, AAC and Ogg Vorbis.';
   const addBtn = hs && hasOp('addFolder') ? '<button class="btn ghost" data-act="addFolder"' + (scanning ? ' disabled' : '') + '>Add folder</button>' : '<button class="btn ghost" disabled title="Folder picking arrives with local file support">Add folder</button>';
   const rescanBtn = hs && hasOp('rescan') ? '<button class="btn ghost" data-act="rescan"' + (scanning ? ' disabled' : '') + '>Rescan now</button>' : '<button class="btn ghost" disabled title="Scanning arrives with local file support">Rescan now</button>';
   return '<section class="sgroup" aria-label="Music folders"><h3>Music folders</h3><div class="scard">' + folders.map((f, i) => '<div class="srow folder"><div class="l"><div class="lt ellipsis">' + esc(f.path) + '</div>' + (f.songs != null ? '<div class="ld">' + plural(+f.songs, 'song', 'songs') + '</div>' : '') + '</div>' + (canRemove ? '<button class="btn ghost" data-act="removeFolder" data-index="' + i + '" aria-label="' + esc('Remove ' + f.path) + '"' + (scanning ? ' disabled' : '') + '>Remove</button>' : i === 0 ? '<span class="val">Main</span>' : '') + '</div>').join('') +
    row('addFolder', 'Add a folder', esc((demo ? 'Add a folder to play your own music. ' : '') + formats), addBtn) + '</div></section>' +
    group('Scanning', [
     sw('watchFolders', 'Watch folders for changes', 'Adds, updates and removes songs when files in your music folders change.'),
     sw('preferEmbedded', 'Prefer embedded artwork', 'Uses the cover inside the file before cover.jpg. Changing it reads your folders again.'),
     row('rescan', 'Rescan library', hs ? scanLines(hs.scan).map(esc).join('<br>') : st.lastScan ? 'Last scan ' + esc(st.lastScan) : 'Not scanned yet', rescanBtn)
    ]) + appleCardHtml();
  }
  case 'appearance': {
   const z = cleanZoom(valueOf('zoom'));
   const zoom = row('zoom', 'Zoom', 'Preview app size while this panel stays in place.', '<div class="rng zoomctl"><button class="stepbtn" data-act="zoomOut" aria-label="Zoom out"' + (z <= ZOOM.min ? ' disabled' : '') + '>-</button><input type="range" id="zoomRange" min="' + ZOOM.min + '" max="' + ZOOM.max + '" step="' + ZOOM.step + '" data-set="zoom" value="' + z + '" aria-labelledby="lbl-zoom"><output id="zoomOut" for="zoomRange">' + z + '%</output><button class="stepbtn" data-act="zoomIn" aria-label="Zoom in"' + (z >= ZOOM.max ? ' disabled' : '') + '>+</button></div>');
   return group('Look', [
    seg('theme', 'Theme', '', [['dark', 'Dark'], ['light', 'Light'], ['system', 'Match system']]),
    seg('accent', 'Accent color', 'From album art tints buttons with the colors of what is playing.', [['banana', 'Banana yellow'], ['art', 'From album art']]),
    zoom
   ]) + group('Layout and motion', [
   sw('showNowPlaying', 'Show Now playing panel', 'The right panel with the cover and Up next.'),
   sw('reduceMotion', 'Reduce animations', 'Turns off hover lifts, fades and the playing bars animation. Banana also follows your system setting.')
  ]);
  }
  case 'shortcuts': {
   const groups = shortcutGroups(isMacPlatform()).map(g => group(g.title, g.items.map(it => row('sc-' + it.id, it.label, it.desc, keysHtml(it.keys)))));
   return group('Shortcut sheet', [
    row('scSheet', 'Keyboard shortcut sheet', 'Open the full list without leaving what you are doing. Press ? or use this button.', '<button class="btn ghost" data-act="shortcutHelp" aria-keyshortcuts="?">Open shortcut sheet</button>')
   ]) + groups.join('') + group('System', [sw('mediaKeys', 'Use keyboard media keys', 'Play, pause and skip from your keyboard even when Banana is in the background.')]);
  }
  case 'system': return group('Window', [
   sw('openAtStartup', 'Open Banana when Windows starts', 'Starts Banana by itself when you sign in to Windows.'),
   sw('keepInTray', 'Keep playing in the tray when closed', 'Closing the window leaves the music on.'),
   sw('discord', 'Show what I am playing on Discord', 'Shares the current song over Discord\'s local app connection when Discord is running.')
  ]) + group('About', [
   sw('autoUpdate', 'Check for updates automatically', ''),
   row('version', 'Version', '', '<span class="val">' + esc(appVersionLabel()) + '</span>'),
   H.settings && hasOp('clearArtCache') ? row('cache', 'Cache', 'Artwork from your music files. It is read again on the next scan.', '<button class="btn ghost" data-act="clearArtCache"' + (H.settings.scan && H.settings.scan.state === 'scanning' ? ' disabled' : '') + '>Clear cache</button>') : row('cache', 'Cache', 'Artwork and waveforms', '<button class="btn ghost" disabled title="Nothing is cached yet">Clear cache</button>')
  ]);
 }
 return '';
}
export function outputDevices() {
 const audio = H.settings?.audioOutput;
 const list = [[audio ? '' : 'default', 'System default']];
 for (const d of audio?.devices || []) {
  list.push([d.id, d.name + (d.systemDefault ? ' (system default)' : '')]);
 }
 if (audio?.selected && !list.some(([id]) => id === audio.selected)) {
  list.push([audio.selected, 'Saved device unavailable']);
 }
 return list;
}
export const EXCLUSIVE_NOTE = 'For local files. While a song plays, Banana takes the output device for itself, so Windows neither mixes nor converts the sound. Other apps on that device go silent until you pause or the music stops, and the Windows volume does not apply, only Banana\'s. If Windows refuses, Banana plays in shared mode and says why below.';
/* Why Windows did not give exclusive mode, as the path line says it. */
export const REFUSAL_TEXT = {
 notAllowed: 'Windows does not let apps take this device. Turn on "Allow applications to take exclusive control" in the device\'s Sound properties to use it',
 inUse: 'another app is using the device in exclusive mode',
 noFormat: 'the device took none of the formats Banana offered',
 failed: 'the device did not open in exclusive mode',
 unsupported: 'this system has no exclusive mode'
};
const kHz = r => r / 1000 + ' kHz';
/* Why the samples the device receives are not the file's own, from what the host reports: the stream, the volume and the sound
   choices. Empty when nothing changes them. Only asked about an exclusive stream: in shared mode the Windows mixer decides. */
export function notBitPerfect(p, settings) {
 const why = [];
 if (p.sourceRate !== p.streamRate) why.push('the file is resampled');
 // A mono file is copied to every channel; a wider file keeps only the first channels of the stream.
 if (p.sourceChannels && p.streamChannels && p.sourceChannels !== p.streamChannels) why.push('the file has ' + p.sourceChannels + (p.sourceChannels === 1 ? ' channel' : ' channels') + ' and the stream ' + p.streamChannels);
 if (!p.sourceBits) why.push('the file has no fixed bit depth');
 else if (p.streamFloat ? p.sourceBits > 24 : !p.streamBits || p.streamBits < p.sourceBits) why.push('the stream has fewer bits than the file');
 if (settings.muted || settings.volume < 100) why.push('the volume is below 100%');
 const s = settings.sound;
 if (s && s.eqOn && s.steps.some(x => x !== 0)) why.push('the equalizer is on');
 if (s && s.normalization !== 'off') why.push('volume normalization is on');
 // A crossfade changes the samples of both songs while they overlap, so the claim cannot hold with it on.
 if (s && s.crossfade === true) why.push('crossfade is on');
 return why;
}
const joinWords = list => list.length < 2 ? list.join('') : list.slice(0, -1).join(', ') + ' and ' + list[list.length - 1];
function audioPathRow() {
 const audio = H.settings?.audioOutput;
 if (!audio) return '';
 const p = audio.path;
 if (!p) return row('outputPath', 'Local playback format', 'Play a local file to see its source and output formats.', '');
 const exclusive = p.mode === 'exclusive';
 const parts = ['Source ' + kHz(p.sourceRate) + (p.sourceBits ? ' ' + p.sourceBits + '-bit' : '') + ', output stream ' + kHz(p.streamRate) +
  (exclusive ? (p.streamFloat ? ' 32-bit float' : p.streamBits ? ' ' + p.streamBits + '-bit' : '') : '') + '.'];
 parts.push(p.sourceRate === p.streamRate ? 'No resampling by Banana.' : 'Resampled by Banana.');
 if (exclusive) {
  parts.push('Exclusive mode: the device receives this stream directly.');
  const why = notBitPerfect(p, H.settings);
  parts.push(why.length ? 'Not bit-perfect because ' + joinWords(why) + '.' : 'Bit-perfect: Banana sends the file\'s own samples to the device unchanged.');
 } else {
  parts.push('Shared mode: Windows mixes this stream with other apps and does not report the bit depth it sends to the device. The system mixer may still convert the stream.');
  if (p.exclusiveRefused) parts.push('Exclusive mode is on, but ' + REFUSAL_TEXT[p.exclusiveRefused] + ', so Banana is playing in shared mode.');
 }
 if (audio.switchFailed) parts.push('Could not switch output. Playback is still on the previous device.');
 else if (p.usedSystemFallback === true) parts.push('Using the system default because the selected device is unavailable.');
 return row('outputPath', 'Local playback format', esc(parts.join(' ')), '');
}
export function renderSettings(focusTab) {
 const d = $('#settings');
 const title = SECTIONS.find(s => s[0] === settingsTab)[1];
 const scroll = d.querySelector('.sbody') ? d.querySelector('.sbody').scrollTop : 0;
 d.innerHTML = '<div class="setwin"><div class="snav"><h2 id="setTitle">Settings</h2><div role="tablist" aria-orientation="vertical" aria-labelledby="setTitle">' + SECTIONS.map(([id, t]) => '<button role="tab" id="tab-' + id + '" data-act="setTab" data-tab="' + id + '" aria-selected="' + (id === settingsTab) + '" aria-controls="setPanel" tabindex="' + (id === settingsTab ? 0 : -1) + '">' + t + '</button>').join('') + '</div><div class="foot">Settings are auto-saved.</div></div>' +
  '<div class="spane"><div class="shead"><h2>' + title + '</h2><button class="circle" data-act="closeSettings" aria-label="Close settings">' + icon('x', 2) + '</button></div><div class="sbody" id="setPanel" role="tabpanel" tabindex="0" aria-labelledby="tab-' + settingsTab + '">' + sectionHtml(settingsTab) + '</div></div></div>';
 if (!focusTab) d.querySelector('.sbody').scrollTop = scroll;
 $$('#settings input[type=range]:not(.eqrange)').forEach(r => r.style.setProperty('--p', ((r.value - r.min) / (r.max - r.min) * 100) + '%'));
 if (focusTab) $('#tab-' + settingsTab).focus();
}
export let settingsOpener = null;
export const isSettingsShortcut = e => !!(e && (e.ctrlKey || e.metaKey) && e.key === ',');
export function openSettings() { const d = $('#settings'); if (d.open) return; if (!openedOnce) { openedOnce = true; settingsTab = 'accounts'; } settingsOpener = document.activeElement; if (settingsTab === 'audio' && hasOp('requestSettings')) send('requestSettings'); closeMenu(); renderSettings(true); d.showModal(); $('#tab-' + settingsTab).focus(); }
export function closeSettings() { const d = $('#settings'); if (d.open) d.close(); }
/* Re-renders the open dialog and puts focus back on the same control. */
export function refreshSettings() {
 const a = document.activeElement, inside = a && a.closest && a.closest('#settings .sbody');
 const panelFocused = inside && a === inside;
 const tabFocused = !!a && a === $('#tab-' + settingsTab);
 const sel = !inside ? null : a.dataset.set ? '[data-set="' + CSS.escape(a.dataset.set) + '"]' + (a.dataset.val ? '[data-val="' + CSS.escape(a.dataset.val) + '"]' : '') + (a.dataset.band ? '[data-band="' + CSS.escape(a.dataset.band) + '"]' : '') : a.dataset.act ? '[data-act="' + CSS.escape(a.dataset.act) + '"]' + (a.dataset.index ? '[data-index="' + CSS.escape(a.dataset.index) + '"]' : '') : null;
 renderSettings();
 const target = tabFocused ? $('#tab-' + settingsTab) : panelFocused ? $('#setPanel') : sel ? $('#settings .sbody ' + sel) : null;
 if (target && !target.disabled) target.focus({preventScroll: true});
}
// Page settings apply at once and stay in this window; the host's own settings go through setSetting only.
export function setSetting(k, v) {
 if (SOUND_KEYS.includes(k)) { soundSetting(k, v); return store.settings; }
 // The output choices go to the host, which answers with its settings; the page keeps no copy of them.
 if (QUALITY_KEYS.includes(k) && qualityOf()) {
  const ok = k === 'exclusive' ? typeof v === 'boolean' : (k === 'sampleRate' ? SAMPLE_RATES : k === 'bitDepth' ? BIT_DEPTHS : RESAMPLERS).includes(v);
  if (ok && !isLocked(k)) send('setSetting', {key: k, value: v});
  return store.settings;
 }
 if (isLocked(k) || hostOwned(k)) return store.settings;
 if (k === 'outputDevice') {
  if (outputDevices().some(([id]) => id === v)) send('setSetting', {key: k, value: v});
  return store.settings;
 }
 if (k === 'zoom') v = cleanZoom(v);
 if (k === 'playFrom' && !PLAY_FROM.includes(v)) return store.settings;
 store.settings[k] = v;
 if (k === 'resume' && !v) store.resume = null;
 save(); flushSave();
 const st = store.settings;
 applySettings();
 return st;
}
/* The sound controls send a message and wait for the host's answer, which redraws the window. Nothing is sent while the
   control is locked, and the page keeps no copy of the choice. */
export function soundSetting(k, v) {
 if (isLocked(k) || !hasOp('setSound')) return false;
 const m = soundMessage(k, v);
 if (!m) return false;
 send('setSound', m);
 return true;
}
function soundControl(b) {
 const k = b.dataset.set;
 if (k === 'eq') soundSetting('eq', !valueOf('eq'));
 else if (k === 'crossfade') soundSetting('crossfade', !valueOf('crossfade'));
 else if (b.dataset.val !== undefined) soundSetting(k, b.dataset.val);
}
/* A band slider sends the whole curve, at most once every BAND_GAP_MS while it moves and once more when it stops, so the
   host hears every stopping point. The window is not redrawn under the pointer while a slider is held. */
export const BAND_GAP_MS = 40;
let bandDraft = null, bandTimer = 0, bandQueued = false, bandHeld = false, bandStale = false;
export const eqDragging = () => bandHeld;
/* The host sent its settings while a band was held. The window is redrawn from them once the band is let go. */
export function holdRefresh() { bandStale = true; }
function sendBands() {
 bandTimer = 0;
 if (!bandQueued || !bandDraft) return;
 bandQueued = false;
 soundSetting('eqBands', bandDraft);
 bandTimer = setTimeout(sendBands, BAND_GAP_MS);
}
export function bandInput(t) {
 const i = +t.dataset.band;
 if (t.disabled || isLocked('eqBands') || !Number.isInteger(i) || i < 0 || i >= bandSteps(soundOf()).length) return;
 if (!bandHeld || !bandDraft) bandDraft = bandSteps(soundOf());
 bandHeld = true;
 bandDraft[i] = clamp(Math.round(+t.value), -EQ_MAX, EQ_MAX);
 const out = $('#eqo-' + i);
 if (out) out.textContent = gainText(bandDraft[i]);
 t.setAttribute('aria-valuetext', gainWords(bandDraft[i]));
 bandQueued = true;
 if (!bandTimer) sendBands();
}
export function bandEnd() {
 if (!bandHeld) return;
 clearTimeout(bandTimer); bandTimer = 0;
 const last = bandQueued ? bandDraft : null, stale = bandStale;
 // Let go first, so an answer that comes back at once is drawn instead of held.
 bandHeld = false; bandStale = false; bandQueued = false; bandDraft = null;
 const sent = last ? soundSetting('eqBands', last) : false;
 // With nothing more to send, no answer is coming: draw the one that was held back.
 if (stale && !sent) refreshSettings();
}
// A settings slider: the same single writer as the switches, so a locked key is never written.
export function rangeSetting(t) {
 if (t.dataset.set === 'eqBands') { bandInput(t); return; }
 const k = t.dataset.set; if (t.disabled || isLocked(k) || hostOwned(k)) return;
 const v = +t.value;
 t.style.setProperty('--p', ((v - t.min) / (t.max - t.min) * 100) + '%');
 if (k === 'crossfadeSec') { const o = $('#xfOut'); if (o) o.textContent = v + ' s'; soundSetting(k, v); return; }
 const out = k === 'zoom' ? $('#zoomOut') : k === 'crossfadeSec' ? $('#xfOut') : null;
 if (k === 'zoom') {
  $('[data-act="zoomOut"]').disabled = v <= ZOOM.min;
  $('[data-act="zoomIn"]').disabled = v >= ZOOM.max;
 }
 if (out) out.textContent = k === 'zoom' ? v + '%' : v + ' s';
 setSetting(k, v);
}
// Appearance zoom steps, clamped to 90-120% in 5% steps; the Settings window refreshes after a button click.
export function nudgeZoom(dir) {
 const cur = cleanZoom(valueOf('zoom')), next = cleanZoom(cur + (dir < 0 ? -ZOOM.step : ZOOM.step));
 if (next === cur || isLocked('zoom')) return false;
 setSetting('zoom', next);
 return true;
}
// The switch shows the host's value; it changes when the host answers with its settings.
export function setHostSetting(k) { if (hostOwned(k) && hasOp('setSetting')) send('setSetting', {key: k, value: !H.settings[k]}); }
export function settingControl(b) {
 const k = b.dataset.set;
 if (b.disabled || isLocked(k)) return;
 if (SOUND_KEYS.includes(k)) { soundControl(b); return; }
 if (QUALITY_KEYS.includes(k) && qualityOf()) { setSetting(k, b.getAttribute('role') === 'switch' ? !valueOf(k) : b.dataset.val); return; }
 if (hostOwned(k)) { setHostSetting(k); return; }
 if (b.getAttribute('role') === 'switch') { const v = !store.settings[k]; b.setAttribute('aria-checked', v); setSetting(k, v); }
 else if (b.getAttribute('role') === 'radio') { const g = b.closest('[role=radiogroup]'); $$('[role=radio]', g).forEach(r => { const on = r === b; r.setAttribute('aria-checked', on); r.tabIndex = on ? 0 : -1; }); setSetting(k, b.dataset.val); }
}
export function bindSettingsDialog() {
$('#settings').addEventListener('click', e => { const d = $('#settings'); if (e.target !== d) return; const r = d.firstElementChild.getBoundingClientRect(); if (e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom) closeSettings(); });
$('#settings').addEventListener('close', () => { bandEnd(); if (settingsOpener && document.body.contains(settingsOpener)) settingsOpener.focus(); settingsOpener = null; });
}
export function setSettingsTab(t) { settingsTab = t; if (t === 'audio' && hasOp('requestSettings')) send('requestSettings'); }
// Opens at a tab other than the first-open default (Add music folders opens Library), even when Settings was never open.
export function openSettingsAt(t) { settingsTab = t; openedOnce = true; openSettings(); }
