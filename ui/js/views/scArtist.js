import {canProviderBrowse, providerArtistState, requestProviderArtist} from '../addons.js';
import {fallbackCover} from '../logic/color.js';
import {fmt, plural} from '../logic/util.js';
import {scLink, scUserLink} from '../soundcloud.js';
import {Lib, S, store} from '../state.js';
import {artHtml, coverTint} from '../ui/art.js';
import {esc} from '../ui/dom.js';
import {SERVICE_PATHS, icon} from '../ui/icons.js';
import {heartBtn, likeableSong, overflowBtn, setTint, shelfCols} from './shared.js';

/* ---------- SoundCloud artist page ----------
   Reuses the artist page layout (.arthead, .artgrid, .latest, .topsongs, .shelf). Shows the artist's name once with
   the SoundCloud mark; no repeated "Uploaded by" and no visible "Open on SoundCloud" link ("Open on SoundCloud" lives
   in the More / right-click context menu only). */

export const SC_ARTIST_TOP_ROWS = 6;
const personCover = id => ['avatar', ...fallbackCover(id).slice(1)];
export const scFollowKey = ref => 'sc.artist.' + ref;

function scMarkHtml(size = 14) {
 return '<span class="findLogos" role="img" aria-label="SoundCloud"><svg viewBox="0 0 24 24" width="' + size + '" height="' + size + '" fill="currentColor" aria-hidden="true"><path d="' + SERVICE_PATHS.soundcloud + '"/></svg></span>';
}

function registerBrowseTrack(track) {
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
  art: s.art || null,
  sc: {link, sound: null}
 });
 Lib.songs.set(id, s);
 return s;
}

function kindLabel(kind) {
 if (kind === 'album') return 'Album';
 if (kind === 'ep') return 'EP';
 if (kind === 'single') return 'Single';
 return 'Playlist';
}

function topRowHtml(s) {
 const playing = S.cur && S.cur.song === s.id;
 const heart = likeableSong(s) ? heartBtn(s.id, 'topheart') : '';
 const more = overflowBtn(s.title, 'topmore', ' data-song="' + esc(s.id) + '"');
 const sub = s.albumName || '';
 return '<div class="toprow' + (heart ? ' hearted' : '') + '" role="listitem"><button class="bigrow' + (playing ? ' playing' : '') + '" data-act="scBrowsePlay" data-link="' + esc(s.sc.link) + '" data-song="' + esc(s.id) + '" aria-label="Play ' + esc(s.title) + '">' +
  '<span class="bcov">' + artHtml({cover: fallbackCover(s.albumName || s.title || s.id), art: s.art}) + '<span class="bplay" aria-hidden="true">' + icon('play') + '</span></span>' +
  '<span class="tx"><span class="tl ellipsis db">' + esc(s.title) + '</span>' + (sub ? '<span class="ar ellipsis db">' + esc(sub) + '</span>' : '') + '</span><span class="tm">' + esc(s.durationMs ? fmt(s.durationMs) : '') + '</span></button><span class="topacts">' + heart + more + '</span></div>';
}

function collectionCardHtml(col) {
 const sub = [kindLabel(col.kind), col.releaseYear, col.trackCount ? plural(col.trackCount, 'song', 'songs') : ''].filter(Boolean).join(' · ');
 return '<div class="card"><button class="open" data-act="go" data-route="scCollection" data-id="' + esc(col.permalink) + '" data-fk="sc-col-' + esc(col.permalink) + '" aria-label="Open ' + esc(col.title) + '">' + artHtml({cover: fallbackCover(col.id)}) + '</button>' +
  '<button class="t" data-act="go" data-route="scCollection" data-id="' + esc(col.permalink) + '" tabindex="-1">' + esc(col.title) + '</button><span class="s">' + esc(sub) + '</span></div>';
}

function latestHtml(col) {
 const meta = [kindLabel(col.kind), col.releaseYear].filter(Boolean).join(' · ');
 const count = col.trackCount ? '<div class="s">' + esc(plural(col.trackCount, 'song', 'songs')) + '</div>' : '';
 return '<section class="latest" aria-label="Latest release"><div class="sechead"><h2>Latest release</h2></div>' +
  '<button class="open" data-act="go" data-route="scCollection" data-id="' + esc(col.permalink) + '" data-fk="sc-latest-' + esc(col.permalink) + '" aria-label="Open ' + esc(col.title) + '">' + artHtml({cover: fallbackCover(col.id)}) + '</button>' +
  (meta ? '<div class="d">' + esc(meta) + '</div>' : '') +
  '<button class="t" data-act="go" data-route="scCollection" data-id="' + esc(col.permalink) + '" tabindex="-1">' + esc(col.title) + '</button>' + count + '</section>';
}

