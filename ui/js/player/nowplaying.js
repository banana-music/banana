import {afterQueueRender} from '../selection.js';
import {applyAccent} from '../appearance.js';
import {live} from '../host.js';
import {keyOk, reasonShort, reasonText} from '../logic/availability.js';
import {fmt, plural} from '../logic/util.js';
import {motionReduced, whenMotionReduced} from '../motion.js';
import {pickSleepOption, sleepButtonLabel, sleepMenuItems, sleepStatus} from '../sleepTimer.js';
import {createGtaMode, isGtaTrack} from '../gtaMode.js';
import {SONIC_TIMING, createSonicMode, isSonicTrack} from '../sonicMode.js';
import {curFixButtons, renderBar} from './bar.js';
import {renderFullscreen, updateNowPlayingActions} from './fullscreen.js';
import {closeMenu, openMenu} from '../ui/menu.js';
import {toast} from '../ui/toast.js';
import {renderMini} from './mini.js';
import {fillMashPics, mashQueueHtml, mashQueueKey} from './mashQueue.js';
import {panelLyrics, syncLyrics} from './lyrics.js';
import {bigCoverArt, coverInSidebar, flyCover, foldPanelCover, rectOf, rememberCover, renderSideCover, slideBar} from './cover.js';
import {captureSongTransitionPlaces, resumeSongTransitionPlaces, runSongTransitionPlaces, settleSongTransitions, takeSongDirection} from './songTransition.js';
import {canBlend, captureBlend, holdBlend, startBlend, syncBlend} from './crossfadeBlend.js';
import {S, albumTitle, artistName, curSong, save, scTrackLink, song, store} from '../state.js';
import {artHtml, artKey, songCover} from '../ui/art.js';
import {patchCover, patchRows, scheduleDemand} from '../ui/artRegistry.js';
import {$, $$, esc} from '../ui/dom.js';
import {keepFocus} from '../ui/focus.js';
import {MARK, icon} from '../ui/icons.js';
import {albumLinkHtml, appleCreditKey, artistLinkHtml, spotifyCreditKey} from '../ui/links.js';
import {cancelWithin} from '../views/sidebarMotion.js';
import {refreshSettings} from '../views/settings.js';
import {scCredit, scLogoStatic} from '../soundcloud.js';
import {autoplayNotice, pickKind} from '../radio.js';
import {AUTO_TEXT, sparkle} from '../ui/autoMark.js';
import {syncSling} from '../slingshot.js';

let sonicBrand = null;
let sonicMode = null;

let gtaMode = null;
let gtaBrand = null;
let gtaWatch = null;
let gtaWanted = false;

/* Both brand easter eggs move the same layers, so one starts only after the other has left. GTA VI wins over Sonic. */
function syncSonicBrand(track) {
 const info = track && {title: track.title, artist: artistName(track), album: albumTitle(track)};
 // While the next song is still starting, a GTA logo that is already wanted stays; a pause or stop takes it away.
 gtaWanted = !!((S.playing || (S.playPending && gtaWanted)) && isGtaTrack(info));
 const sonicGone = !sonicMode || (sonicMode.state === 'off' && !sonicMode.busy);
 sonicMode?.set(S.playing && !gtaWanted && (!gtaMode || gtaMode.phase === 'off') && isSonicTrack(info));
 gtaMode?.set(gtaWanted && sonicGone);
}

export function mountGtaBrand() {
 if (gtaMode) return;
 const brand = $('.bn-brand');
 if (!brand?.querySelector('.bn-brand__layer')) return;
 gtaBrand = brand;
 gtaMode = createGtaMode(brand, {assets: '/img/', reducedMotion: motionReduced});
 // A Sonic song waiting behind the GTA logo starts once the logo has gone.
 if (typeof MutationObserver === 'function') {
  gtaWatch = new MutationObserver(() => { if (gtaMode?.phase === 'off') syncSonicBrand(curSong()); });
  gtaWatch.observe(brand, {attributes: true, attributeFilter: ['data-gta']});
 }
 syncSonicBrand(curSong());
}

