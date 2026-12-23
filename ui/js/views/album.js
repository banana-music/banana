import {fmtTotal, longDate, plural} from '../logic/util.js';
import {album, artist, totalMs} from '../state.js';
import {artHtml, avatarSrc, coverTint} from '../ui/art.js';
import {esc} from '../ui/dom.js';
import {icon} from '../ui/icons.js';
import {libButton, notFound, setTint, trackTable, yearOf} from './shared.js';

export function viewAlbum(id) {
 const a = album(id); if (!a) return notFound();
 const ar = artist(a.artistId); setTint(coverTint(a));
 const ctx = {key: 'album:' + id, ids: a.songIds, src: {kind: 'album', id, title: a.title}};
 return '<div class="colhead">' + artHtml(a, 'cover') + '<div class="info"><div class="kind">Album</div><h1>' + esc(a.title) + '</h1>' +
  (ar ? '<button class="byline" data-act="go" data-route="artist" data-id="' + esc(ar.id) + '">' + artHtml(avatarSrc(ar)) + esc(ar.name) + '</button>' : '') +
  '<div class="chips">' + [a.genre, yearOf(a), plural(a.songIds.length, 'song', 'songs')].filter(Boolean).map(t => '<span class="chip">' + esc(t) + '</span>').join('') + '</div>' +
  '<div class="colacts"><button class="btn primary" data-act="playCtx" data-ctx="' + esc(ctx.key) + '">' + icon('play') + 'Play</button><button class="btn ghost" data-act="shuffleCtx" data-ctx="' + esc(ctx.key) + '">' + icon('shuffle') + 'Shuffle</button><span class="spacer"></span>' + libButton(a.songIds) + '<button class="roundbtn" data-act="more" data-kind="album" data-id="' + esc(id) + '" aria-haspopup="menu" aria-expanded="false" aria-label="More options for ' + esc(a.title) + '">' + icon('more') + '</button></div></div></div>' +
  trackTable(a.songIds, ctx, {covers: false, album: false, label: a.title + ' songs', counted: true}) +
  '<div class="albfoot">' + [longDate(a.released) === yearOf(a) ? '' : longDate(a.released), a.songIds.length ? fmtTotal(totalMs(a.songIds)) : ''].filter(Boolean).map(esc).join(' · ') + '</div>';
}
