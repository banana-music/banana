import {appleConnected, appleOn} from '../apple.js';
import {appleArtistOf} from '../appleArtist.js';
import {ARTIST_LINES} from '../logic/appleText.js';
import {fallbackCover} from '../logic/color.js';
import {plural} from '../logic/util.js';
import {artHtml, coverTint} from '../ui/art.js';
import {esc} from '../ui/dom.js';
import {icon} from '../ui/icons.js';
import {ctxs, setTint, shelfCols, trackTable} from './shared.js';

/* ---------- Apple Music artist page ----------
   Drawn from the entry in appleArtist.js for the artist on screen, never from another one. Every state has a heading, so the
   page can take focus: not connected, loading, failed (with Try again unless Apple has no such artist), empty and done.
   Songs play through the same Apple route as search rows. Albums have no page of their own yet, so their cards only show. */

export const SOURCE_KIND = 'appleArtist';

function head(title) { setTint(null); return '<div class="pagehead"><div><h1>' + esc(title) + '</h1></div></div>'; }
const note = (text, cls = '') => '<div class="empty"><p' + (cls ? ' class="' + cls + '"' : '') + ' role="status">' + esc(text) + '</p></div>';

export function viewAppleArtist(id) {
 if (!appleOn() || !appleConnected()) {
  return head(ARTIST_LINES.title) + '<div class="empty"><p>' + esc(ARTIST_LINES.notConnected) + ' <button class="textlink" data-act="appleSettings">' + esc(ARTIST_LINES.openSettings) + '</button></p></div>';
 }
 const e = appleArtistOf(id);
 if (!e || e.state === 'loading') return head(ARTIST_LINES.title) + note(ARTIST_LINES.loading);
 if (e.state === 'failed') {
  const text = ARTIST_LINES[e.error] || ARTIST_LINES.unavailable;
  const retry = e.error === 'notFound' || e.error === 'notListed' ? '' : '<p><button class="btn ghost" data-act="appleArtistRetry" data-id="' + esc(id) + '">' + esc(ARTIST_LINES.retry) + '</button></p>';
  return head(ARTIST_LINES.title) + '<div class="empty"><p class="warn" role="status">' + esc(text) + '</p>' + retry + '</div>';
 }
 const src = {cover: fallbackCover(id), art: e.art};
 setTint(coverTint(src), 'glow');
 const ids = e.songs;
 const ctx = {key: 'appleArtist:' + id, ids, src: ids.length ? {kind: SOURCE_KIND, id, title: e.name} : null};
 ctxs.set(ctx.key, ctx);
 const acts = ids.length ? '<div class="artacts"><button class="roundbtn" data-act="shuffleCtx" data-ctx="' + esc(ctx.key) + '" aria-label="Shuffle ' + esc(e.name) + '">' + icon('shuffle') + '</button><button class="roundbtn play" data-act="playCtx" data-ctx="' + esc(ctx.key) + '" aria-label="Play ' + esc(e.name) + '">' + icon('play') + '</button></div>' : '';
 let html = '<div class="arthead">' + artHtml(src, 'avatar') + '<h1>' + esc(e.name) + '</h1>' + acts + '</div>';
 if (!ids.length && !e.albums.length) return html + note(ARTIST_LINES.empty);
 html += '<section class="sec"><div class="sechead"><h2>' + esc(ARTIST_LINES.songs) + '</h2></div>' + (ids.length ? trackTable(ids, ctx, {label: ARTIST_LINES.songs, likes: false}) : '<p class="scmsg">' + esc(ARTIST_LINES.noSongs) + '</p>') + '</section>';
 if (e.albums.length) {
  const cards = e.albums.map(a => {
   const sub = [a.year, a.trackCount ? plural(a.trackCount, 'song', 'songs') : ''].filter(Boolean).join(' · ');
   return '<div class="card">' + artHtml({cover: fallbackCover(a.id), art: a.art}) + '<span class="t" title="' + esc(a.name) + '">' + esc(a.name) + '</span><span class="s">' + esc(sub) + '</span></div>';
  }).join('');
  html += '<section class="sec" aria-label="' + esc(ARTIST_LINES.albums) + '"><div class="sechead"><h2>' + esc(ARTIST_LINES.albums) + '</h2></div><div class="shelf" data-cols="' + shelfCols + '">' + cards + '</div><p class="scmsg">' + esc(ARTIST_LINES.albumsNote) + '</p></section>';
 }
 return html;
}
