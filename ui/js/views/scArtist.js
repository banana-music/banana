import {canBrowseTracks, canProviderBrowse, feedHasMore, providerArtistState, requestProviderArtist, requestProviderArtistTracks} from '../addons.js';
import {fallbackCover} from '../logic/color.js';
import {listQueryOf} from '../logic/listTools.js';
import {fmt, plural} from '../logic/util.js';
import {scLogoStatic, scUserLink} from '../soundcloud.js';
import {S} from '../state.js';
import {artHtml, coverTint} from '../ui/art.js';
import {esc} from '../ui/dom.js';
import {icon} from '../ui/icons.js';
import {serviceArtistHeader} from './artistHeader.js';
import {feedRowsOf, kindLabel, pagedFootHtml, registerBrowseTrack, songListHtml} from './scCollection.js';
import {heartBtn, likeableSong, overflowBtn, setTint, shelfCols} from './shared.js';

/* ---------- SoundCloud artist page ----------
   Laid out like the Apple Music artist page: the shared header (artistHeader.js) with the profile's own banner, or without
   one a soft glow from the artist picture and the round avatar, then the name and the play button; then the latest release beside the top songs in two columns of big rows; then albums, singles and EPs, and playlists, and last every
   song the artist uploaded, newest first, a page at a time (a song need not be on any release, so this is the only place
   that shows them all). SoundCloud's own logo and the profile's facts sit on one quiet line under the name. No repeated
   "Uploaded by" and no visible "Open on SoundCloud" link ("Open on SoundCloud" lives in the More / right-click context menu
   only). There is no Follow button: following needs a connected SoundCloud account.
   Pictures come from the host after the answer (`providerBrowseArt`). `data-scart` numbers each place for one, as the host
   counts: 0 is the avatar, then the tracks, then the releases, and after them the profile's banner. A page of the song list names its places `p<query>.<n>`. */

export const SC_ARTIST_TOP_ROWS = 6;
/* How many pages of the song list are asked for unprompted while none has held a song. */
const EMPTY_PAGES_ON_OWN = 3;
/* For songs SoundCloud lists and will not play here. It names no reason: the page is not told one. */
export const SC_HELD_BACK = 'SoundCloud doesn\'t let these songs play here.';
const personCover = id => ['avatar', ...fallbackCover(id).slice(1)];
const avatarSource = (entry, ref) => ({cover: personCover(entry.artist.id || ref), art: entry.art?.[0]});

function head(message, extra = '') {
 setTint(null);
 return '<div class="pagehead"><div><h1>SoundCloud artist</h1></div></div><div class="empty"><p role="status">' + message + '</p>' + extra + '</div>';
}

