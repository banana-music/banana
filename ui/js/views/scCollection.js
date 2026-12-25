import {canBrowseTracks, canProviderBrowse, feedCapped, feedHasMore, providerCollectionState, requestProviderArtistTracks, requestProviderCollection} from '../addons.js';
import {fallbackCover} from '../logic/color.js';
import {listQueryOf, normalizeListValue} from '../logic/listTools.js';
import {dateHeading, dateLabel} from '../logic/trackDates.js';
import {fmt, fmtTotal, plural} from '../logic/util.js';
import {scLink, scLogoStatic, scSetLink, scUserLink} from '../soundcloud.js';
import {Lib, S} from '../state.js';
import {artHtml, coverTint} from '../ui/art.js';
import {esc} from '../ui/dom.js';
import {artistLinkHtml} from '../ui/links.js';
import {MARK_SMALL, SERVICE_PATHS, icon} from '../ui/icons.js';
import {arrangeListFor, listEmptyHtml, listToolbarHtml} from './listControls.js';
import {SC_HELD_BACK} from './scArtist.js';
import {heartBtn, likeableSong, overflowBtn, setTint} from './shared.js';

/* The header cover: SoundCloud's picture once the host has sent it. */
const coverSource = (entry, ref) => ({cover: fallbackCover(entry.collection.id || ref), art: entry.art?.[0]});

export function tintScCollection(rawRef) {
 const ref = scSetLink(rawRef);
 const entry = ref && providerCollectionState('soundcloud', ref);
 if (entry && entry.state === 'done' && entry.collection) setTint(coverTint(coverSource(entry, ref)));
}

/* ---------- SoundCloud album and playlist page ----------
   Reuses the album page header (.colhead) and standard song rows (.findRows.full). Shows the uploader/artist once with
   a link to their SoundCloud artist page, SoundCloud mark, no repeated "Uploaded by", and no visible "Open on
   SoundCloud" link ("Open on SoundCloud" lives in right-click and More menus only). */

function scMarkHtml(size = 13) {
 return '<span class="findLogos" role="img" aria-label="SoundCloud"><svg viewBox="0 0 24 24" width="' + size + '" height="' + size + '" fill="currentColor" aria-hidden="true">' + SERVICE_PATHS.soundcloud + '</svg></span>';
}

export function kindLabel(kind) {
 if (kind === 'album') return 'Album';
 if (kind === 'ep') return 'EP';
 if (kind === 'single') return 'Single';
 return 'Playlist';
}

/* The page's song for a track of an artist or release page, with its day when the add-on knew it, and its picture once the
   host has sent it. */
export function registerBrowseTrack(track, art, date) {
 const link = scLink(track?.identity?.soundCloud);
 const title = typeof track?.title === 'string' ? track.title.trim() : '';
 const artist = typeof track?.artist === 'string' ? track.artist.trim() : '';
 if (!link || !title || !artist) return null;
 const id = 'sc.browse.' + link;
 const s = Lib.songs.get(id) || {id, transient: true};
 Object.assign(s, {
  transient: true,
  providerSearch: true,
  providerSource: 'soundcloud',
  title,
  artistName: artist,
  albumName: typeof track.album === 'string' ? track.album.trim() : '',
  durationMs: Number.isFinite(+(track.durationMs ?? track.duration_ms)) ? Math.max(0, Math.round(+(track.durationMs ?? track.duration_ms))) : 0,
  identity: {soundCloud: link},
  art: art || s.art || null,
  date: date || s.date || null,
  sc: {link, sound: null}
 });
 Lib.songs.set(id, s);
 return s;
}

/* The song rows of a release, and of an artist's whole list. `rows` holds each song and its place for a picture.
   `hearts` is false for a list that is SoundCloud's own likes, where a Banana heart would say something else.
   `owner` is the artist whose page this is: a release lists every song's uploader (releases mix uploaders), while an artist's
   own list names one only when it is someone else. The Album column shows only when some song has an album, which a
   SoundCloud track seldom has. Without one, that column holds the day of each song when some song has a day.
   `page` is the page the list belongs to, as [kind, id]: a click plays on through its list (see scPlay.js).
   `first` is the number of the first row. `homeRow` names the Home row a list belongs to: a click plays on through it, and there
   is no third column, because the few songs with an album would leave it nearly empty. */