export function unmountGtaBrand() {
 if (!gtaMode) return;
 gtaWatch?.disconnect();
 gtaMode.destroy();
 // destroy() only stops the timers: put the normal logo back.
 gtaBrand.dataset.gta = 'off';
 $('.bn-gta', gtaBrand)?.classList.remove('is-sweeping');
 gtaMode = gtaBrand = gtaWatch = null;
 gtaWanted = false;
}

export function mountSonicBrand() {
 if (sonicMode) return;
 const brand = $('.bn-brand');
 if (!brand?.querySelector('.bn-brand__layer')) return;
 sonicBrand = brand;
 sonicMode = createSonicMode(sonicBrand, {reducedMotion: motionReduced, onSettle: () => syncSonicBrand(curSong())});
 // The blue copy uses the ring spin alone. Keep the normal equalizer on the original mark.
 const blueMark = $('.bn-brand__layer--blue .bn-np', sonicBrand);
 blueMark.classList.remove('bn-np', 'bn-np--m', 'is-playing', 'brand-mark');
 syncSonicBrand(curSong());
}

function cancelSonicSpins() {
 for (const rect of $$('.bn-brand__layer--blue rect', sonicBrand)) {
  for (const animation of rect.getAnimations()) animation.cancel();
 }
}

whenMotionReduced(() => {
 if (!sonicMode) return;
 // Settle any dash in flight. A queued color change will now use the reduced-motion fade.
 for (const part of $$('.bn-brand__layer, .bn-streak', sonicBrand)) {
  for (const animation of part.getAnimations()) {
   if (animation.effect.getTiming().duration === SONIC_TIMING.dashMs) animation.finish();
  }
 }
 cancelSonicSpins();
});

export function unmountSonicBrand() {
 if (!sonicMode) return;
 sonicMode.destroy();
 cancelSonicSpins();
 const base = $('.bn-brand__layer', sonicBrand);
 const blue = $('.bn-brand__layer--blue', sonicBrand);
 for (const layer of [base, blue]) {
  layer.style.removeProperty('opacity');
  layer.style.removeProperty('clip-path');
 }
 sonicMode = null;
 sonicBrand = null;
}

/* ---------- Now playing panel and player bar ---------- */
// Up next starts with 25 songs whether the big cover sits beside it or lives in the sidebar; the list scrolls inside the rail, and
// near its end it draws 25 more (ui/artRegistry.js). upShown is how many each list draws; back at the top it starts over.
export const UP_NEXT_CAP = 25;
export const upShown = {np: UP_NEXT_CAP, fs: UP_NEXT_CAP};
/* Where the list under `root` was scrolled to, so a redraw keeps its place. */
export function upScroll(root, which) {
 const list = root && typeof root.querySelector === 'function' ? root.querySelector('.uplist') : null, top = list && list.scrollTop > 0 ? list.scrollTop : 0;
 if (!top) upShown[which] = UP_NEXT_CAP;
 return top;
}
export function restoreUpScroll(root, top) {
 const list = top && typeof root.querySelector === 'function' ? root.querySelector('.uplist') : null;
 if (list) list.scrollTop = top;
}
export const UP_NEXT = UP_NEXT_CAP, UP_NEXT_EXPANDED = UP_NEXT_CAP;

/* Whether the Now playing panel is on screen: the setting is on and the window is wide enough (responsive.css hides the panel
   at this width). A hidden panel still draws, but its cover asks for no high-resolution form; it asks once the panel shows. */
