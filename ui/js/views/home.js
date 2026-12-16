import {fmtTotal, plural} from '../logic/util.js';
import {Lib, artistName, song, songsOf, store, totalMs} from '../state.js';
import {artHtml} from '../ui/art.js';
import {esc} from '../ui/dom.js';
import {icon} from '../ui/icons.js';
import {albumCard, artistCircle, circleCols, setTint, shelfCols, songCard, yearOf} from './shared.js';
import {sortedPlaylists} from './sidebar.js';

export function viewHome() {
 setTint(null);
 const pls = sortedPlaylists(), feat = pls[0];
 let html = '';
 if (feat) {
  const artists = [...new Set(songsOf(feat.songIds).map(artistName))];
  const by = artists.slice(0, 3).join(', ') + (artists.length > 3 ? ' and more' : '');
  html += '<section class="sec"><div class="hero"><div class="copy"><div class="eyebrow">Your playlist</div><h1>' + esc(feat.title) + '</h1><div class="meta">' + [plural(feat.songIds.length, 'song', 'songs'), fmtTotal(totalMs(feat.songIds)), by].filter(Boolean).map(esc).join(' · ') + '</div><div class="acts"><button class="btn primary" data-act="playPlaylist" data-id="' + esc(feat.id) + '">' + icon('play') + 'Play</button><button class="btn ghost" data-act="go" data-route="playlist" data-id="' + esc(feat.id) + '">Open playlist</button></div></div>' + artHtml({cover: feat.cover, art: feat.art}, '', {stretch: true}) + '</div></section>';
 }
 const recent = store.recent.filter(id => song(id)).slice(0, shelfCols);
 if (recent.length) html += '<section class="sec"><div class="sechead"><h2>Jump back in</h2><button class="linkbtn" data-act="go" data-route="library">Show library</button></div><div class="shelf" data-cols="' + shelfCols + '">' + recent.map(songCard).join('') + '</div></section>';
 const added = [...Lib.albums.values()].sort((a, b) => String(b.added).localeCompare(String(a.added))).slice(0, shelfCols);
 if (added.length) html += '<section class="sec"><div class="sechead"><h2>Recently added</h2></div><div class="shelf" data-cols="' + shelfCols + '">' + added.map(a => albumCard(a, artistName({artistId: a.artistId}) + ' · ' + yearOf(a))).join('') + '</div></section>';
 const top = [...Lib.artists.values()].sort((a, b) => (store.plays[b.id] || 0) - (store.plays[a.id] || 0)).slice(0, circleCols);
 if (top.length) html += '<section class="sec"><div class="sechead"><h2>Artists you play most</h2></div><div class="shelf" data-cols="' + circleCols + '">' + top.map(artistCircle).join('') + '</div></section>';
 if (pls.length) html += '<section class="sec"><div class="sechead"><h2>Your playlists</h2></div><div class="plcards">' + pls.slice(0, 6).map(p => '<button class="plcard" data-act="go" data-route="playlist" data-id="' + esc(p.id) + '">' + artHtml({cover: p.cover, art: p.art}) + '<span class="ellipsis"><span class="t ellipsis db">' + esc(p.title) + '</span><span class="s db">' + plural(p.songIds.length, 'song', 'songs') + '</span></span></button>').join('') + '</div></section>';
 if (!html) html = '<div class="empty"><h2>Your library is empty</h2><p>Add a music folder in Settings to get started.</p></div>';
 return html;
}
