import {SET, Sim, live} from '../host.js';
import {keyOk, reasonShort, reasonText} from '../logic/availability.js';
import {clamp, fmt} from '../logic/util.js';
import {motionReduced} from '../motion.js';
import {S, curSong, currentLikeId, position, seekDrag, song, store} from '../state.js';
import {artKey} from '../ui/art.js';
import {patchCover} from '../ui/artRegistry.js';
import {$, $$, esc} from '../ui/dom.js';
import {keepFocus} from '../ui/focus.js';
import {MARK, icon} from '../ui/icons.js';
import {heartBtn, likeableSong} from '../views/shared.js';
import {appleCreditKey, artistLinkHtml, spotifyCreditKey} from '../ui/links.js';
import {scLogoStatic} from '../soundcloud.js';
import {barCoverHtml, coverArt, coverInSidebar} from './cover.js';
import {npShown} from './nowplaying.js';

// The bar is built once; host snapshots arrive every tick, so updates touch only what changed.
// Replacing the buttons would drop clicks in flight, keyboard focus and slider drags.
export const barCache = {};
export function setIn(cache, key, value, apply) { if (cache[key] !== value) { cache[key] = value; apply(value); } }
export function setOnce(key, value, apply) { setIn(barCache, key, value, apply); }
/* The words for the play and repeat controls, shared by the bar, the full-screen Now playing view and the mini player. */
export const playLabel = playing => playing ? 'Pause' : 'Play';
export const repeatLabel = mode => mode === 'one' ? 'Repeat one song' : mode === 'all' ? 'Repeat all' : 'Repeat';
/* Play button morph (playbar handoff): two halves, each a clip-path polygon with four points in both shapes, so CSS can
   transition one into the other (playbar.css, .24s). These are the handoff's exact percent strings for its 24-unit box. */
export const SHAPES = {
 pauseL: 'polygon(25.00% 18.75%, 41.67% 18.75%, 41.67% 81.25%, 25.00% 81.25%)',
 pauseR: 'polygon(58.33% 18.75%, 75.00% 18.75%, 75.00% 81.25%, 58.33% 81.25%)',
 playL: 'polygon(29.17% 18.75%, 56.25% 35.00%, 56.25% 65.00%, 29.17% 81.25%)',
 playR: 'polygon(56.25% 35.00%, 81.25% 50.00%, 81.25% 50.00%, 56.25% 65.00%)'
};
/* The speaker: a body, a small wave (volume above 0), a big wave (above 50%) and an X (muted or at 0). bar.js sets
   data-spk on the button and playbar.css fades each part with opacity .2s. */
export const SPEAKER = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M11 5 6 9H2v6h4l5 4z"/><path class="w1" d="M15.5 8.5a5 5 0 0 1 0 7"/><path class="w2" d="M19 5a10 10 0 0 1 0 14"/><path class="mx" d="M16 9.5l5 5M21 9.5l-5 5"/></svg>';
export const speakerState = (volume, muted) => muted || !(volume > 0) ? 'x' : volume > 50 ? 'w1 w2' : 'w1';
export const slider = (id, label, extra = '', bare = false) => '<div class="' + id + '"' + (bare ? '' : ' id="' + id + '"') + ' role="slider" tabindex="0" aria-label="' + label + '" aria-valuemin="0"' + extra + '><div class="track"><div class="fill"></div></div><div class="knob"></div>' + (id === 'seek' ? '<span class="bubble" hidden></span>' : '') + '</div>';
export function buildBar() {
 $('#bar').innerHTML = '<div class="now" id="barNow"></div>' +
  '<div class="center"><div class="ctrls"><button class="ctl tg" id="shufBtn" data-act="shuffle" aria-label="Shuffle">' + icon('shuffle') + '<span class="dot"></span></button><button class="ctl" id="prevBtn" data-act="prev" aria-label="Previous">' + icon('prev') + '</button><button class="ctl big" id="playBtn" data-act="toggle"><span class="pmbox" aria-hidden="true"><span class="pm" id="pmL"></span><span class="pm" id="pmR"></span></span></button><button class="ctl" id="nextBtn" data-act="next" aria-label="Next">' + icon('next') + '</button><button class="ctl tg" id="repBtn" data-act="repeat" data-mode="off">' + icon('repeat') + '<span class="one">1</span><span class="dot"></span></button></div>' +
  '<div class="prog"><span class="tm" id="tPos">0:00</span>' + slider('seek', 'Seek', ' aria-valuenow="0" aria-valuemax="1" aria-disabled="true"') + '<span class="tm" id="tDur">0:00</span></div></div>' +
  '<div class="right"><button class="ctl" data-act="mute" id="muteBtn" aria-label="Mute" data-spk="w1 w2">' + SPEAKER + '</button>' + slider('vol', 'Volume', ' aria-valuemax="100"') + '<button class="ctl" id="fsBtn" data-act="openFS" aria-label="Full screen Now playing" title="Full screen">' + icon('expand') + '</button></div>';
}
/* The arrow in the window's top right corner opens and closes the Now playing panel. It points to where the panel goes:
   right while it is open, left while it is closed. index.html holds the button, so it stays put while the panel slides. It comes
   right before the panel, so Tab goes from the arrow into what it opened. */