export const NP_NARROW = '(max-width:1180px)';
const mqNarrow = typeof matchMedia === 'function' ? matchMedia(NP_NARROW) : null;
export const npShown = () => store.settings.showNowPlaying !== false && !(mqNarrow && mqNarrow.matches);
let lastShown = null;
/* The panel was shown or hidden (the setting or the window width): it is drawn again, so its cover can ask now. */
export function syncNPShown() { if (lastNPKey && npShown() !== lastShown) onPlayerChange(); }
if (mqNarrow && typeof mqNarrow.addEventListener === 'function') mqNarrow.addEventListener('change', () => syncNPShown());

/* An unavailable Up next row keeps a short visible label and carries the full instruction in its tooltip and
   screen-reader text, so a narrow row never trims the explanation to a guess. */
function upWarn(r) {
 const full = reasonText(r), short = reasonShort(r);
 if (short === full) return '<span class="ar warn ellipsis db">' + esc(full) + '</span>';
 return '<span class="ar warn ellipsis db" title="' + esc(full) + '"><span aria-hidden="true">' + esc(short) + '</span><span class="sr">' + esc(full) + '</span></span>';
}

/* Sleep timer button: clock icon at rest; active timer shows its remaining time or End of track. main.js calls
   updateSleepButton on state and second changes so the button updates in place without rebuilding the panel or losing focus. */
