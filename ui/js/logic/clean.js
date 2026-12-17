import {fallbackCover} from './color.js';
import {cleanService, cleanSource, orderServices} from './playlists.js';

export function identKey(ident) { ident = ident || {}; return ident.catalog !== undefined ? 'c:' + ident.catalog : ident.libraryUpload !== undefined ? 'u:' + ident.libraryUpload : ident.local !== undefined ? 'l:' + ident.local : 'x:' + JSON.stringify(ident); }

/* ---------- Host library checks ----------
   Everything the host sends is data. Ids, colours, cover kinds, dates, durations and artwork paths
   are checked here before any of it reaches markup; text still goes through esc() when rendered. */
export const GROUP_ID = /^[a-z]{1,2}\.[A-Za-z0-9._-]{1,64}$/;
export const SONG_ID = /^(?:[a-z]{1,2}\.[A-Za-z0-9._-]{1,64}|[A-Za-z0-9][A-Za-z0-9._-]{0,63})$/;
export const LOCAL_ID = /^l\.[0-9a-f]{32}$/;
export const APPLE_ID = /^(?=.*[A-Za-z0-9])[A-Za-z0-9._-]{1,64}$/;
export const ART_PATH = /^\/art\/[0-9a-f]{32}\.(jpg|png)$/;
export const HEX = /^#[0-9a-fA-F]{6}$/;
export const COVER_KINDS = new Set(['sunset', 'arch', 'bands', 'orb', 'slope']);
export const DATE = /^\d{4}(-\d{2}-\d{2})?$/;
export const LIMITS = {songs: 100000, albums: 50000, artists: 50000, playlists: 2000, text: 1024};
export const isId = (re, v) => typeof v === 'string' && re.test(v);
export const str = v => typeof v === 'string' ? v.slice(0, LIMITS.text) : '';
export const hex = v => typeof v === 'string' && HEX.test(v) ? v : '#2A2620';
export const artPath = v => typeof v === 'string' && ART_PATH.test(v) ? v : undefined;
export const date = v => typeof v === 'string' && DATE.test(v) ? v : '';
export function cleanCover(c, seed) {
 if (!Array.isArray(c) || !COVER_KINDS.has(c[0])) return fallbackCover(seed);
 return [c[0], ...c.slice(1, 5).map(hex)];
}
export function cleanIdentity(v) {
 if (!v || typeof v !== 'object' || Array.isArray(v)) return null;
 const keys = Object.keys(v); if (keys.length !== 1) return null;
 const k = keys[0], x = v[k];
 if (k === 'local') return typeof x === 'string' && LOCAL_ID.test(x) ? {local: x} : null;
 if (k === 'catalog' || k === 'libraryUpload') return typeof x === 'string' && APPLE_ID.test(x) ? {[k]: x} : null;
 return null;
}
/* Builds a library from host parts. Bad entries are dropped, and references to songs, albums or
   artists that did not arrive are removed before the page swaps to it. */
export function cleanLibrary(raw) {
 const arr = (v, max) => Array.isArray(v) ? v.slice(0, max) : [];
 const artists = new Map(), albums = new Map(), songs = new Map(), playlists = new Map();
 for (const a of arr(raw.artists, LIMITS.artists)) {
  if (!a || !isId(GROUP_ID, a.id) || artists.has(a.id)) continue;
  const av = Array.isArray(a.avatar) ? a.avatar : [];
  const b = a.banner && typeof a.banner === 'object' ? {sky: hex(a.banner.sky), sun: hex(a.banner.sun), hill: hex(a.banner.hill)} : null;
  artists.set(a.id, {id: a.id, name: str(a.name), avatar: [hex(av[0]), hex(av[1]), hex(av[2])], banner: b, photo: artPath(a.art)});
 }
 for (const s of arr(raw.songs, LIMITS.songs)) {
  if (!s || !isId(SONG_ID, s.id) || songs.has(s.id)) continue;
  const identity = cleanIdentity(s.identity); if (!identity) continue;
  const ms = +s.durationMs;
  const song = {id: s.id, title: str(s.title), artistId: artists.has(s.artistId) ? s.artistId : undefined, albumId: typeof s.albumId === 'string' ? s.albumId : undefined, durationMs: Number.isFinite(ms) && ms > 0 ? Math.min(Math.round(ms), 86400000) : 0, identity};
  const service = cleanService(s.service);
  if (service) song.service = service;
  if (typeof s.serviceId === 'string' && /^[A-Za-z0-9._:-]{1,128}$/.test(s.serviceId)) song.serviceId = s.serviceId;
  songs.set(s.id, song);
 }
 for (const a of arr(raw.albums, LIMITS.albums)) {
  if (!a || !isId(GROUP_ID, a.id) || albums.has(a.id)) continue;
  albums.set(a.id, {id: a.id, title: str(a.title), artistId: artists.has(a.artistId) ? a.artistId : undefined, released: date(a.released), genre: str(a.genre), added: date(a.added), cover: cleanCover(a.cover, a.id), art: artPath(a.art), songIds: arr(a.songIds, LIMITS.songs).filter(id => songs.has(id)), collection: a.collection === true});
 }
 for (const s of songs.values()) if (s.albumId !== undefined && !albums.has(s.albumId)) s.albumId = undefined;
 for (const p of arr(raw.playlists, LIMITS.playlists)) {
  if (!p || !isId(GROUP_ID, p.id) || playlists.has(p.id)) continue;
  const playlist = {id: p.id, title: str(p.title), cover: cleanCover(p.cover, p.id), songIds: arr(p.songIds, LIMITS.songs).filter(id => songs.has(id))};
  const source = cleanSource(p.source);
  if (source) playlist.source = source;
  if (Array.isArray(p.services)) {
   const services = orderServices(p.services);
   if (services.length) playlist.services = services;
  }
  playlists.set(p.id, playlist);
 }
 const related = Object.create(null);
 if (raw.related && typeof raw.related === 'object') for (const id of artists.keys()) { const r = raw.related[id]; if (Array.isArray(r)) related[id] = r.filter(x => x !== id && artists.has(x)).slice(0, 50); }
 return {demo: raw.demo === true, local: raw.local === true, artists: [...artists.values()], albums: [...albums.values()], songs: [...songs.values()], playlists: [...playlists.values()], related};
}
