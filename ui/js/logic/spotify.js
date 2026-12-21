/* ---------- Spotify ids ----------
   The host names an artist, album or song by its Spotify address, spotify:<kind>:<22 letters and digits>, and checks it. The
   page checks it again and keeps only the 22 characters, which is also what its routes carry. */

const ID = /^[A-Za-z0-9]{22}$/;
const MAX_CREDITS = 20;

export const isSpotifyId = v => typeof v === 'string' && ID.test(v);
export const spotifyRef = (kind, id) => isSpotifyId(id) ? 'spotify:' + kind + ':' + id : null;
/* The id in an address of this kind, or null. */
export function spotifyId(ref, kind) {
 const start = 'spotify:' + kind + ':';
 const id = typeof ref === 'string' && ref.startsWith(start) ? ref.slice(start.length) : null;
 return isSpotifyId(id) ? id : null;
}
/* The page on spotify.com, for Copy link and Open on Spotify. */
export const spotifyLink = (kind, id) => isSpotifyId(id) ? 'https://open.spotify.com/' + kind + '/' + id : null;

/* The credited artists the host sent, [{id, name}] with the bare ids, each once. */
export function cleanCredits(raw) {
 const seen = new Set();
 return (Array.isArray(raw) ? raw.slice(0, MAX_CREDITS) : []).flatMap(one => {
  const id = spotifyId(one && one.id, 'artist'), name = one && typeof one.name === 'string' ? one.name.trim().slice(0, 512) : '';
  if (!id || !name || seen.has(id)) return [];
  seen.add(id);
  return [{id, name}];
 });
}
