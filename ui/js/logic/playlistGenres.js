import {cleanGenre} from './appleWire.js';
import {genreKey} from './genreTiles.js';

const COMMON = ['Pop', 'Rock', 'Hip-Hop/Rap', 'Electronic', 'Alternative', 'Indie', 'R&B/Soul', 'Jazz'];
const BUILT_IN = [
 ...COMMON, 'Acoustic', 'Afrobeat', 'Afrobeats', 'Ambient', 'Americana', 'Anime', 'Bachata', 'Bluegrass',
 'Blues', 'Bossa Nova', 'Brazilian', 'Breakbeat', 'Britpop', 'Chillout', 'Classical', 'Country', 'Dance',
 'Dancehall', 'Deep House', 'Disco', 'Drum & Bass', 'Dub', 'Dubstep', 'EDM', 'Emo', 'Experimental',
 'Flamenco', 'Folk', 'Funk', 'Garage Rock', 'Gospel', 'Grime', 'Grunge', 'Hard Rock', 'Hardcore',
 'Heavy Metal', 'House', 'Indie Folk', 'Indie Pop', 'Indie Rock', 'Industrial', 'J-Pop', 'K-Pop',
 'Latin', 'Latin Pop', 'Lo-Fi', 'Mandopop', 'Metal', 'MPB', 'New Age', 'New Wave', 'Opera', 'Pagode',
 'Phonk', 'Post-Punk', 'Progressive Rock', 'Punk', 'Reggae', 'Reggaeton', 'Salsa', 'Samba', 'Shoegaze',
 'Singer/Songwriter', 'Ska', 'Soul', 'Soundtrack', 'Synth-Pop', 'Techno', 'Trance', 'Trap', 'Trip Hop', 'World'
];

export function playlistGenreOptions(songGenres, feed, selected = '') {
 const own = new Map();
 for (const genres of songGenres) {
  const seen = new Set();
  for (const raw of Array.isArray(genres) ? genres : [genres]) {
   const name = cleanGenre(raw);
   const key = genreKey(name);
   if (!key || key === 'music' || seen.has(key)) continue;
   seen.add(key);
   if (!own.has(key)) own.set(key, {name, count: 0});
   own.get(key).count++;
  }
 }
 const byCount = [...own.values()].sort((a, b) => b.count - a.count);
 const full = new Map();
 for (const raw of [...byCount.map(item => item.name), ...BUILT_IN, ...feed, selected]) {
  const name = cleanGenre(raw);
  const key = genreKey(name);
  if (key && key !== 'music' && !full.has(key)) full.set(key, name);
 }
 return {full, suggested: new Set([...own.keys(), ...COMMON.map(genreKey), genreKey(selected)])};
}

export function filterPlaylistGenres({full, suggested}, query) {
 const q = genreKey(query);
 return [...full].filter(([key]) => q ? key.includes(q) : suggested.has(key)).map(([, name]) => name);
}

const MAX_PLAYLIST_GENRES = 512;
const playlistGenreKey = id => typeof id === 'string' &&
 (id.startsWith('local:') && id.length > 6 && id.length <= 256 || /^apple:[a-f0-9]{64}$/.test(id));

export function setPlaylistGenre(result, id, name) {
 if (!playlistGenreKey(id)) return;
 result.delete(id);
 if (!name) return;
 result.set(id, name);
 if (result.size > MAX_PLAYLIST_GENRES) result.delete(result.keys().next().value);
}

export function cleanPlaylistGenres(raw) {
 const result = new Map();
 if (!Array.isArray(raw)) return result;
 for (const entry of raw.slice(-MAX_PLAYLIST_GENRES)) {
  if (!Array.isArray(entry)) continue;
  const [id, rawName] = entry;
  const name = cleanGenre(rawName);
  if (name && genreKey(name) !== 'music') setPlaylistGenre(result, id, name);
 }
 return result;
}