export function sleepButtonHtml() {
 const st = sleepStatus(), label = sleepButtonLabel(st);
 return '<button class="iconbtn sleepbtn' + (st.active ? ' sleepon' : '') + '" data-act="sleepMenu" aria-label="' + esc(label) + '" aria-haspopup="menu" aria-expanded="false" title="' + esc(label) + '">' + (st.active ? '<span class="sleepleft">' + esc(st.buttonText) + '</span>' : icon('clock')) + '</button>';
}
/* The sleep timer's menu under a button: the panel's clock and the full-screen top bar's clock share it. A second click closes it. */
export function toggleSleepMenu(b) {
 if (b && b.getAttribute && b.getAttribute('aria-expanded') === 'true') { closeMenu(); return; }
 openMenu(b, sleepMenuItems(), {align: 'right', onPick: pick => {
  if (pick === 'sleep:track' && !S.cur) { toast('Start a song before choosing End of track.'); return; }
  pickSleepOption(pick);
 }});
}
export function updateSleepButton() {
 updateNowPlayingActions();
 const np = $('#np');
 const b = np && typeof np.querySelector === 'function' ? np.querySelector('.sleepbtn') : null;
 const target = b || $('#np .sleepbtn');
 if (!target) return;
 const st = sleepStatus(), label = sleepButtonLabel(st);
 if (target.classList) target.classList.toggle('sleepon', st.active);
 target.setAttribute('aria-label', label); target.setAttribute('title', label);
 target.innerHTML = st.active ? '<span class="sleepleft">' + esc(st.buttonText) + '</span>' : icon('clock');
}
/* The row after the last song the page knows of, once `count` rows are drawn. */
export const upMoreHtml = count => (S.upMore && count >= S.up.length ? '<div class="upmore" role="listitem">and ' + plural(S.upMore, 'more song', 'more songs') + '</div>' : '');
/* The linked names of a queued song. The host can name them after its row is drawn, and the lists then redraw. */
export const queuedCreditKey = u => u ? appleCreditKey(u) + ';' + spotifyCreditKey(u) : '';
export function upRowHtml(e, i, list) {
 const u = song(e.song); if (!u) return '';
 const dk = keyOk(e.key) ? ' data-key="' + esc(e.key) + '"' : ' disabled';
 const title = esc(u.title);
 const more = keyOk(e.key) ? '<button class="iconbtn" data-act="rowMore" data-key="' + esc(e.key) + '"' + (e.unavailable ? ' data-unavailable="true"' : '') + ' aria-haspopup="menu" aria-expanded="false" aria-label="More options for ' + title + '">' + icon('more') + '</button>' : '';
 const remove = '<button class="upact" data-act="removeQ"' + dk + ' aria-label="Remove ' + title + ' from Up next" title="Remove from queue">' + icon('x', 2.2) + '</button>';
 const time = !e.unavailable && u.durationMs > 0 ? '<span class="tm">' + fmt(u.durationMs) + '</span>' : '';
 // Autoplay's songs carry the sparkle; related songs after a search pick carry a "Related" chip, shown on hover and focus.
 const kind = pickKind(e.key), auto = kind === 'autoplay', mark = auto ? sparkle(12) : '';
 const chip = kind === 'related' ? '<span class="autotag" title="Related to the song you picked in search">Related</span>' : '';
 const grip = '<span class="upgrip" aria-hidden="true"></span>';
 // The small cloud mark starts the artist line before the uploader's name, the same size and colour as in search rows.
 const credit = u.sc ? scLogoStatic('SoundCloud', 'sclogo-row', true) : '';
 // The artist gives way (ellipsis) before the sparkle or the chip does. A row without an artist line carries it after its message.
 const links = artistLinkHtml(u), who = credit + links;
 // A row with an artist link cannot be one button, so its jump button lies under the text and the links sit beside it.
 const linked = links.includes('<button') && !(e.unavailable && !u.sc);
 const hide = linked ? ' aria-hidden="true"' : '';
 const artist = e.unavailable && !u.sc ? '' : auto || (chip && !e.unavailable) ? '<span class="ar marked"><span class="arname ellipsis">' + who + '</span>' + mark + (e.unavailable ? '' : chip) + '</span>' : '<span class="ar ellipsis db">' + who + '</span>';
 const warn = !e.unavailable ? '' : (auto || chip) && !u.sc ? '<span class="marked">' + upWarn(e.unavailable) + mark + chip + '</span>' : upWarn(e.unavailable);
 const jump = '<button class="upbtn" data-act="jump"' + dk + (linked && e.unavailable ? ' title="' + esc(reasonText(e.unavailable)) + '"' : '') + ' aria-label="Play ' + title + ' by ' + esc(artistName(u)) + ' now"' + (auto ? ' aria-description="' + AUTO_TEXT + '"' : chip ? ' aria-description="Related to the song you picked in search"' : '') + '>';
 const face = grip + artHtml(songCover(e.song)) + '<span class="tx"><span class="tl db"' + hide + '>' + title + '</span>' + artist + warn + '</span>';
 const main = linked ? '<span class="upmain">' + jump.replace('"upbtn"', '"upbtn uphit"') + '</button><span class="upface">' + face + '</span></span>' : jump + face + '</button>';
 return '<div class="uprow' + (u.sc ? ' sc' : '') + (auto ? ' autoplay' : '') + '" role="listitem" data-song="' + esc(e.song) + '">' + main + (e.unavailable ? '<button class="mini" data-act="skipU"' + dk + '>Skip</button><button class="mini" data-act="retryU"' + dk + '>Retry</button>' : '') + more + '<span class="upend"><span class="upside">' + time + remove + '</span></span></div>';
}

/* Confirming Clear closes the dialog and empties Up next, so its Clear button disappears in the next redraw. The panel's
   hide button is the stable next stop; the flag covers the dialog button being the active element when the snapshot lands. */
let focusHideAfterClear = false;
export function focusHideOnQueueClear() { focusHideAfterClear = true; }

/* Replacing the panel markup drops the clicked queue button. Put focus back on the moved row's same control, or on the
   row that took the removed row's place; an emptied queue falls back to the panel's hide button. */