export function trackRowsHtml(rows, owner, first = 1, {hearts = true, homeRow = '', page = ['', '']} = {}) {
 if (!rows.length) return '<div class="empty"><p>No public tracks found in this release.</p></div>';
 const album = rows.some(({s}) => s.albumName), column = homeRow ? '' : album ? 'Album' : dateHeading(rows.map(({s}) => s.date));
 const play = homeRow ? 'data-act="scHomePlay" data-row="' + esc(homeRow) + '"' : 'data-act="scBrowsePlay" data-kind="' + page[0] + '" data-id="' + esc(page[1]) + '"';
 const head = '<div class="findRow findHead"><span>#</span><span>Title</span>' + (column ? '<span class="findAlbum">' + column + '</span>' : '') + '<span>Time</span></div>';
 const body = rows.map(({s, at}, i) => {
  const playing = S.cur && S.cur.song === s.id;
  const heart = hearts && likeableSong(s) ? heartBtn(s.id) : '';
  const more = overflowBtn(s.title);
  const acts = heart + more;
  const showArtist = s.artistName && (owner === null || s.artistName !== owner) ? artistLinkHtml(s) : '';
  return '<div class="findRow' + (playing ? ' playing' : '') + '" data-song="' + esc(s.id) + '">' +
   '<button class="findNum" aria-label="Play ' + esc(s.title) + '" ' + play + ' data-place="' + i + '" data-link="' + esc(s.sc.link) + '"><span>' + (first + i) + '</span>' + MARK_SMALL + icon('play') + '</button>' +
   '<div class="findTrack" data-scart="' + at + '">' + artHtml({cover: fallbackCover(s.albumName || s.title || s.id), art: s.art}) +
   '<div><button class="ellipsis" ' + play + ' data-place="' + i + '" data-link="' + esc(s.sc.link) + '">' + esc(s.title) + '</button>' +
   (showArtist ? '<span class="findMeta">' + scMarkHtml(12) + '<span class="ellipsis">' + showArtist + '</span></span>' : '') +
   '</div></div>' +
   (column ? '<span class="findAlbum ellipsis">' + esc(album ? s.albumName : dateLabel(s.date)) + '</span>' : '') +
   '<span>' + esc(s.durationMs ? fmt(s.durationMs) : '') + '</span>' +
   (acts ? '<span class="findacts">' + acts + '</span>' : '') +
   '</div>';
 }).join('');
 return '<div class="findRows full' + (column ? '' : ' noalbum') + '">' + head + body + '</div>';
}

/* What the filter box looks at in a song: its title, its uploader when that is not the page's own artist (typing the artist's
   name would otherwise match every song), and its album. Play and Shuffle read the same words, so they play what is listed. */
export const songFilterText = (title, artist, album, owner) => [title, normalizeListValue(artist) === normalizeListValue(owner) ? '' : artist, album].filter(Boolean).join(' ');

/* The song rows under a filter box, as on an Apple album. The box filters the songs the page holds, by title, uploader and
   album; `key` names this list so its words are kept while the page redraws. */
export function songListHtml(key, label, rows, owner, opts) {
 if (!rows.length) return trackRowsHtml(rows, owner);
 const info = arrangeListFor(key, rows, {textOf: ({s}) => songFilterText(s.title, s.artistName, s.albumName, owner)});
 return listToolbarHtml(key, label, info, false, opts?.counted) + (info.items.length ? trackRowsHtml(info.items, owner, 1, opts) : listEmptyHtml(key, info.query, label));
}

