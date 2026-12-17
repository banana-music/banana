import {applyAccent} from '../appearance.js';
import {live} from '../host.js';
import {keyOk, reasonText} from '../logic/availability.js';
import {fmt} from '../logic/util.js';
import {curFixButtons, renderBar} from './bar.js';
import {S, album, albumTitle, artistName, curSong, song} from '../state.js';
import {artHtml, songCover} from '../ui/art.js';
import {$, $$, esc} from '../ui/dom.js';
import {MARK, icon} from '../ui/icons.js';
import {heartBtn} from '../views/shared.js';
import {refreshSettings} from '../views/settings.js';
import {logoLabel, scCredit, scLogo, workLink} from '../soundcloud.js';

/* ---------- Now playing panel and player bar ---------- */
export function renderNP() {
 const np = $('#np'), s = curSong();
 const head = '<div class="nphead"><h2>Now playing</h2><button class="iconbtn" data-act="hideNP" aria-label="Hide Now playing panel">' + icon('right', 2) + '</button></div>';
 let body;
 if (!s) body = '<div class="bigart art blank npblank">' + MARK + '</div><div class="nptitle"><div><h3>Nothing playing</h3><div class="sub">' + (S.locked && live ? 'Sign in to play your music.' : 'Pick a song to start listening.') + '</div></div></div>';
 else {
  const al = album(s.albumId);
  // A SoundCloud item credits its uploader and links the logo and the original page. It has no
  // artist or album page and no like: it is not part of the library.
  body = artHtml(songCover(s.id), 'bigart') + '<div class="nptitle"><div class="ellipsis"><h3 class="ellipsis">' + esc(s.title) + '</h3><div class="sub ellipsis">' + (s.artistId ? '<button class="textlink" data-act="go" data-route="artist" data-id="' + esc(s.artistId) + '">' + esc(artistName(s)) + '</button>' : esc(artistName(s))) + (albumTitle(s) ? ' · ' + (al ? '<button class="textlink" data-act="go" data-route="album" data-id="' + esc(al.id) + '">' + esc(al.title) + '</button>' : esc(albumTitle(s))) : '') + '</div></div>' + (s.sc || s.apple ? '' : heartBtn(s.id)) + '</div>';
  if (s.sc) body += scCredit(s);
  if (S.cur && S.cur.unavailable) body += '<div class="npwarn"><span class="warn" role="status">' + esc(reasonText(S.cur.unavailable)) + '</span>' + curFixButtons() + '</div>';
 }
 const up = S.up.slice(0, 40);
 const list = up.length ? up.map(e => { const u = song(e.song); if (!u) return ''; const dk = keyOk(e.key) ? ' data-key="' + esc(e.key) + '"' : ' disabled'; return '<div class="uprow' + (u.sc ? ' sc' : '') + '" role="listitem" data-song="' + esc(e.song) + '"><button class="upbtn" data-act="jump"' + dk + ' aria-label="Play ' + esc(u.title) + ' by ' + esc(artistName(u)) + ' now">' + artHtml(songCover(e.song)) + '<span class="tx"><span class="tl db">' + esc(u.title) + '</span>' + (e.unavailable && !u.sc ? '' : '<span class="ar ellipsis db">' + esc(artistName(u)) + '</span>') + (e.unavailable ? '<span class="ar warn ellipsis db">' + esc(reasonText(e.unavailable)) + '</span>' : '') + '</span></button>' + (u.sc ? scLogo(workLink(u), logoLabel(u), 'sclogo-row') : '') + (e.unavailable ? '<button class="mini" data-act="skipU"' + dk + '>Skip</button><button class="mini" data-act="retryU"' + dk + '>Retry</button>' : u.sc && !u.durationMs ? '' : '<span class="tm">' + fmt(u.durationMs) + '</span>') + '</div>'; }).join('') : '<div class="upempty">Nothing queued. Songs you play next show up here.</div>';
 np.innerHTML = head + body + '<div class="rule"></div><div class="uphead"><h2 id="uph">Up next</h2>' + (S.up.length ? '<button class="linkbtn" data-act="clearQ">Clear</button>' : '') + '</div><div class="uplist" role="list" aria-labelledby="uph">' + list + '</div>';
}
export function markPlaying() {
 const id = S.cur && S.cur.song;
 $$('[data-song]').forEach(el => { const on = el.dataset.song === id; el.classList.toggle('playing', on); });
 $$('.bars').forEach(b => b.classList.toggle('paused', !S.playing));
}
export let lastNPKey = '', lastApple = false;
export function onPlayerChange() {
 const s = curSong();
 // A SoundCloud playlist renames its entry as the widget moves to the next sound.
 const key = JSON.stringify([s && s.sc ? [s.title, s.artistName, s.albumName, s.sc.sound, s.art] : 0, s && s.apple ? [s.title, s.artistName, s.albumName, s.art] : 0, S.up.map(e => { const u = song(e.song); return u && u.sc ? u.title + '|' + u.artistName + '|' + u.art : u && u.apple ? 'a|' + u.art : 0; }), S.cur && S.cur.key, S.cur && S.cur.song, S.cur && S.cur.unavailable, S.cur && S.cur.unavailable && S.canNext, S.up.map(e => e.key + (e.unavailable ? '!' + e.unavailable : '')), S.locked]);
 if (key !== lastNPKey) { lastNPKey = key; renderNP(); }
 // Local-only settings lock while an Apple Music song plays: an open Settings window follows the song.
 const appleNow = !!(s && s.apple);
 if (appleNow !== lastApple) { lastApple = appleNow; if ($('#settings').open) refreshSettings(); }
 renderBar(); markPlaying(); applyAccent();
 document.title = s ? s.title + ' · ' + artistName(s) : 'Banana';
}
export function resetNPKey() { lastNPKey = ''; }
