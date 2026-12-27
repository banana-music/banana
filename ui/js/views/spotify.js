import {browseStatus, canBrowseTracks, feedCapped, feedHasMore, providerArtistState, providerCollectionState, providerFeedState, requestProviderArtist, requestProviderArtistTracks, requestProviderCollection} from '../addons.js';
import {ARTIST_LINES, SPOTIFY_LIKES_LINES as SP} from '../logic/appleText.js';
import {fallbackCover} from '../logic/color.js';
import {cleanCredits, isSpotifyId, spotifyId, spotifyRef} from '../logic/spotify.js';
import {fmtTotal, longDate, plural} from '../logic/util.js';
import {spotifyLibraryAsk} from '../spotifyLikes.js';
import {wantSpotifyCovers} from '../spotifyCovers.js';
import {SIDEBAR} from '../providers.js';
import {noteSpotifyPlaylistCovers, spotifyPlaylists, spotifyPlaylistsAddon} from '../spotifyPlaylists.js';
import {MAX_RUN_SONGS} from '../spotifyRun.js';
import {Lib, songFromMeta, totalMs} from '../state.js';
import {artHtml, coverTint} from '../ui/art.js';
import {esc} from '../ui/dom.js';
import {icon} from '../ui/icons.js';
import {spotifyArtistLink} from '../ui/links.js';
import {TOP_ROWS, followButton, personCover, topRow} from './appleArtist.js';
import {serviceArtistHeader} from './artistHeader.js';
import {kindLabel} from './scCollection.js';
import {ctxs, setTint, shelfCols, trackTable} from './shared.js';

/* ---------- Spotify artist, album and playlist pages ----------
   The same pages as Apple Music's, filled by the Spotify add-on. The artist page has the shared header (artistHeader.js) with
   Shuffle, Play and Follow, the latest release beside the top songs, and then the releases. The album page is a library
   album's page. Songs play through the add-on, so there are no hearts: Banana keeps no likes for songs only an add-on plays.
   Follow is a switch kept on this PC and is not sent to Spotify.
   Every state has a heading and says what to do next. Pictures come after the page (`providerBrowseArt`). `data-scart` marks
   the place of the page's own picture (0) and of each release, and a song's row is found by its id. */

const LINES = {
 artist: {
  title: 'Spotify artist', invalid: 'That Spotify artist link isn\'t valid.',
  missing: 'Install the Spotify add-on in Settings to open Spotify artists.', off: 'Turn on the Spotify add-on in Settings to open Spotify artists.',
  old: 'Update the Spotify add-on in Settings to open Spotify artists.', notFound: 'Spotify has no page for this artist.', failed: 'Couldn\'t load this artist from Spotify.'
 },
 album: {
  title: 'Spotify album', invalid: 'That Spotify album link isn\'t valid.',
  missing: 'Install the Spotify add-on in Settings to open Spotify albums.', off: 'Turn on the Spotify add-on in Settings to open Spotify albums.',
  old: 'Update the Spotify add-on in Settings to open Spotify albums.', notFound: 'Spotify has no page for this album.', failed: 'Couldn\'t load this album from Spotify.'
 },
 playlist: {
  title: 'Spotify playlist', invalid: 'That Spotify playlist link isn\'t valid.',
  missing: 'Install the Spotify add-on in Settings to open Spotify playlists.', off: 'Turn on the Spotify add-on in Settings to open Spotify playlists.',
  old: 'Update the Spotify add-on in Settings to open Spotify playlists.', notFound: 'Spotify has no page for this playlist.', failed: 'Couldn\'t load this playlist from Spotify.',
  library: 'Your Spotify playlists show here once you let Banana show your Spotify library.'
 }
};
const SHARED = {
 loading: 'Loading from Spotify…',
 checking: 'Checking your Spotify account…',
 signedOut: 'Connect a Spotify Premium account in Settings to open this page.',
 offline: 'Couldn\'t reach Spotify. Check your connection, then try again.',
 rateLimited: 'Spotify is busy. Wait a minute, then try again.',
 timedOut: 'Spotify didn\'t answer. Try again in a moment.'
};
const lineOf = (kind, code) => LINES[kind][code] || SHARED[code] || LINES[kind].failed;

