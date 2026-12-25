import {canBrowseTracks, feedHasMore, providerArtistState, providerCollectionState, providerFeedState, requestProviderArtistTracks} from './addons.js';
import {scLink} from './logic/clean.js';
import {filterListItems, listQueryOf} from './logic/listTools.js';
import {playLink, playRowFrom, playRun, queueRun} from './soundcloud.js';
import {SC_ARTIST_TOP_ROWS} from './views/scArtist.js';
import {moreOf, scItems, scList, scListMore} from './scLibrary.js';
import {songFilterText} from './views/scCollection.js';
import {homeRow} from './views/scHome.js';
import {SC_LIKES_KEY} from './views/scLibrary.js';

/* What Play and Shuffle on a SoundCloud artist or release page queue. The page is read when the button is pressed and
   again whenever the run asks for more, so songs that were still loading when it started are queued too. */

/* A song as the host takes it. The host keeps its own copy of the rest of what the add-on said. */
const songsOf = tracks => (Array.isArray(tracks) ? tracks : []).flatMap(track => {
 const link = scLink(track && track.identity && track.identity.soundCloud);
 return link ? [{identity: {soundCloud: link}, title: String(track.title ?? ''), artist: String(track.artist ?? ''), album: null, durationMs: null}] : [];
});

/* With words in the page's filter box, only the songs that box lists: the same words are matched the same way (title, an uploader
   that is not the page's artist, album), so what plays is what the list shows. Without words every song is wanted. */
const keeping = (query, owner) => {
 const words = String(query || '').trim();
 return tracks => {
  const list = Array.isArray(tracks) ? tracks : [];
  return words ? filterListItems(list, words, t => songFilterText(t && t.title, t && t.artist, t && t.album, owner)) : list;
 };
};

/* The artist's top songs first, then the whole song list from the first song on, each song once (the run drops repeats). A
   list that is paged asks for its next page when the run needs more; an add-on that cannot list every song gives what its
   artist answer held. With a filter the top songs are not put first: the songs of the list that match come in list order, and
   later pages are asked for while the run needs more, so the whole catalog is searched. */
export const artistRunSource = (ref, top = SC_ARTIST_TOP_ROWS, query = '') => pagedRunSource({
 ref,
 query,
 entryOf: providerArtistState,
 ownerOf: entry => entry.artist && entry.artist.name,
 pagedOf: () => true,
 // The top songs come first, unless a filter is on: then only the list's matches play, as the list shows them.
 headOf: (own, filtered) => (filtered ? [] : own.slice(0, top))
});

/* The songs of a release, in its own order: the ones its answer held (50) until the pages of its song list come, which hold those
   again and the rest, when the add-on has them and the release has more than the answer held. This is the list the page shows. An add-on that cannot page a release gives the songs the
   answer held, and the page says that is not all of them. */
export const collectionRunSource = (ref, query = '') => pagedRunSource({
 ref,
 query,
 entryOf: providerCollectionState,
 // The songs of a release come from different uploaders, so every song's uploader counts, as in the list.
 ownerOf: () => null,
 pagedOf: entry => (entry.collection && entry.collection.trackCount || 0) > (entry.tracks || []).length,
 headOf: (own, filtered, listed) => (listed.length ? [] : own)
});

function pagedRunSource({ref, query, entryOf, ownerOf, pagedOf, headOf}) {
 const filtered = !!String(query || '').trim();
 // `wantMore` is whether the run is short of songs: the next page is asked for only then, so a long list is paged in as it plays.
 return (wantMore = true) => {
  const entry = entryOf('soundcloud', ref);
  if (!entry || entry.state !== 'done') return {tracks: [], state: 'end'};
  const keep = keeping(query, ownerOf(entry));
  const own = songsOf(keep(entry.tracks));
  if (!canBrowseTracks('soundcloud') || !pagedOf(entry)) return {tracks: own, state: 'end'};
  let feed = providerFeedState('soundcloud', ref);
  if (!feed || feed.state === 'idle') feed = requestProviderArtistTracks('soundcloud', ref) || feed;
  if (!feed) return {tracks: own, state: 'failed'};
  const listed = feed.pages.flatMap(page => songsOf(keep(page.tracks)));
  const first = headOf(own, filtered, listed);
  // A first page that never came leaves the answer's own tracks as the whole list.
  if (feed.state === 'failed') return {tracks: listed.length ? first.concat(listed) : own, state: 'failed'};
  const tracks = first.concat(listed);
  if (feed.state === 'loading') return {tracks, state: 'wait'};
  if (feedHasMore(feed)) {
   if (!wantMore) return {tracks, state: 'more'};
   const asked = requestProviderArtistTracks('soundcloud', ref);
   return {tracks, state: asked && asked.state === 'loading' ? 'wait' : 'failed'};
  }
  return {tracks, state: 'end'};
 };
}

