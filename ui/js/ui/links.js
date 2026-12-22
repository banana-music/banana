import {canProviderBrowse} from '../addons.js';
import {creditSegments, guestCredit} from '../logic/artistCredits.js';
import {scArtistFromTrack, scSetOwner} from '../soundcloud.js';
import {addonSong, album, albumTitle, artist, artistName} from '../state.js';
import {esc} from './dom.js';

export const appleLink = (id, text) => '<button class="textlink" data-act="go" data-route="appleArtist" data-id="' + esc(id) + '">' + esc(text) + '</button>';
export const spotifyArtistLink = (id, text) => '<button class="textlink" data-act="go" data-route="spotifyArtist" data-id="' + esc(id) + '" data-artist-name="' + esc(text) + '">' + esc(text) + '</button>';

/* The artist of a song as page HTML: a link to the library artist, links to the Apple Music or Spotify artist pages the host
   named for this song (each credited name opens its own artist; see creditSegments), a SoundCloud artist page link when the
   SoundCloud browse add-on is on, else plain text. */
export function artistLinkHtml(s) {
 if (!s) return '';
 const local = localCredit(s);
 if (local) return '<button class="textlink" data-act="go" data-route="artist" data-id="' + esc(s.artistId) + '">' + esc(local[0]) + '</button>' + esc(local[1]);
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

/* The album of a song as page HTML: a link to the library album, or to the Apple Music album the host named for this song,
   else plain text. */
export function albumLinkHtml(s) {
 const name = albumTitle(s);
 if (!name) return '';
 const al = album(s.albumId);
 if (al) return '<button class="textlink" data-act="go" data-route="album" data-id="' + esc(al.id) + '">' + esc(al.title) + '</button>';
 return s.apple && s.appleAlbum ? '<button class="textlink" data-act="appleAlbum" data-id="' + esc(s.id) + '">' + esc(name) + '</button>' : esc(name);
}

/* The owner of a SoundCloud album or playlist as page HTML. The set's own address starts with its owner's profile, so that is
   the page the name opens. Without the add-on, or a set address, it is plain text. */
export function scOwnerHtml(name, setLink) {
 const ref = canProviderBrowse('soundcloud') ? scSetOwner(setLink) : null;
 if (!ref || !name) return esc(name);
 return '<button class="textlink" data-act="go" data-route="scArtist" data-id="' + esc(ref) + '" data-artist-name="' + esc(name) + '" data-artist-ref="' + esc(ref) + '" data-artist-source="soundcloud">' + esc(name) + '</button>';
}

/* The part of a library song's artist line that opens its library artist, and the plain text after it: the whole name, or
   the album artist before the guests. A compilation performer has no library page, so there is none. */
export function localCredit(s) {
 if (!s.artistId) return null;
 if (!s.performer) return [artistName(s), ''];
 const main = artist(s.artistId)?.name;
 return guestCredit(s.performer, main) ? [s.performer.slice(0, main.length), s.performer.slice(main.length)] : null;
}

/* The credited artists the host named for an Apple song, [{id, name|null}], or none. */
export const appleCredits = s => s && s.apple && Array.isArray(s.appleArtists) ? s.appleArtists : [];
/* The credited artists of a Spotify add-on song, [{id, name}], while the add-on has pages for them. Without it the names stay
   plain text, so no link leads nowhere. */
export const spotifyCredits = s => s && addonSong(s) && Array.isArray(s.addonArtists) && canProviderBrowse('spotify') ? s.addonArtists : [];
/* A short key of those credits, so a redraw happens when they change. */
const keyOf = list => list.map(c => c.id + '=' + (c.name || '')).join('|');
export const appleCreditKey = s => keyOf(appleCredits(s)) + (s && s.apple && s.appleAlbum ? '|' + s.appleAlbum.id : '');
export const spotifyCreditKey = s => keyOf(spotifyCredits(s));