const followKey = id => 'spotify.artist.' + id;
const stateOf = (kind, id) => (kind === 'artist' ? providerArtistState : providerCollectionState)('spotify', spotifyRef(kind, id));
const ask = (kind, id, again) => (kind === 'artist' ? requestProviderArtist : requestProviderCollection)('spotify', spotifyRef(kind, id), again);

function message(kind, code, button = '') {
 setTint(null);
 const calm = code === 'loading' || code === 'checking';
 return '<div class="pagehead"><div><h1>' + esc(LINES[kind].title) + '</h1></div></div><div class="empty"><p' + (calm ? '' : ' class="warn"') + ' role="status">' + esc(lineOf(kind, code)) + '</p>' + (button ? '<p>' + button + '</p>' : '') + '</div>';
}
const settingsButton = '<button class="btn ghost" data-act="appleSettings">' + esc(ARTIST_LINES.openSettings) + '</button>';

/* The loaded page of this id, or the message that stands in for it. */
function load(kind, id) {
 if (!isSpotifyId(id)) return {html: message(kind, 'invalid')};
 const status = browseStatus('spotify');
 if (status !== 'ready') return {html: message(kind, status, status === 'checking' ? '' : settingsButton)};
 const entry = stateOf(kind, id) || ask(kind, id);
 if (!entry || entry.state === 'loading') return {html: message(kind, 'loading')};
 if (entry.state !== 'failed') return {entry};
 const problem = entry.problem;
 if (problem === 'signedOut') return {html: message(kind, problem, settingsButton)};
 // Banana held a playlist back because the listener has not let it show the Spotify library.
 if (kind === 'playlist' && problem === 'off' && spotifyLibraryAsk()) return {html: message(kind, 'library', '<button class="btn primary" data-act="showSpotifyLibrary">' + esc(SP.show) + '</button>')};
 const retry = problem === 'notFound' ? '' : '<button class="btn ghost" data-act="spotifyRetry" data-kind="' + kind + '" data-id="' + esc(id) + '">' + esc(ARTIST_LINES.retry) + '</button>';
 return {html: message(kind, problem || 'failed', retry)};
}
export function retrySpotifyPage(kind, id) {
 if (LINES[kind] && isSpotifyId(id)) ask(kind, id, true);
}

/* The page's songs for the tracks of an answer, with their credited artists and the pictures that have come. */
function songsOf(entry) {
 return entry.tracks.flatMap((track, i) => {
  if (!track?.identity?.addon) return [];
  const id = songFromMeta(track), s = Lib.songs.get(id), credits = cleanCredits(entry.credits[i]);
  // The newest answer counts: the song may be known from a search that credited fewer artists.
  s.artistName = String(track.artist || '');
  if (credits.length) s.addonArtists = credits;
  if (entry.art[1 + i]) s.art = entry.art[1 + i];
  return [id];
 });
}

const day = col => /^\d{4}(-\d{2}){0,2}$/.test(col.releaseDate || '') ? col.releaseDate : /^\d{4}$/.test(col.releaseYear || '') ? col.releaseYear : '';
const yearOf = col => day(col).slice(0, 4);
const dayText = col => { const d = day(col); return d.length === 10 ? longDate(d) : d.slice(0, 4); };

const openAttrs = col => ' data-act="go" data-route="spotifyAlbum" data-id="' + esc(col.key) + '"';
const releaseArt = col => artHtml({cover: fallbackCover(col.key), art: col.art});

