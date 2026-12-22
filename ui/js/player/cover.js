import {bigArtHtml} from '../appleHiRes.js';
import {motionReduced, whenMotionReduced} from '../motion.js';
import {albumTitle, curSong, flushSave, save, store} from '../state.js';
import {artHtml, songCover} from '../ui/art.js';
import {patchCover} from '../ui/artRegistry.js';
import {$, esc} from '../ui/dom.js';
import {keepFocus} from '../ui/focus.js';
import {icon} from '../ui/icons.js';

/* Bigger cover: there is one big cover on screen at a time. By default it sits at the top of the right
   panel's Now playing view; the up arrow on the small player-bar cover moves it to the bottom of the
   sidebar, and the down arrow on it moves it back. The choice is remembered between launches. */

export const COVER_DURATION = 250;
export const COVER_EASE = 'cubic-bezier(.2,.7,.2,1)';

/* The cover lives in the sidebar only while a song is playing. With nothing playing the sidebar slot
   is empty and the up arrow is not drawn, so Now playing keeps its blank cover. */
export const coverInSidebar = () => store.coverInSidebar === true && !!curSong();

export function rememberCover(open) { store.coverInSidebar = !!open; save(); flushSave(); }

/* The current song's artwork box, the same cover the Now playing view shows. */
export const coverArt = s => artHtml(songCover(s.id));
/* The same cover where it is shown large (Now playing and the sidebar): an Apple Music song's cover also gets its
   high-resolution form laid over it. Other songs draw exactly as before. */
export const bigCoverArt = (s, cls = '', shown = true) => s && s.apple ? bigArtHtml(songCover(s.id), cls, shown) : artHtml(songCover(s.id), cls);

function sideAlbumCover(s) {
 const art = bigCoverArt(s);
 return s.albumId
  ? '<button class="open" data-act="go" data-route="album" data-id="' + esc(s.albumId) + '" aria-label="Open ' + esc(albumTitle(s)) + '">' + art + '</button>'
  : art;
}

/* The small 56px cover in the player bar with its up arrow (shown on hover or keyboard focus). */
export function barCoverHtml(s) {
 return '<div class="barcover"><button class="open" data-act="openFS" aria-label="Open full screen Now playing">' + coverArt(s) + '</button><button class="coverarrow up" data-act="showCover" aria-label="Show bigger cover" title="Show bigger cover">' + icon('up', 2.4) + '</button></div>';
}

/* The big cover at the bottom of the sidebar: the cover opens the song's album, the down arrow brings it back. */
export function sideCoverHtml(s) {
 return sideAlbumCover(s) + '<button class="coverarrow down" data-act="hideCover" aria-label="Hide bigger cover" title="Hide bigger cover">' + icon('down', 2.4) + '</button>';
}

/* Hide the sidebar cover while there is no current song. Keep the saved choice for the next song. */
export function renderSideCover() {
 const el = $('#sideCover'); if (!el) return;
 const s = curSong();
 const on = store.coverInSidebar === true && !!s;
 const html = on ? sideCoverHtml(s) : '';
 // Only the picture changed: it is laid on the cover that is there, so its arrow and link keep their focus.
 const art = on ? bigCoverArt(s) : '', frame = html.replace(art, '');
 if (el._coverHtml !== html && !(on && el._coverFrame === frame && patchCover(el.querySelector('.art:not(.song-ghost)'), art))) keepFocus(el, () => { el.innerHTML = html; }, '.coverarrow');
 el._coverHtml = html; el._coverFrame = frame;
 el.hidden = !on;
 const app = $('#app'); if (app && app.classList) app.classList.toggle('cover-side', on);
}

/* The up and down arrows stay in the tab order while invisible (opacity only), so keyboard users reach
   them. After a move started from the keyboard, focus follows the arrow that reverses it; a mouse click
   leaves focus off the arrow so the stills match. */
export function keyboardFocus() {
 const a = document.activeElement;
 try { return !!(a && typeof a.matches === 'function' && a.matches(':focus-visible')); } catch { return false; }
}

export function rectOf(el) {
 if (!el || typeof el.getBoundingClientRect !== 'function') return null;
 const r = el.getBoundingClientRect();
 return r && r.width > 0 && r.height > 0 ? {left: r.left, top: r.top, width: r.width, height: r.height} : null;
}

/* Slides the song title and artist left into the room the small cover left behind, and back. */
let slideTimer = 0;
export function slideBar(dir) {
 const app = $('#app'); if (!app || !app.classList) return;
 app.classList.remove('cover-left', 'cover-right');
 clearTimeout(slideTimer);
 if (motionReduced()) return;
 app.classList.add(dir > 0 ? 'cover-left' : 'cover-right');
 slideTimer = setTimeout(() => app.classList.remove('cover-left', 'cover-right'), COVER_DURATION + 70);
 if (slideTimer && typeof slideTimer.unref === 'function') slideTimer.unref();
}

