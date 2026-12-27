import {hasOp, send} from '../host.js';
import {MAC_UNAVAILABLE_NOTE} from '../logic/settingsModel.js';
import {isMacPlatform} from '../shortcuts.js';
import {S, artistName, curSong, save, store} from '../state.js';
import {artHtml, artKey, songCover} from '../ui/art.js';
import {patchCover} from '../ui/artRegistry.js';
import {$, esc} from '../ui/dom.js';
import {appleCreditKey, artistLinkHtml, spotifyCreditKey} from '../ui/links.js';
import {keepFocus} from '../ui/focus.js';
import {MARK, icon} from '../ui/icons.js';
import {closeMenu} from '../ui/menu.js';
import {heartBtn, likeableSong} from '../views/shared.js';
import {closeFullscreen, fsOpen} from './fullscreen.js';
import {ctrlsHtml, progHtml, syncTransport} from './transport.js';

/* ---------- Mini player (backlog item 42) ----------
   A compact player: the cover, the title and artist, the shared heart, the seek slider and the transport, and a pin that keeps the
   window above other windows. The desktop shell moves the same page into its mini window and back via windowMode.
   The controls reuse the play bar's transport and sliders, so switching windows leaves playback running.
   Without the desktop shell (the page in a browser, an older host with no windowMode op) the layout still works at any size and
   the pin says it needs the desktop app. The pin is remembered (store.miniOnTop, on by default); the mode itself is not: Banana
   always starts in the full window. Esc or the expand button leaves it.
   On a Mac there is no mini window yet, so the mode never starts there and the buttons that open it say why. */
let active = false, trigger = null;
const cache = {};
export const miniActive = () => active;
export const miniPinned = () => store.miniOnTop !== false;
export const miniCanPin = () => hasOp('windowMode');
const noMiniYet = () => isMacPlatform() && !hasOp('windowMode');
/* The tooltip of the buttons that open it (the Now playing panel and full screen), with the lock on a Mac. */
export const openMiniState = () => noMiniYet() ? ' disabled title="' + MAC_UNAVAILABLE_NOTE + '"' : ' title="Mini player"';

export function shellHtml() {
 return '<div class="mini-row"><div class="mini-art" data-mini="art"></div><div class="mini-head" data-mini="head"></div></div>' + progHtml() +
  '<div class="mini-foot">' + ctrlsHtml() + '<div class="mini-win" data-mini="win"></div></div>';
}
export function headHtml(s) {
 if (!s) return '<div class="mini-ti"><div class="mini-title">Nothing playing</div></div>';
 return '<div class="mini-ti"><div class="mini-title ellipsis">' + esc(s.title) + '</div><div class="mini-by ellipsis">' + artistLinkHtml(s) + '</div></div>' + (likeableSong(s) ? heartBtn(s.id, 'miniheart') : '');
}
export function winHtml() {
 const can = miniCanPin(), on = miniPinned() && can;
 return '<button class="iconbtn" data-act="miniPin" aria-pressed="' + on + '" aria-label="Keep on top"' + (can ? '' : ' disabled') + ' title="' + (can ? 'Keep on top of other windows' : 'Keeping on top needs the Banana desktop app') + '">' + icon('pin', 2) + '</button>' +
  '<button class="iconbtn" data-act="closeMini" aria-label="Back to the full window" title="Back to the full window (Esc)">' + icon('expand', 2) + '</button>';
}
const part = name => { const r = $('#mini'); return r && typeof r.querySelector === 'function' ? r.querySelector('[data-mini="' + name + '"]') : null; };

/* Redraws what changed; called by onPlayerChange, silent and cheap while the mini player is closed. */
export function renderMini() {
 if (!active) return;
 const r = $('#mini'); if (!r) return;
 keepFocus(r, () => drawMini(r), '[data-ctl="play"]');
}
function drawMini(r) {
 const s = curSong();
 const key = JSON.stringify([s && s.id, s && s.title, s ? artistName(s) : '', s ? [s.artistId, appleCreditKey(s), spotifyCreditKey(s)] : '', S.cur && S.cur.key]), cover = s ? artKey(songCover(s.id).art) : '';
 if (cache.song === key && cache.cover !== cover) {
  const art = part('art');
  if (art && !patchCover(art.querySelector('.art:not(.song-ghost)'), artHtml(songCover(s.id)))) art.innerHTML = artHtml(songCover(s.id));
 }
 cache.cover = cover;
 if (cache.song !== key) {
  cache.song = key;
  const art = part('art'), head = part('head');
  if (art) art.innerHTML = s ? artHtml(songCover(s.id)) : '<div class="art blank">' + MARK + '</div>';
  if (head) head.innerHTML = headHtml(s);
 }
 const winKey = miniPinned() + '|' + miniCanPin();
 if (cache.win !== winKey) { cache.win = winKey; const w = part('win'); if (w) w.innerHTML = winHtml(); }
 syncTransport(r, cache);
}

/* Tells the shell the window mode. A shell without the op ignores it (host.send returns at once). */
function tellShell(mini) { send('windowMode', {mini, onTop: mini && miniPinned()}); }

export function enterMini(notifyShell = true) {
 const r = $('#mini');
 if (!r || active || noMiniYet()) return false;
 if (fsOpen()) closeFullscreen({restoreFocus: false});
 closeMenu();
 active = true;
 trigger = typeof document !== 'undefined' ? document.activeElement : null;
 for (const k of Object.keys(cache)) delete cache[k];
 r.innerHTML = shellHtml();
 r.hidden = false;
 document.documentElement.classList.add('mini-mode');
 renderMini();
 if (notifyShell) tellShell(true);
 const play = typeof r.querySelector === 'function' ? r.querySelector('[data-ctl="play"]') : null;
 if (play && typeof play.focus === 'function') play.focus({preventScroll: true});
 return true;
}
export function exitMini(notifyShell = true) {
 const r = $('#mini');
 if (!r || !active) return false;
 active = false;
 document.documentElement.classList.remove('mini-mode');
 r.hidden = true; r.innerHTML = '';
 if (notifyShell) tellShell(false);
 const back = trigger; trigger = null;
 const target = back && typeof back.focus === 'function' && document.body && document.body.contains(back) ? back : $('#playBtn');
 if (target && typeof target.focus === 'function') target.focus({preventScroll: true});
 return true;
}
export function setMiniPinned(on) {
 store.miniOnTop = !!on; save();
 cache.win = undefined;
 if (active) { tellShell(true); renderMini(); }
 return miniPinned();
}
export function miniKeys(e) {
 if (!active) return false;
 if (e.key === 'Escape') { e.preventDefault(); exitMini(); return true; }
 return false;
}

// A native close returns to the main window. The shell also restores the page's view if a move fails.
document.addEventListener('banana:close-mini', () => exitMini(false));
document.addEventListener('banana:open-mini', () => enterMini(false));
