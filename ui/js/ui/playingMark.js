import {move} from '../beat.js';
import {ICE} from '../christmas.js';
import {motionReduced, whenMotionChanges} from '../motion.js';
import {$$} from './dom.js';
import {NP_CUTS} from './icons.js';

/* ---------- The mark that bounces while a song plays ----------
   The logo, and the mark that stands where the number of the playing song was. The still mark is an svg (icons.js, index.html).
   While it bounces, a canvas over it draws the same bars, and the svg hides (now-playing-mark.css). A canvas because it can be
   drawn on the page's own beat (beat.js): as animations of the browser, seven bars were shown anew in every frame of the screen
   and cost more than everything else on the page together. */

const LOOP_MS = 1600, TURN_MS = 40;
/* From the design board: how tall each bar is at 24 moments of the loop, in the picture's own units. A bar grows and shrinks
   around its middle, and in between it changes at an even pace. In one turn its ends move by half a pixel at most. */
export const HEIGHTS = {
 s: [
  [18, 21.6, 23.7, 23.6, 21.5, 18.5, 15.8, 14.5, 14.6, 15.6, 16.8, 17.6, 18, 18.5, 19.3, 20.4, 21.5, 21.6, 20.2, 17.6, 14.6, 12.5, 12.4, 14.5],
  [28.4, 25.2, 20.6, 16.6, 14.9, 16, 19.4, 23.4, 26.5, 27.6, 26.8, 24.9, 23, 21.8, 21.3, 21, 20.3, 19.4, 18.7, 19.1, 21.1, 24.3, 27.5, 29.3],
  [20.9, 19.9, 21.9, 26.6, 32.2, 36.3, 37.3, 34.7, 29.7, 24.5, 21.2, 20.7, 22.6, 25.7, 28.5, 30, 30.4, 30.4, 30.7, 31.2, 31.4, 30.4, 27.8, 24.1],
  [23.7, 26.2, 28, 28, 25.7, 21.7, 17.5, 15, 15.3, 18.2, 22.6, 26.6, 28.7, 28.3, 25.9, 23, 20.6, 19.6, 19.6, 20, 20.3, 20.3, 20.6, 21.6],
  [18.6, 17.7, 16.3, 14.7, 13.8, 14.4, 16.7, 19.9, 22.8, 24.1, 23.1, 20.1, 16.4, 13.5, 12.5, 13.5, 16, 18.7, 20.5, 21, 20.6, 19.8, 19.3, 19]
 ],
 m: [
  [14.8, 17.6, 19.4, 19.3, 17.6, 15.1, 13, 11.9, 11.9, 12.8, 13.7, 14.4, 14.8, 15.1, 15.8, 16.7, 17.6, 17.6, 16.6, 14.4, 11.9, 10.2, 10.1, 11.9],
  [23, 20.4, 16.7, 13.5, 12.1, 13, 15.7, 19, 21.5, 22.4, 21.7, 20.2, 18.7, 17.7, 17.3, 17, 16.4, 15.7, 15.1, 15.5, 17.1, 19.7, 22.3, 23.7],
  [19.1, 18.1, 20, 24.3, 29.4, 33.2, 34, 31.7, 27.1, 22.4, 19.3, 18.9, 20.7, 23.5, 26, 27.4, 27.8, 27.8, 28, 28.5, 28.7, 27.8, 25.4, 22],
  [29.5, 32.6, 34.9, 34.9, 32, 27, 21.8, 18.7, 19, 22.7, 28.2, 33.2, 35.8, 35.2, 32.3, 28.6, 25.7, 24.4, 24.4, 25, 25.3, 25.3, 25.6, 26.9],
  [26.2, 25, 23, 20.8, 19.5, 20.3, 23.5, 28.1, 32.2, 34, 32.6, 28.4, 23.2, 19.1, 17.6, 19.1, 22.6, 26.3, 28.9, 29.7, 29.1, 28, 27.2, 26.8],
  [17.6, 18.1, 18.4, 19.2, 20.3, 21.4, 21.7, 20.7, 18.2, 15.2, 12.8, 12.3, 14.1, 17.4, 21.1, 23.6, 23.8, 22, 19.1, 16.3, 14.7, 14.6, 15.5, 16.7],
  [16.7, 15.4, 14.5, 14.1, 13.9, 13.5, 12.9, 12.4, 12.5, 13.6, 15.6, 17.8, 19.2, 19, 17.1, 14.1, 11.4, 9.9, 10.3, 12.3, 15, 17.2, 18.2, 17.9]
 ]
};
export function heightAt(heights, ms) {
 const at = ms % LOOP_MS / LOOP_MS * heights.length, k = Math.floor(at);
 return heights[k] + (heights[(k + 1) % heights.length] - heights[k]) * (at - k);
}

