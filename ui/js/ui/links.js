import {canProviderBrowse} from '../addons.js';
import {creditSegments} from '../logic/artistCredits.js';
import {scArtistFromTrack} from '../soundcloud.js';
import {addonSong, artistName} from '../state.js';
import {esc} from './dom.js';

const appleLink = (id, text) => '<button class="textlink" data-act="go" data-route="appleArtist" data-id="' + esc(id) + '">' + esc(text) + '</button>';
export const spotifyArtistLink = (id, text) => '<button class="textlink" data-act="go" data-route="spotifyArtist" data-id="' + esc(id) + '" data-artist-name="' + esc(text) + '">' + esc(text) + '</button>';

/* The artist of a song as page HTML: a link to the library artist, links to the Apple Music or Spotify artist pages the host
   named for this song (each credited name opens its own artist; see creditSegments), a SoundCloud artist page link when the
   SoundCloud browse add-on is on, else plain text. */
export function artistLinkHtml(s) {
 if (!s) return '';
 if (s.artistId && !s.performer) return '<button class="textlink" data-act="go" data-route="artist" data-id="' + esc(s.artistId) + '">' + esc(artistName(s)) + '</button>';
 const credits = appleCredits(s);
 if (credits.length && artistName(s)) return creditSegments(artistName(s), credits).map(p => p.id ? appleLink(p.id, p.text) : esc(p.text)).join('');
 const spotify = spotifyCredits(s);
 if (spotify.length && artistName(s)) return creditSegments(artistName(s), spotify).map(p => p.id ? spotifyArtistLink(p.id, p.text) : esc(p.text)).join('');
 if (s.sc && artistName(s)) {
  const ref = canProviderBrowse('soundcloud') ? scArtistFromTrack(s.sc.link) : null;
  if (ref) return '<button class="textlink" data-act="go" data-route="scArtist" data-id="' + esc(ref) + '" data-artist-name="' + esc(artistName(s)) + '" data-artist-ref="' + esc(ref) + '" data-artist-source="soundcloud">' + esc(artistName(s)) + '</button>';
  return '<span data-artist-name="' + esc(artistName(s)) + '" data-artist-source="soundcloud">' + esc(artistName(s)) + '</span>';
 }
 return esc(artistName(s));
}

/* The credited artists the host named for an Apple song, [{id, name|null}], or none. */
export const appleCredits = s => s && s.apple && Array.isArray(s.appleArtists) ? s.appleArtists : [];
/* The credited artists of a Spotify add-on song, [{id, name}], while the add-on has pages for them. Without it the names stay
   plain text, so no link leads nowhere. */
export const spotifyCredits = s => s && addonSong(s) && Array.isArray(s.addonArtists) && canProviderBrowse('spotify') ? s.addonArtists : [];
/* A short key of those credits, so a redraw happens when they change. */
const keyOf = list => list.map(c => c.id + '=' + (c.name || '')).join('|');
export const appleCreditKey = s => keyOf(appleCredits(s));
export const spotifyCreditKey = s => keyOf(spotifyCredits(s));
