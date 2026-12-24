import {LIBRARY_LINES as L, SC_LIBRARY_LINES as T, scLibraryWhy} from '../logic/appleText.js';
import {fallbackCover} from '../logic/color.js';
import {listQueryOf} from '../logic/listTools.js';
import {plural} from '../logic/util.js';
import {ensureScList, moreOf, scItems, scLibraryStatus, scList, scListCapped, scListMore} from '../scLibrary.js';
import {artHtml} from '../ui/art.js';
import {esc} from '../ui/dom.js';
import {scOwnerHtml} from '../ui/links.js';
import {icon} from '../ui/icons.js';
import {skeletonCards, skeletonRows} from './appleBrowse.js';
import {kindLabel, registerBrowseTrack, songListHtml} from './scCollection.js';
import {circleCols, shelfCols} from './shared.js';

/* ---------- The signed-in SoundCloud account on Library and Liked songs ----------
   Drawn from what scLibrary.js holds in memory. Nothing here can like, follow or edit: a heart on a SoundCloud song is Banana's
   own like, so this list, which is SoundCloud's, shows none. */

export const SC_LIKES_KEY = 'scLiked';

/* SoundCloud is a source on both pages while its account is signed in, or being checked at start. A page that was already open
   on it stays, to say what happened. */
export const scSourceShown = open => ['ready', 'checking'].includes(scLibraryStatus()) || (open && scLibraryStatus() !== 'off');

/* What stands in for the rows when there is no account to list, or '' when there is one. */
function standIn(skeleton) {
 const status = scLibraryStatus();
 if (status === 'ready') return '';
 if (status === 'checking') return '<div aria-busy="true"><p class="sr" role="status">' + esc(T.loading) + '</p>' + skeleton + '</div>';
 return '<p class="scmsg" role="status">' + esc(T.signedOut) + ' <button class="textlink" data-act="appleSettings">' + esc(L.openSettings) + '</button></p>';
}
const againBtn = names => '<button class="linkbtn" data-act="scLibMore" data-list="' + names + '" data-fk="scl:more:' + names + '">Try again</button>';
const settingsBtn = '<button class="linkbtn" data-act="appleSettings">' + esc(L.openSettings) + '</button>';

/* The line below a list: loading, failed with why, a button for more, or that the list stops here. */
function footHtml(name, shown, what) {
 const list = scList(name);
 if (list.state === 'loading') return shown ? '<p class="scmsg" role="status">' + esc(T.loadingMore) + '</p>' : '';
 if (list.state === 'failed') return '<p class="scmsg" role="status">' + esc(scLibraryWhy(list.problem)) + ' ' + (list.problem === 'signedOut' ? settingsBtn : againBtn(name)) + '</p>';
 if (scListMore(name)) return '<button class="btn ghost scmore" data-act="scLibMore" data-list="' + name + '" data-fk="scl:more:' + name + '">Show more ' + what + '</button>';
 if (scListCapped(name)) return '<p class="scmsg" role="status">Showing the first ' + shown.toLocaleString('en-US') + ' ' + what + '.</p>';
 if (list.partial) return '<p class="scmsg" role="status">Some ' + what + ' could not be listed.</p>';
 return '';
}
const waiting = name => ['idle', 'loading'].includes(scList(name).state) && !scItems(name).length;

/* ---------- Liked songs ---------- */
export function scLikesMeta() {
 const n = scLibraryStatus() === 'ready' ? scItems('likes').length : 0;
 return n ? (scList('likes').next ? n.toLocaleString('en-US') + '+ songs' : plural(n, 'song', 'songs')) : '';
}
export function scLikesActs(group = false) {
 if (scLibraryStatus() !== 'ready' || !scItems('likes').length) return '';
 const attrs = shuffle => ' data-act="scRun" data-kind="liked" data-id="likes"' + (shuffle ? ' data-shuffle="1"' : '') + ' data-fk="liked:' + (group ? 'g' : 'top') + ':sc:' + (shuffle ? 'shuffle' : 'play') + '"';
 return group
  ? '<button class="linkbtn"' + attrs(false) + '>Play all</button><button class="linkbtn"' + attrs(true) + '>Shuffle</button>'
  : '<button class="btn primary"' + attrs(false) + '>' + icon('play') + 'Play all</button><button class="btn ghost"' + attrs(true) + '>' + icon('shuffle') + 'Shuffle</button>';
}
export function scLikesBody(counted = false) {
 const stand = standIn(skeletonRows(5));
 if (stand) return stand;
 ensureScList('likes');
 // The filter looks through the whole list, so while words are typed the rest of the pages are asked for as well.
 if (scList('likes').state === 'ready' && listQueryOf(SC_LIKES_KEY).trim()) moreOf('likes');
 if (waiting('likes')) return '<div aria-busy="true"><p class="sr" role="status">' + esc(T.loading) + '</p>' + skeletonRows(5) + '</div>';
 const rows = scItems('likes').map(({item, art, at}) => ({s: registerBrowseTrack(item, art), at})).filter(row => row.s);
 const foot = footHtml('likes', rows.length, 'songs');
 if (!rows.length) return foot || '<p class="scmsg">' + esc(T.noLikes) + '</p>';
 return songListHtml(SC_LIKES_KEY, 'SoundCloud liked songs', rows, null, {hearts: false, counted, page: ['liked', 'likes']}) + foot;
}

