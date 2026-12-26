import {arrangeRows} from '../homeEdit.js';
import {PLAY_FROM, store} from '../state.js';
import {esc} from '../ui/dom.js';
import {APPLE_FRUIT, SERVICE_PATHS, icon} from '../ui/icons.js';

/* ---------- Service sections on Home ----------
   Each music service that has something for Home gets one section: its logo heading, then its shelves. A service adds
   itself with addHomeService(id, draw); draw() returns null when the service has nothing for Home (signed out, off, or
   every shelf empty or refused), or {body, busy, rows} where body is the shelves or a loading, failed or Connect again state
   and rows are the shelves in it (serviceRows), which Edit mode on Home lists.
   The sections follow "Play songs from", the chosen service first, then the others in that menu's order, until the listener
   moves one in Edit mode (homeEdit.js). One service
   failing to draw is left out on its own and never hides or moves the others. */

const LOCKUPS = {
 // Apple keeps its own class names next to the shared ones, so its section looks as it did before this file.
 apple: {label: 'Apple Music', mark: APPLE_FRUIT, word: 'music', cls: ' applelock', markCls: ' applemark', wordCls: ' amword'},
 spotify: {label: 'Spotify', mark: SERVICE_PATHS.spotify, word: 'Spotify'},
 soundcloud: {label: 'SoundCloud', mark: SERVICE_PATHS.soundcloud, word: 'SoundCloud'}
};

/* The service's mark and name on their own, for Edit mode. */
export function serviceMarkHtml(id) {
 const l = LOCKUPS[id];
 return l ? '<svg class="svcmark' + (l.markCls || '') + '" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">' + l.mark + '</svg><span class="svcword' + (l.wordCls || '') + '" aria-hidden="true">' + esc(l.word) + '</span>' : '';
}
/* The section heading: the service's unaltered mark and its name in one colour. The heading's accessible name is the
   service's name; the mark and the visible word are hidden from screen readers so the name is read once. */
export function serviceLockupHtml(id) {
 const l = LOCKUPS[id];
 if (!l) return '';
 return '<h2 id="src-' + id + '" class="svclock' + (l.cls || '') + '" aria-label="' + esc(l.label) + '">' + serviceMarkHtml(id) + '</h2>';
}

/* A service's shelves in the listener's order. `rows` are {key, title, html} in their usual order; one without html is left out. */
export function serviceRows(id, rows, {lead = '', tail = ''} = {}) {
 const shown = rows.filter(r => r.html);
 const own = arrangeRows(id, shown);
 return {body: lead + own.map(r => r.html).join('') + tail, rows: own.map(({key, title}) => ({key, title})), usual: shown.map(r => r.key)};
}

/* One service's section around its body. `tag` is "src" for a section with shelves and "sec" for a one-line state
   under the local music. */
export function serviceSectionHtml(id, body, {busy = false, tag = 'src'} = {}) {
 return '<section class="' + tag + ' svcsrc ' + id + 'src" aria-labelledby="src-' + id + '"' + (busy ? ' aria-busy="true"' : '') + '><div class="srchead">' + serviceLockupHtml(id) + '</div>' + body + '</section>';
}

/* A one-line state inside a section (failed, Connect again): the line and one button. `more` is a second button's HTML. */
export function serviceLineHtml(text, act, label, fk = act, more = '') {
 return '<div class="amsg"><p>' + esc(text) + '</p>' + (act ? '<button class="btn ghost" data-act="' + esc(act) + '" data-fk="' + esc(fk) + '">' + esc(label) + '</button>' : '') + more + '</div>';
}

/* ---------- One shelf of a service section ----------
   The same shelf for every service (Apple Music's look): a heading, then one row of cards that scrolls sideways, with arrows
   only when there is more than one row of cards. `key` stays the same across redraws, so focus and the scroll place survive a
   late answer; `extra` goes before the arrows (Apple's See all). */
export function serviceShelfHtml({id, key, title, head, cards, cols, extra = ''}) {
 let end = extra;
 // The arrows stay focusable at an end and say so.
 if (cards.length > cols) {
  end += '<span class="shelfnav" role="group" aria-label="Scroll ' + esc(title) + '"><button class="iconbtn" data-act="shelfScroll" data-dir="-1" data-fk="sh:' + esc(key) + ':p" aria-disabled="true" aria-label="Scroll ' + esc(title) + ' back">' + icon('left', 2) + '</button><button class="iconbtn" data-act="shelfScroll" data-dir="1" data-fk="sh:' + esc(key) + ':n" aria-label="Scroll ' + esc(title) + ' forward">' + icon('right', 2) + '</button></span>';
 }
 const heading = '<h3 id="' + id + '">' + (head || esc(title)) + '</h3>' + (end ? '<span class="shelfend">' + end + '</span>' : '');
 return '<section class="sec" aria-labelledby="' + id + '"><div class="sechead">' + heading + '</div><div class="shelf hs" data-cols="' + cols + '" data-sk="' + esc(key) + '">' + cards.join('') + '</div></section>';
}
/* A shelf heading that names an artist: one button that opens the artist, with the round picture (`face`), the name and the rest
   of the title ("More from") in a smaller line above it. */
export function artistShelfHead({route, id, key, by, name, face}) {
 return '<button class="artisthead" data-act="go" data-route="' + esc(route) + '" data-id="' + esc(id) + '" data-fk="who:' + esc(key) + '" data-hv>' +
  '<span class="face">' + face + '</span>' +
  '<span class="words">' + (by ? '<span class="by">' + esc(by) + '</span> ' : '') + '<span class="who"><span class="ellipsis">' + esc(name) + '</span>' + icon('right', 2) + '</span></span></button>';
}

const draws = new Map();
export function addHomeService(id, draw) { if (LOCKUPS[id]) draws.set(id, draw); }

/* The services in Home order: the "Play songs from" choice first, then the menu's order. */
export function homeServiceOrder() {
 const ids = PLAY_FROM.filter(id => LOCKUPS[id]);
 const chosen = store.settings?.playFrom;
 return ids.includes(chosen) ? [chosen, ...ids.filter(id => id !== chosen)] : ids;
}

/* The service sections Home shows now, in order. Each is {id, html, rows, usual}: the shelves by name in the listener's order,
   and their names in the usual one. */
export function homeServiceSections() {
 const out = [];
 for (const id of homeServiceOrder()) {
  const draw = draws.get(id);
  if (!draw) continue;
  let got = null;
  // A service whose drawing throws is left out, so the others still show in their places.
  try { got = draw(); } catch { got = null; }
  if (got && got.body) out.push({id, html: serviceSectionHtml(id, got.body, {busy: !!got.busy}), rows: got.rows || [], usual: got.usual || []});
 }
 return out;
}