function latestHtml(col) {
 const date = dayText(col), fk = 'sp-latest-' + col.key;
 return '<section class="latest" aria-label="' + esc(ARTIST_LINES.latest) + '"><div class="sechead"><h2>' + esc(ARTIST_LINES.latest) + '</h2></div>' +
  '<button class="open" data-scart="' + col.at + '"' + openAttrs(col) + ' data-fk="' + fk + ':o" aria-label="Open ' + esc(col.title) + '">' + releaseArt(col) + '</button>' +
  (date ? '<div class="d">' + esc(date) + '</div>' : '') +
  '<button class="t"' + openAttrs(col) + ' data-fk="' + fk + ':t">' + esc(col.title) + '</button>' +
  (col.trackCount ? '<div class="s">' + esc(plural(col.trackCount, 'song', 'songs')) + '</div>' : '') + '</section>';
}
/* The artist's own releases on an artist answer, newest first, with their places for pictures (Home's More from shelves). */
export function spotifyReleases(entry) {
 const first = 1 + entry.tracks.length;
 return entry.collections.flatMap((col, i) => {
  const key = spotifyId(col?.id, 'album');
  return key && col.appearsOn !== true ? [{...col, key, at: first + i, art: entry.art[first + i]}] : [];
 }).sort((a, b) => day(b).localeCompare(day(a)));
}
export const spotifyReleaseCard = col => cardHtml(col);
export const spotifyArtistFace = (entry, id) => artHtml(avatarOf(entry, id));
function cardHtml(col) {
 // Someone else's release always names whose it is.
 const sub = [col.kind === 'album' || col.appearsOn === true ? col.artist : kindLabel(col.kind), yearOf(col)].filter(Boolean).join(' · ');
 return '<div class="card"><button class="open" data-scart="' + col.at + '"' + openAttrs(col) + ' data-fk="sp-col-' + col.key + '" aria-label="Open ' + esc(col.title) + '">' + releaseArt(col) + '</button>' +
  '<button class="t"' + openAttrs(col) + ' tabindex="-1" title="' + esc(col.title) + '">' + esc(col.title) + '</button><span class="s">' + esc(sub) + '</span></div>';
}
const shelf = (title, list) => list.length
 ? '<section class="sec" aria-label="' + esc(title) + '"><div class="sechead"><h2>' + esc(title) + '</h2></div><div class="shelf" data-cols="' + shelfCols + '">' + list.map(cardHtml).join('') + '</div></section>'
 : '';

const avatarOf = (entry, id) => ({cover: personCover(id), art: entry.art[0]});
const coverOf = (entry, id) => ({cover: fallbackCover(id), art: entry.art[0]});

/* The page takes its colour from its picture once that has been read, which is after the page was drawn. An artist page with
   a wide header has no glow. */
export function tintSpotify({name, id}) {
 const artist = name === 'spotifyArtist', kind = artist ? 'artist' : name === 'spotifyPlaylist' ? 'playlist' : 'album';
 const entry = isSpotifyId(id) && stateOf(kind, id);
 if (!entry || entry.state !== 'done') return;
 if (artist) { if (plainArtist === id) setTint(coverTint(avatarOf(entry, id)), 'glow'); }
 else setTint(coverTint(coverOf(entry, id)));
}

let plainArtist = null;
export function viewSpotifyArtist(id) {
 const {entry, html: instead} = load('artist', id);
 if (!entry) return instead;
 const name = String(entry.artist.name || ''), ids = songsOf(entry), first = 1 + entry.tracks.length;
 const all = entry.collections.flatMap((col, i) => {
  const key = spotifyId(col?.id, 'album');
  return key ? [{...col, key, at: first + i, art: entry.art[first + i]}] : [];
 }).sort((a, b) => day(b).localeCompare(day(a)));
 const releases = all.filter(col => col.appearsOn !== true), guest = all.filter(col => col.appearsOn === true);
 const avatar = avatarOf(entry, id);
 const ctx = {key: 'spotifyArtist:' + id, ids, src: ids.length ? {kind: 'spotifyArtist', id, title: name} : null};
 ctxs.set(ctx.key, ctx);
 const play = ids.length
  ? '<button class="roundbtn" data-act="shuffleCtx" data-ctx="' + ctx.key + '" aria-label="Shuffle ' + esc(name) + '">' + icon('shuffle') + '</button>' +
   '<button class="roundbtn play" data-act="playCtx" data-ctx="' + ctx.key + '" aria-label="Play ' + esc(name) + '">' + icon('play') + '</button>'
  : '';
 const {plain, html: head} = serviceArtistHeader('spotify', spotifyRef('artist', id), entry, {
  name, attrs: ' data-artist-name="' + esc(name) + '" data-artist-source="spotify" data-artist-id="' + id + '"',
  avatar: '<span class="scart" data-scart="0">' + artHtml(avatar, 'avatar') + '</span>', actions: play + followButton(followKey(id))
 });
 plainArtist = plain ? id : null;
 setTint(plain ? coverTint(avatar) : null, 'glow');
 if (!ids.length && !all.length) return head + '<div class="empty"><p role="status">' + 'Spotify has no songs or albums for this artist.' + '</p></div>';
 const latest = releases.length ? latestHtml(releases[0]) : '';
 const rows = ids.slice(0, TOP_ROWS).map(sid => topRow(sid, ctx, new Map())).join('');
 const songs = '<section aria-label="' + esc(ARTIST_LINES.songs) + '"><div class="sechead"><h2>' + esc(ARTIST_LINES.songs) + '</h2></div>' + (rows ? '<div class="topsongs" role="list">' + rows + '</div>' : '<p class="scmsg">' + esc(ARTIST_LINES.noSongs) + '</p>') + '</section>';
 return head + '<div class="artgrid' + (latest ? '' : ' solo') + '">' + latest + songs + '</div>' +
  shelf(ARTIST_LINES.albums, releases.filter(col => col.kind === 'album')) + shelf('Singles and EPs', releases.filter(col => col.kind !== 'album')) + shelf('Appears on', guest);
}