export function restoreUpRowFocus(np, spec, fallback = '[data-act="hideNP"]') {
 const find = sel => typeof np.querySelector === 'function' ? np.querySelector(sel) : null;
 const key = typeof spec.key === 'string' && /^\d+$/.test(spec.key) ? spec.key : null;
 let target = key && spec.act !== 'removeQ' ? find('[data-act="' + spec.act + '"][data-key="' + key + '"]') : null;
 if (!target && ['removeQ', 'rowMore', 'skipU', 'retryU'].includes(spec.act)) {
  const rows = typeof np.querySelectorAll === 'function' ? np.querySelectorAll('[data-act="' + spec.act + '"]') : [];
  if (rows.length) target = rows[Math.min(spec.row, rows.length - 1)];
 }
 if (key && spec.act === 'go') {
  const jump = find('[data-act="jump"][data-key="' + key + '"]');
  target = [...jump?.closest('.uprow').querySelectorAll('[data-act="go"]') || []].find(l => l.dataset.id === spec.id) || jump;
 }
 if (!target) target = find(fallback);
 if (target && typeof target.focus === 'function') target.focus({preventScroll: true});
}

/* The Up next control that has focus inside `root` (its action and queue key, or its row for a removed one), so a redraw of the
   list can put focus back on the same control. Shared by the panel and the full-screen view's queue. */
export function upFocusSpec(root) {
 const active = typeof document !== 'undefined' ? document.activeElement : null;
 if (!(active && root && typeof root.contains === 'function' && root.contains(active) && active.dataset)) return null;
 const act = active.dataset.act;
 const rowAct = act === 'rowMore' || act === 'skipU' || act === 'retryU';
 const link = act === 'go';
 if (act !== 'jump' && act !== 'removeQ' && act !== 'clearQ' && !rowAct && !link) return null;
 const row = typeof active.closest === 'function' ? active.closest('.uprow') : null;
 // Retry also sits beside the current song's warning, outside the list.
 if ((rowAct || link) && !row) return null;
 const siblings = row && row.parentNode && row.parentNode.children ? row.parentNode.children : [];
 // An artist link has no queue key of its own: it is found again by its row's and its artist's id.
 const key = link ? row.querySelector('.upbtn[data-key]')?.dataset.key : active.dataset.key;
 return {act, key, id: link ? active.dataset.id : undefined, row: Math.max(0, Array.prototype.indexOf.call(siblings, row))};
}

/* Lyrics take over the panel under its header (player/lyrics.js). The choice stays over song changes and restarts. */
export const npLyricsOn = () => store.npLyrics === true;
/* The Up next scroll position from before lyrics covered the list, so closing them brings it back. */
let upBeforeLyrics = null;
export function toggleNPLyrics(on) {
 const next = on === undefined ? !npLyricsOn() : !!on;
 if (next === npLyricsOn()) return next;
 if (next) upBeforeLyrics = upScroll($('#np'), 'np');
 // A running song animation would be left pointing at a panel that is about to change.
 settleSongTransitions();
 store.npLyrics = next;
 save();
 resetNPKey();
 onPlayerChange({repaintOnly: true});
 return next;
}
/* An unavailable song keeps its warning with Skip and Retry, in either form of the panel. */
const npWarnHtml = () => S.cur && S.cur.unavailable ? '<div class="npwarn"><span class="warn" role="status">' + esc(reasonText(S.cur.unavailable)) + '</span>' + curFixButtons() + '</div>' : '';

