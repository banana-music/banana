import {AB} from '../appleBrowse.js';
import {route} from '../router.js';
import {addonSong, song} from '../state.js';
import {goneArt, tokenArt} from '../ui/art.js';
import {ART, syncDemand} from '../ui/artRegistry.js';
import {$, $$, esc} from '../ui/dom.js';
import {ctxs} from './shared.js';
import {searchSource, setSuggestState, suggestState} from './search.js';

/* ---------- New search results show together with their covers ----------
   New results are first laid out in a copy of the page nobody sees. What is on screen stays, and works as before, until the
   covers a reader would see without scrolling are there. Then the copy moves into the page, with the pictures it loaded.

   HOLD_MS: results never wait longer than this for covers. Twelve Apple covers, a screenful, took 34 to 530 ms, half of them
   up to 124 ms (22 December 2026, twelve searches).
   QUIET_MS and GAP_MS: the page is not told when a SoundCloud or Spotify song has no cover. One without a picture is waited
   for only this long for the first cover to come in, and this long after the latest one: 168 ms was enough for 95 of 100.
   LOOK_MS: how often a wait looks again, besides at once when a picture has loaded. */
export const HOLD_MS = 600;
export const QUIET_MS = 250;
export const GAP_MS = 150;
const LOOK_MS = 30;
const RESULT = '.findRow[data-song], .findCard';
const now = () => performance.now();

let box = null, held = null;
export const holding = () => held !== null;

/* What the rows and cards on screen act on. The copy gets its own, so a click during the wait still means what it shows. */
export function pageRefs() { return {ctxs: new Map(ctxs), reg: new Map(AB.reg), regN: AB.regN, suggest: suggestState()}; }
function useRefs(r) {
 ctxs.clear(); for (const [k, x] of r.ctxs) ctxs.set(k, x);
 AB.reg.clear(); for (const [k, x] of r.reg) AB.reg.set(k, x);
 AB.regN = r.regN;
 setSuggestState(r.suggest);
}

const keyOf = el => el.dataset.song || el.dataset.scRef || el.querySelector('[data-fk]')?.dataset.fk || '';
/* A place without a picture whose cover may still be on its way though nothing names it yet. Apple names the covers of an
   answer all at once, so when one is named the others have none. */
function unnamed(el, appleNamed) {
 const s = el.dataset.song ? song(el.dataset.song) : null;
 if (s?.apple || el.querySelector('[data-ai]')) return !appleNamed;
 return el.dataset.scRef !== undefined || (!!s && (!!s.providerSearch || !!addonSong(s)) && !s.art);
}
function waiting(el, quiet, appleNamed) {
 return [...el.querySelectorAll('.art')].some(art => {
  const img = art.querySelector('img');
  if (img) return !img.complete;
  const token = art.getAttribute('data-art');
  // A cover with a path that is not drawn failed to load; one that is gone will not come.
  if (token) return !goneArt.has(token) && !tokenArt.has(token);
  return !quiet && unnamed(el, appleNamed);
 });
}

/* The suggestions show with the results. Theirs are waited for only when the page asked for them anyway. */
const popWaiting = () => [...box.lastElementChild.querySelectorAll('.art')].some(art => {
 const img = art.querySelector('img'), token = art.getAttribute('data-art');
 return img ? !img.complete : ART.asked.has(token) && !goneArt.has(token) && !tokenArt.has(token);
});

function stage() {
 if (box?.isConnected) return box;
 box = document.createElement('div');
 box.className = 'findstage';
 box.inert = true;
 box.setAttribute('aria-hidden', 'true');
 box.innerHTML = '<div class="view"></div><div class="sgstage"></div>';
 // Neither event bubbles.
 box.addEventListener('load', look, true);
 $('#main').appendChild(box);
 return box;
}
export function dropHold() {
 if (held) clearTimeout(held.timer);
 held = null;
 box?.firstElementChild?.replaceChildren();
 box?.lastElementChild?.replaceChildren();
}

