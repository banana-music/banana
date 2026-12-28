import {onLeavingForPage, routeValid} from '../router.js';
import {canProviderBrowse} from '../addons.js';
import {clearSel, paintQueue} from '../selection.js';
import {motionReduced, whenMotionReduced} from '../motion.js';
import {pcOrMac} from '../shortcuts.js';
import {S, album, albumTitle, artist, artistName, curSong, currentLikeId, song} from '../state.js';
import {serviceName} from '../logic/playlists.js';
import {fmt} from '../logic/util.js';
import {settleSongPlace} from './songTransition.js';
import {artKey, songCover} from '../ui/art.js';
import {patchCover, patchRows} from '../ui/artRegistry.js';
import {reasonText} from '../logic/availability.js';
import {$, $$, esc} from '../ui/dom.js';
import {keepFocus} from '../ui/focus.js';
import {holdHeight} from '../ui/holdHeight.js';
import {WAVE_HTML, backgroundHtml, startMotion, stopMotion, syncMotion} from './fullscreenMotion.js';
import {MARK, icon} from '../ui/icons.js';
import {syncMarks} from '../ui/playingMark.js';
import {albumLinkHtml, appleCreditKey, artistLinkHtml, spotifyCreditKey} from '../ui/links.js';
import {scCredit} from '../soundcloud.js';
import {heartBtn, likeableSong} from '../views/shared.js';
import {autoplayNotice} from '../radio.js';
import {curFixButtons} from './bar.js';
import {fullLyrics, panelLyrics} from './lyrics.js';
import {clearLineMode, lineModeOn, stopLineMode, syncLineMode} from './fullscreenLyrics.js';
import {bigCoverArt} from './cover.js';
import {queuedCreditKey, restoreUpRowFocus, restoreUpScroll, upFocusSpec, upMoreHtml, upRowHtml, upScroll, upShown} from './nowplaying.js';
import {cancelWithin} from '../views/sidebarMotion.js';
import {ctrlsHtml, progHtml, syncTransport, volumeHtml} from './transport.js';
import {miniActive, openMiniState} from './mini.js';
import {fillMashPics, mashQueueHtml, mashQueueKey} from './mashQueue.js';
import {playMotion} from '../appleArtistMotion.js';

/* ---------- Full-screen Now playing (backlog item 42) ----------
   One large, focused screen over the whole app: the big cover, the title and artist, the shared heart, the seek slider, the full
   transport, the volume and the queue. It is a view of the player, not a second player: every control carries the play bar's own
   data-act (transport.js), the sliders are the bar's sliders (player/sliders.js), the heart is views/shared.js heartBtn, the queue
   rows are the Now playing panel's (nowplaying.js upRowHtml), and the song-change motion is the shared song transition
   (songTransition.js, the 'fs' place). Nothing here talks to the host. The drifting background, the breath, the cover glow and the
   wave mark are fullscreenMotion.js (design handoff "Drift and pulse").
   Opening: the Full screen buttons (bar, Now playing panel) or F. Closing: Esc, the close button or F; focus goes back to what
   opened it. While it is open the shell behind it is inert, so Tab stays inside. Reduced motion (the setting or the OS) shows and
   hides it at once. It is drawn only while open: onPlayerChange calls renderFullscreen, which returns at once when closed.

   Hooks for more of the song (lyrics, credits, Song info):
   - registerNowPlayingSlot(id, {title, order, render(song)}) adds a titled card under the controls. render returns an HTML string
     (escape what you print) or '' to hide the card for that song. The built-in "Credits" card (order 10) is one of them.
   - registerNowPlayingAction({id, label, icon, run(song)}) adds an icon button to the top bar (with pressed() a toggle).
   Both can be called at any time; an open view redraws. With none registered nothing extra shows. */

/* ---------- Slots and actions ---------- */
const slots = new Map(), actions = new Map();
export function registerNowPlayingSlot(id, def) {
 if (typeof id !== 'string' || !id || !def || typeof def.render !== 'function') return false;
 slots.set(id, {id, title: String(def.title || ''), order: Number.isFinite(def.order) ? def.order : 100, render: def.render});
 redrawHooks();
 return true;
}
export function unregisterNowPlayingSlot(id) { const had = slots.delete(id); redrawHooks(); return had; }
/* label and badge may be strings or functions (read each time the button is drawn or updated); badge is short text shown
   instead of the icon (a countdown); needsSong greys the button while nothing plays; menu marks a button that opens a menu
   (aria-haspopup, aria-expanded); pressed, a function, makes it a toggle (aria-pressed). run(song, button) gets the clicked
   button so a menu can open under it. */
