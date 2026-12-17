import {artistName} from '../state.js';
import {esc} from './dom.js';

/* The artist of a song as page HTML: a link to the library artist, a link to the Apple Music artist page when the host named
   one for this Apple song, else plain text. The artist id of an Apple song comes from the host and is checked on arrival. */
export function artistLinkHtml(s) {
 if (!s) return '';
 if (s.artistId) return '<button class="textlink" data-act="go" data-route="artist" data-id="' + esc(s.artistId) + '">' + esc(artistName(s)) + '</button>';
 if (s.apple && s.appleArtistId && artistName(s)) return '<button class="textlink" data-act="go" data-route="appleArtist" data-id="' + esc(s.appleArtistId) + '">' + esc(artistName(s)) + '</button>';
 return esc(artistName(s));
}
