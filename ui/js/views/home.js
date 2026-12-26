import {streamingReady} from '../addons.js';
import {arrangePlaces, arrangeRows, homeEditButton, homeEditHtml, homeEditing} from '../homeEdit.js';
import {BROWSE_LINES} from '../logic/appleText.js';
import {RECENT_ASK, RECENT_SONGS} from '../logic/recentSongs.js';
import {fmtTotal, plural} from '../logic/util.js';
import {pcOrMac} from '../shortcuts.js';
import {Lib, addonSong, artist, artistName, serviceSong, song, songsOf, store, totalMs} from '../state.js';
import {artHtml} from '../ui/art.js';
import {esc} from '../ui/dom.js';
import {artistLinkHtml} from '../ui/links.js';
import {icon} from '../ui/icons.js';
import {appleConnectHtml} from './appleBrowse.js';
import {connectMusicHtml, noMusicHtml} from './connectMusic.js';
import {addHomeService, homeServiceSections} from './homeServices.js';
import {spotifyHomeDraw} from './spotifyHome.js';
import {localGenreRowHtml} from './genreTiles.js';
import {SEARCH_BUTTON, albumCard, artistCircle, circleCols, overflowBtn, setTint, shelfCols, songCard, yearOf} from './shared.js';
import {sortedPlaylists} from './sidebar.js';

addHomeService('spotify', spotifyHomeDraw);

/* The local Home sections. `h` is the shelf heading level: h2 on a Home with only local music, h3 under "On this PC" when the
   Apple Music section sits above it. The featured playlist title follows the same rule. `after` goes right after the first
   local section, so a short note can sit on the first screen without coming before the local music. */
function localHomeHtml(rows, after = '') {
 const sections = rows.map(r => r.html);
 return sections.length ? sections[0] + after + sections.slice(1).join('') : '';
}
/* A song of Jump back in that is not on this PC: one Spotify played, or with recently played from every source switched on
   (logic/recentSongs.js) one from any service. */
const awaySong = s => RECENT_SONGS.on ? serviceSong(s) : addonSong(s);
/* Someone who used an earlier version is asked once whether songs from the services are kept too (state.js), when the row
   shows one. A Yes or No takes the line away for good; Settings, Playback holds the same choice. */
function recentAskHtml(ids) {
 if (!RECENT_SONGS.on || typeof store.settings.keepRecent === 'boolean' || !ids.some(id => serviceSong(song(id)))) return '';
 return '<div class="amsg recentask" role="group" aria-labelledby="recentAsk"><p id="recentAsk">' + esc(RECENT_ASK) + '</p><span class="askbtns"><button class="btn ghost" data-act="recentAsk" data-val="yes">Yes</button><button class="btn ghost" data-act="recentAsk" data-val="no">No thanks</button></span></div>';
}
/* Jump back in. Under "On this PC" (h3) it keeps to the songs on this PC; on its own (h2) it holds what any service played
   too. */