export function registerNowPlayingAction(def) {
 if (!def || typeof def.id !== 'string' || !def.id || typeof def.run !== 'function') return false;
 actions.set(def.id, {id: def.id, label: def.label || def.id, icon: String(def.icon || 'info'), badge: def.badge, needsSong: !!def.needsSong, menu: !!def.menu, pressed: typeof def.pressed === 'function' ? def.pressed : null, run: def.run});
 redrawHooks();
 return true;
}
export function unregisterNowPlayingAction(id) { const had = actions.delete(id); redrawHooks(); return had; }
export function runNowPlayingAction(id, button) { const a = actions.get(id); if (!a) return false; try { a.run(curSong(), button); } catch { /* a hook must not break the player */ } return true; }
const read = v => { try { return typeof v === 'function' ? v() : v; } catch { return ''; } };
function actionHtml(a) {
 const label = String(read(a.label) || a.id), badge = String(read(a.badge) || '');
 return '<button class="iconbtn' + (badge ? ' fs-tool-on' : '') + '" data-act="fsAction" data-id="' + esc(a.id) + '" aria-label="' + esc(label) + '" title="' + esc(label) + '"' +
  (a.menu ? ' aria-haspopup="menu" aria-expanded="false"' : '') + (a.pressed ? ' aria-pressed="' + !!read(a.pressed) + '"' : '') + (a.needsSong && !curSong() ? ' disabled' : '') + '>' + (badge ? '<span class="fs-badge">' + esc(badge) + '</span>' : icon(a.icon, 2)) + '</button>';
}
/* Updates the top bar's hook buttons in place (a countdown, a label, enabled or not) without rebuilding them, so a focused
   button or an open menu is kept. */
export function updateNowPlayingActions() {
 if (!open) return;
 const tools = part('tools');
 if (!tools || typeof tools.querySelector !== 'function') return;
 for (const a of actions.values()) {
  const b = tools.querySelector('[data-act="fsAction"][data-id="' + a.id + '"]');
  if (!b) continue;
  const label = String(read(a.label) || a.id), badge = String(read(a.badge) || '');
  b.setAttribute('aria-label', label); b.setAttribute('title', label);
  if (b.classList) b.classList.toggle('fs-tool-on', !!badge);
  if (a.pressed) b.setAttribute('aria-pressed', String(!!read(a.pressed)));
  b.innerHTML = badge ? '<span class="fs-badge">' + esc(badge) + '</span>' : icon(a.icon, 2);
  if (a.needsSong) { if (curSong()) b.removeAttribute('disabled'); else b.setAttribute('disabled', ''); }
 }
}
function redrawHooks() { if (open) { cache.slots = cache.tools = undefined; renderFullscreen(); } }

const sourceLabel = s => s.sc ? 'SoundCloud' : s.apple ? 'Apple Music' : serviceName(s.service) || 'This ' + pcOrMac();
/* The built-in card: what Banana itself knows about the song. Only rows with a value are drawn. */
export function creditsHtml(s) {
 const rows = [['Artist', artistLinkHtml(s)],
  ['Album', albumLinkHtml(s)],
  ['Length', s.durationMs ? fmt(s.durationMs) : ''], ['From', esc(sourceLabel(s))]].filter(r => r[1]);
 return '<dl class="fs-dl">' + rows.map(([k, v]) => '<div><dt>' + k + '</dt><dd>' + v + '</dd></div>').join('') + '</dl>' + (s.sc ? scCredit(s) : '');
}
slots.set('credits', {id: 'credits', title: 'Credits', order: 10, render: creditsHtml});
export function slotsHtml(s) {
 if (!s) return '';
 return [...slots.values()].sort((a, b) => a.order - b.order).map(slot => {
  let body = '';
  try { body = slot.render(s) || ''; } catch { body = ''; }
  return body ? '<section class="fs-slot" data-slot="' + esc(slot.id) + '">' + (slot.title ? '<h3>' + esc(slot.title) + '</h3>' : '') + body + '</section>' : '';
 }).join('');
}

