import {fmt} from '../logic/util.js';
import {S, curSong} from '../state.js';
import {icon} from '../ui/icons.js';
import {SHAPES, SPEAKER, playLabel, renderVolume, repeatLabel, setIn, slider, tickProgress} from './bar.js';

/* ---------- Transport copies: the full-screen Now playing view and the mini player ----------
   The play bar owns the transport. These two surfaces show the same controls and run the same code: every button carries the
   bar's own data-act (toggle, prev, next, shuffle, repeat, mute), so main.js, A.* and the host see one set of actions, and the two
   sliders carry data-slider="seek" | "vol" so player/sliders.js drags, clamps and sends them exactly as it does the bar's.
   The look is the play bar handoff's (playbar.css): the play/pause morph with its exact clip-path shapes, the shuffle and repeat
   dots, the repeat-one badge, the speaker waves and X. This module only builds the markup once per surface and keeps the states
   in step; syncTransport is called from the player-change redraw like renderBar is, and writes only what changed. */

/* Hooks are data-ctl attributes (not ids), so a surface can exist beside the bar without duplicate ids. */
export const ctl = (root, name) => root && typeof root.querySelector === 'function' ? root.querySelector('[data-ctl="' + name + '"]') : null;

/* The five transport buttons, in the bar's order. `big` is the 52px yellow play button; the mini player uses the smaller size. */
export function ctrlsHtml() {
 return '<div class="ctrls">' +
  '<button class="ctl tg" data-ctl="shuffle" data-act="shuffle" aria-label="Shuffle">' + icon('shuffle') + '<span class="dot"></span></button>' +
  '<button class="ctl" data-ctl="prev" data-act="prev" aria-label="Previous">' + icon('prev') + '</button>' +
  '<button class="ctl big" data-ctl="play" data-act="toggle"><span class="pmbox" aria-hidden="true"><span class="pm" data-pm="L"></span><span class="pm" data-pm="R"></span></span></button>' +
  '<button class="ctl" data-ctl="next" data-act="next" aria-label="Next">' + icon('next') + '</button>' +
  '<button class="ctl tg" data-ctl="repeat" data-act="repeat" data-mode="off">' + icon('repeat') + '<span class="one">1</span><span class="dot"></span></button></div>';
}
/* Elapsed time, the seek slider and the length, in the bar's own row. */
export function progHtml() {
 return '<div class="prog"><span class="tm" data-tpos>0:00</span>' + slider('seek', 'Seek', ' data-slider="seek" aria-valuenow="0" aria-valuemax="1" aria-disabled="true"', true) + '<span class="tm" data-tdur>0:00</span></div>';
}
/* The mute button with the speaker and the volume slider. */
export function volumeHtml() {
 return '<div class="volrow"><button class="ctl" data-ctl="mute" data-act="mute" aria-label="Mute" data-spk="w1 w2">' + SPEAKER + '</button>' + slider('vol', 'Volume', ' data-slider="vol" aria-valuemax="100"', true) + '</div>';
}

/* Keeps one surface's controls in step with the player. `cache` is that surface's own change cache, so a write happens only when a
   value changed (replacing a button would drop a click in flight and its keyboard focus). */
export function syncTransport(root, cache) {
 if (!root) return;
 const s = curSong(), dur = s ? s.durationMs || 0 : 0, playing = S.playing || S.playPending;
 const play = ctl(root, 'play');
 setIn(cache, 'shuffle', S.shuffle, v => { const b = ctl(root, 'shuffle'); if (b) b.setAttribute('aria-pressed', v); });
 setIn(cache, 'prev', !s, v => { const b = ctl(root, 'prev'); if (b) b.disabled = v; });
 setIn(cache, 'next', !(s && S.canNext), v => { const b = ctl(root, 'next'); if (b) b.disabled = v; });
 setIn(cache, 'playing', playing, v => {
  if (!play) return;
  const l = root.querySelector('[data-pm="L"]'), r = root.querySelector('[data-pm="R"]');
  if (l) l.style.clipPath = v ? SHAPES.pauseL : SHAPES.playL;
  if (r) r.style.clipPath = v ? SHAPES.pauseR : SHAPES.playR;
  play.setAttribute('aria-label', playLabel(v));
 });
 setIn(cache, 'repeat', S.repeat, v => { const b = ctl(root, 'repeat'); if (!b) return; b.dataset.mode = v; b.setAttribute('aria-pressed', v !== 'off'); b.setAttribute('aria-label', repeatLabel(v)); });
 setIn(cache, 'dur', dur + '|' + !s, () => {
  const r = root.querySelector('[data-slider="seek"]');
  if (r) { r.setAttribute('aria-valuemax', Math.max(1, Math.round(dur / 1000))); r.setAttribute('aria-disabled', String(!s)); r.tabIndex = s ? 0 : -1; }
  const d = root.querySelector('[data-tdur]'); if (d) d.textContent = fmt(dur);
 });
 // The volume and the position are drawn for every copy at once by renderVolume and tickProgress (bar.js).
 renderVolume(); tickProgress();
}
