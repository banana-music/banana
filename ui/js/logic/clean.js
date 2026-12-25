import {fallbackCover} from './color.js';
import {cleanService, cleanSource, orderServices} from './playlists.js';

export function identKey(ident) {
 ident = ident || {};
 return ident.catalog !== undefined ? 'c:' + ident.catalog :
  ident.libraryUpload !== undefined ? 'u:' + ident.libraryUpload :
  ident.local !== undefined ? 'l:' + ident.local :
  ident.spotify !== undefined ? 'sp:' + ident.spotify :
  ident.soundcloud !== undefined ? 'sc:' + ident.soundcloud :
  ident.addon !== undefined ? 'a:' + ident.addon?.source + ':' + ident.addon?.id :
  'x:' + JSON.stringify(ident);
}

/* ---------- Host library checks ----------
   Everything the host sends is data. Ids, colours, cover kinds, dates, durations and artwork paths
   are checked here before any of it reaches markup; text still goes through esc() when rendered.
   Provider library contract: a Spotify or SoundCloud item is addressed by a provider-qualified id
   (`spotify:<raw>` / `soundcloud:<raw>`), with a matching identity (`{spotify: id}` or
   `{soundcloud: id}`). Apple Music and local ids keep their existing bare spellings so current hosts
   and local libraries behave exactly as before. A provider playlist lists raw service ids; they are
   resolved against that playlist's own source first, so Apple and Spotify can share raw ids safely. */
export const GROUP_ID = /^[a-z]{1,2}\.[A-Za-z0-9._-]{1,64}$/;
export const SONG_ID = /^(?:[a-z]{1,2}\.[A-Za-z0-9._-]{1,64}|[A-Za-z0-9][A-Za-z0-9._-]{0,63})$/;
export const LOCAL_ID = /^l\.[0-9a-f]{32}$/;
export const APPLE_ID = /^(?=.*[A-Za-z0-9])[A-Za-z0-9._-]{1,64}$/;
export const PROVIDER_ITEM_ID = /^(?=.*[A-Za-z0-9])[A-Za-z0-9._:-]{1,128}$/;
export const ART_PATH = /^\/art\/[0-9a-f]{32}\.(jpg|png|webp)$/;
// The one public SoundCloud link form the host accepts and returns: https://soundcloud.com/<owner>/<track> or
// https://soundcloud.com/<owner>/sets/<playlist>, no query, no fragment.
export const SC_LINK = /^https:\/\/soundcloud\.com\/[A-Za-z0-9_-]+\/(?:sets\/)?[A-Za-z0-9_-]+$/;
export const scLink = v => typeof v === 'string' && SC_LINK.test(v) ? v : null;
export const HEX = /^#[0-9a-fA-F]{6}$/;
export const COVER_KINDS = new Set(['sunset', 'arch', 'bands', 'orb', 'slope']);
export const DATE = /^\d{4}(-\d{2}-\d{2})?$/;
export const LIMITS = {songs: 100000, albums: 50000, artists: 50000, playlists: 2000, text: 1024};
export const isId = (re, v) => typeof v === 'string' && re.test(v);
export const str = v => typeof v === 'string' ? v.slice(0, LIMITS.text) : '';
export const hex = v => typeof v === 'string' && HEX.test(v) ? v : '#2A2620';
export const artPath = v => typeof v === 'string' && ART_PATH.test(v) ? v : undefined;
export const date = v => typeof v === 'string' && DATE.test(v) ? v : '';
const providerPrefix = v => {
 if (typeof v !== 'string') return null;
 const i = v.indexOf(':');
 if (i <= 0) return null;
 const prefix = v.slice(0, i);
 return ['apple', 'spotify', 'soundcloud'].includes(prefix) ? {prefix, base: v.slice(i + 1)} : null;
};
const splitId = v => {
 const p = providerPrefix(v);
 return p || {prefix: null, base: typeof v === 'string' ? v : ''};
};
const qualified = (service, base) => service === 'spotify' || service === 'soundcloud' ? service + ':' + base : base;
const syncTime = v => {
 if (typeof v === 'number' && v > 0) {
  const when = new Date(v);
  if (Number.isFinite(when.getTime())) return when.toISOString();
 }
 if (typeof v === 'string' && v.length <= 40 && !Number.isNaN(Date.parse(v))) return v;
 return undefined;
};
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
 if (k === 'spotify' || k === 'soundcloud') return typeof x === 'string' && PROVIDER_ITEM_ID.test(x) ? {[k]: x} : null;
 if (k === 'soundCloud') return typeof x === 'string' && PROVIDER_ITEM_ID.test(x) ? {soundcloud: x} : null;
 return null;
}
/* Builds a library from host parts. Bad entries are dropped, and references to songs, albums or
   artists that did not arrive are removed before the page swaps to it. */