/* The rows of a list of songs that comes a page at a time (every track of an artist, or every song of a release). */
export const feedRowsOf = feed => feed.pages.flatMap(page => page.tracks.map((track, i) => ({s: registerBrowseTrack(track, page.art[1 + i], page.dates?.[i]), at: 'p' + page.answered + '.' + (1 + i)}))).filter(row => row.s);

/* What is said, or offered, under such a list: that more is on its way, that it failed (and a way to try again), how many are
   shown of how many, a button for the next page, or that the list stops short on purpose. `count` is the rows shown, `have` the
   rows that came a page at a time, `total` what the page says it holds, and `unit` what to call them. */
export function pagedFootHtml({feed, count, have, total, ref, unit}) {
 const retry = '<button class="linkbtn" data-act="scArtistSongs" data-id="' + esc(ref) + '" data-fk="sc-songs">Try again</button>';
 if (feed.state === 'loading') return '<p class="scmsg" role="status">' + (count ? 'Loading more songs...' : 'Loading songs...') + '</p>';
 if (feed.state === 'failed') return '<p class="scmsg" role="status">Could not load ' + (have ? 'more' : 'all') + ' songs. ' + retry + '</p>';
 if (feedHasMore(feed)) {
  const left = total > count && count ? '<p class="scmsg">Showing ' + count + ' of ' + total + ' ' + unit + '.</p>' : '';
  return left + '<button class="btn ghost scmore" data-act="scArtistSongs" data-id="' + esc(ref) + '" data-fk="sc-songs">Show more songs</button>';
 }
 // The list stops at the page limit on purpose; saying so is better than a button that does nothing.
 if (feedCapped(feed) && count) return '<p class="scmsg" role="status">Showing the first ' + count.toLocaleString('en-US') + (total > count ? ' of ' + total.toLocaleString('en-US') : '') + ' songs.</p>';
 if (feed.partial) return '<p class="scmsg" role="status">Some songs could not be listed.</p>';
 return '';
}

/* A release the add-on counts no playable song in. An album without any song at all does not happen, so its songs are held
   back; a playlist may also simply be empty, so its line holds for both. */
const noSongsHtml = kind => '<div class="empty"><p>' + (kind === 'playlist' ? 'No songs here can play.' : SC_HELD_BACK) + '</p></div>';