/* ---------- Markup ---------- */
/* The design's progress block: the bar, then the wave mark and the elapsed time on the left and the length on the right. */
const fsProgHtml = () => progHtml().replace('<span class="tm" data-tpos>', WAVE_HTML + '<span class="tm" data-tpos>');
export function shellHtml() {
 return backgroundHtml() + '<div class="fs-line" data-fs="line"><div class="fsl-stage" data-fs="linestage"></div></div><div class="fs-top"><button class="iconbtn fs-close" data-act="closeFS" aria-label="Close full screen Now playing" title="Close (Esc)">' + icon('down', 2) + '</button>' +
  '<div class="fs-from" data-fs="from"></div><div class="fs-tools" data-fs="tools"></div></div>' +
  '<div class="fs-body"><div class="fs-main" data-fs="main"><div class="fs-grid"><div class="fs-art" data-fs="art"></div><div class="fs-side">' +
  '<div class="fs-head" data-fs="head"></div>' + fsProgHtml() + ctrlsHtml() + volumeHtml() + '<div class="fs-slots" data-fs="slots"></div></div><div class="fs-lyrics" data-fs="lyrics"></div></div></div>' +
  '<aside class="fs-queue" data-fs="queue" id="fsQueue" aria-label="Up next"></aside></div>';
}
export function artHtml(s, shown = true) {
 return s ? bigCoverArt(s, 'fsart', shown) : '<div class="art fsart blank">' + MARK + '</div>';
}
export function headHtml(s) {
 if (!s) return '<div class="fs-ti"><h2 class="fs-title">Nothing playing</h2></div>';
 const warn = S.cur && S.cur.unavailable ? '<div class="npwarn"><span class="warn" role="status">' + esc(reasonText(S.cur.unavailable)) + '</span>' + curFixButtons() + '</div>' : '';
 const albumPart = albumTitle(s) ? ' · ' + albumLinkHtml(s) : '';
 return '<div class="fs-ti"><h2 class="fs-title ellipsis" tabindex="0">' + esc(s.title) + '</h2><div class="fs-by ellipsis">' + artistLinkHtml(s) + albumPart + '</div></div>' + (likeableSong(song(currentLikeId(s)) || s) ? heartBtn(currentLikeId(s), 'fsheart') : '') + warn;
}
export function toolsHtml() {
 const own = [...actions.values()].map(actionHtml).join('');
 return own + '<button class="iconbtn" data-act="fsQueue" id="fsQueueBtn" aria-controls="fsQueue" aria-pressed="' + queueOpen + '" aria-label="Up next" title="Up next">' + icon('queue', 2) + '</button>' +
  '<button class="iconbtn" data-act="openMini" aria-label="Open the mini player"' + openMiniState() + '>' + icon('mini', 2) + '</button>';
}
export function queueHtml() {
 const up = S.up.slice(0, upShown.fs);
 // In a Mash a guest's Up next is the host's queue, as in Now playing.
 const mash = mashQueueHtml();
 return '<div class="fs-qhead"><h3 id="fsqh">Up next</h3>' + (S.up.length && mash === null ? '<button class="linkbtn" data-act="clearQ">Clear</button>' : '') + '<button class="iconbtn" data-act="fsQueue" aria-label="Close Up next" title="Close">' + icon('x', 2) + '</button></div>' +
  '<div class="uplist fs-uplist" role="list" aria-labelledby="fsqh" tabindex="-1">' + (mash !== null ? mash : up.length ? up.map((e, i) => upRowHtml(e, i, S.up)).join('') + upMoreHtml(up.length) : '<div class="upempty">' + (autoplayNotice() ? esc(autoplayNotice()) : 'Nothing queued.') + '</div>') + '</div>';
}
/* The source's title is an artist or album name for these kinds, so it opens that page, by the source's own id. */
const FROM_PAGES = {album: id => !!album(id), artist: id => !!artist(id), appleArtist: id => routeValid({name: 'appleArtist', id}), spotifyArtist: id => routeValid({name: 'spotifyArtist', id}) && canProviderBrowse('spotify'), spotifyAlbum: id => routeValid({name: 'spotifyAlbum', id}) && canProviderBrowse('spotify'), spotifyPlaylist: id => routeValid({name: 'spotifyPlaylist', id}) && canProviderBrowse('spotify')};
function fromHtml() {
 const src = S.cur && S.source && S.source.title ? S.source : null;
 if (!src) return S.cur ? '' : 'Nothing playing';
 const title = Object.hasOwn(FROM_PAGES, src.kind) && FROM_PAGES[src.kind](src.id)
  ? '<button class="textlink" data-act="go" data-route="' + esc(src.kind) + '" data-id="' + esc(src.id) + '">' + esc(src.title) + '</button>' : esc(src.title);
 return 'Playing from ' + title;
}