export function viewSpotifyAlbum(id) {
 const {entry, html: instead} = load('album', id);
 if (!entry) return instead;
 const col = entry.collection, title = String(col.title || ''), artist = String(col.artist || ''), ids = songsOf(entry);
 const cover = coverOf(entry, id);
 setTint(coverTint(cover));
 const ctx = {key: 'spotifyAlbum:' + id, ids, src: {kind: 'spotifyAlbum', id, title}};
 ctxs.set(ctx.key, ctx);
 const credits = cleanCredits(col.artists);
 const byline = credits.length === 1
  ? '<button class="byline" data-act="go" data-route="spotifyArtist" data-id="' + credits[0].id + '" data-artist-name="' + esc(credits[0].name) + '">' + esc(credits[0].name) + '</button>'
  : '<div class="madeby">' + (credits.length ? credits.map(c => spotifyArtistLink(c.id, c.name)).join(', ') : esc(artist)) + '</div>';
 const total = Math.max(ids.length, Number.isSafeInteger(col.trackCount) ? col.trackCount : 0), partial = total > ids.length;
 const count = total ? plural(total, 'song', 'songs') : '';
 const chips = [yearOf(col), count, 'Spotify'].filter(Boolean).map(t => '<span class="chip">' + esc(t) + '</span>').join('');
 const play = ids.length
  ? '<button class="btn primary" data-act="playCtx" data-ctx="' + ctx.key + '">' + icon('play') + 'Play</button><button class="btn ghost" data-act="shuffleCtx" data-ctx="' + ctx.key + '">' + icon('shuffle') + 'Shuffle</button>'
  : '';
 const more = '<button class="roundbtn" data-act="spotifyAlbumMore" data-id="' + id + '" aria-haspopup="menu" aria-expanded="false" aria-label="More options for ' + esc(title) + '">' + icon('more') + '</button>';
 // The rows name their artists only when the album has more than its own, as on a compilation or with guests.
 const mixed = ids.some(sid => Lib.songs.get(sid).artistName !== artist);
 const table = ids.length ? trackTable(ids, ctx, {covers: mixed, album: false, likes: false, label: title + ' songs', counted: true}) : '<div class="empty"><p role="status">Spotify lists no songs you can play here.</p></div>';
 // The length is of the songs shown, so it is left out when they are not all. The count and a bare year are in the chips.
 const date = dayText(col), foot = [date === yearOf(col) ? '' : date, ids.length && !partial ? fmtTotal(totalMs(ids)) : ''].filter(Boolean).map(esc).join(' · ');
 return '<div class="colhead"><span class="scart" data-scart="0">' + artHtml(cover, 'cover') + '</span><div class="info"><div class="kind">' + esc(kindLabel(col.kind)) + '</div><h1>' + esc(title) + '</h1>' + byline +
  '<div class="chips">' + chips + '</div><div class="colacts">' + play + '<span class="spacer"></span>' + more + '</div></div></div>' + table +
  (partial && ids.length ? '<p class="scmsg">Showing ' + ids.length + ' of ' + total + ' songs.</p>' : '') +
  (foot ? '<div class="albfoot">' + foot + '</div>' : '');
}