/* The marks that bounce now, by their element. */
const marks = new Map();

/* The screen's own pixels under each canvas, so that no bar looks soft at any zoom. A mark that is not laid out, such as the one
   under the pointer's play button, has none, and draws nothing. */
const exact = typeof ResizeObserverEntry === 'function' && 'devicePixelContentBoxSize' in ResizeObserverEntry.prototype;
const sizes = typeof ResizeObserver === 'function' ? new ResizeObserver(entries => {
 for (const {target, contentRect, devicePixelContentBoxSize} of entries) {
  const mark = marks.get(target.parentNode);
  if (!mark || mark.canvas !== target) continue;
  const [wide, tall] = devicePixelContentBoxSize ? [devicePixelContentBoxSize[0].inlineSize, devicePixelContentBoxSize[0].blockSize] : [contentRect.width, contentRect.height].map(v => Math.round(v * devicePixelRatio));
  target.width = wide; target.height = tall;
  // As the svg fits its picture into its box: whole, in the middle.
  const [x, y, w, h] = mark.box, scale = Math.min(wide / w, tall / h);
  mark.fit = wide && tall ? [scale, 0, 0, scale, (wide - w * scale) / 2 - x * scale, (tall - h * scale) / 2 - y * scale] : null;
  if (mark.fit) draw(mark, performance.now());
 }
 move(turn);
}) : null;

/* The colour is the still mark's, whatever theme sets it. The Christmas logo's bars are ice with a little snow on top. */
const colourOf = el => el.classList.contains('brand-mark') && document.documentElement.classList.contains('christmas') ? ICE : getComputedStyle(el.querySelector('svg g')).fill;

function draw(mark, now) {
 const {canvas, pen, cut} = mark, colour = mark.colour || (mark.colour = colourOf(canvas.parentNode));
 pen.setTransform(1, 0, 0, 1, 0, 0);
 pen.clearRect(0, 0, canvas.width, canvas.height);
 pen.setTransform(...mark.fit);
 pen.beginPath();
 NP_CUTS[cut].bars.forEach(([x, y, w, h], i) => {
  const tall = heightAt(HEIGHTS[cut][i], now), foot = y + h / 2 + tall / 2;
  if (colour === ICE) {
   // Each bar has its own ice: as tall as the bar gets, and standing at its foot.
   const ice = pen.createLinearGradient(0, foot - Math.max(...HEIGHTS[cut][i]), 0, foot);
   for (const [at, shade] of ICE) ice.addColorStop(at, shade);
   pen.fillStyle = ice;
   pen.beginPath();
  }
  pen.roundRect(x, foot - tall, w, tall, w / 2);
  if (colour === ICE) pen.fill();
 });
 if (colour === ICE) return;
 pen.fillStyle = colour;
 pen.fill();
}
function turn(now) {
 let any = false;
 for (const [el, mark] of marks) {
  if (!el.isConnected) stop(el);
  else if (mark.fit) { draw(mark, now); any = true; }
 }
 return any ? TURN_MS : 0;
}

function start(el) {
 if (!sizes) return;
 const svg = el.querySelector('svg'), canvas = document.createElement('canvas'), pen = canvas.getContext('2d');
 marks.set(el, {canvas, pen, cut: el.classList.contains('bn-np--s') ? 's' : 'm', box: svg.getAttribute('viewBox').split(' ').map(Number), fit: null, colour: null});
 el.append(canvas);
 el.classList.add('is-moving');
 sizes.observe(canvas, exact ? {box: 'device-pixel-content-box'} : undefined);
}
function stop(el) {
 const {canvas} = marks.get(el);
 marks.delete(el);
 sizes.unobserve(canvas);
 canvas.remove();
 el.classList.remove('is-moving');
}

/* Starts and stops the marks to match the page: those of the song that plays bounce (is-playing, nowplaying.js), but not with
   less motion, and not where nobody sees them: under the full-screen view, which makes everything behind it inert, or under the
   GTA logo once it stands in the logo's place (gta-mode.css). */
export function syncMarks() {
 const still = motionReduced();
 for (const el of marks.keys()) if (!el.isConnected) stop(el);
 for (const el of $$('.bn-np')) {
  const on = !still && el.classList.contains('is-playing') && !el.closest('[inert],[data-gta="on"]'), mark = marks.get(el);
  if (on && !mark) start(el); else if (!on && mark) stop(el);
  // The accent may follow the song's cover, and a theme may have changed.
  else if (mark) mark.colour = null;
 }
 if (marks.size) move(turn);
}
whenMotionChanges(syncMarks);