export function renderNP() {
 const np = $('#np'), s = curSong(), side = coverInSidebar(), lyrics = npLyricsOn();
// Full screen and the mini player open from here too; Lyrics and the sleep timer follow; the panel's own hide button stays last.
 const lyricsLabel = lyrics ? 'Hide lyrics' : 'Show lyrics';
 const head = '<div class="nphead"><h2>' + (lyrics ? 'Lyrics' : 'Now playing') + '</h2><span class="nphbtns"><button class="iconbtn" data-act="openMini" aria-label="Open the mini player" title="Mini player">' + icon('mini', 2) + '</button><button class="iconbtn" data-act="openFS" aria-label="Open full screen Now playing" title="Full screen">' + icon('expand', 2) + '</button>'
  + '<button class="iconbtn" data-act="lyrics" aria-pressed="' + lyrics + '" aria-label="' + lyricsLabel + '" title="' + lyricsLabel + '">' + icon('lyrics', 2) + '</button>' + sleepButtonHtml()
  + '<button class="iconbtn" data-act="hideNP" aria-label="Hide Now playing panel">' + icon('right', 2) + '</button></span></div>';
 // Rebuilding the header drops a focused button in it; focus goes back to the same one.
 const active = typeof document !== 'undefined' ? document.activeElement : null;
 const headAct = active && typeof active.closest === 'function' && typeof np.contains === 'function' && np.contains(active) && active.closest('.nphead') ? active.dataset.act : null;
 if (lyrics) renderNPLyrics(np, s, head); else renderNPSong(np, s, side, head);
 if (headAct) { const again = typeof np.querySelector === 'function' ? np.querySelector('.nphead [data-act="' + headAct + '"]') : null; if (again) again.focus({preventScroll: true}); }
 if (np.classList) { np.classList.toggle('cover-side', side); np.classList.toggle('lyrics-on', lyrics); }
}
/* Lyrics on: the header, what must not be hidden (a warning, a SoundCloud item's credit) and the lyrics to the bottom. The
   lyrics element is the same one before and after, so its scroll, focus and following state stay. */
function renderNPLyrics(np, s, head) {
 panelLyrics.keep();
 cancelWithin(np);
 np.innerHTML = head + npWarnHtml() + (s && s.sc ? scCredit(s) : '') + '<div class="nplyrics"></div>';
 panelLyrics.mount(typeof np.querySelector === 'function' ? np.querySelector('.nplyrics') : null);
}
function renderNPSong(np, s, side, head) {
 panelLyrics.hide();
 let body;
 if (!s) body = '<div class="bigart art blank npblank">' + MARK + '</div><div class="nptitle"><div><h3>Nothing playing</h3>' + (S.locked && live ? '<div class="sub">Sign in to play your music.</div>' : '') + '</div></div>';
 else {
  // A SoundCloud item credits its uploader and links the logo and the original page. It has no
  // artist or album page and no like: it is not part of the library. The panel has no heart at all: the play bar's heart is
  // the one like button for the current song (it is always on screen and never moves).
  // With the big cover in the sidebar the panel drops its own cover: title, artist and album sit at the
  // top and Up next takes the freed space.
  body = (side ? '' : bigCoverArt(s, 'bigart', npShown())) + '<div class="nptitle"><div class="ellipsis"><h3 class="ellipsis" tabindex="0">' + esc(s.title) + '</h3><div class="sub ellipsis">' + artistLinkHtml(s) + (albumTitle(s) ? ' · ' + albumLinkHtml(s) : '') + '</div></div></div>';
  if (s.sc) body += scCredit(s);
  body += npWarnHtml();
 }

 const scrolled = upBeforeLyrics !== null ? upBeforeLyrics : upScroll(np, 'np');
 upBeforeLyrics = null;
 const up = S.up.slice(0, upShown.np);
 const notice = autoplayNotice();
 // In a Mash a guest's Up next is the host's queue.
 const mash = mashQueueHtml();
 const list = mash !== null ? mash : up.length ? up.map((e, i) => upRowHtml(e, i, S.up)).join('') + upMoreHtml(up.length) : '<div class="upempty">' + (notice ? esc(notice) : 'Nothing queued.') + '</div>';
 cancelWithin(np);
 const focusSpec = upFocusSpec(np);
 keepFocus(np, () => { np.innerHTML = head + body + '<div class="rule"></div><div class="uphead"><h2 id="uph">Up next</h2>' + (S.up.length && mash === null ? '<button class="linkbtn" data-act="clearQ">Clear</button>' : '') + '</div><div class="uplist" role="list" aria-labelledby="uph" tabindex="-1">' + list + '</div>'; }, '[data-act="hideNP"]');
 afterQueueRender();
 fillMashPics(np);
 restoreUpScroll(np, scrolled);
 if (focusHideAfterClear) {
  focusHideAfterClear = false;
  const hide = typeof np.querySelector === 'function' ? np.querySelector('[data-act="hideNP"]') : null;
  if (hide && typeof hide.focus === 'function') hide.focus({preventScroll: true});
 } else if (focusSpec) restoreUpRowFocus(np, focusSpec);
}
/* Lays the covers as they are now on the panel as it is drawn. False when there is nothing to lay them on. */
function patchNP() {
 const np = $('#np'), s = curSong();
 // Lyrics show no covers.
 if (npLyricsOn()) return true;
 if (s && !coverInSidebar() && !patchCover(np.querySelector('.bigart:not(.song-ghost):not(.coverfold)'), bigCoverArt(s, 'bigart', npShown()))) return false;
 return patchRows(np);
}
export function markPlaying() {
 const id = S.cur && S.cur.song;
 // A SoundCloud song has an id of its own for every queue entry, so a row of a list knows it by its link.
 const link = scTrackLink(song(id)), ids = link ? [id, 'sc.search.' + link, 'sc.browse.' + link, 'scLike:' + link] : [id];
 // A row that lists the song under the id it had before Apple moved it plays too.
 if (S.cur && S.cur.was) ids.push(S.cur.was);
 // A merged search row lists every version it stands for, and counts as playing when any of them plays.
 $$('[data-song]').forEach(el => { const on = !!id && (ids.includes(el.dataset.song) || (el.dataset.versions || '').split(' ').some(v => ids.includes(v))); el.classList.toggle('playing', on); });
 // The brand mark bounces while audio plays; a song row mark only bounces while its row is the current song
 // and audio plays. Paused or stopped removes is-playing everywhere, so the supplied CSS shows the still mark.
 $$('.bn-np').forEach(m => {
  const row = typeof m.closest === 'function' ? m.closest('tr[data-song]') || m.closest('.findRow') : null;
  m.classList.toggle('is-playing', !!(S.playing && (!row || row.classList.contains('playing'))));
 });
}
export let lastNPKey = '', lastNPArt = '', lastApple = false, lastShownSong = null, lastShownEntryKey = null;
/* A SoundCloud playlist entry keeps one queue id while the widget moves between sounds. The sound link is
   its identity whenever the queue supplies one, so a title or uploader refresh for the same sound is not a
   song change. A single track's own link identifies it; only a playlist sound with no usable link falls back
   to the refreshed credit. */
