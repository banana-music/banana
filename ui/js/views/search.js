import {L, live, send} from '../host.js';
import {plural} from '../logic/util.js';
import {go, route, setRoute} from '../router.js';
import {Lib, albumTitle, artistName} from '../state.js';
import {artHtml} from '../ui/art.js';
import {$, esc} from '../ui/dom.js';
import {renderView} from './index.js';
import {albumCard, artistCircle, circleCols, setTint, shelfCols, trackTable, yearOf} from './shared.js';
import {canAdd, linkPanel, looksLikeSoundCloud, resetLink} from '../soundcloud.js';
import {appleSearch, appleSearchHtml} from '../apple.js';

export function viewSearch(q) {
 setTint(null);
 const t = q.trim().toLowerCase();
 if (!t) return '<div class="empty"><h2>Search your music</h2><p>Find songs, artists and albums.</p>' + (canAdd() ? '<p>Paste a SoundCloud track link to add it to your queue.</p>' : '') + '</div>';
 if (looksLikeSoundCloud(q)) return linkPanel(q);
 const has = s => s.toLowerCase().includes(t);
 const local = [...Lib.songs.values()].filter(s => !s.transient && (has(s.title) || has(artistName(s)) || has(albumTitle(s)))).map(s => s.id);
 const ids = [...new Set((L.results || []).concat(local))].slice(0, 50);
 const albums = [...Lib.albums.values()].filter(a => has(a.title) || has(artistName({artistId: a.artistId}))).slice(0, shelfCols);
 const artists = [...Lib.artists.values()].filter(a => has(a.name)).slice(0, circleCols);
 const pls = [...Lib.playlists.values()].filter(p => has(p.title));
 let html = '<div class="pagehead"><div><h1>Results for “' + esc(q.trim()) + '”</h1></div></div>';
 if (ids.length) html += '<section class="sec"><div class="sechead"><h2>Songs</h2></div>' + trackTable(ids, {key: 'search', ids, src: null}, {label: 'Matching songs'}) + '</section>';
 if (artists.length) html += '<section class="sec"><div class="sechead"><h2>Artists</h2></div><div class="shelf" data-cols="' + circleCols + '">' + artists.map(artistCircle).join('') + '</div></section>';
 if (albums.length) html += '<section class="sec"><div class="sechead"><h2>Albums</h2></div><div class="shelf" data-cols="' + shelfCols + '">' + albums.map(a => albumCard(a, artistName({artistId: a.artistId}) + ' · ' + yearOf(a))).join('') + '</div></section>';
 if (pls.length) html += '<section class="sec"><div class="sechead"><h2>Playlists</h2></div><div class="plcards">' + pls.map(p => '<button class="plcard" data-act="go" data-route="playlist" data-id="' + esc(p.id) + '">' + artHtml({cover: p.cover, art: p.art}) + '<span class="ellipsis"><span class="t db">' + esc(p.title) + '</span><span class="s db">' + plural(p.songIds.length, 'song', 'songs') + '</span></span></button>').join('') + '</div></section>';
 html += appleSearchHtml();
 if (!ids.length && !albums.length && !artists.length && !pls.length) html += '<div class="empty"><p>' + (live && L.results === null ? 'Searching…' : 'No matches. Check the spelling or try fewer words.') + '</p></div>';
 return html;
}
export let searchTimer = 0, searchFrom = null;
export function onSearchInput(v) {
 const q = v; $('#qk').hidden = !!q;
 clearTimeout(searchTimer);
 resetLink();
 if (!q.trim()) { L.results = null; appleSearch(''); if (route.name === 'search') { if (searchFrom) go(searchFrom, {replace: true, focus: false}); else go({name: 'home'}, {replace: true, focus: false}); searchFrom = null; } return; }
 searchTimer = setTimeout(() => {
  // A pasted SoundCloud link is not a search: the page offers to add it instead.
  if (live && !looksLikeSoundCloud(q)) { let b = q.trim(); while (new TextEncoder().encode(b).length > 256) b = b.slice(0, -1); L.results = null; L.query = send('search', {query: b}); appleSearch(q); }
  if (route.name === 'search') { setRoute({name: 'search', q}); renderView({keepFocus: true}); }
  else { searchFrom = route; go({name: 'search', q}, {focus: false}); }
 }, 140);
}