export function cleanLibrary(raw) {
 const arr = (v, max) => Array.isArray(v) ? v.slice(0, max) : [];
 const artists = new Map(), albums = new Map(), songs = new Map(), playlists = new Map();
 const byRawSong = new Map();
 for (const a of arr(raw.artists, LIMITS.artists)) {
  if (!a || !isId(GROUP_ID, a.id) || artists.has(a.id)) continue;
  const av = Array.isArray(a.avatar) ? a.avatar : [];
  const b = a.banner && typeof a.banner === 'object' ? {sky: hex(a.banner.sky), sun: hex(a.banner.sun), hill: hex(a.banner.hill)} : null;
  artists.set(a.id, {id: a.id, name: str(a.name), avatar: [hex(av[0]), hex(av[1]), hex(av[2])], banner: b, photo: artPath(a.art)});
 }
 for (const s of arr(raw.songs, LIMITS.songs)) {
  if (!s) continue;
  const id = splitId(s.id);
  if (!isId(SONG_ID, id.base)) continue;
  const identity = cleanIdentity(s.identity); if (!identity) continue;
  const declared = cleanService(s.service);
  const identityKey = Object.keys(identity)[0];
  const identityService = identityKey === 'catalog' || identityKey === 'libraryUpload' ? 'apple' : identityKey;
  if ((declared && declared !== identityService) || (id.prefix && id.prefix !== identityService)) continue;
  const service = declared || id.prefix || cleanService(identityKey) || undefined;
  const storedId = qualified(service, id.base);
  if (songs.has(storedId)) continue;
  const ms = +s.durationMs;
  const song = {id: storedId, title: str(s.title), artistId: artists.has(s.artistId) ? s.artistId : undefined, albumId: typeof s.albumId === 'string' ? s.albumId : undefined, durationMs: Number.isFinite(ms) && ms > 0 ? Math.min(Math.round(ms), 86400000) : 0, identity};
  if (identity.local && typeof s.performer === 'string' && s.performer) song.performer = str(s.performer);
  if (identity.local && Array.isArray(s.genreNames)) {
   const genre = s.genreNames[0];
   if (typeof genre === 'string' && genre.length <= 96) song.genre = str(genre);
  }
  if (identity.local !== undefined && s.unplayable === 'opusSurround') song.unplayable = s.unplayable;
  if (service) song.service = service;
  const serviceId = typeof s.serviceId === 'string' && PROVIDER_ITEM_ID.test(s.serviceId) ? s.serviceId
   : identity.spotify !== undefined ? identity.spotify : identity.soundcloud !== undefined ? identity.soundcloud : undefined;
  if (serviceId) song.serviceId = serviceId;
  songs.set(storedId, song);
  if (!byRawSong.has(id.base)) byRawSong.set(id.base, []);
  byRawSong.get(id.base).push(storedId);
 }
 const resolveSong = (rawId, source) => {
  if (typeof rawId !== 'string') return null;
  const id = splitId(rawId);
  if (!isId(SONG_ID, id.base)) return null;
  const playlistService = cleanService(source);
  if (playlistService && id.prefix && id.prefix !== playlistService) return null;
  const service = playlistService || id.prefix;
  if (service) {
   const own = qualified(service, id.base);
   const song = songs.get(own);
   if (!song || (service === 'apple' && song.identity.local !== undefined)) return null;
   return own;
  }
  if (songs.has(rawId)) return rawId;
  const candidates = byRawSong.get(id.base) || [];
  return candidates.length === 1 ? candidates[0] : null;
 };
 for (const a of arr(raw.albums, LIMITS.albums)) {
  if (!a || !isId(GROUP_ID, a.id) || albums.has(a.id)) continue;
  albums.set(a.id, {id: a.id, title: str(a.title), artistId: artists.has(a.artistId) ? a.artistId : undefined, released: date(a.released), genre: str(a.genre), added: date(a.added), cover: cleanCover(a.cover, a.id), art: artPath(a.art), songIds: arr(a.songIds, LIMITS.songs).map(id => resolveSong(id, null)).filter(Boolean), collection: a.collection === true, ...(a.single === true ? {single: true} : {})});
 }
 for (const s of songs.values()) if (s.albumId !== undefined && !albums.has(s.albumId)) s.albumId = undefined;
 for (const p of arr(raw.playlists, LIMITS.playlists)) {
  if (!p) continue;
  const id = splitId(p.id);
  if (!isId(GROUP_ID, id.base)) continue;
  const declared = cleanSource(p.source);
  if (id.prefix && declared && id.prefix !== declared) continue;
  const source = declared || id.prefix || undefined;
  const storedId = qualified(source, id.base);
  if (playlists.has(storedId)) continue;
  const songIds = arr(p.songIds, LIMITS.songs).map(songId => resolveSong(songId, source)).filter(Boolean);
  const playlist = {id: storedId, title: str(p.title), cover: cleanCover(p.cover, storedId), songIds};
  if (source) playlist.source = source;
  const services = orderServices(songIds.map(songId => songs.get(songId)).map(song => song && song.service));
  if (services.length) playlist.services = services;
  const syncedAt = syncTime(p.syncedAt);
  if (syncedAt) playlist.syncedAt = syncedAt;
  playlists.set(storedId, playlist);
 }
 const related = Object.create(null);
 if (raw.related && typeof raw.related === 'object') for (const id of artists.keys()) { const r = raw.related[id]; if (Array.isArray(r)) related[id] = r.filter(x => x !== id && artists.has(x)).slice(0, 50); }
 return {demo: raw.demo === true, local: raw.local === true, artists: [...artists.values()], albums: [...albums.values()], songs: [...songs.values()], playlists: [...playlists.values()], related};
}
