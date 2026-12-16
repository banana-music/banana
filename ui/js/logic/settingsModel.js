import {LIMITS} from './clean.js';
import {clamp, count} from './util.js';

export const nat = v => Number.isSafeInteger(v) && v >= 0 ? v : 0;
export function cleanSettings(p) {
 if (!p || typeof p !== 'object' || (p.mode !== 'demo' && p.mode !== 'local') || typeof p.keepInTray !== 'boolean' || typeof p.mediaKeys !== 'boolean' || !Number.isFinite(p.volume) || typeof p.muted !== 'boolean') return null;
 const sc = p.scan && typeof p.scan === 'object' ? p.scan : {}, sk = sc.skipped && typeof sc.skipped === 'object' ? sc.skipped : {};
 const scan = sc.state === 'scanning' ? {state: 'scanning', found: nat(sc.found)} : sc.state === 'failed' ? {state: 'failed'} : sc.state === 'idle' ? {state: 'idle', songs: nat(sc.songs), skipped: {unsupported: nat(sk.unsupported), unreadable: nat(sk.unreadable), overCap: nat(sk.overCap)}} : null;
 const strs = v => Array.isArray(v) ? v.filter(x => typeof x === 'string').slice(0, 16).map(x => x.slice(0, LIMITS.text)) : [];
 const volume = clamp(Math.round(p.volume), 0, 100);
 return {mode: p.mode, keepInTray: p.keepInTray, mediaKeys: p.mediaKeys, volume, muted: p.muted || volume === 0, locked: strs(p.locked), folders: strs(p.folders), scan};
}
/* Plain-text status lines; the caller escapes them. */
export function scanLines(sc) {
 if (!sc) return ['Not scanned yet'];
 if (sc.state === 'scanning') return ['Scanning… ' + count(sc.found) + (sc.found === 1 ? ' song found' : ' songs found')];
 if (sc.state === 'failed') return ['The last scan didn\'t finish. Try Rescan now.'];
 const k = sc.skipped, out = [count(sc.songs) + (sc.songs === 1 ? ' song in your library' : ' songs in your library')];
 if (k.unreadable) out.push(count(k.unreadable) + (k.unreadable === 1 ? ' file couldn\'t be read' : ' files couldn\'t be read'));
 if (k.unsupported) out.push(count(k.unsupported) + (k.unsupported === 1 ? ' file isn\'t supported yet' : ' files aren\'t supported yet'));
 if (k.overCap) out.push(count(k.overCap) + (k.overCap === 1 ? ' file was over the library limits' : ' files were over the library limits'));
 return out;
}
