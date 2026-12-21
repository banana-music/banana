import {canProviderBrowse} from '../addons.js';
import {creditSegments} from '../logic/artistCredits.js';
import {scArtistFromTrack} from '../soundcloud.js';
import {artistName} from '../state.js';
import {esc} from './dom.js';

const appleLink = (id, text) => '<button class="textlink" data-act="go" data-route="appleArtist" data-id="' + esc(id) + '">' + esc(text) + '</button>';

/* The artist of a song as page HTML: a link to the library artist, links to the Apple Music artist pages the host named for
   this Apple song (each credited name opens its own artist; see creditSegments), a SoundCloud artist page link when the
   SoundCloud browse add-on is on, else plain text. */
export function artistLinkHtml(s) {
 if (!s) return '';
 if (s.artistId) return '<button class="textlink" data-act="go" data-route="artist" data-id="' + esc(s.artistId) + '">' + esc(artistName(s)) + '</button>';
 const credits = appleCredits(s);
 if (credits.length && artistName(s)) return creditSegments(artistName(s), credits).map(p => p.id ? appleLink(p.id, p.text) : esc(p.text)).join('');
 if (s.sc && artistName(s)) {
  const ref = canProviderBrowse('soundcloud') ? scArtistFromTrack(s.sc.link) : null;
  if (ref) return '<button class="textlink" data-act="go" data-route="scArtist" data-id="' + esc(ref) + '" data-artist-name="' + esc(artistName(s)) + '" data-artist-ref="' + esc(ref) + '" data-artist-source="soundcloud">' + esc(artistName(s)) + '</button>';
  return '<span data-artist-name="' + esc(artistName(s)) + '" data-artist-source="soundcloud">' + esc(artistName(s)) + '</span>';
 }
 return esc(artistName(s));
}

/* The credited artists the host named for an Apple song, [{id, name|null}], or none. */
export const appleCredits = s => s && s.apple && Array.isArray(s.appleArtists) ? s.appleArtists : [];
/* A short key of those credits, so a redraw happens when they change. */
export const appleCreditKey = s => appleCredits(s).map(c => c.id + '=' + (c.name || '')).join('|');