/* The songs of the pages that came after a click on Show more songs, in order and each once, with their pictures. */
function feedIds(feed) {
 const seen = new Set();
 return feed.pages.flatMap(page => page.tracks.map((track, i) => {
  if (!track?.identity?.addon) return null;
  const sid = songFromMeta(track), s = Lib.songs.get(sid);
  s.artistName = String(track.artist || '');
  if (page.art[1 + i]) s.art = page.art[1 + i];
  return seen.has(sid) ? null : (seen.add(sid), sid);
 })).filter(Boolean);
}
/* Four different covers of the first songs, for a playlist without a picture of its own, or null until four have come. */
function firstCovers(ids) {
 const paths = [...new Set(ids.map(sid => Lib.songs.get(sid)?.art).filter(Boolean))].slice(0, 4);
 return paths.length === 4 ? paths : null;
}
/* Why the next songs didn't come, with Retry, or with Settings when nobody is signed in any more. */
function moreFailed(problem, id) {
 const retry = '<button class="linkbtn" data-act="spotifyPlaylistSongs" data-id="' + id + '" data-fk="sp:pl:more">' + esc(ARTIST_LINES.retry) + '</button>';
 if (problem === 'signedOut') return '<p class="scmsg" role="status">' + esc(SHARED.signedOut) + '</p><p>' + settingsButton + '</p>';
 const why = problem === 'offline' || problem === 'rateLimited' || problem === 'timedOut' ? SHARED[problem] : 'Couldn\'t load more songs.';
 return '<p class="scmsg" role="status">' + esc(why) + ' ' + retry + '</p>';
}
/* What is said, or offered, under a playlist that holds more songs than its page brought. More are read only when asked for. */
function playlistFoot(feed, id, shown, total) {
 const more = '<button class="btn ghost scmore" data-act="spotifyPlaylistSongs" data-id="' + id + '" data-fk="sp:pl:more">' + esc(SP.more) + '</button>';
 const left = total > shown ? '<p class="scmsg">Showing ' + shown + ' of ' + total + ' songs.</p>' : '';
 if (!feed) return left + more;
 if (feed.state === 'loading') return '<p class="scmsg" role="status">' + esc(SHARED.loading) + '</p>';
 if (feed.state === 'failed') return moreFailed(feed.problem, id);
 if (feedHasMore(feed)) return left + more;
 if (feedCapped(feed)) return '<p class="scmsg" role="status">Showing the first ' + shown.toLocaleString('en-US') + ' songs.</p>';
 if (feed.partial) return '<p class="scmsg" role="status">' + esc(SP.partial) + '</p>';
 return '';
}

export function spotifyPlaylistCard({item, id, art, quad}) {
 const title = String(item.title || ''), open = ' data-act="go" data-route="spotifyPlaylist" data-id="' + esc(id) + '"';
 const count = Number.isInteger(item.trackCount) && item.trackCount > 0 ? plural(item.trackCount, 'song', 'songs') : '';
 return '<div class="card"><button class="open"' + open + ' data-fk="spp:' + esc(id) + '" aria-label="Open ' + esc(title) + '">' + artHtml({cover: fallbackCover(id), art, quad}) + '</button><button class="t"' + open + ' tabindex="-1">' + esc(title) + '</button><span class="s">' + esc(count) + '</span></div>';
}

/* Share the sidebar list and its cover budget. Opening a card reads its songs. */
export function spotifyLibraryPlaylists() {
 wantSpotifyCovers();
 const {state, missing, problem} = SIDEBAR.spotify;
 const cards = spotifyPlaylists().map(spotifyPlaylistCard);
 const grid = cards.length ? '<div class="shelf agrid" data-cols="' + shelfCols + '">' + cards.join('') + '</div>' : '';
 let message = '', action = '';
 if (state === 'loading') message = SP.loading;
 else if (state === 'failed') {
  const expired = problem === 'signedOut';
  message = ['offline', 'rateLimited', 'timedOut', 'signedOut'].includes(problem) ? SP[problem] : 'Couldn\'t load your Spotify playlists.';
  action = '<button class="linkbtn" data-act="' + (expired ? 'appleSettings' : 'spSidebarRetry') + '" data-fk="lib:sp:retry">' + (expired ? 'Open Settings' : 'Retry') + '</button>';
 } else if (missing === 'capped') message = 'Showing the first ' + cards.length + ' of your Spotify playlists.';
 else if (missing) message = 'Some of your Spotify playlists are missing.';
 else if (!cards.length) message = 'No playlists on Spotify yet.';
 return grid + (message ? '<p class="scmsg" role="status">' + esc(message) + (action ? ' ' + action : '') + '</p>' : '');
}