/* ---------- Library: playlists and followed artists ---------- */
export function scLibraryMeta(section) {
 if (scLibraryStatus() !== 'ready') return '';
 const names = section === 'artists' ? ['following'] : ['playlists', 'likedPlaylists'];
 const n = names.reduce((sum, name) => sum + scItems(name).length, 0);
 if (!n) return '';
 const more = names.some(name => scList(name).next);
 const [one, many] = section === 'artists' ? ['artist', 'artists'] : ['playlist', 'playlists'];
 return more ? n.toLocaleString('en-US') + '+ ' + many : plural(n, one, many);
}
function playlistCard({item, link, art, at}, own) {
 const open = ' data-act="go" data-route="scCollection" data-id="' + esc(link) + '"';
 const sub = [own ? esc(kindLabel(item.kind)) : scOwnerHtml(item.artist || '', link), Number.isInteger(item.trackCount) ? esc(plural(item.trackCount, 'song', 'songs')) : ''].filter(Boolean).join(' · ');
 return '<div class="card"><button class="open" data-scart="' + at + '"' + open + ' data-fk="scl:p:' + esc(link) + '" aria-label="Open ' + esc(item.title) + '">' + artHtml({cover: fallbackCover(item.id || link), art}) + '</button>' +
  '<button class="t"' + open + ' tabindex="-1">' + esc(item.title) + '</button><span class="s">' + sub + '</span></div>';
}
function playlistSection(name, title, empty) {
 const items = scItems(name);
 const foot = footHtml(name, items.length, 'playlists');
 let body;
 if (waiting(name)) body = '<div aria-busy="true"><p class="sr" role="status">' + esc(T.loading) + '</p><div class="shelf" data-cols="' + shelfCols + '" aria-hidden="true">' + skeletonCards(shelfCols) + '</div></div>';
 else if (items.length) body = '<div class="shelf" data-cols="' + shelfCols + '">' + items.map(p => playlistCard(p, name === 'playlists')).join('') + '</div>';
 else body = foot ? '' : '<p class="scmsg">' + esc(empty) + '</p>';
 return '<section class="sec" aria-label="' + esc(title) + '"><div class="sechead"><h2>' + esc(title) + '</h2></div>' + body + foot + '</section>';
}
function artistCircle({item, link, art, at}) {
 return '<div class="circ" data-artist-name="' + esc(item.name) + '" data-artist-ref="' + esc(link) + '" data-artist-source="soundcloud"><button class="open" data-scart="' + at + '" data-act="go" data-route="scArtist" data-id="' + esc(link) + '" data-fk="scl:a:' + esc(link) + '" aria-label="Open ' + esc(item.name) + '">' +
  artHtml({cover: ['avatar', ...fallbackCover(item.id || link).slice(1)], art}) + '</button><span class="t ellipsis">' + esc(item.name) + '</span></div>';
}
export function scLibraryBody(section) {
 const artists = section === 'artists';
 const skeleton = '<div class="shelf" data-cols="' + shelfCols + '" aria-hidden="true">' + skeletonCards(shelfCols) + '</div>';
 const stand = standIn(skeleton);
 if (stand) return stand;
 if (!artists) return playlistSection('playlists', T.ownPlaylists, T.noPlaylists) + playlistSection('likedPlaylists', T.likedPlaylists, T.noLikedPlaylists);
 ensureScList('following');
 if (waiting('following')) return '<div aria-busy="true"><p class="sr" role="status">' + esc(T.loading) + '</p>' + skeleton + '</div>';
 const items = scItems('following'), foot = footHtml('following', items.length, 'artists');
 return (items.length ? '<div class="shelf" data-cols="' + circleCols + '">' + items.map(artistCircle).join('') + '</div>' : foot ? '' : '<p class="scmsg">' + esc(T.noArtists) + '</p>') + foot;
}