/* ---------- State ---------- */
let open = false, queueOpen = false, lyricsOpen = false, trigger = null, closeTimer = 0;
const cache = {};
export const fsOpen = () => open;
export const fsQueueOpen = () => queueOpen;
export const fsLyricsOpen = () => lyricsOpen;
const root = () => $('#fs');
const part = name => { const r = root(); return r && typeof r.querySelector === 'function' ? r.querySelector('[data-fs="' + name + '"]') : null; };
/* Everything behind the view stops taking focus and clicks while it is open. */
const BEHIND = '#app > .side, #app > .main, #npBtn, #app > .np, #app > .bar, #app > .rz-handle, #selbar';
function setInert(on) {
 for (const el of $$(BEHIND)) { if (on) el.setAttribute('inert', ''); else el.removeAttribute('inert'); }
 // The marks under the view stop, and go on once it is gone.
 syncMarks();
}

const songKey = s => JSON.stringify([s && s.id, s && s.title, s ? artistName(s) : '', s ? albumTitle(s) : '', s && s.art && !s.apple ? artKey(s.art) : '', s && s.apple ? appleCreditKey(s) : spotifyCreditKey(s), s && s.sc ? [s.sc.sound, s.artistName] : 0, S.cur && S.cur.key, S.cur && S.cur.unavailable, S.cur && S.cur.unavailable && S.canNext]);

/* Redraws what changed. Called by onPlayerChange with every player change; cheap and silent while closed. */
export function renderFullscreen() {
 if (!open) return;
 const r = root(); if (!r) return;
 keepFocus(r, () => drawFullscreen(r), '[data-ctl="play"]');
}
function drawFullscreen(r) {
 const s = curSong();
 const key = songKey(s), cover = s && s.apple ? artKey(s.art) : '';
 if (cache.song === key && cache.cover !== cover) {
  const art = part('art');
  if (art && !patchCover(art.querySelector('.fsart:not(.song-ghost)'), artHtml(s))) art.innerHTML = artHtml(s);
 }
 cache.cover = cover;
 // In a short window the column may be scrolled, and it stays there.
 const release = cache.song !== key || cache.slots === undefined ? holdHeight(part('main')?.firstElementChild) : null;
 if (cache.song !== key) {
  cache.song = key;
  const art = part('art'), head = part('head');
  if (art) art.innerHTML = artHtml(s);
  if (head) head.innerHTML = headHtml(s);
  cache.slots = undefined;
  if (cache.tools) updateNowPlayingActions();
 }
 syncMotion(s);
 if (cache.slots === undefined) { cache.slots = true; const el = part('slots'); if (el) el.innerHTML = slotsHtml(s); }
 release?.();
 if (cache.tools === undefined) { cache.tools = true; const el = part('tools'); if (el) el.innerHTML = toolsHtml(); }
 const from = fromHtml();
 if (cache.from !== from) { cache.from = from; const el = part('from'); if (el) el.innerHTML = from; }
 const q = part('queue');
 if (q) {
  q.hidden = !queueOpen;
  if (queueOpen) {
   const qk = JSON.stringify([autoplayNotice(), S.upMore, ...S.up.map(e => [e.key, e.song, e.unavailable || '', e.zone || '', queuedCreditKey(song(e.song))]), mashQueueKey()]);
   const covers = S.up.map(e => artKey(songCover(e.song).art)).join('|');
   if (cache.queue !== qk || (cache.covers !== covers && !patchRows(q))) { cache.queue = qk; cancelWithin(q); const spec = upFocusSpec(q), top = upScroll(q, 'fs'); q.innerHTML = queueHtml(); fillMashPics(q); paintQueue(); restoreUpScroll(q, top); if (spec) restoreUpRowFocus(q, spec, '[data-act="fsQueue"]'); }
   cache.covers = covers;
  }
 }
 if (lyricsOpen) fullLyrics.mount(part('lyrics')); else fullLyrics.hide();
 syncLineMode(r, lyricsOpen);
 syncTransport(r, cache);
}
/* Lyrics, or back to the cover and the cards: one line at a time when the song's lyrics have times (fullscreenLyrics.js), else
   the list beside the cover. The choice stays until the app closes. */
