import {fallbackCover} from '../logic/color.js';
import {artHtml} from '../ui/art.js';
import {esc} from '../ui/dom.js';

/* A guest's Up next during a Mash: the host's songs up next, which the Mash pop-up hands over (`setMashQueue`), with a small
   picture of the guest who added a song. Outside a Mash there is none, and the guest's own queue shows again. */

let queue = null, people = [];

export function setMashQueue(list, who) {
 queue = Array.isArray(list) ? list.filter(e => e && typeof e === 'object').slice(0, 50) : null;
 people = Array.isArray(who) ? who : [];
}

export const mashQueueOn = () => queue !== null;
export const mashQueueKey = () => queue === null ? '' : JSON.stringify([queue, people.map(p => [p.id, p.name, p.pic])]);

const colour = handle => { let h = 0; for (const c of String(handle)) h = (h * 31 + c.charCodeAt(0)) >>> 0; return 'c' + (h % 8 + 1); };
const initial = name => (Array.from(String(name || '').trim())[0] || '?').toUpperCase();

/* The coloured initial of one person in the Mash; `fillMashPics` lays the picture over it where there is one. */
export function personPicHtml(p, cls = '') {
 return '<span class="lt-pic ' + colour(p.handle || p.name) + (cls ? ' ' + cls : '') + '" data-mash-person="' + esc(p.id) + '" aria-hidden="true">' + esc(initial(p.name)) + '</span>';
}

export function fillMashPics(root) {
 if (!root || typeof root.querySelectorAll !== 'function' || typeof window === 'undefined' || typeof window.__bananaPic !== 'function') return;
 for (const el of root.querySelectorAll('[data-mash-person]')) {
  if (el.dataset.filled) continue;
  const p = people.find(x => x.id === el.dataset.mashPerson);
  el.dataset.filled = '1';
  if (p) window.__bananaPic(el, {handle: p.handle, name: p.name, pic: p.pic});
 }
}

const coverOf = e => e.art && typeof e.art === 'object' ? artHtml(e.art) : artHtml({art: typeof e.art === 'string' ? e.art : undefined, cover: fallbackCover(String(e.title || '') + '\u0000' + String(e.artist || ''))});

/* The rows of the host's queue, or null outside a Mash. They play only through the host, so they have no buttons. */
export function mashQueueHtml() {
 if (queue === null) return null;
 if (!queue.length) return '<div class="upempty">Nothing queued.</div>';
 return queue.map(e => {
  const by = e.by ? people.find(p => p.id === e.by) : null;
  const mark = by ? personPicHtml(by, 'lt-qpic') : '';
  const label = by ? ' title="Added by ' + esc(by.name) + '"' : '';
  return '<div class="uprow mashrow" role="listitem"' + label + '>' + coverOf(e) + '<span class="tx"><span class="tl db">' + esc(e.title || '') + '</span><span class="ar ellipsis db">' + esc(e.artist || '') + '</span></span>' + mark + (by ? '<span class="sr">Added by ' + esc(by.name) + '</span>' : '') + '</div>';
 }).join('');
}