function recentShelfHtml(h) {
 const recent = store.recent.filter(id => song(id) && !song(id).unplayable && (h === 'h2' || !awaySong(song(id)))).slice(0, shelfCols);
 if (!recent.length) return '';
 const libLink = Lib.data?.songs?.length ? '<button class="linkbtn" data-act="go" data-route="library">Show library</button>' : '';
 return '<section class="sec"><div class="sechead"><' + h + '>Jump back in</' + h + '>' + libLink + '</div>' + recentAskHtml(recent) + '<div class="shelf" data-cols="' + shelfCols + '">' + recent.map(songCard).join('') + '</div></section>';
}
/* The local sections as rows ({key, title, html}) in their usual order. */
function localRows(h, noRecent) {
 const hero = h === 'h2' ? 'h1' : 'h3';
 const pls = sortedPlaylists(), feat = pls[0];
 const out = [], add = (key, title, html) => { if (html) out.push({key, title, html}); };
 if (feat) {
  // One song per artist name, so each name links the way that song's own artist line does.
  const named = [...new Map(songsOf(feat.songIds).map(s => [artistName(s), s])).values()];
  const by = named.slice(0, 3).map(artistLinkHtml).filter(Boolean).join(', ') + (named.length > 3 ? ' and more' : '');
  add('featured', feat.title, '<section class="sec"><div class="hero"><div class="copy"><div class="eyebrow">Your playlist</div><' + hero + '>' + esc(feat.title) + '</' + hero + '><div class="meta">' + [esc(plural(feat.songIds.length, 'song', 'songs')), esc(fmtTotal(totalMs(feat.songIds))), by].filter(Boolean).join(' · ') + '</div><div class="acts"><button class="btn primary" data-act="playPlaylist" data-id="' + esc(feat.id) + '">' + icon('play') + 'Play</button><button class="btn ghost" data-act="go" data-route="playlist" data-id="' + esc(feat.id) + '">Open playlist</button></div></div>' + artHtml({cover: feat.cover, art: feat.art}, '', {stretch: true}) + '</div></section>');
 }
 // Songs an add-on played (Spotify) are not on this PC, so they stay out of the section under that heading.
 add('recent', 'Jump back in', noRecent ? '' : recentShelfHtml(h));
 add('genres', 'Genres on this ' + pcOrMac(), localGenreRowHtml(h));
 const added = [...Lib.albums.values()].sort((a, b) => String(b.added).localeCompare(String(a.added))).slice(0, shelfCols);
 if (added.length) add('added', 'Recently added', '<section class="sec"><div class="sechead"><' + h + '>Recently added</' + h + '></div><div class="shelf" data-cols="' + shelfCols + '">' + added.map(a => albumCard(a, [artist(a.artistId) ? artistLinkHtml(a) : '', esc(yearOf(a))].filter(Boolean).join(' · '))).join('') + '</div></section>');
 const top = [...Lib.artists.values()].sort((a, b) => (store.plays[b.id] || 0) - (store.plays[a.id] || 0)).slice(0, circleCols);
 if (top.length) add('artists', 'Artists you play most', '<section class="sec"><div class="sechead"><' + h + '>Artists you play most</' + h + '></div><div class="shelf" data-cols="' + circleCols + '">' + top.map(artistCircle).join('') + '</div></section>');
 if (pls.length) add('playlists', 'Your playlists', '<section class="sec"><div class="sechead"><' + h + '>Your playlists</' + h + '></div><div class="plcards">' + pls.slice(0, 6).map(p => '<div class="plcardwrap"><button class="plcard" data-act="go" data-route="playlist" data-id="' + esc(p.id) + '">' + artHtml({cover: p.cover, art: p.art}) + '<span class="ellipsis"><span class="t ellipsis db">' + esc(p.title) + '</span><span class="s db">' + plural(p.songIds.length, 'song', 'songs') + '</span></span></button>' + overflowBtn(p.title, 'cardmore') + '</div>').join('') + '</div></section>');
 return out;
}

const placeOf = (id, rows) => { const own = arrangeRows(id, rows); return {id, rows: own, usual: rows.map(r => r.key)}; };
/* Home. When a music service has something for Home, its section comes first (homeServices.js orders them) and the local
   music follows under "On this PC"; otherwise Home is the local page it always was, with one line about Apple
   Music when its sign-in ended or, on the first setup, about connecting any service, and with the songs Spotify played in
   this run under Jump back in. The listener can put the sections and their rows in another order (homeEdit.js). */
export function viewHome() {
 setTint(null);
 const services = homeServiceSections();
 if (services.length) {
  // Jump back in holds songs from more than one place once a service played something, so it belongs to no section and
  // sits above them all; "On this PC" then leaves it out.
  const mixed = store.recent.some(id => song(id) && !song(id).unplayable && awaySong(song(id))) ? recentShelfHtml('h2') : '';
  const pc = placeOf('local', localRows('h3', !!mixed)), local = localHomeHtml(pc.rows);
  const body = local || '<div class="amsg"><p>' + esc(BROWSE_LINES.noLocal) + '</p><button class="btn ghost" data-act="librarySettings" data-fk="folders">' + esc(BROWSE_LINES.addFolders) + '</button></div>';
  pc.html = '<section class="src" aria-labelledby="src-local"><div class="srchead"><h2 id="src-local">' + esc(BROWSE_LINES.local) + '</h2></div>' + body + '</section>';
  const parts = arrangePlaces([...(mixed ? [{id: 'recent', html: mixed, rows: [], usual: []}] : []), ...services, pc]);
  if (homeEditing()) return homeEditHtml(parts);
  return '<h1 class="sr">' + esc(BROWSE_LINES.home) + '</h1>' + homeEditButton(parts) + parts.map(x => x.html).join('');
 }
 // The connect line follows the first local section (the featured playlist), so it shows on the first screen while the
 // local music still comes first.
 const connect = store.appleUsed ? appleConnectHtml() : connectMusicHtml();
 const pc = placeOf('local', localRows('h2')), html = localHomeHtml(pc.rows, connect);
 if (html && homeEditing()) return homeEditHtml([pc]);
 if (html) return homeEditButton([pc]) + html;
 // With Spotify or SoundCloud ready, the way in is Search. What plays then shows under Jump back in.
 if (streamingReady()) return '<div class="empty"><h2>Nothing played yet</h2><div class="acts">' + SEARCH_BUTTON + '<button class="btn ghost" data-act="librarySettings" data-fk="folders">' + esc(BROWSE_LINES.addFolders) + '</button></div></div>' + connect;
 return store.appleUsed ? '<div class="empty"><h2>Your library is empty</h2><p>Add a music folder in Settings to get started.</p></div>' + connect : noMusicHtml();
}
