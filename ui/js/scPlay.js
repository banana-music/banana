import {canBrowseTracks, feedHasMore, providerArtistState, providerCollectionState, providerFeedState, requestProviderArtistTracks} from './addons.js';
import {scLink} from './logic/clean.js';
import {playRun} from './soundcloud.js';
import {SC_ARTIST_TOP_ROWS} from './views/scArtist.js';

/* What Play and Shuffle on a SoundCloud artist or release page queue. The page is read when the button is pressed and
   again whenever the run asks for more, so songs that were still loading when it started are queued too. */

const linkOf = track => scLink(track && track.identity && track.identity.soundCloud);
const linksOf = tracks => (Array.isArray(tracks) ? tracks : []).map(linkOf).filter(Boolean);

/* The artist's top songs first, then the whole song list from the first song on, each song once (the run drops repeats). A
   list that is paged asks for its next page when the run needs more; an add-on that cannot list every song gives what its
   artist answer held. */
export function artistRunSource(ref, top = SC_ARTIST_TOP_ROWS) {
 // `wantMore` is whether the run is short of songs: the next page is asked for only then, so a long list is paged in as it plays.
 return (wantMore = true) => {
  const entry = providerArtistState('soundcloud', ref);
  if (!entry || entry.state !== 'done') return {links: [], state: 'end'};
  const own = linksOf(entry.tracks);
  if (!canBrowseTracks('soundcloud')) return {links: own, state: 'end'};
  let feed = providerFeedState('soundcloud', ref);
  if (!feed || feed.state === 'idle') feed = requestProviderArtistTracks('soundcloud', ref) || feed;
  if (!feed) return {links: own, state: 'failed'};
  const listed = feed.pages.flatMap(page => linksOf(page.tracks));
  // A first page that never came leaves the answer's own tracks as the whole list.
  if (feed.state === 'failed') return {links: listed.length ? own.slice(0, top).concat(listed) : own, state: 'failed'};
  const links = own.slice(0, top).concat(listed);
  if (feed.state === 'loading') return {links, state: 'wait'};
  if (feedHasMore(feed)) {
   if (!wantMore) return {links, state: 'more'};
   const asked = requestProviderArtistTracks('soundcloud', ref);
   return {links, state: asked && asked.state === 'loading' ? 'wait' : 'failed'};
  }
  return {links, state: 'end'};
 };
}

/* The songs of a release the page holds. */
export function collectionRunSource(ref) {
 return () => {
  const entry = providerCollectionState('soundcloud', ref);
  return {links: linksOf(entry && entry.tracks), state: 'end'};
 };
}

export function playPage(kind, ref, shuffle) {
 if (!ref) return false;
 return playRun(kind === 'artist' ? artistRunSource(ref) : collectionRunSource(ref), {shuffle: !!shuffle});
}
