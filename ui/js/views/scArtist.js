import {canProviderBrowse, providerArtistState, requestProviderArtist} from '../addons.js';
import {fallbackCover} from '../logic/color.js';
import {fmt, plural} from '../logic/util.js';
import {scLogoStatic, scUserLink} from '../soundcloud.js';
import {S} from '../state.js';
import {artHtml, coverTint} from '../ui/art.js';
import {esc} from '../ui/dom.js';
import {icon} from '../ui/icons.js';
import {kindLabel, registerBrowseTrack, trackRowsHtml} from './scCollection.js';
import {heartBtn, likeableSong, overflowBtn, setTint, shelfCols} from './shared.js';

/* ---------- SoundCloud artist page ----------
   Laid out like the Apple Music artist page: a soft glow from the artist picture, the round avatar, the name and the play
   button; then the latest release beside the top songs in two columns of big rows; then albums and playlists. SoundCloud's
   own logo and the profile's facts sit on one quiet line under the name. No repeated "Uploaded by" and no visible "Open on
   SoundCloud" link ("Open on SoundCloud" lives in the More / right-click context menu only). There is no Follow button:
   following needs a connected SoundCloud account.
   Pictures come from the host after the answer (`providerBrowseArt`). `data-scart` numbers each place for one, as the host
   counts: 0 is the avatar, then the tracks, then the releases. */

export const SC_ARTIST_TOP_ROWS = 6;
const personCover = id => ['avatar', ...fallbackCover(id).slice(1)];
const avatarSource = (entry, ref) => ({cover: personCover(entry.artist.id || ref), art: entry.art?.[0]});

function head(message, extra = '') {
 setTint(null);
 return '<div class="pagehead"><div><h1>SoundCloud artist</h1></div></div><div class="empty"><p role="status">' + message + '</p>' + extra + '</div>';
}

/* The big rows of Top songs, as on the Apple page. */
function topRowHtml({s, at}) {
 const playing = S.cur && S.cur.song === s.id;
 const heart = likeableSong(s) ? heartBtn(s.id, 'topheart') : '';
 const more = overflowBtn(s.title, 'topmore', ' data-song="' + esc(s.id) + '"');
 const sub = s.albumName || s.artistName;
 return '<div class="toprow' + (heart ? ' hearted' : '') + '" role="listitem"><button class="bigrow' + (playing ? ' playing' : '') + '" data-act="scBrowsePlay" data-link="' + esc(s.sc.link) + '" data-song="' + esc(s.id) + '" aria-label="Play ' + esc(s.title) + '">' +
  '<span class="bcov" data-scart="' + at + '">' + artHtml({cover: fallbackCover(s.albumName || s.title || s.id), art: s.art}) + '<span class="bplay" aria-hidden="true">' + icon('play') + '</span></span>' +
  '<span class="tx"><span class="tl ellipsis db">' + esc(s.title) + '</span><span class="ar ellipsis db">' + esc(sub) + '</span></span><span class="tm">' + esc(s.durationMs ? fmt(s.durationMs) : '') + '</span></button><span class="topacts">' + heart + more + '</span></div>';
}

const openAttrs = col => ' data-act="go" data-route="scCollection" data-id="' + esc(col.permalink) + '"';
const releaseArt = col => artHtml({cover: fallbackCover(col.id), art: col.art});

function collectionCardHtml(col) {
 const sub = [kindLabel(col.kind), col.releaseYear, col.trackCount ? plural(col.trackCount, 'song', 'songs') : ''].filter(Boolean).join(' · ');
 return '<div class="card"><button class="open" data-scart="' + col.at + '"' + openAttrs(col) + ' data-fk="sc-col-' + esc(col.permalink) + '" aria-label="Open ' + esc(col.title) + '">' + releaseArt(col) + '</button>' +
  '<button class="t"' + openAttrs(col) + ' tabindex="-1">' + esc(col.title) + '</button><span class="s">' + esc(sub) + '</span></div>';
}

/* The newest album, EP or single. A playlist stands in only for a profile with no tracks and no releases, and says so. */
function latestHtml(col) {
 const playlist = col.kind === 'playlist';
 const heading = playlist ? 'Playlist' : 'Latest release';
 const meta = playlist ? '' : [kindLabel(col.kind), col.releaseYear].filter(Boolean).join(' · ');
 const count = col.trackCount ? '<div class="s">' + esc(plural(col.trackCount, 'song', 'songs')) + '</div>' : '';
 return '<section class="latest" aria-label="' + heading + '"><div class="sechead"><h2>' + heading + '</h2></div>' +
  '<button class="open" data-scart="' + col.at + '"' + openAttrs(col) + ' data-fk="sc-latest-' + esc(col.permalink) + '" aria-label="Open ' + esc(col.title) + '">' + releaseArt(col) + '</button>' +
  (meta ? '<div class="d">' + esc(meta) + '</div>' : '') +
  '<button class="t"' + openAttrs(col) + ' tabindex="-1">' + esc(col.title) + '</button>' + count + '</section>';
}