/* The Now playing view's own big cover leaves and comes back with the same timing as the flying cover,
   so the panel never jumps: when the cover moves to the sidebar a throwaway copy of the panel cover
   folds away (height to zero, fading and shrinking a little) while Up next slides up into its room,
   and when it comes back the real panel cover unfolds the same way. `rect` is the panel cover's box
   before it left; `leaving` is true for the move to the sidebar. Returns whether anything animates. */
let folding = null;
export function foldPanelCover(leaving, s, rect) {
 if (folding) folding.cancel();
 const np = $('#np');
 if (motionReduced() || !np || typeof np.querySelector !== 'function') return false;
 let el;
 if (leaving) {
  const head = np.querySelector('.nphead');
  if (!rect || !head || typeof head.insertAdjacentHTML !== 'function') return false;
  // The same markup the panel drew for its cover, so the copy looks exactly like what left.
  head.insertAdjacentHTML('afterend', artHtml(songCover(s.id), 'bigart coverfold'));
  el = head.nextElementSibling;
  if (!el) return false;
  el.setAttribute('aria-hidden', 'true');
 } else {
  el = np.querySelector('.bigart');
  rect = rectOf(el);
  if (!rect) return false;
 }
 if (typeof el.animate !== 'function') { if (leaving) el.remove(); return false; }
 const open = {height: rect.height + 'px', opacity: 1, transform: 'none'};
 const shut = {height: '0px', opacity: 0, transform: 'scale(.92)', marginTop: '0px'};
 const anim = el.animate(leaving ? [open, shut] : [shut, open], {duration: COVER_DURATION, easing: COVER_EASE});
 let ended = false, fallback = 0, handle = null;
 const end = () => {
  if (ended) return; ended = true;
  clearTimeout(fallback);
  if (leaving) el.remove();
  if (folding === handle) folding = null;
 };
 handle = {cancel: () => { if (typeof anim.cancel === 'function') anim.cancel(); end(); }};
 folding = handle;
 fallback = setTimeout(end, COVER_DURATION + 150);
 if (fallback && typeof fallback.unref === 'function') fallback.unref();
 anim.onfinish = end; anim.oncancel = end;
 return true;
}

/* The cover grows from the player bar into the sidebar and shrinks back the same way: a throwaway
   fixed layer flies between the two boxes while the destination waits (cover-arriving). With Reduce
   animations on nothing flies and the swap is instant. */
let flying = null;
export function flyCover(from, s, to, reveal, growing) {
 const app = $('#app');
 const done = () => { if (reveal) reveal(); };
 // A quick second toggle cuts the first flight short instead of stacking two layers.
 if (flying) flying.cancel();
 if (motionReduced() || !from || !to || !app || typeof app.append !== 'function') { done(); return false; }
 const fly = document.createElement('div');
 fly.className = 'coverfly';
 fly.setAttribute('aria-hidden', 'true');
 fly.innerHTML = coverArt(s);
 fly.style.setProperty('left', from.left + 'px');
 fly.style.setProperty('top', from.top + 'px');
 fly.style.setProperty('width', from.width + 'px');
 fly.style.setProperty('height', from.height + 'px');
 if (typeof fly.animate !== 'function') { done(); return false; }
 const dx = to.left - from.left, dy = to.top - from.top, sc = to.width / from.width;
 // The corner radius is read in the layer's own scaled pixels, so it interpolates from the small
 // cover's 6px to the big cover's 12px, and the other way round, without a visible jump at the end.
 const radius = growing ? ['6px', (12 / sc) + 'px'] : ['12px', (6 / sc) + 'px'];
 const anim = fly.animate([
  {transform: 'none', borderRadius: radius[0]},
  {transform: 'translate(' + dx + 'px,' + dy + 'px) scale(' + sc + ')', borderRadius: radius[1]}
 ], {duration: COVER_DURATION, easing: COVER_EASE});
 app.append(fly);
 let ended = false, fallback = 0, handle = null;
 const end = () => {
  if (ended) return; ended = true;
  clearTimeout(fallback); fly.remove();
  if (flying === handle) flying = null;
  done();
 };
 handle = {cancel: end};
 flying = handle;
 fallback = setTimeout(end, COVER_DURATION + 150);
 if (fallback && typeof fallback.unref === 'function') fallback.unref();
 anim.onfinish = end; anim.oncancel = end;
 return true;
}

/* Reduced motion turned on (the setting or the OS) while the cover moves: the fold, the unfold of the real panel cover, the
   flying layer and the text slide all end at once in their final state, as the instant swap would have left them. */
export function settleCoverMotion() {
 if (folding) folding.cancel();
 if (flying) flying.cancel();
 clearTimeout(slideTimer); slideTimer = 0;
 const app = $('#app'); if (app && app.classList) app.classList.remove('cover-left', 'cover-right');
}
whenMotionReduced(settleCoverMotion);