function transitionSongKey(s) {
 if (!s) return null;
 if (!s.sc) return s.id;
 const sound = s.sc.sound || (s.sc.link && !/\/sets\//.test(s.sc.link) ? s.sc.link : '');
 if (sound) return s.id + '|sound|' + sound;
 return s.id + '|credit|' + s.title + '|' + s.artistName;
}
/* `opts.repaintOnly` marks a redraw that is not playback (a cover or artist credit arriving for a song already shown): it
   leaves a pending Previous or Next hint for the playback change it belongs to, unless the song on screen did change. */
export function onPlayerChange(opts = {}) {
 const s = curSong(), side = coverInSidebar(), shown = npShown();
 lastShown = shown;
 syncSonicBrand(s);
 const songId = transitionSongKey(s), prevSongId = lastShownSong;
 const changed = !!(prevSongId && songId && prevSongId !== songId);
 // The pending direction is consumed on every playback change so a Prev that only restarted the same song never leaks
 // into a later auto-advance. Without an action or host hint, only the old queue entry itself back at the
 // front of the new queue means Previous; a repeated song under another entry key stays Next.
 const direction = opts.repaintOnly && !changed ? null : takeSongDirection(lastShownEntryKey, S.up && S.up[0] ? S.up[0].key : null);
 const reduced = changed && motionReduced();
 // A local song that fades in over the one before it: its cover and text change with the sound (crossfadeBlend.js).
 const blend = changed && !reduced && canBlend();
 let capture = null;
 if (changed) {
  // Snapshot the on-screen covers before any redraw, including a half-finished fast skip, then drop old ghosts.
  if (!reduced) { holdBlend(); capture = blend ? captureBlend() : captureSongTransitionPlaces(); }
  settleSongTransitions();
 } else if (!songId) settleSongTransitions();
 // A SoundCloud playlist renames its entry as the widget moves to the next sound.
 const key = JSON.stringify([shown, s && s.sc ? [s.title, s.artistName, s.albumName, s.sc.sound, s.art] : 0, s && s.apple ? [s.title, s.artistName, s.albumName, appleCreditKey(s)] : spotifyCreditKey(s), S.up.map(e => { const u = song(e.song); return u && u.sc ? u.title + '|' + u.artistName + '|' + u.art : queuedCreditKey(u); }), S.cur && S.cur.key, S.cur && S.cur.song, S.cur && S.cur.unavailable, S.cur && S.cur.unavailable && S.canNext, S.up.map(e => e.key + (e.unavailable ? '!' + e.unavailable : '') + (pickKind(e.key) ? '*' + pickKind(e.key) : '')), S.upMore, S.locked, side, autoplayNotice(), npLyricsOn(), mashQueueKey()]);
 // A cover alone is laid on what is drawn: the rows, their focus, the scroll and a drag stay.
 const covers = [s].concat(S.up.map(e => song(e.song))).map(u => u && u.apple ? artKey(u.art) : '').join('|');
 if (key !== lastNPKey || (covers !== lastNPArt && !patchNP())) { lastNPKey = key; renderNP(); }
 lastNPArt = covers;
 // Local-only settings lock while an Apple Music or SoundCloud song plays: an open Settings window follows the song.
 const appleNow = !!(s && (s.apple || s.sc));
 if (appleNow !== lastApple) { lastApple = appleNow; if ($('#settings').open) refreshSettings(); }
 renderBar(); renderFullscreen(); renderMini(); syncLyrics(); markPlaying(); applyAccent(); renderSideCover();
 scheduleDemand();
 if (blend) startBlend(capture, songId);
 else if (changed && !reduced) runSongTransitionPlaces({capture, direction, songId});
 else if (!changed && songId) { resumeSongTransitionPlaces(songId); syncBlend(songId); }
 lastShownSong = songId;
 lastShownEntryKey = S.cur ? S.cur.key : null;
 document.title = s ? s.title + ' · ' + artistName(s) : 'Banana';
}
export function resetNPKey() { lastNPKey = ''; }

/* Moves the big cover between the Now playing view and the bottom of the sidebar. The layer flies
   from the box it is leaving to the box it is entering; with Reduce animations on it swaps at once. */
export function toggleCoverInSidebar(open, opts = {}) {
 const s = curSong();
 const was = coverInSidebar();
 const next = open === undefined ? !was : !!open;
 if (next === was) return was;
 if (next && !s) { renderSideCover(); return false; }
 // Moving the cover is instant: stop running song animations and drop every old-cover copy before measuring.
 settleSongTransitions();
 const from = rectOf($(next ? '#barNow .barcover' : '#sideCover'));
 // The panel's own cover is measured before the redraw drops it, so it can fold away instead of vanishing.
 const panelCover = next ? rectOf($('#np .bigart')) : null;
 rememberCover(next);
 resetNPKey();
 onPlayerChange();
 foldPanelCover(next, s, panelCover);
 const dest = $(next ? '#sideCover' : '#barNow .barcover');
 const to = rectOf(dest);
 const reveal = () => { if (dest && dest.classList) dest.classList.remove('cover-arriving'); };
 if (dest && dest.classList) dest.classList.add('cover-arriving');
 slideBar(next ? 1 : -1);
 flyCover(from, s, to, reveal, next);
 syncSling();
 if (opts.focus) { const arrow = $(next ? '#sideCover .coverarrow' : '#barNow .coverarrow'); if (arrow && arrow.focus) arrow.focus({preventScroll: true}); }
 return next;
}
