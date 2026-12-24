import {PLAY_FROM, store} from '../state.js';
import {esc} from '../ui/dom.js';
import {APPLE_FRUIT, SERVICE_PATHS} from '../ui/icons.js';

/* ---------- Service sections on Home ----------
   Each music service that has something for Home gets one section: its logo heading, then its shelves. A service adds
   itself with addHomeService(id, draw); draw() returns null when the service has nothing for Home (signed out, off, or
   every shelf empty or refused), or {body, busy} where body is the shelves or a loading, failed or Connect again state.
   The sections follow "Play songs from": the chosen service first, then the others in that menu's order. One service
   failing to draw is left out on its own and never hides or moves the others. */

const LOCKUPS = {
 // Apple keeps its own class names next to the shared ones, so its section looks as it did before this file.
 apple: {label: 'Apple Music', mark: APPLE_FRUIT, word: 'music', cls: ' applelock', markCls: ' applemark', wordCls: ' amword'},
 spotify: {label: 'Spotify', mark: SERVICE_PATHS.spotify, word: 'Spotify'},
 soundcloud: {label: 'SoundCloud', mark: SERVICE_PATHS.soundcloud, word: 'SoundCloud'}
};

/* The section heading: the service's unaltered mark and its name in one colour. The heading's accessible name is the
   service's name; the mark and the visible word are hidden from screen readers so the name is read once. */
export function serviceLockupHtml(id) {
 const l = LOCKUPS[id];
 if (!l) return '';
 return '<h2 id="src-' + id + '" class="svclock' + (l.cls || '') + '" aria-label="' + esc(l.label) + '"><svg class="svcmark' + (l.markCls || '') + '" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">' + l.mark + '</svg><span class="svcword' + (l.wordCls || '') + '" aria-hidden="true">' + esc(l.word) + '</span></h2>';
}

/* One service's section around its body. `tag` is "src" for a section with shelves and "sec" for a one-line state
   under the local music. */
export function serviceSectionHtml(id, body, {busy = false, tag = 'src'} = {}) {
 return '<section class="' + tag + ' svcsrc ' + id + 'src" aria-labelledby="src-' + id + '"' + (busy ? ' aria-busy="true"' : '') + '><div class="srchead">' + serviceLockupHtml(id) + '</div>' + body + '</section>';
}

/* A one-line state inside a section (failed, Connect again): the line and one button. */
export function serviceLineHtml(text, act, label, fk = act) {
 return '<div class="amsg"><p>' + esc(text) + '</p>' + (act ? '<button class="btn ghost" data-act="' + esc(act) + '" data-fk="' + esc(fk) + '">' + esc(label) + '</button>' : '') + '</div>';
}

const draws = new Map();
export function addHomeService(id, draw) { if (LOCKUPS[id]) draws.set(id, draw); }

/* The services in Home order: the "Play songs from" choice first, then the menu's order. */
export function homeServiceOrder() {
 const ids = PLAY_FROM.filter(id => LOCKUPS[id]);
 const chosen = store.settings?.playFrom;
 return ids.includes(chosen) ? [chosen, ...ids.filter(id => id !== chosen)] : ids;
}

/* The service sections Home shows now, in order. Each is {id, html}. */
export function homeServiceSections() {
 const out = [];
 for (const id of homeServiceOrder()) {
  const draw = draws.get(id);
  if (!draw) continue;
  let got = null;
  // A service whose drawing throws is left out, so the others still show in their places.
  try { got = draw(); } catch { got = null; }
  if (got && got.body) out.push({id, html: serviceSectionHtml(id, got.body, {busy: !!got.busy})});
 }
 return out;
}