function drawPanelArrow(open) {
 const b = $('#npBtn');
 b.innerHTML = icon(open ? 'right' : 'left', 2);
 b.setAttribute('aria-expanded', String(!!open));
 b.setAttribute('title', open ? 'Hide Now playing panel' : 'Show Now playing panel');
}
/* SoundCloud's player says that it plays up to a second before its sound moves. Until then the song still starts. */
const starts = s => S.playPending || !!s.sc && S.playing && S.held;
const drawNow = s => keepFocus($('#bar'), () => { $('#barNow').outerHTML = nowHtml(s); }, '#playBtn');
export function renderBar() {
 if (!$('#playBtn')) buildBar();
 const s = curSong(), dur = s ? s.durationMs || 0 : 0, nowArt = s && s.apple ? artKey(s.art) : '';
 setOnce('now', s ? s.id + '|' + (s.sc ? [s.title, s.artistName, s.sc.sound, s.art].join('|') + '|' : '') + (s.apple ? [s.title, s.artistName, appleCreditKey(s)].join('|') + '|' : '') + spotifyCreditKey(s) + (S.cur && S.cur.key) + '|' + (S.cur && S.cur.unavailable || '') + '|' + (S.cur && S.cur.unavailable ? S.canNext : '') + '|' + (starts(s) ? '1' : '') + '|' + (coverInSidebar() ? 'side' : 'bar') : '', () => { barCache.nowArt = nowArt; drawNow(s); });
 setOnce('nowArt', nowArt, () => { if (!coverInSidebar() && !patchCover($('#barNow .barcover .art:not(.song-ghost)'), coverArt(s))) drawNow(s); });
 setOnce('shuffle', S.shuffle, v => $('#shufBtn').setAttribute('aria-pressed', v));
 setOnce('prev', !s, v => { $('#prevBtn').disabled = v; });
 setOnce('next', !(s && S.canNext), v => { $('#nextBtn').disabled = v; });
 setOnce('playing', S.playing || S.playPending, v => { const b = $('#playBtn'); $('#pmL').style.clipPath = v ? SHAPES.pauseL : SHAPES.playL; $('#pmR').style.clipPath = v ? SHAPES.pauseR : SHAPES.playR; b.setAttribute('aria-label', playLabel(v)); });
 setOnce('repeat', S.repeat, v => { const b = $('#repBtn'); b.dataset.mode = v; b.setAttribute('aria-pressed', v !== 'off'); b.setAttribute('aria-label', repeatLabel(v)); });
 setOnce('dur', dur + '|' + !s, () => { const r = $('#seek'); r.setAttribute('aria-valuemax', Math.max(1, Math.round(dur / 1000))); r.setAttribute('aria-disabled', String(!s)); r.tabIndex = s ? 0 : -1; $('#tDur').textContent = fmt(dur); });
 setOnce('np', npShown(), drawPanelArrow);
 renderVolume(); tickProgress();
}
/* While the seek bar is dragged the time it shows is the dragged time, not the playing clock (sliders.js sets it). */
export let seekPreviewMs = null;
export function setSeekPreview(ms) { seekPreviewMs = ms; }
/* Skip nudge: the arrow of the pressed button moves 4px toward its side and back (playbar.css). The animation restarts on
   every press: drop the class, force a reflow, add it again. Reduced motion (setting or OS) skips it. */
export function nudgeSkip(dir) {
 if (motionReduced()) return;
 // The bar's arrow and the same arrow in the full-screen view and the mini player, whichever are on screen.
 for (const b of [$(dir === 'prev' ? '#prevBtn' : '#nextBtn'), ...$$('[data-ctl="' + dir + '"]')]) {
  if (!b || !b.classList) continue;
  b.classList.remove('nudge'); void b.offsetWidth; b.classList.add('nudge');
 }
}
/* The current entry can be unavailable too. Skip moves on with Next: the host skips only upcoming
   entries. Retry asks the host to try the same entry again. */
export function curFixButtons() {
 const dk = S.cur && keyOk(S.cur.key) ? ' data-key="' + esc(S.cur.key) + '"' : ' disabled';
 return '<button class="mini" data-act="skipCur"' + (S.canNext ? '' : ' disabled') + '>Skip</button><button class="mini" data-act="retryU"' + dk + '>Retry</button>';
}
/* The bar's reason cell is narrow: a short visible label keeps the whole line readable, with the full instruction as
   its tooltip and as screen-reader text instead of truncating the only explanation. */
function warnBar(r) {
 const full = reasonText(r), short = reasonShort(r);
 if (short === full) return '<span class="warn">' + esc(full) + '</span>';
 return '<span class="warn" title="' + esc(full) + '"><span aria-hidden="true">' + esc(short) + '</span><span class="sr">' + esc(full) + '</span></span>';
}
/* The play bar heart follows the shared like rule: local songs and Apple catalog songs; a SoundCloud item or an Apple
   upload without a catalog id has no like. */