/* The new results a reader sees without scrolling, where the page stands now. */
function inSight(page, fresh) {
 const main = $('#main'), from = page.getBoundingClientRect().top;
 const top = main.scrollTop - $('#view').offsetTop, bottom = top + main.clientHeight;
 return fresh.filter(el => { const r = el.getBoundingClientRect(); return r.bottom - from > top && r.top - from < bottom; });
}

function look() {
 if (!held) return;
 clearTimeout(held.timer);
 const at = now(), page = box.firstElementChild, drawn = page.querySelectorAll('.art img').length;
 if (drawn > held.drawn) { held.moved = at; held.gap = GAP_MS; }
 held.drawn = drawn;
 const appleNamed = !!page.querySelector('.art[data-art]'), quiet = at - held.moved >= held.gap;
 const wait = held.seen.some(el => waiting(el, quiet, appleNamed)) || popWaiting();
 if (wait && at - held.from < HOLD_MS) { held.timer = setTimeout(look, LOOK_MS); return; }
 const {refs, show} = held;
 // With the pictures that came during the wait.
 [...box.lastElementChild.children || []].forEach((el, i) => { refs.suggest.rows[i].pic = el.innerHTML; });
 useRefs(refs);
 const nodes = [...page.childNodes];
 held = null;
 show(nodes);
 dropHold();
}

/* What an empty search page shows for the short wait: the heading at its place and, a moment later, the quiet line. */
const heading = q => 'Results for “' + q + '”';
const quietHtml = (q, later) => '<div class="find"><h1>' + esc(heading(q)) + '</h1><p class="scmsg' + (later ? ' findwait' : '') + '" role="status">Searching…</p></div>';

/* Lays the search page `html` out unseen. Answers the nodes to show at once when no cover has to be waited for, null when the
   page has to be drawn from `html`, and true when the results wait: `show` then gets their nodes. `before` holds what the
   page on screen acts on, and `quiet` draws the waiting page when there are no results on screen. */
export function holdResults(html, before, show, quiet) {
 const v = $('#view'), q = (route.q || '').trim();
 if (typeof v.replaceChildren !== 'function' || !/class="find(?:Card |Row")/.test(html)) { dropHold(); return null; }
 const page = stage().firstElementChild, pop = box.lastElementChild;
 page.innerHTML = html;
 $$('[data-cols]', page).forEach(el => el.style.setProperty('--cols', el.dataset.cols));
 const old = [...v.querySelectorAll(RESULT)], shown = new Set(old.map(keyOf));
 // A result that is on screen keeps nothing back, with or without its picture.
 const fresh = [...page.querySelectorAll(RESULT)].filter(el => !shown.has(keyOf(el)));
 const refs = pageRefs();
 pop.innerHTML = refs.suggest.rows.map(r => '<span>' + r.pic + '</span>').join('');
 const key = searchSource() + '\u0000' + q, same = held?.key === key ? held : null, at = now();
 if (held) clearTimeout(held.timer);
 held = null;
 const seen = fresh.length ? inSight(page, fresh) : [];
 const appleNamed = !!page.querySelector('.art[data-art]');
 if (!seen.some(el => waiting(el, false, appleNamed)) || (same && at - same.from >= HOLD_MS)) {
  const nodes = [...page.childNodes];
  page.replaceChildren();
  pop.replaceChildren();
  return nodes;
 }
 // Typing on starts a new wait. Another answer to the same text joins the one that runs, and its covers may still come.
 const keys = new Set(seen.map(keyOf)), more = !same || [...keys].some(k => !same.keys.has(k));
 held = {key, from: same ? same.from : at, moved: more ? at : same.moved, gap: more ? QUIET_MS : same.gap, drawn: same ? same.drawn : 0, keys, seen, refs, show, timer: 0};
 if (old.length) useRefs(before);
 else {
  setSuggestState(before.suggest);
  // A page that already says it is searching for this text stays as it is.
  const line = v.querySelector('.find [role="status"]');
  if (!line || v.querySelector('h1')?.textContent !== heading(q)) quiet(quietHtml(q, !line));
 }
 // The host downloads a cover once the page says it shows it.
 syncDemand();
 held.timer = setTimeout(look, LOOK_MS);
 return true;
}
