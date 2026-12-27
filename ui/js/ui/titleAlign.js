// Big titles start where the lines around them start. A letter has blank space before its ink (the side bearing),
// which grows with the font size and differs per letter, so a large title looks indented beside the small label above
// it. No fixed margin fits every letter: each title is measured and moved by its own amount. `left` on a relatively
// positioned heading moves it without rewrapping it or adding sideways scrolling, and the CSP allows it from script.
const TITLES = '.colhead h1, .pagehead h1, .banner h1, .arthead.wide h1, .hero h1, .hero h3, .find h1';
const LINES = '.kind, .eyebrow, .madeby, .byline, .meta';
// What can move a title. Rows added to a long list move neither a title nor its lines, and measuring lays out the whole page.
const AROUND = TITLES + ', ' + LINES + ', .titleline';
// The letter is drawn large and its pixels are read: the font's own measurements are wrong for colour emoji.
const EM = 400, ORIGIN = EM / 4, SIDE = EM * 1.5;
const inks = new Map();
let pen = null;

/* How far right of its origin the text's ink starts, in ems. */
function ink(text, style) {
 const font = style.fontStyle + ' ' + style.fontWeight + ' ' + EM + 'px ' + style.fontFamily, key = font + '\n' + text;
 let found = inks.get(key);
 if (found !== undefined) return found;
 if (!pen) {
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = SIDE;
  pen = canvas.getContext('2d', {willReadFrequently: true});
 }
 pen.clearRect(0, 0, SIDE, SIDE);
 pen.font = font;
 pen.direction = 'ltr';
 pen.textAlign = 'left';
 pen.fillText(text, ORIGIN, EM);
 const alpha = pen.getImageData(0, 0, SIDE, SIDE).data;
 found = 0;
 for (let x = 0; x < SIDE; x++) {
  let most = 0;
  for (let y = 0; y < SIDE; y++) most = Math.max(most, alpha[(y * SIDE + x) * 4 + 3]);
  // A column the ink only partly covers counts for that part.
  if (most > 8) { found = (x + 1 - most / 255 - ORIGIN) / EM; break; }
 }
 if (inks.size > 500) inks.clear();
 inks.set(key, found);
 return found;
}

/* The visible left edge of an element's first line, in screen pixels: the leftmost word there, which with
   right-to-left text is not the first one written. A leading picture (an artist's avatar) is its own edge. */
function inkEdge(el, zoom) {
 const picture = el.firstElementChild;
 if (picture && !picture.textContent.trim() && picture.getBoundingClientRect().width) return picture.getBoundingClientRect().left;
 const walker = document.createTreeWalker(el, NodeFilter.SHOW_TEXT), range = document.createRange();
 let first = null, best = null, words = 0;
 for (let node = walker.nextNode(); node && words < 80; node = walker.nextNode()) {
  if (node.parentElement.closest('.sr')) continue;
  for (const word of node.data.matchAll(/\S+/g)) {
   range.setStart(node, word.index);
   range.setEnd(node, word.index + word[0].length);
   const rect = range.getClientRects()[0];
   if (!rect) continue;
   if (!first) first = rect;
   if (rect.top >= first.top + first.height / 2 || ++words >= 80) { words = 80; break; }
   if (!best || rect.left < best.rect.left) best = {rect, text: word[0], style: getComputedStyle(node.parentElement)};
  }
 }
 return best && best.rect.left + ink(best.text, best.style) * parseFloat(best.style.fontSize) * zoom;
}

function align(title) {
 title.style.position = title.style.left = '';
 const align = getComputedStyle(title).textAlign;
 if (align !== 'start' && align !== 'left') return;
 const zoom = title.currentCSSZoom || 1, edge = inkEdge(title, zoom);
 if (edge === null) return;
 const row = title.closest('.titleline') || title;
 const around = [title.previousElementSibling, row.nextElementSibling]
  .filter(el => el && el.matches(LINES))
  .map(el => inkEdge(el, zoom))
  .filter(x => x !== null);
 // Buttons and chips start at their box, which is where the title's own box starts.
 const want = around.length ? around.reduce((a, b) => a + b, 0) / around.length : title.getBoundingClientRect().left;
 title.style.position = 'relative';
 title.style.left = ((want - edge) / zoom).toFixed(3) + 'px';
}

const holdsTitle = node => node.nodeType === 1 && (node.matches(AROUND) || !!node.querySelector(AROUND));
/* Whether one change in the view touches a title or a line beside one. */
export const movesTitles = record => !!(record.target.nodeType === 1 ? record.target : record.target.parentElement)?.closest(AROUND)
 || [...record.addedNodes].some(holdsTitle) || [...record.removedNodes].some(holdsTitle);

/* Titles are aligned before the next paint after one of them or a line beside one changes: a new page, a late name, typing
   in a playlist's name. Fonts that arrive later and a window or view of another width measure again. */
export function initTitleAlign(view) {
 if (!view || typeof MutationObserver !== 'function') return;
 const all = () => view.querySelectorAll(TITLES).forEach(align);
 new MutationObserver(records => { if (records.some(movesTitles)) all(); }).observe(view, {childList: true, characterData: true, subtree: true});
 // The view grows taller with its list; only its width moves a title.
 let width = -1;
 new ResizeObserver(([entry]) => { if (entry.contentRect.width !== width) { width = entry.contentRect.width; all(); } }).observe(view);
 addEventListener('resize', all);
 document.fonts.addEventListener('loadingdone', () => { inks.clear(); all(); });
 all();
}