export function nowHtml(s) {
 if (!s) return '<div class="now" id="barNow"><span class="art nowblank"><span class="nowmark">' + MARK + '</span></span><div class="ar">Nothing playing</div></div>';
 const un = S.cur && S.cur.unavailable;
 // With the big cover in the sidebar the small cover leaves the bar and the text slides into its place.
 const side = coverInSidebar();
 const art = side ? '' : barCoverHtml(s);
 const reason = un ? warnBar(un) : '';
 // A SoundCloud item keeps its whole credit in the text column: title, the uploader (also beside an
 // error), then the linked logo on its own line. A sibling logo would take the title's width.
 const by = s.sc ? artistLinkHtml(s) + (un ? ' · ' + reason : '') : un ? reason : artistLinkHtml(s);
 const liked = song(currentLikeId(s)) || s;
 const heart = likeableSong(liked) ? heartBtn(liked.id) : '';
 const starting = starts(s) ? '<span class="starting" role="status">Starting...</span>' : '';
 const sub = starting ? starting + (by ? ' · ' : '') + by : by;
 const text = '<div class="ellipsis' + (s.sc ? ' sctext' : '') + '"><div class="tl ellipsis" tabindex="0">' + esc(s.title) + '</div><div class="ar ellipsis">' + sub + '</div>' + (s.sc ? scLogoStatic('SoundCloud', 'sclogo-bar') : '') + '</div>';
 if (!un) return '<div class="now' + (side ? ' no-cover' : '') + '" id="barNow">' + art + text + heart + '</div>';
 // Unavailable: one inner row the bar restacks (title, reason, then Skip and Retry) when the
 // buttons would squeeze the title out. player.css sizes it by the width .now really gets.
 return '<div class="now un' + (side ? ' no-cover' : '') + '" id="barNow"><div class="nowin' + (side ? ' no-cover' : '') + '">' + art + text + '<span class="nowfix">' + curFixButtons() + '</span></div>' + heart + '</div>';
}
export function renderVolume() {
 const v = $('#vol'); if (!v) return;
 const waiting = live && !SET.got, b = $('#muteBtn');
 b.disabled = waiting; v.setAttribute('aria-disabled', String(waiting));
 const val = waiting || S.muted ? 0 : S.volume;
 setOnce('vol', val, () => { v.style.setProperty('--p', val + '%'); v.setAttribute('aria-valuenow', val); v.setAttribute('aria-valuetext', val + '%'); });
 setOnce('mute', speakerState(val, waiting || S.muted), spk => { b.dataset.spk = spk; });
 setOnce('muteLabel', S.muted, muted => b.setAttribute('aria-label', muted ? 'Unmute' : 'Mute'));
 renderVolumeCopies(val, waiting);
}
/* The same volume in the full-screen view and the mini player: their slider and speaker follow the bar's, so a drag or a mute
   in one place shows in all of them. They are drawn only while open, so this costs nothing otherwise. */
function renderVolumeCopies(val, waiting) {
 for (const v of $$('[data-slider="vol"]')) { v.style.setProperty('--p', val + '%'); v.setAttribute('aria-valuenow', val); v.setAttribute('aria-valuetext', val + '%'); v.setAttribute('aria-disabled', String(waiting)); }
 for (const b of $$('[data-ctl="mute"]')) { b.disabled = waiting; b.dataset.spk = speakerState(val, waiting || S.muted); b.setAttribute('aria-label', S.muted ? 'Unmute' : 'Mute'); }
}
/* What each seek bar and each time shows now. The full-screen view and the mini player make new ones whenever they open. */
const shown = new WeakMap();
const shownOn = el => { if (!shown.has(el)) shown.set(el, {}); return shown.get(el); };
function showPlace(el, share, pos, dur) {
 const on = shownOn(el);
 setIn(on, 'share', share, v => el.style.setProperty('--p', v + '%'));
 setIn(on, 'now', Math.round(pos / 1000), v => el.setAttribute('aria-valuenow', v));
 setIn(on, 'text', fmt(pos) + ' of ' + fmt(dur), v => el.setAttribute('aria-valuetext', v));
}
/* The new time goes into the text that is already there. A new piece of text makes the page work out the style of everything. */
function showTime(el, time) { setIn(shownOn(el), 'time', time, () => { if (el.firstChild) el.firstChild.data = time; else el.textContent = time; }); }
/* Runs several times a second while a song plays, so it writes only what changed. The bar moves in steps of a fifth of a
   percent, about a pixel, and follows the pointer exactly while it is dragged. */
export function tickProgress() {
 const r = $('#seek'); if (!r) return;
 const s = curSong(), dur = s ? s.durationMs || 0 : 0, dragged = seekPreviewMs !== null;
 const pos = dragged ? seekPreviewMs : position(), exact = dur ? clamp(pos / dur * 100, 0, 100) : 0;
 const share = dragged ? exact : Math.round(exact * 5) / 5, time = fmt(pos);
 for (const x of [r, ...$$('[data-slider="seek"]')]) showPlace(x, share, pos, dur);
 for (const x of [$('#tPos'), ...$$('[data-tpos]')]) showTime(x, time);
 if (!live && S.playing && dur && pos >= dur && !seekDrag) Sim.skip(true);
}