const shelf = (title, list) => list.length
 ? '<section class="sec" aria-label="' + title + '"><div class="sechead"><h2>' + title + '</h2></div><div class="shelf" data-cols="' + shelfCols + '">' + list.map(collectionCardHtml).join('') + '</div></section>'
 : '';

/* The glow takes its colour from the avatar once the picture has been read, which is after the page was drawn. */
export function tintScArtist(rawRef) {
 const ref = scUserLink(rawRef);
 const entry = ref && providerArtistState('soundcloud', ref);
 if (entry && entry.state === 'done' && entry.artist) setTint(coverTint(avatarSource(entry, ref)), 'glow');
}

export function viewScArtist(rawRef) {
 const ref = scUserLink(rawRef);
 if (!ref) return head('That SoundCloud artist link isn\'t valid.');
 if (!canProviderBrowse('soundcloud')) return head('Turn on the SoundCloud add-on in Settings to open SoundCloud artist pages.');
 const entry = providerArtistState('soundcloud', ref) || requestProviderArtist('soundcloud', ref);
 if (!entry || entry.state === 'loading') return head('Loading SoundCloud artist...');
 if (entry.state === 'failed' || !entry.artist) return head('Could not load this SoundCloud artist.', '<button class="btn ghost" data-act="scArtistRetry" data-id="' + esc(ref) + '">Try again</button>');

 const a = entry.artist;
 const list = entry.tracks || [];
 const rows = list.map((track, i) => ({s: registerBrowseTrack(track, entry.art?.[1 + i]), at: 1 + i})).filter(row => row.s);
 const collections = (entry.collections || []).map((col, i) => ({...col, at: 1 + list.length + i, art: entry.art?.[1 + list.length + i]}));
 const releases = collections.filter(c => c.kind !== 'playlist').sort((x, y) => (+y.releaseYear || 0) - (+x.releaseYear || 0));
 const playlists = collections.filter(c => c.kind === 'playlist');
 const latest = releases[0] || (rows.length ? null : playlists[0] || null);

 const avatar = avatarSource(entry, ref);
 setTint(coverTint(avatar), 'glow');
 const playBtn = rows.length
  ? '<button class="roundbtn play" data-act="scBrowsePlay" data-link="' + esc(rows[0].s.sc.link) + '" aria-label="Play ' + esc(a.name) + '">' + icon('play') + '</button>'
  : '';
 const moreBtn = '<button class="roundbtn" data-act="scArtistMore" data-id="' + esc(ref) + '" data-name="' + esc(a.name) + '" aria-haspopup="menu" aria-expanded="false" aria-label="More options for ' + esc(a.name) + '">' + icon('more') + '</button>';
 const facts = [
  a.trackCount ? plural(a.trackCount, 'track', 'tracks') : '',
  a.followersCount ? a.followersCount.toLocaleString('en-US') + ' followers' : '',
  a.location || ''
 ].filter(Boolean).join(' · ');

 let html = '<div class="arthead" data-artist-name="' + esc(a.name) + '" data-artist-ref="' + esc(ref) + '" data-artist-source="soundcloud">' +
  '<span class="scart" data-scart="0">' + artHtml(avatar, 'avatar') + '</span>' +
  '<h1>' + esc(a.name) + '</h1>' +
  '<div class="artmeta">' + scLogoStatic() + (facts ? '<span>' + esc(facts) + '</span>' : '') + '</div>' +
  '<div class="artacts">' + playBtn + moreBtn + '</div></div>';

 if (!rows.length && !collections.length) return html + '<div class="empty"><p>No public tracks or releases found for this artist.</p></div>';

 // Top songs shows six big rows, like the Apple page; Show all swaps them for the whole list SoundCloud gave.
 const more = rows.length > SC_ARTIST_TOP_ROWS;
 const all = more && entry.all === true;
 const toggle = more ? '<button class="linkbtn" data-act="scArtistAll" data-id="' + esc(ref) + '" data-fk="sc-all" aria-expanded="' + all + '">' + (all ? 'Show less' : 'Show all') + '</button>' : '';
 const songsHead = title => '<div class="sechead"><h2>' + title + '</h2>' + toggle + '</div>';
 if (all) {
  const short = a.trackCount > rows.length ? '<p class="scmsg">Showing ' + rows.length + ' of ' + a.trackCount + ' tracks.</p>' : '';
  html += '<section class="sec scall" aria-label="Songs">' + songsHead('Songs') + trackRowsHtml(rows, a.name) + short + '</section>';
 } else if (rows.length || latest) {
  const songs = rows.length
   ? '<section aria-label="Top songs">' + songsHead('Top songs') + '<div class="topsongs" role="list">' + rows.slice(0, SC_ARTIST_TOP_ROWS).map(topRowHtml).join('') + '</div></section>'
   : '';
  html += '<div class="artgrid' + (latest && songs ? '' : ' solo') + '">' + (latest ? latestHtml(latest) : '') + songs + '</div>';
 }

 // The playlist standing in as the latest release is not listed a second time.
 return html + shelf('Albums and EPs', releases) + shelf('Playlists', playlists.filter(c => c !== latest));
}
