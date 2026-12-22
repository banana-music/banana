import {LYRICS_MOTION as M} from './lyricsMotion.js';

/* ---------- The sung line's letters, drawn on one canvas ----------
   As elements of their own, 30 letters are 30 pictures the browser lays over each other on every frame, each with a glow to
   blur and a style to work out. Here each letter is drawn once, into a sheet, and a frame only copies it from there to where
   the wave has it. The spans stay in the page, unseen: they wrap the line and say where every letter goes. */

/* Room around the line for the lift and the glow, and around a letter in the sheet for what reaches out of its box, in px. */
const PAD = 28, EDGE = 5;
const SHEET = 2048;
/* The light on the crest: the module's own cream. */
const SHINE = /\((.*),/.exec(M.unsungColor)[1];
/* A letter not sung yet is the sung colour at this strength (--lyr-unsung in lyrics.css). */
const UNSUNG = +/([\d.]+)\)$/.exec(M.unsungColor)[1];
/* To a whole pixel, halves down as the browser has it, in spite of the last digits a scale leaves behind. */
const snap = v => Math.floor(v + .492);
const NUMBERS = /-?[\d.]+(?=%)/g, GLOW = /([\d.]+)px rgba\((.*),([\d.]+)\)/;

/* A blur is the dearest thing to draw, and the same letters come back all song long. So each character's glow is drawn once
   at a few widths, and the ones in between are two of them over each other. A glow has no fine detail, so about a third of a
   pixel for each px is enough on any screen, and the sheet holds some 160 characters. */
const WIDTHS = [3, 4, 5, 6, 7.5, 9], SMALL = .35, GLOWS = {width: 1024, height: 1024};
const glows = {look: '', sheet: null, g: null, cells: new Map(), x: 0, y: 0, row: 0};
function glowOf(text, wide, font) {
 const look = font(1);
 const room = Math.ceil(3 * WIDTHS.at(-1) * SMALL) + 1, w = Math.ceil(wide * SMALL) + 2 * room, h = Math.ceil(40 * SMALL) + 2 * room, all = w * WIDTHS.length;
 // Past the end of its row a glow goes to the next one, and that one has to fit too.
 const top = glows.x + all > GLOWS.width ? glows.y + glows.row : glows.y;
 if (glows.look !== look || !glows.cells.has(text) && top + h > GLOWS.height) {
  if (!glows.sheet) { glows.sheet = document.createElement('canvas'); glows.g = glows.sheet.getContext('2d'); }
  Object.assign(glows.sheet, GLOWS); Object.assign(glows, {look, x: 0, y: 0, row: 0}); glows.cells = new Map();
 }
 let cell = glows.cells.get(text);
 if (cell) return cell;
 const g = glows.g;
 if (glows.x + all > GLOWS.width) { glows.x = 0; glows.y += glows.row; glows.row = 0; }
 cell = {x: glows.x, y: glows.y, w, h, room, foot: room + Math.round(28 * SMALL)};
 WIDTHS.forEach((width, k) => {
  g.save();
  g.beginPath(); g.rect(cell.x + k * w, cell.y, w, h); g.clip();
  // Only the glow: the letter itself is drawn off the sheet and its shadow brought back.
  g.shadowColor = `rgb(${SHINE})`; g.shadowBlur = 2 * width * SMALL; g.shadowOffsetX = 2 * GLOWS.width;
  g.setTransform(SMALL, 0, 0, SMALL, cell.x + k * w + room - 2 * GLOWS.width, cell.y + cell.foot);
  g.font = font(1); g.fontKerning = 'none'; g.fillText(text, 0, 0);
  g.restore();
 });
 glows.x += all; glows.row = Math.max(glows.row, h);
 glows.cells.set(text, cell);
 return cell;
}