export function toggleFsLyrics(on) {
 lyricsOpen = on === undefined ? !lyricsOpen : !!on;
 // A running cover animation must not carry on over the lyrics, or the other way round.
 settleSongPlace('fs');
 renderFullscreen();
 updateNowPlayingActions();
 return lyricsOpen;
}

export function openFullscreen(opts = {}) {
 const r = root();
 if (!r || open || miniActive()) return false;
 open = true;
 trigger = opts.from || (typeof document !== 'undefined' ? document.activeElement : null);
 clearTimeout(closeTimer); closeTimer = 0;
 for (const k of Object.keys(cache)) delete cache[k];
 clearLineMode(r);
 r.innerHTML = shellHtml();
 startMotion(r);
 r.hidden = false;
 if (r.classList) { r.classList.remove('in'); r.classList.toggle('q-open', queueOpen); }
 clearSel();
 setInert(true);
 playMotion();
 renderFullscreen();
 // Forcing a layout between hidden=false and .in lets the fade and rise run; reduced motion skips them in CSS.
 void r.offsetWidth;
 if (r.classList) r.classList.add('in', 'fsl-ready');
 const close = typeof r.querySelector === 'function' ? r.querySelector('.fs-close') : null;
 if (close && typeof close.focus === 'function') close.focus({preventScroll: true});
 return true;
}
function finishClose() {
 clearTimeout(closeTimer); closeTimer = 0;
 const r = root(); if (!r || open) return;
 r.hidden = true; r.innerHTML = ''; clearLineMode(r);
}
export function closeFullscreen(opts = {}) {
 const r = root();
 if (!r || !open) return false;
 cancelWithin(r);
 open = false;
 fullLyrics.hide();
 stopLineMode();
 playMotion();
 stopMotion();
 if (r.classList) r.classList.remove('in');
 clearSel();
 setInert(false);
 // The panel's lines rested under the view. They stand at the line of now before it has faded.
 panelLyrics.sync();
 if (motionReduced()) finishClose(); else { clearTimeout(closeTimer); closeTimer = setTimeout(finishClose, 260); if (closeTimer && typeof closeTimer.unref === 'function') closeTimer.unref(); }
 const back = trigger; trigger = null;
 if (opts.restoreFocus !== false) {
  const live = back && typeof back.focus === 'function' && typeof document !== 'undefined' && document.body && document.body.contains(back) ? back : $('#fsBtn') || $('#playBtn');
  if (live && typeof live.focus === 'function') live.focus({preventScroll: true});
 }
 return true;
}
onLeavingForPage(() => closeFullscreen({restoreFocus: false}));
export function toggleFullscreen(opts) { return open ? closeFullscreen(opts) : openFullscreen(opts); }
export function toggleFsQueue(on) {
 clearSel();
 queueOpen = on === undefined ? !queueOpen : !!on;
 const r = root();
 if (r && r.classList) r.classList.toggle('q-open', queueOpen);
 cache.tools = undefined; cache.queue = undefined;
 renderFullscreen();
 const btn = $('#fsQueueBtn');
 if (btn && typeof btn.focus === 'function' && !queueOpen) btn.focus({preventScroll: true});
 else if (queueOpen) { const first = $('#fsQueue .upbtn') || $('#fsQueue [data-act="fsQueue"]'); if (first && typeof first.focus === 'function') first.focus({preventScroll: true}); }
 return queueOpen;
}
/* Esc closes the view (first the drawer when focus is inside it, then the lyrics-only mode); F toggles it. Returns whether the
   key was used. */
export function fullscreenKeys(e) {
 if (!open) return false;
 if (e.key === 'Escape') { e.preventDefault(); if (queueOpen && typeof e.target?.closest === 'function' && e.target.closest('#fsQueue')) toggleFsQueue(false); else if (lineModeOn()) toggleFsLyrics(false); else closeFullscreen(); return true; }
 return false;
}
whenMotionReduced(() => { if (closeTimer) finishClose(); });
