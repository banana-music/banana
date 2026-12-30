import {LIMITS} from './clean.js';
import {cleanSound} from './sound.js';
import {clamp, count} from './util.js';

export const LATER_NOTE = 'Coming later.', ALWAYS_ON_NOTE = 'Always on for now.';
// The one sentence for everything a Mac does not have yet.
export const MAC_UNAVAILABLE_NOTE = 'Not available on Mac yet.';
// The same about a song: a like or a recent play can come from a computer that has Apple Music.
export const MAC_APPLE_SONG_NOTE = 'This Mac build does not include the Apple Music helper.';
/* Gapless is the engine's normal behaviour: banana-audio decodes the next song into the same output
   stream, and the decoders drop the encoder delay and padding that MP3 (LAME tag) and Ogg files record.
   AAC files keep theirs (the AAC decoder does not trim), and so do MP3s without a LAME tag, so say so. */
export const GAPLESS_NOTE = 'AAC and some MP3 files can still have a short gap.';
/* Settings the playback engine has no support for. Each one is shown disabled with what Banana really
   does (value) and a note; a null value means the engine has no single answer, so no option shows as
   chosen. Nothing here is saved or sent anywhere. */
export const ENGINE_LOCKS = {
 gapless: {value: true, note: GAPLESS_NOTE},
 outputDevice: {value: 'default', note: LATER_NOTE},
 exclusive: {value: false, note: LATER_NOTE},
 sampleRate: {value: null, note: LATER_NOTE},
 bitDepth: {value: null, note: LATER_NOTE},
 resampler: {value: null, note: LATER_NOTE}
};
export const nat = v => Number.isSafeInteger(v) && v >= 0 ? v : 0;
/* The output choices for local files, as the host names them. A host that does not send them (an older one) leaves the
   controls locked, so the page never offers what the engine cannot do. */
export const SAMPLE_RATES = ['source', '44100', '48000', '96000', '192000'];
export const BIT_DEPTHS = ['source', '16', '24', '32f'];
export const RESAMPLERS = ['fast', 'balanced', 'best'];
export const REFUSALS = ['notAllowed', 'inUse', 'noFormat', 'failed', 'unsupported'];
export function cleanQuality(q) {
 if (!q || typeof q !== 'object' || typeof q.exclusive !== 'boolean' || !SAMPLE_RATES.includes(q.sampleRate) || !BIT_DEPTHS.includes(q.bitDepth) || !RESAMPLERS.includes(q.resampler)) return null;
 return {exclusive: q.exclusive, sampleRate: q.sampleRate, bitDepth: q.bitDepth, resampler: q.resampler};
}
/* The choices about the Discord card: each control's key on the page, its name at the host and the values it takes, the
   default first. A host that does not send every one of them (an older one) leaves the controls locked. */
