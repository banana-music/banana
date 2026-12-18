import {icon} from './icons.js';

/* ---------- The one heart ----------
   Every like button in Banana (play bar, song rows, search, headers, future places) is drawn by heartBtn in
   views/shared.js from heartInner() below and animated by popHeart() on a click, so the pop and the burst have a single
   source. The motion is the play bar handoff's: the heart plays pbPop (scale 1 > .7 > 1.25 > 1 over .42s) and, when the
   click liked the song, six 5px dots burst 16px from the heart's centre, evenly around the circle from the top
   (pbBurst .5s after .08s). Unliking only pops. The CSS lives in components.css; reduced motion (the setting or the
   OS) removes it there while the fill still changes. */
export const BURST_DOTS = 6;
const BURST = '<span class="hburst" aria-hidden="true">' + '<i></i>'.repeat(BURST_DOTS) + '</span>';
/* The heart's contents: the outline icon, which CSS fills when aria-pressed is true, and the burst dots. */
export const heartInner = () => icon('heart') + BURST;
/* Dot k's end point: evenly around a 16px circle, the first straight up. The CSS holds the same numbers. */
export function burstOffsets(radius = 16) {
 return Array.from({length: BURST_DOTS}, (_, k) => {
  const a = (k / BURST_DOTS) * Math.PI * 2 - Math.PI / 2;
  return {dx: Math.round(Math.cos(a) * radius), dy: Math.round(Math.sin(a) * radius)};
 });
}
/* Restart the pop (and the burst for a like) on one heart button: drop the classes, force a reflow so the browser sees the
   change, then add them back. A repeat click replays the whole animation every time. */
export function popHeart(button, liked) {
 if (!button || !button.classList) return;
 button.classList.remove('pop');
 button.classList.remove('burst');
 void button.offsetWidth;
 button.classList.add('pop');
 if (liked) button.classList.add('burst');
}