export function viewScCollection(rawRef) {
 const ref = scSetLink(rawRef);
 if (!ref) {
  setTint(null);
  return '<div class="pagehead"><div><h1>SoundCloud release</h1></div></div><div class="empty"><p role="status">That SoundCloud album or playlist link isn\'t valid.</p></div>';
 }
 if (!canProviderBrowse('soundcloud')) {
  setTint(null);
  return '<div class="pagehead"><div><h1>SoundCloud release</h1></div></div><div class="empty"><p role="status">Turn on the SoundCloud add-on in Settings to open SoundCloud albums and playlists.</p></div>';
 }
 const entry = providerCollectionState('soundcloud', ref) || requestProviderCollection('soundcloud', ref);
 if (!entry || entry.state === 'loading') {
  setTint(null);
  return '<div class="pagehead"><div><h1>SoundCloud release</h1></div></div><div class="empty"><p role="status">Loading from SoundCloud...</p></div>';
 }
 if (entry.state === 'failed' || !entry.collection) {
  setTint(null);
  return '<div class="pagehead"><div><h1>SoundCloud release</h1></div></div><div class="empty"><p role="status">Could not load this SoundCloud release.</p><button class="btn ghost" data-act="scCollectionRetry" data-id="' + esc(ref) + '">Try again</button></div>';
 }

 const col = entry.collection;
 const heldRows = (entry.tracks || []).map((track, i) => ({s: registerBrowseTrack(track, entry.art?.[1 + i], entry.dates?.[i]), at: 1 + i})).filter(row => row.s);
 // An add-on sends the first 50 songs of a release with its answer. One that lists `browseTracks` has the rest, a page at a time:
 // the first page is asked for as soon as the page knows there is more, and the button asks for each page after it. The list is
 // the pages once the first has come, which hold the songs of the answer again.
 const paged = canBrowseTracks('soundcloud') && (col.trackCount || 0) > heldRows.length;
 const feed = paged ? entry.feed || requestProviderArtistTracks('soundcloud', ref) : null;
 const feedRows = feed ? feedRowsOf(feed) : [];
 const rows = feedRows.length ? feedRows : heldRows;
 const key = 'scCollection:' + ref;
 // The filter looks through the whole list, so while words are typed the rest of the pages are asked for as well.
 if (feed && feedHasMore(feed) && feed.state === 'ready' && listQueryOf(key).trim()) requestProviderArtistTracks('soundcloud', ref);
 const tracks = rows.map(row => row.s);
 const cover = coverSource(entry, ref);
 setTint(coverTint(cover));

 const artistRef = scUserLink(col.artistPermalink);
 const byline = artistRef
  ? '<button class="byline" data-act="go" data-route="scArtist" data-id="' + esc(artistRef) + '" data-artist-name="' + esc(col.artist) + '" data-artist-ref="' + esc(artistRef) + '" data-artist-source="soundcloud">' + esc(col.artist) + '</button>'
  : '<div class="byline">' + esc(col.artist) + '</div>';
 const totalCount = col.trackCount || tracks.length;
 // The source is the last chip, as on an Apple album or playlist page.
 const chips = [col.releaseYear || '', totalCount ? plural(totalCount, 'song', 'songs') : ''].filter(Boolean);
 const chipsHtml = '<div class="chips">' + chips.map(t => '<span class="chip">' + esc(t) + '</span>').join('') + '<span class="chip chip-sc">' + scLogoStatic() + '</span></div>';

 // Play and Shuffle queue the whole release, not only its first song.
 const playBtn = tracks.length
  ? '<button class="btn primary" data-act="scRun" data-kind="collection" data-id="' + esc(ref) + '">' + icon('play') + 'Play</button>' +
   '<button class="btn ghost" data-act="scRun" data-kind="collection" data-id="' + esc(ref) + '" data-shuffle="1">' + icon('shuffle') + 'Shuffle</button>'
  : '';
 const queueBtn = tracks.length
  ? '<button class="btn ghost" data-act="scBrowseQueue" data-id="' + esc(ref) + '">' + icon('queue') + 'Add to queue</button>'
  : '';
 const moreBtn = '<button class="roundbtn" data-act="scCollectionMore" data-id="' + esc(ref) + '" data-title="' + esc(col.title) + '"' + (artistRef ? ' data-artist-ref="' + esc(artistRef) + '"' : '') + ' aria-haspopup="menu" aria-expanded="false" aria-label="More options for ' + esc(col.title) + '">' + icon('more') + '</button>';

 // The length is of the songs shown, so it is left out when they are not all.
 const partial = totalCount > tracks.length;
 const totalDur = tracks.reduce((sum, s) => sum + (s.durationMs || 0), 0);
 const foot = totalDur && !partial ? esc(fmtTotal(totalDur)) : '';
 const shown = feed
  ? pagedFootHtml({feed, count: tracks.length, have: feedRows.length, total: totalCount, ref, unit: 'songs'})
  : partial && tracks.length ? '<p class="scmsg">Showing ' + tracks.length + ' of ' + totalCount + ' songs.</p>' : '';

 return '<div class="colhead"><span class="scart" data-scart="0">' + artHtml(cover, 'cover') + '</span><div class="info"><div class="kind">' + esc(kindLabel(col.kind)) + '</div><h1>' + esc(col.title) + '</h1>' +
  byline + chipsHtml +
  '<div class="colacts">' + playBtn + queueBtn + '<span class="spacer"></span>' + moreBtn + '</div></div></div>' +
  (!rows.length && col.trackCount === 0 ? noSongsHtml(col.kind) : songListHtml(key, col.title, rows, null, {counted: totalCount > 0, page: ['collection', ref]})) + shown +
  (foot ? '<div class="albfoot">' + foot + '</div>' : '');
}