/* The big rows of Top songs, as on the Apple page. */
function topRowHtml({s, at}, ref) {
 const playing = S.cur && S.cur.song === s.id;
 const heart = likeableSong(s) ? heartBtn(s.id, 'topheart') : '';
 const more = overflowBtn(s.title, 'topmore', ' data-song="' + esc(s.id) + '"');
 const sub = s.albumName || s.artistName;
 return '<div class="toprow' + (heart ? ' hearted' : '') + '" role="listitem"><button class="bigrow' + (playing ? ' playing' : '') + '" data-act="scBrowsePlay" data-kind="artist" data-top="1" data-id="' + esc(ref) + '" data-link="' + esc(s.sc.link) + '" data-song="' + esc(s.id) + '" aria-label="Play ' + esc(s.title) + '">' +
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

/* The songs below the releases. An add-on that can list every track (`browseTracks`) fills it a page at a time, and the first page
   is asked for as the page opens. One that cannot (an older release), or whose first page failed, shows the tracks its artist
   answer held, which may be only some of them, and says so. */
function songsHtml(entry, a, rows, ref) {
 const feed = canBrowseTracks('soundcloud') ? entry.feed : null;
 const key = 'scSongs:' + ref;
 const section = (list, foot) => '<section class="sec scall" aria-label="Songs"><div class="sechead"><h2>Songs</h2></div>' + list + foot + '</section>';
 if (feed) {
  const feedRows = feedRowsOf(feed);
  // SoundCloud's pages can be empty of songs and name a next one, so a few are read on before a button is offered. A page
  // that failed stops this.
  if (!feedRows.length && feed.state === 'ready' && feedHasMore(feed) && feed.pages.length <= EMPTY_PAGES_ON_OWN) requestProviderArtistTracks('soundcloud', ref);
  // A first page that failed leaves the artist answer's own tracks, so the list is never empty because of a failure alone.
  const shown = feedRows.length ? feedRows : feed.state === 'failed' && rows.length > SC_ARTIST_TOP_ROWS ? rows : [];
  const more = feedHasMore(feed);
  // The filter looks through the whole list, so while words are typed the rest of the pages are asked for as well.
  if (more && feed.state === 'ready' && listQueryOf(key).trim()) requestProviderArtistTracks('soundcloud', ref);
  const list = shown.length ? songListHtml(key, 'songs by ' + a.name, shown, a.name, {page: ['artist', ref]}) : '';
  const foot = pagedFootHtml({feed, count: shown.length, have: feedRows.length, total: a.trackCount || 0, ref, unit: 'tracks'});
  return list || foot ? section(list, foot) : '';
 }
 if (rows.length <= SC_ARTIST_TOP_ROWS) return '';
 // While words are typed, the list is searched, so it says plainly that only the songs it holds can be.
 const searching = !!listQueryOf(key).trim();
 const short = a.trackCount > rows.length ? '<p class="scmsg" role="status">' + (searching ? 'Only ' + rows.length + ' of ' + a.trackCount + ' songs can be searched here.' : 'Showing ' + rows.length + ' of ' + a.trackCount + ' tracks.') + '</p>' : '';
 return section(songListHtml(key, 'songs by ' + a.name, rows, a.name, {page: ['artist', ref]}), short);
}

/* The glow takes its colour from the avatar once the picture has been read, which is after the page was drawn. A wide header
   has none. */
let plainArtist = null;
export function tintScArtist(rawRef) {
 const ref = scUserLink(rawRef);
 const entry = ref && providerArtistState('soundcloud', ref);
 if (plainArtist === ref && entry && entry.state === 'done' && entry.artist) setTint(coverTint(avatarSource(entry, ref)), 'glow');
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
 const rows = list.map((track, i) => ({s: registerBrowseTrack(track, entry.art?.[1 + i], entry.dates?.[i]), at: 1 + i})).filter(row => row.s);
 const collections = (entry.collections || []).map((col, i) => ({...col, at: 1 + list.length + i, art: entry.art?.[1 + list.length + i]}));
 const releases = collections.filter(c => c.kind !== 'playlist').sort((x, y) => (+y.releaseYear || 0) - (+x.releaseYear || 0));
 const playlists = collections.filter(c => c.kind === 'playlist');
 const latest = releases[0] || (rows.length ? null : playlists[0] || null);

 const avatar = avatarSource(entry, ref);
 // The song list is asked for here, before anything else decides the page is empty: an artist may have releases and a song list
 // and no top songs. The first page is asked for once, as the page opens; the button asks for each page after it.
 if (!entry.feed) requestProviderArtistTracks('soundcloud', ref);
 const songs = songsHtml(entry, a, rows, ref);
 // Whether every list has been read to its end and held no song. A list that failed or was cut short does not count.
 const feed = canBrowseTracks('soundcloud') ? entry.feed : null;
 const noSongs = !rows.length && (feed ? feed.state === 'ready' && !feed.next && !feed.partial && !feedRowsOf(feed).length : !canBrowseTracks('soundcloud'));
 const heldBack = noSongs && !collections.length && a.trackCount > 0;
 // Play queues the top songs and then every song; Shuffle mixes them. Either needs a song to start from.
 const playable = !noSongs && (rows.length > 0 || !!entry.feed);
 const playBtn = playable
  ? '<button class="roundbtn" data-act="scRun" data-kind="artist" data-id="' + esc(ref) + '" data-shuffle="1" aria-label="Shuffle ' + esc(a.name) + '">' + icon('shuffle') + '</button>' +
   '<button class="roundbtn play" data-act="scRun" data-kind="artist" data-id="' + esc(ref) + '" aria-label="Play ' + esc(a.name) + '">' + icon('play') + '</button>'
  : '';
 const moreBtn = '<button class="roundbtn" data-act="scArtistMore" data-id="' + esc(ref) + '" data-name="' + esc(a.name) + '" aria-haspopup="menu" aria-expanded="false" aria-label="More options for ' + esc(a.name) + '">' + icon('more') + '</button>';
 const facts = [
  a.trackCount && !heldBack ? plural(a.trackCount, 'track', 'tracks') : '',
  a.followersCount ? a.followersCount.toLocaleString('en-US') + ' followers' : '',
  a.location || ''
 ].filter(Boolean).join(' · ');

 const {plain, html: header} = serviceArtistHeader('soundcloud', ref, entry, {
  name: a.name, attrs: ' data-artist-name="' + esc(a.name) + '" data-artist-ref="' + esc(ref) + '" data-artist-source="soundcloud"',
  avatar: '<span class="scart" data-scart="0">' + artHtml(avatar, 'avatar') + '</span>',
  meta: scLogoStatic() + (facts ? '<span>' + esc(facts) + '</span>' : ''), actions: playBtn + moreBtn
 });
 plainArtist = plain ? ref : null;
 setTint(plain ? coverTint(avatar) : null, 'glow');
 let html = header;

 if (!rows.length && !collections.length && !songs) return html + '<div class="empty"><p>' + (heldBack ? SC_HELD_BACK : 'No public tracks or releases found for this artist.') + '</p></div>';

 // Top songs shows six big rows, like the Apple page. Every song is in the list below the releases.
 if (rows.length || latest) {
  const top = rows.length
   ? '<section aria-label="Top songs"><div class="sechead"><h2>Top songs</h2></div><div class="topsongs" role="list">' + rows.slice(0, SC_ARTIST_TOP_ROWS).map(row => topRowHtml(row, ref)).join('') + '</div></section>'
   : '';
  html += '<div class="artgrid' + (latest && top ? '' : ' solo') + '">' + (latest ? latestHtml(latest) : '') + top + '</div>';
 }

 // The playlist standing in as the latest release is not listed a second time.
 return html + shelf('Albums', releases.filter(c => c.kind === 'album')) + shelf('Singles and EPs', releases.filter(c => c.kind !== 'album')) + shelf('Playlists', playlists.filter(c => c !== latest)) + songs;
}