export function viewScArtist(rawRef) {
 const ref = scUserLink(rawRef);
 if (!ref) {
  setTint(null);
  return '<div class="pagehead"><div><h1>SoundCloud artist</h1></div></div><div class="empty"><p role="status">That SoundCloud artist link isn\'t valid.</p></div>';
 }
 if (!canProviderBrowse('soundcloud')) {
  setTint(null);
  return '<div class="pagehead"><div><h1>SoundCloud artist</h1></div></div><div class="empty"><p role="status">Turn on the SoundCloud add-on in Settings to open SoundCloud artist pages.</p></div>';
 }
 const entry = providerArtistState('soundcloud', ref) || requestProviderArtist('soundcloud', ref);
 if (!entry || entry.state === 'loading') {
  setTint(null);
  return '<div class="pagehead"><div><h1>SoundCloud artist</h1></div></div><div class="empty"><p role="status">Loading SoundCloud artist...</p></div>';
 }
 if (entry.state === 'failed' || !entry.artist) {
  setTint(null);
  return '<div class="pagehead"><div><h1>SoundCloud artist</h1></div></div><div class="empty"><p role="status">Could not load this SoundCloud artist.</p><button class="btn ghost" data-act="scArtistRetry" data-id="' + esc(ref) + '">Try again</button></div>';
 }
 const a = entry.artist;
 const tracks = (entry.tracks || []).map(registerBrowseTrack).filter(Boolean);
 const collections = Array.isArray(entry.collections) ? entry.collections : [];
 const releases = collections.filter(c => c.kind !== 'playlist');
 const playlists = collections.filter(c => c.kind === 'playlist');
 const latest = releases[0] || collections[0] || null;

 const cover = {cover: personCover(a.id || ref)};
 setTint(coverTint(cover), 'glow');
 const fKey = scFollowKey(ref);
 const following = store.follows.has(fKey);
 const playBtn = tracks.length
  ? '<button class="roundbtn play" data-act="scBrowsePlay" data-link="' + esc(tracks[0].sc.link) + '" aria-label="Play ' + esc(a.name) + '">' + icon('play') + '</button>'
  : '';
 const followBtn = '<button class="btn ghost" data-act="follow" data-id="' + esc(fKey) + '" aria-pressed="' + following + '">' + (following ? 'Following' : 'Follow') + '</button>';
 const moreBtn = '<button class="roundbtn" data-act="scArtistMore" data-id="' + esc(ref) + '" data-name="' + esc(a.name) + '" aria-haspopup="menu" aria-expanded="false" aria-label="More options for ' + esc(a.name) + '">' + icon('more') + '</button>';
 const chips = [
  a.location || '',
  a.trackCount ? plural(a.trackCount, 'track', 'tracks') : '',
  a.followersCount ? a.followersCount.toLocaleString('en-US') + ' followers' : ''
 ].filter(Boolean);
 const chipsHtml = chips.length ? '<div class="chips">' + chips.map(t => '<span class="chip">' + esc(t) + '</span>').join('') + '</div>' : '';

 let html = '<div class="arthead" data-artist-name="' + esc(a.name) + '" data-artist-ref="' + esc(ref) + '" data-artist-source="soundcloud">' +
  artHtml(cover, 'avatar') +
  '<div><div class="kind">' + scMarkHtml(13) + ' SoundCloud</div><h1>' + esc(a.name) + '</h1>' + chipsHtml + '</div>' +
  '<div class="artacts">' + playBtn + followBtn + moreBtn + '</div></div>';

 if (tracks.length || latest) {
  const top = tracks.slice(0, SC_ARTIST_TOP_ROWS);
  html += '<div class="artgrid">' + (latest ? latestHtml(latest) : '<div></div>') +
   '<section><div class="sechead"><h2>Top songs</h2></div>' +
   (top.length ? '<div class="topsongs" role="list">' + top.map(topRowHtml).join('') + '</div>' : '<div class="empty"><p>No public tracks found.</p></div>') +
   '</section></div>';
 } else {
  html += '<div class="empty"><p>No public tracks or releases found for this artist.</p></div>';
 }

 if (releases.length) {
  html += '<section class="sec"><div class="sechead"><h2>Albums and EPs</h2></div><div class="shelf" data-cols="' + shelfCols + '">' + releases.map(collectionCardHtml).join('') + '</div></section>';
 }
 if (playlists.length) {
  html += '<section class="sec"><div class="sechead"><h2>Playlists</h2></div><div class="shelf" data-cols="' + shelfCols + '">' + playlists.map(collectionCardHtml).join('') + '</div></section>';
 }
 return html;
}