/* Add to queue on a release takes what the page lists, the same songs Play would. */
export function queuePage(ref) {
 if (ref) queueRun(collectionRunSource(ref, listQueryOf('scCollection:' + ref)));
}

/* The signed-in account's liked songs, newest first, a page at a time while the run needs more. */
export function likedRunSource(query = '') {
 return (wantMore = true) => {
  const tracks = songsOf(keeping(query, null)(scItems('likes').map(({item}) => item)));
  const {state} = scList('likes');
  if (state === 'loading') return {tracks, state: 'wait'};
  if (state === 'failed') return {tracks, state: 'failed'};
  if (!scListMore('likes')) return {tracks, state: 'end'};
  if (!wantMore) return {tracks, state: 'more'};
  return {tracks, state: moreOf('likes') && scList('likes').state === 'loading' ? 'wait' : 'failed'};
 };
}

/* A song of a Home row, or of the page behind its See all: the songs shown there follow it. Nothing more is asked for. */
export function playHomeRow(key, link) {
 const {title, tracks} = homeRow(key);
 playRowFrom(songsOf(tracks), scLink(link), {kind: 'scHome', id: 'soundcloud-home-' + key, title});
}

/* Play and Shuffle play what the page lists: with words in its filter box that is the songs that match them, as of the moment
   the button was pressed. `from` is the link of a song that was clicked instead, and `place` its row: the list goes on behind it. */
export function playPage(kind, ref, shuffle, from = null, place = 0) {
 if (!ref) return false;
 const how = {shuffle: !!shuffle, from, place};
 if (kind === 'liked') return playRun(likedRunSource(listQueryOf(SC_LIKES_KEY)), {kind: 'scLiked', id: 'soundcloud-likes', title: 'Liked songs'}, how);
 const artist = kind === 'artist';
 const query = listQueryOf((artist ? 'scSongs:' : 'scCollection:') + ref);
 const src = pageSource(kind, ref);
 return artist ? playRun(artistRunSource(ref, SC_ARTIST_TOP_ROWS, query), src, how) : playRun(collectionRunSource(ref, query), src, {...how, whole: true});
}
function pageSource(kind, ref) {
 const artist = kind === 'artist';
 const entry = artist ? providerArtistState('soundcloud', ref) : providerCollectionState('soundcloud', ref);
 const page = (artist ? entry?.artist : entry?.collection) || {};
 return {kind: artist ? 'scArtist' : page.kind === 'playlist' ? 'scPlaylist' : 'scAlbum', id: ref, title: String((artist ? page.name : page.title) || '')};
}

/* A clicked song of a page plays, and the rest of its list follows; one the page does not hold any more plays by itself. An
   album, a playlist and the liked songs go on to their end, like Play. An artist has two lists, Top songs (`top`) and Songs, and
   only the songs that the clicked one shows follow: nothing more is asked of SoundCloud. */
export function playPageFrom(kind, ref, link, top = false, place = 0) {
 const from = scLink(link);
 if (!from) return;
 if (kind === 'artist') playRowFrom(songsOf(artistSongs(ref, top)), from, pageSource(kind, ref), place);
 else if (!playPage(kind, ref, false, from, place)) playLink(from);
}
/* The songs one of an artist's two lists shows, as the page draws them (views/scArtist.js). */
function artistSongs(ref, top) {
 const entry = providerArtistState('soundcloud', ref), own = entry?.tracks || [];
 if (top) return own.slice(0, SC_ARTIST_TOP_ROWS);
 const listed = (canBrowseTracks('soundcloud') && entry?.feed?.pages || []).flatMap(page => page.tracks);
 return keeping(listQueryOf('scSongs:' + ref), entry?.artist?.name)(listed.length ? listed : own);
}
