import {fmt, longDate, plural} from '../logic/util.js';
import {Lib, S, album, artist, artistAlbums, artistAppearsOn, artistSongs, song, songPlays, store} from '../state.js';
import {artHtml, avatarSrc, coverTint, songCover} from '../ui/art.js';
import {esc} from '../ui/dom.js';
import {albumLinkHtml} from '../ui/links.js';
import {icon} from '../ui/icons.js';
import {albumCard, artistCircle, bigRowHtml, circleCols, ctxs, notFound, overflowBtn, setTint, shelfCols, yearOf} from './shared.js';

export let uid = 0;
export function viewArtist(id) {
 const a = artist(id); if (!a) return notFound();
 const byTitle = (x, y) => String(x.title).localeCompare(String(y.title), undefined, {sensitivity: 'base', numeric: true});
 const albums = artistAlbums(id), top = artistSongs(id).filter(x => !x.unplayable).sort((x, y) => songPlays(y.id) - songPlays(x.id) || byTitle(x, y)).slice(0, 6).map(s => s.id);
 const ctx = {key: 'artist:' + id, ids: top.length ? top : artistSongs(id).filter(x => !x.unplayable).map(s => s.id), src: {kind: 'artist', id, title: a.name}};
 ctxs.set(ctx.key, ctx);
 const following = store.follows.has(id);
 const follow = '<button class="btn ghost" data-act="follow" data-id="' + esc(id) + '" aria-pressed="' + following + '">' + (following ? 'Following' : 'Follow') + '</button>';
 const shuffleB = '<button class="roundbtn" data-act="shuffleCtx" data-ctx="' + esc(ctx.key) + '" aria-label="Shuffle ' + esc(a.name) + '">' + icon('shuffle') + '</button>';
 const playB = '<button class="roundbtn play" data-act="playCtx" data-ctx="' + esc(ctx.key) + '" aria-label="Play ' + esc(a.name) + '">' + icon('play') + '</button>';
 let html;
 if (a.banner) {
  setTint(null);
  const bsrc = a.banner.art ? {art: a.banner.art} : {cover: ['scene', a.banner.sky, a.banner.sun, a.banner.hill]};
  html = '<div class="banner">' + artHtml(bsrc, '', {stretch: true, uid: ++uid}) + '<div class="scrim"></div><div class="over"><h1>' + esc(a.name) + '</h1><div class="artacts">' + playB + shuffleB + follow + '</div></div></div>';
 } else {
  setTint(coverTint(avatarSrc(a)), 'glow');
  html = '<div class="arthead">' + artHtml(avatarSrc(a), 'avatar') + '<h1>' + esc(a.name) + '</h1><div class="artacts">' + shuffleB + playB + follow + '</div></div>';
 }
 const latest = albums[0];
 html += '<div class="artgrid">' + (latest ? '<section class="latest"><div class="sechead"><h2>Latest release</h2></div><button class="open" data-act="go" data-route="album" data-id="' + esc(latest.id) + '" aria-label="Open ' + esc(latest.title) + '">' + artHtml(latest) + '</button><div class="d">' + esc(longDate(latest.released)) + '</div><button class="t" data-act="go" data-route="album" data-id="' + esc(latest.id) + '" tabindex="-1">' + esc(latest.title) + '</button><div class="s">' + plural(latest.songIds.length, 'song', 'songs') + '</div></section>' : '<div></div>') +
  '<section><div class="sechead"><h2>Top songs</h2></div><div class="topsongs" role="list">' + top.map(sid => { const s = song(sid), al = album(s.albumId); const where = al ? [albumLinkHtml(s), esc(yearOf(al))].filter(Boolean).join(' · ') : ''; const body = artHtml(songCover(sid), '', {px: 60}) + '<span class="tx"><span class="tl ellipsis db">' + esc(s.title) + '</span><span class="ar ellipsis db">' + where + '</span></span><span class="tm">' + fmt(s.durationMs) + '</span>'; return '<div class="toprow" role="listitem">' + bigRowHtml({playing: S.cur && S.cur.song === sid, act: 'data-act="playTop" data-ctx="' + esc(ctx.key) + '" data-id="' + esc(sid) + '"', id: sid, title: s.title, body}) + '<span class="topacts">' + overflowBtn(s.title, 'topmore', ' data-song="' + esc(sid) + '"') + '</span></div>'; }).join('') + '</div></section></div>';
 const shelf = (title, list, by = () => a.name) => list.length ? '<section class="sec"><div class="sechead"><h2>' + title + '</h2></div><div class="shelf" data-cols="' + shelfCols + '">' + list.map(al => albumCard(al, esc([by(al), yearOf(al)].filter(Boolean).join(' · ')))).join('') + '</div></section>' : '';
 // Only a release type tag in the files makes a release a single or an EP; everything else is an album.
 html += shelf('Albums', albums.filter(al => !al.single)) + shelf('Singles and EPs', albums.filter(al => al.single));
 html += shelf('Appears on', artistAppearsOn(id), al => artist(al.artistId)?.name);
 const rel = (Lib.data.related && Lib.data.related[id] || []).map(artist).filter(Boolean).slice(0, circleCols);
 if (rel.length) html += '<section class="sec"><div class="sechead"><h2>Fans also like</h2></div><div class="shelf" data-cols="' + circleCols + '">' + rel.map(artistCircle).join('') + '</div></section>';
 return html;
}