/* `letters` holds a span for each character, with holes for the spaces. Null when the line cannot be drawn this way. */
export function createLetters(line, box, letters, isEmoji, glowing) {
 const canvas = document.createElement('canvas'), sheet = document.createElement('canvas');
 const g = canvas.getContext && canvas.getContext('2d'), s = g && sheet.getContext('2d');
 if (!s) return null;
 const frame = box.getBoundingClientRect(), wide = box.offsetWidth, tall = box.offsetHeight;
 if (!wide || !frame.width) return null;
 // The line may be on its way to another size, so the places are read against the box's own.
 const shown = frame.width / wide, dpr = globalThis.devicePixelRatio || 1, ratio = dpr * M.activeScale;
 const edge = Math.ceil(EDGE * ratio);
 canvas.className = 'lyr-canvas';
 canvas.width = Math.ceil((wide + 2 * PAD) * ratio); canvas.height = Math.ceil((tall + 2 * PAD) * ratio);
 canvas.style.width = canvas.width / dpr + 'px'; canvas.style.height = canvas.height / dpr + 'px';
 /* The canvas has a pixel for each one of the screen, and the two must fall on each other once the line rests at its full
    size, or every letter would look soft. The browser starts a scaled element on a whole pixel, and so the canvas inside it
    before its own transform. The line grows from the middle of its left edge. All of this is in screen pixels. */
 const at = line.getBoundingClientRect(), inX = (frame.left - at.left) / shown * dpr, inY = (frame.top - at.top) / shown * dpr;
 const middle = line.offsetHeight / 2 * dpr, grown = y => middle + (y - middle) * M.activeScale;
 const startX = Math.round((inX - PAD * dpr) * M.activeScale), startY = Math.round(grown(inY - PAD * dpr));
 canvas.style.transform = `translate(${(startX / M.activeScale - snap(inX)) / dpr}px, ${(middle + (startY - middle) / M.activeScale - snap(inY)) / dpr}px) scale(${1 / M.activeScale})`;

 const look = getComputedStyle(letters.find(Boolean)), font = size => `${look.fontWeight} ${parseFloat(look.fontSize) * size}px ${look.fontFamily}`;
 // The browser rounds a font's height at its size on the screen.
 s.font = font(dpr);
 const {fontBoundingBoxAscent, fontBoundingBoxDescent} = s.measureText('x'), up = Math.round(fontBoundingBoxAscent), down = Math.round(fontBoundingBoxDescent);
 const cells = [];
 let x = 0, y = 0, row = 0;
 letters.forEach((el, i) => {
  const r = el.getBoundingClientRect(), left = snap((r.left - at.left) / shown * dpr) * M.activeScale - startX;
  const width = r.width / shown * ratio, height = r.height / shown * ratio, w = Math.ceil(width) + 2 * edge + 1, h = Math.ceil(height) + 2 * edge;
  if (x + w > SHEET) { x = 0; y += row; row = 0; }
  // Across, a letter sits in the sheet exactly as it will on the canvas, so copying it does not soften it. Its baseline is on a
  // whole pixel in both.
  const base = snap((r.height / shown * dpr - up - down) / 2 + up), foot = edge + Math.round(base * M.activeScale);
  cells[i] = {text: el.textContent, emoji: isEmoji(el.textContent), x, y, w, h, at: Math.floor(left) - edge, part: left - Math.floor(left), width, foot, top: Math.round(grown(snap((r.top - at.top) / shown * dpr) + base)) - startY - foot};
  x += w; row = Math.max(row, h);
 });
 sheet.width = y ? SHEET : x; sheet.height = Math.max(1, y + row);
 s.font = font(1);
 s.fontKerning = 'none';
 const write = emoji => cells.forEach(c => {
  if (c.emoji !== emoji) return;
  s.setTransform(ratio, 0, 0, ratio, c.x + edge + c.part, c.y + c.foot);
  s.fillText(c.text, 0, 0);
 });
 write(false);
 // Painted over afterwards, as the browser does for text filled with a background: the edges come out the same.
 s.setTransform(1, 0, 0, 1, 0, 0);
 s.globalCompositeOperation = 'source-in';
 s.fillStyle = look.color; s.fillRect(0, 0, sheet.width, sheet.height);
 s.globalCompositeOperation = 'source-over';
 write(true);
 box.appendChild(canvas);
 // Two rounds: a sheet that was full starts empty again, and the first letters are then drawn anew.
 if (glowing) for (let round = 0; round < 2; round++) cells.forEach(c => { c.glow = glowOf(c.text, c.width / ratio, font); });

 function shine(c, top, width, alpha) {
  const cell = c.glow, size = ratio / SMALL, k = Math.max(0, WIDTHS.findLastIndex((w, i) => w <= width && i < WIDTHS.length - 1));
  const part = Math.min(1, (width - WIDTHS[k]) / (WIDTHS[k + 1] - WIDTHS[k]));
  for (const [n, share] of [[k, 1 - part], [k + 1, part]]) {
   if (!share) continue;
   g.globalAlpha = alpha * share;
   g.drawImage(glows.sheet, cell.x + n * cell.w, cell.y, cell.w, cell.h, c.at + edge + c.part - cell.room * size, top + c.foot - cell.foot * size, cell.w * size, cell.h * size);
  }
 }

 /* One frame of the design's motion. `glowing` is off on the light theme. */
 function draw(frames, glowing) {
  g.clearRect(0, 0, canvas.width, canvas.height);
  cells.forEach((c, i) => {
   const f = frames[i], top = c.top + f.ty * ratio, glow = glowing && GLOW.exec(f.filter);
   const [sung, unsung] = c.emoji ? [100, 200] : f.background.match(NUMBERS).map(Number);
   const strength = column => 1 - (1 - UNSUNG) * Math.max(0, Math.min(1, ((column + .5 - edge - c.part) / c.width * 100 - sung) / (unsung - sung)));
   const from = strength(0), to = strength(c.w - 1);
   if (glow) shine(c, top, +glow[1], glow[3] * (from + to) / 2);
   if (from === to) {
    g.globalAlpha = from;
    g.drawImage(sheet, c.x, c.y, c.w, c.h, c.at, top, c.w, c.h);
    return;
   }
   // The soft edge of the fill crosses this letter: equal columns go together, the rest one by one.
   for (let a = 0, b; a < c.w; a = b) {
    const alpha = strength(a);
    b = a + 1;
    while (b < c.w && strength(b) === alpha) b++;
    g.globalAlpha = alpha;
    g.drawImage(sheet, c.x + a, c.y, b - a, c.h, c.at + a, top, b - a, c.h);
   }
  });
  g.globalAlpha = 1;
 }
 return {canvas, draw, remove() { canvas.remove(); }};
}
