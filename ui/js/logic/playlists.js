/* Pure model for playlists that can come from several music services. No browser state lives here. */
export const SERVICES = ['apple', 'spotify', 'soundcloud'];
export const SOURCES = ['apple', 'spotify', 'soundcloud', 'banana'];
export const SERVICE_NAMES = {apple: 'Apple Music', spotify: 'Spotify', soundcloud: 'SoundCloud'};
export const SYNC_SCHEDULES = ['launch', 'hourly', 'manual'];
export const MIDDLE_DOT = String.fromCharCode(0xb7);

export const cleanService = v => typeof v === 'string' && SERVICES.includes(v) ? v : null;
export const cleanSource = v => typeof v === 'string' && SOURCES.includes(v) ? v : null;
export const serviceName = v => SERVICE_NAMES[cleanService(v)] || '';
export function orderServices(list) {
 const found = new Set(Array.isArray(list) ? list : []);
 return SERVICES.filter(s => found.has(s));
}

/* A playlist without an explicit source is an older Banana playlist. A playlist from a streaming
   service only ever holds that service's songs, so its source alone decides its services. */
export function playlistSource(p) {
 return p && cleanSource(p.source) || 'banana';
}
export function playlistServices(p, lookup) {
 if (!p) return [];
 const source = playlistSource(p);
 if (SERVICES.includes(source)) return [source];
 const ids = Array.isArray(p.songIds) ? p.songIds : [];
 const fromSongs = [];
 if (typeof lookup === 'function') {
  for (const id of ids) {
   const song = lookup(id);
   const service = cleanService(song && song.service);
   if (service) fromSongs.push(service);
  }
 }
 return orderServices(fromSongs);
}
function syncedLabel(p) {
 const at = p && p.syncedAt;
 if (at === undefined || at === null || at === '') return '';
 const when = new Date(at);
 if (Number.isNaN(when.getTime())) return '';
 const now = new Date();
 const today = when.getFullYear() === now.getFullYear() && when.getMonth() === now.getMonth() && when.getDate() === now.getDate();
 return today ? 'synced today' : 'synced ' + when.toLocaleDateString('en-GB', {day: 'numeric', month: 'long', year: 'numeric'});
}
export function isMixedPlaylist(p, lookup) {
 return playlistSource(p) === 'banana' && playlistServices(p, lookup).length >= 2;
}
export function playlistTag(p, lookup) {
 const services = playlistServices(p, lookup);
 if (playlistSource(p) === 'banana' && services.length >= 2) return 'Mixed';
 if (services.length === 1) return SERVICE_NAMES[services[0]];
 return null;
}

export function joinWords(words) {
 const list = (words || []).filter(Boolean);
 if (list.length <= 1) return list[0] || '';
 if (list.length === 2) return list[0] + ' and ' + list[1];
 return list.slice(0, -1).join(', ') + ' and ' + list.at(-1);
}
export function serviceListLabel(services) {
 return joinWords(orderServices(services).map(s => SERVICE_NAMES[s]));
}
export function playlistFooter(p, lookup) {
 const services = playlistServices(p, lookup);
 if (playlistSource(p) === 'banana') {
  return services.length ? 'Made in Banana ' + MIDDLE_DOT + ' songs from ' + joinWords(services.map(s => SERVICE_NAMES[s])) : null;
 }
 if (services.length === 1) {
  const label = syncedLabel(p);
  return 'From your ' + SERVICE_NAMES[services[0]] + ' library' + (label ? ' ' + MIDDLE_DOT + ' ' + label : '');
 }
 return null;
}

/* A Banana playlist counts its songs. A provider row without song ids (an Apple Music library playlist in the sidebar)
   has a count only when the service supplied one; otherwise the count is unknown and its line says Playlist. */
export const knownSongCount = p => Array.isArray(p && p.songIds) ? p.songIds.length : p && Number.isInteger(p.trackCount) && p.trackCount >= 0 ? p.trackCount : null;
export const playlistSongCount = p => knownSongCount(p) ?? 0;
export const songCountLabel = p => { const n = knownSongCount(p); return n === null ? 'Playlist' : n + (n === 1 ? ' song' : ' songs'); };

/* Services to show next to a row: only connected services, and only when the list really spans services. */
export function visibleRowServices(p, opts = {}) {
 if (!opts.multi || opts.showService === false) return [];
 const services = playlistServices(p, opts.lookup);
 const connected = Array.isArray(opts.connected) ? new Set(opts.connected) : null;
 return services.filter(s => !connected || connected.has(s));
}
export function rowSrLabel(p, opts = {}) {
 const services = visibleRowServices(p, opts);
 if (!services.length) return '';
 return joinWords(services.map(s => SERVICE_NAMES[s])) + ', ' + (knownSongCount(p) === null ? 'playlist' : songCountLabel(p));
}

/* Recently played: newest play first; rows never played keep their service's own order (order), then the title. Most songs
   puts rows with an unknown count after every known count. */
export function sortPlaylists(list, sort, played) {
 const out = list.slice();
 const byTitle = (a, b) => String(a.title).localeCompare(String(b.title));
 const pos = p => Number.isInteger(p && p.order) ? p.order : Infinity;
 const byOrder = (a, b) => (pos(a) === pos(b) ? 0 : pos(a) < pos(b) ? -1 : 1) || byTitle(a, b);
 const count = p => knownSongCount(p) ?? -1;
 if (sort === 'name') out.sort(byTitle);
 else if (sort === 'songs') out.sort((a, b) => count(b) - count(a) || byTitle(a, b));
 else out.sort((a, b) => ((played && played[b.id]) || 0) - ((played && played[a.id]) || 0) || byOrder(a, b));
 return out;
}
export function filterByService(list, service, lookup) {
 const chosen = cleanService(service);
 if (!chosen) return list.slice();
 return list.filter(p => playlistServices(p, lookup).includes(chosen));
}
export function searchPlaylists(list, query) {
 const q = String(query || '').trim().toLowerCase();
 return q ? list.filter(p => String(p.title || '').toLowerCase().includes(q)) : list.slice();
}

/* Grouped by service: one section per connected service in model order, then Banana-owned local
   playlists (including lists from one disconnected service), then Mixed only for Banana playlists that really span two or more services. Each section
   keeps the sorted order it was given and empty sections are left out. */
export function groupPlaylists(list, opts = {}) {
 const connected = orderServices(opts.connected || []);
 const lookup = opts.lookup;
 const sections = [];
 for (const service of connected) {
  const playlists = list.filter(p => {
   const source = playlistSource(p);
   if (source === service) return true;
   if (source !== 'banana') return false;
   const services = playlistServices(p, lookup);
   return services.length === 1 && services[0] === service;
  });
  if (playlists.length) sections.push({id: service, label: SERVICE_NAMES[service], services: [service], playlists});
 }
 const local = list.filter(p => {
  if (playlistSource(p) !== 'banana') return false;
  const services = playlistServices(p, lookup);
  return !services.length || (services.length === 1 && !connected.includes(services[0]));
 });
 if (local.length) sections.push({id: 'banana', label: 'Banana', services: [], playlists: local});
 const mixed = list.filter(p => playlistSource(p) === 'banana' && playlistServices(p, lookup).length >= 2);
 if (mixed.length) {
  const involved = new Set();
  for (const p of mixed) for (const s of playlistServices(p, lookup)) if (connected.includes(s)) involved.add(s);
  sections.push({id: 'mixed', label: 'Mixed', services: orderServices([...involved]), playlists: mixed});
 }
 return sections;
}