export const DISCORD_CHOICES = {
 discordCover: ['cover', [true, false]],
 discordSmallImage: ['smallImage', ['logo', 'artist', 'none']],
 discordTime: ['time', ['bar', 'passed', 'off']],
 discordOrder: ['order', ['songArtistAlbum', 'songAlbumArtist', 'artistSongAlbum', 'artistAlbumSong', 'albumSongArtist', 'albumArtistSong']],
 discordName: ['memberName', ['song', 'artist', 'banana']],
 discordPaused: ['whenPaused', ['show', 'hide']],
 discordBananaButton: ['bananaButton', [true, false]],
 discordSongButton: ['songButton', [true, false]],
 discordLiveLyrics: ['liveLyrics', [false, true]],
 discordOpenIn: ['openSongIn', ['match', 'apple', 'soundcloud', 'spotify']]
};
export function cleanDiscordCard(card) {
 if (!card || typeof card !== 'object') return null;
 const choices = Object.values(DISCORD_CHOICES);
 return choices.every(([name, values]) => values.includes(card[name])) ? Object.fromEntries(choices.map(([name]) => [name, card[name]])) : null;
}
const bitsOf = b => Number.isInteger(b) && b >= 8 && b <= 32 ? b : null;
const channelsOf = c => Number.isInteger(c) && c >= 1 && c <= 32 ? c : null;
const rateOk = (r, highest) => Number.isInteger(r) && r >= 8000 && r <= highest;
function cleanPath(p) {
 // Banana plays files at up to 384 kHz. On a Mac the stream takes the rate of the device, and some devices run at up to 768 kHz.
 if (!p || !rateOk(p.sourceRate, 384000) || !rateOk(p.streamRate, 768000)) return null;
 return {sourceRate: p.sourceRate, streamRate: p.streamRate, usedSystemFallback: p.usedSystemFallback === true,
  sourceBits: bitsOf(p.sourceBits), sourceChannels: channelsOf(p.sourceChannels), streamChannels: channelsOf(p.streamChannels), mode: p.mode === 'exclusive' ? 'exclusive' : 'shared', streamBits: p.mode === 'exclusive' ? bitsOf(p.streamBits) : null,
  streamFloat: p.mode === 'exclusive' && p.streamFloat === true, exclusiveRefused: REFUSALS.includes(p.exclusiveRefused) ? p.exclusiveRefused : null};
}
function cleanAudioOutput(raw) {
 if (!raw || !Array.isArray(raw.devices)) return null;
 const devices = raw.devices.filter(d => d && typeof d.id === 'string' && d.id.length && d.id.length <= 512 && typeof d.name === 'string').slice(0, 32);
 return {devices, selected: typeof raw.selected === 'string' ? raw.selected : '', path: cleanPath(raw.path), switchFailed: raw.switchFailed === true, webFallback: Array.isArray(raw.webFallback) ? ['appleMusic', 'soundcloud'].filter(k => raw.webFallback.includes(k)) : [], quality: cleanQuality(raw.quality)};
}
export function cleanSettings(p) {
 if (!p || typeof p !== 'object' || (p.mode !== 'demo' && p.mode !== 'local') || typeof p.keepInTray !== 'boolean' || typeof p.mediaKeys !== 'boolean' || !Number.isFinite(p.volume) || typeof p.muted !== 'boolean') return null;
 const sc = p.scan && typeof p.scan === 'object' ? p.scan : {}, sk = sc.skipped && typeof sc.skipped === 'object' ? sc.skipped : {};
 const scan = sc.state === 'scanning' ? {state: 'scanning', found: nat(sc.found)} : sc.state === 'failed' ? {state: 'failed'} : sc.state === 'idle' ? {state: 'idle', songs: nat(sc.songs), skipped: {unsupported: nat(sk.unsupported), unreadable: nat(sk.unreadable), overCap: nat(sk.overCap), ...(nat(sk.denied) ? {denied: nat(sk.denied)} : {}), ...(nat(sk.inCloud) ? {inCloud: nat(sk.inCloud)} : {})}} : null;
 const strs = v => Array.isArray(v) ? v.filter(x => typeof x === 'string').slice(0, 16).map(x => x.slice(0, LIMITS.text)) : [];
 const volume = clamp(Math.round(p.volume), 0, 100);
 // openAtStartup is kept only when the host sends it as a boolean, so an older host leaves the switch locked.
 return {mode: p.mode, keepInTray: p.keepInTray, mediaKeys: p.mediaKeys, ...(typeof p.openAtStartup === 'boolean' ? {openAtStartup: p.openAtStartup} : {}), volume, muted: p.muted || volume === 0, locked: strs(p.locked), folders: strs(p.folders), ...(strs(p.missing).length ? {missing: strs(p.missing)} : {}), scan, sound: cleanSound(p.sound), ...(typeof p.highQualityStreaming === 'boolean' ? {highQualityStreaming: p.highQualityStreaming} : {}), ...(p.audioOutput ? {audioOutput: cleanAudioOutput(p.audioOutput)} : {}), ...(typeof p.preferEmbedded === 'boolean' ? {preferEmbedded: p.preferEmbedded} : {}), ...(typeof p.watchFolders === 'boolean' ? {watchFolders: p.watchFolders} : {}), ...(typeof p.discord === 'boolean' ? {discord: p.discord, discordCard: cleanDiscordCard(p.discordCard)} : {}), ...(typeof p.resume === 'boolean' ? {resume: p.resume} : {}), ...(typeof p.onlineLyrics === 'boolean' ? {onlineLyrics: p.onlineLyrics} : {}), ...(typeof p.autoUpdate === 'boolean' ? {autoUpdate: p.autoUpdate} : {}), ...(typeof p.spotifyLibrary === 'boolean' ? {spotifyLibrary: p.spotifyLibrary} : {}), ...(typeof p.soundcloudHome === 'boolean' ? {soundcloudHome: p.soundcloudHome, soundcloudHomeHidden: p.soundcloudHomeHidden === true} : {}), ...(p.appleArtistLook === null || typeof p.appleArtistLook === 'boolean' ? {appleArtistLook: p.appleArtistLook} : {}), ...(Number.isInteger(p.libraryRev) ? {libraryRev: p.libraryRev} : {})};
}
/* Plain-text status lines; the caller escapes them. */
export function scanLines(sc) {
 if (!sc) return ['Not scanned yet'];
 if (sc.state === 'scanning') return ['Scanning… ' + count(sc.found) + (sc.found === 1 ? ' song found' : ' songs found')];
 if (sc.state === 'failed') return ['The last scan didn\'t finish. Try Rescan now.'];
 const k = sc.skipped, out = [count(sc.songs) + (sc.songs === 1 ? ' song in your library' : ' songs in your library')];
 if (k.denied) out.push('macOS didn\'t let Banana into ' + count(k.denied) + (k.denied === 1 ? ' folder. Allow it' : ' folders. Allow them') + ' in System Settings, Privacy & Security, Files & Folders. Then rescan.');
 if (k.inCloud) out.push(count(k.inCloud) + (k.inCloud === 1 ? ' song is only in the cloud. Download it' : ' songs are only in the cloud. Download them') + ' in the Finder, then rescan.');
 if (k.unreadable) out.push(count(k.unreadable) + (k.unreadable === 1 ? ' file couldn\'t be read' : ' files couldn\'t be read'));
 if (k.unsupported) out.push(count(k.unsupported) + (k.unsupported === 1 ? ' file isn\'t supported yet' : ' files aren\'t supported yet'));
 if (k.overCap) out.push(count(k.overCap) + (k.overCap === 1 ? ' file was over the library limits' : ' files were over the library limits'));
 return out;
}
