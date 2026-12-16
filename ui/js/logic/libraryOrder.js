// The host fills a collection with at most this many songs (banana_host::DEMO_COLLECTION_CAP).
export const HOST_COLLECTION_CAP = 5000;
export function hostArtistOrder(lib, aid) { return [...lib.albums.values()].filter(a => a.artistId === aid).flatMap(a => a.songIds); }
/* Local music is the library itself, in the host's library order: albums as the host listed them,
   each in track order. Songs whose album did not arrive follow; they are not in the host's order. */
/* Each library song the page can start from: `at` is its place in the album lists the host sent,
   `full` its place in the host's full order. The host can cut a long album's list to fit a page; it
   still sends every song, so an album's full length is its song count. */
export function hostLibraryEntries(lib) {
 const sizes = new Map(), seen = new Set(), out = [];
 for (const s of lib.songs.values()) if (!s.transient && s.albumId) sizes.set(s.albumId, (sizes.get(s.albumId) || 0) + 1);
 let at = 0, full = 0;
 for (const a of lib.albums.values()) {
  a.songIds.forEach((id, i) => { if (!seen.has(id) && lib.songs.get(id)) { seen.add(id); out.push({id, at: at + i, full: full + i}); } });
  at += a.songIds.length; full += Math.max(a.songIds.length, sizes.get(a.id) || 0);
 }
 return out;
}
export function hostLibraryOrder(lib) { return hostLibraryEntries(lib).map(e => e.id); }
export function localLibraryIds(lib) { const order = hostLibraryOrder(lib), seen = new Set(order); for (const s of lib.songs.values()) if (!s.transient && !seen.has(s.id)) { seen.add(s.id); order.push(s.id); } return order; }