/* A playlist of the signed-in account, own or followed, opened from Library, Home or the sidebar. It comes with its first 50 songs. A longer one
   offers Show more songs, which reads the songs a page at a time (`artistTracks`): that list starts at the first song again, so
   the page after it is asked for at once. The owner is named unless it is the account itself. Songs play through the add-on, so
   there are no hearts. */
export function viewSpotifyPlaylist(id) {
 const {entry, html: instead} = load('playlist', id);
 if (!entry) return instead;
 const col = entry.collection, title = String(col.title || ''), owner = String(col.artist || ''), ref = spotifyRef('playlist', id);
 const held = songsOf(entry);
 const total = Math.max(held.length, Number.isSafeInteger(col.trackCount) ? col.trackCount : 0);
 const paged = canBrowseTracks('spotify') && total > held.length;
 let feed = paged ? providerFeedState('spotify', ref) : null;
 if (feed && feed.state === 'ready' && feed.pages.length === 1 && feedHasMore(feed) && !feed.chained) {
  feed.chained = true;
  feed = requestProviderArtistTracks('spotify', ref) || feed;
 }
 const fed = feed ? feedIds(feed) : [];
 const ids = fed.length > held.length ? fed : held;
 // Once the last page is in, the songs that came are the count: Spotify's own counts episodes and songs that can't play here.
 const whole = !!feed && feed.state === 'ready' && feed.pages.length > 0 && !feed.next && !feed.partial;
 const count = whole ? ids.length : total;
 const quad = entry.art[0] ? null : firstCovers(ids);
 if (quad) noteSpotifyPlaylistCovers(id, quad);
 const cover = {...coverOf(entry, id), quad};
 setTint(coverTint(cover));
 // `all` keeps the playlist's own order after the table puts the shown, filtered or sorted songs in `ids`, so Play can tell
 // whether the whole playlist is shown.
 const ctx = {key: 'spotifyPlaylist:' + id, ids, all: ids, src: {kind: 'spotifyPlaylist', id, title}};
 ctxs.set(ctx.key, ctx);
 const account = spotifyPlaylistsAddon()?.account?.display;
 const byline = owner && owner !== account ? '<div class="byline">' + esc(owner === 'spotify' ? 'Spotify' : owner) + '</div>' : '';
 const chips = [count ? plural(count, 'song', 'songs') : '', 'Spotify'].filter(Boolean).map(t => '<span class="chip">' + esc(t) + '</span>').join('');
 const play = ids.length
  ? '<button class="btn primary" data-act="playCtx" data-ctx="' + ctx.key + '">' + icon('play') + 'Play</button><button class="btn ghost" data-act="shuffleCtx" data-ctx="' + ctx.key + '">' + icon('shuffle') + 'Shuffle</button>'
  : '';
 const table = ids.length ? trackTable(ids, ctx, {covers: true, likes: false, label: title + ' songs', counted: true}) : '<div class="empty"><p role="status">Spotify lists no songs you can play here.</p></div>';
 const partial = count > ids.length;
 const foot = paged && ids.length ? playlistFoot(feed, id, ids.length, count) : partial && ids.length ? '<p class="scmsg">Showing ' + ids.length + ' of ' + count + ' songs.</p>' : '';
 const length = ids.length && !partial ? '<div class="albfoot">' + esc(fmtTotal(totalMs(ids))) + '</div>' : '';
 // Play and Shuffle bring in the rest of the playlist (spotifyRun.js), up to a limit.
 const capped = paged && total > MAX_RUN_SONGS ? '<p class="scmsg">Play and Shuffle use the first ' + MAX_RUN_SONGS.toLocaleString('en-US') + ' songs.</p>' : '';
 return '<div class="colhead"><span class="scart" data-scart="0">' + artHtml(cover, 'cover') + '</span><div class="info"><div class="kind">' + esc(kindLabel('playlist')) + '</div><h1>' + esc(title) + '</h1>' + byline +
  '<div class="chips">' + chips + '</div><div class="colacts">' + play + '</div></div></div>' + table + foot + capped + length;
}
