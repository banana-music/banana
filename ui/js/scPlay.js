import {canBrowseTracks, feedHasMore, providerArtistState, providerCollectionState, providerFeedState, requestProviderArtistTracks} from './addons.js';
import {scLink} from './logic/clean.js';
import {filterListItems, listQueryOf} from './logic/listTools.js';
import {playRun, queueRun} from './soundcloud.js';
import {SC_ARTIST_TOP_ROWS} from './views/scArtist.js';
import {moreOf, scItems, scList, scListMore} from './scLibrary.js';
import {songFilterText} from './views/scCollection.js';
import {SC_LIKES_KEY} from './views/scLibrary.js';

/* What Play and Shuffle on a SoundCloud artist or release page queue. The page is read when the button is pressed and
   again whenever the run asks for more, so songs that were still loading when it started are queued too. */

const linkOf = track => scLink(track && track.identity && track.identity.soundCloud);
const linksOf = tracks => (Array.isArray(tracks) ? tracks : []).map(linkOf).filter(Boolean);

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

/* The songs of a release, in its own order: the ones its answer held (50), then the rest from the pages of its song list, when
   the add-on has them and the release has more than the answer held. An add-on that cannot page a release gives the songs the
   answer held, and the page says that is not all of them. */
export const collectionRunSource = (ref, query = '') => pagedRunSource({
 ref,
 query,
 entryOf: providerCollectionState,
 // The songs of a release come from different uploaders, so every song's uploader counts, as in the list.
 ownerOf: () => null,
 pagedOf: entry => (entry.collection && entry.collection.trackCount || 0) > (entry.tracks || []).length,
 headOf: own => own
});

function pagedRunSource({ref, query, entryOf, ownerOf, pagedOf, headOf}) {
 const filtered = !!String(query || '').trim();
 // `wantMore` is whether the run is short of songs: the next page is asked for only then, so a long list is paged in as it plays.
 return (wantMore = true) => {
  const entry = entryOf('soundcloud', ref);
  if (!entry || entry.state !== 'done') return {links: [], state: 'end'};
  const keep = keeping(query, ownerOf(entry));
  const own = linksOf(keep(entry.tracks));
  if (!canBrowseTracks('soundcloud') || !pagedOf(entry)) return {links: own, state: 'end'};
  let feed = providerFeedState('soundcloud', ref);
  if (!feed || feed.state === 'idle') feed = requestProviderArtistTracks('soundcloud', ref) || feed;
  if (!feed) return {links: own, state: 'failed'};
  const listed = feed.pages.flatMap(page => linksOf(keep(page.tracks)));
  const first = headOf(own, filtered);
  // A first page that never came leaves the answer's own tracks as the whole list.
  if (feed.state === 'failed') return {links: listed.length ? first.concat(listed) : own, state: 'failed'};
  const links = first.concat(listed);
  if (feed.state === 'loading') return {links, state: 'wait'};
  if (feedHasMore(feed)) {
   if (!wantMore) return {links, state: 'more'};
   const asked = requestProviderArtistTracks('soundcloud', ref);
   return {links, state: asked && asked.state === 'loading' ? 'wait' : 'failed'};
  }
  return {links, state: 'end'};
 };
}

/* Add to queue on a release takes what the page lists, the same songs Play would. */
export function queuePage(ref) {
 if (ref) queueRun(collectionRunSource(ref, listQueryOf('scCollection:' + ref)));
}

/* The signed-in account's liked songs, newest first, a page at a time while the run needs more. */
export function likedRunSource(query = '') {
 return (wantMore = true) => {
  const links = linksOf(keeping(query, null)(scItems('likes').map(({item}) => item)));
  const {state} = scList('likes');
  if (state === 'loading') return {links, state: 'wait'};
  if (state === 'failed') return {links, state: 'failed'};
  if (!scListMore('likes')) return {links, state: 'end'};
  if (!wantMore) return {links, state: 'more'};
  return {links, state: moreOf('likes') && scList('likes').state === 'loading' ? 'wait' : 'failed'};
 };
}

/* Play and Shuffle play what the page lists: with words in its filter box that is the songs that match them, as of the moment
   the button was pressed. */
export function playPage(kind, ref, shuffle) {
 if (!ref) return false;
 if (kind === 'liked') return playRun(likedRunSource(listQueryOf(SC_LIKES_KEY)), {shuffle: !!shuffle});
 const artist = kind === 'artist';
 const query = listQueryOf((artist ? 'scSongs:' : 'scCollection:') + ref);
 return playRun(artist ? artistRunSource(ref, SC_ARTIST_TOP_ROWS, query) : collectionRunSource(ref, query), {shuffle: !!shuffle});
}
