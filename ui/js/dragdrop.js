import {addSongsToPlaylist, addedText, newPlaylist, playlistableSong, restorePlaylistSongs} from './actions.js';
import {A, live} from './host.js';
import {motionReduced} from './motion.js';
import {isReorderRow, reorderBlock} from './reorder.js';
import {ROW, drawnRows, isSelected, selectedRows, selectedEntries} from './selection.js';
import {rowsDrawn} from './listRows.js';
import {isSongPlayable} from './providers.js';
import {openMenu} from './ui/menu.js';
import {Lib, S, album, artistName, metaOf, song, store} from './state.js';
import {zoomFactor} from './shellZoom.js';
import {artHtml, songCover} from './ui/art.js';
import {$, $$, esc} from './ui/dom.js';
import {toast} from './ui/toast.js';
import {MOTION, edgeScroll} from './views/sidebarMotion.js';

/* ---------- Dragging songs onto playlists and into Up next (backlog item 38) ----------
   Reordering a list in place (Up next, a local playlist's tracks, the sidebar playlists) is the sidebar drag, bound to those
   rows (reorder.js, views/sidebarMotion.js). This module is the other half: picking songs up from any song row, search
   result or card and putting them somewhere else. It uses the same numbers as that drag: the 4px threshold, the 1.03 lift and
   shadow (selection.css), edge scrolling within 40px of a list's edge at 8px a move, Escape to cancel, no click after a drag,
   and a 200 ms settle with the same overshoot curve (flying back when the drop is refused). Reduced motion removes the
   animation and keeps every action.
   What can be picked up: a song row (the track tables and the search results), a song card, a local playlist card or an
   album card. Several selected rows go together, shown as a stack with a count.
   Move a playlist or queue row sideways out of its list to copy it. Keyboard users choose the same destinations
   with Ctrl+Shift+Enter. In either case, hold onto the queue entry key while the user chooses a position. */
const SOURCE = ROW + ', .card[data-song], .findCard[data-song], .findCard.album, .findCard.playlist, .plcard[data-route="playlist"], .card:not([data-song])';
const OWN = '.heart, .rowplay, .findNum, .findPlay, .hoverplay, .textlink, .cardmore, a[href], input, select, textarea, [role=slider], [contenteditable]';
const zoom = () => zoomFactor(store.settings.zoom) || 1;
const plural = (n, one, many) => n + ' ' + (n === 1 ? one : many);
const noMods = e => !e.ctrlKey && !e.metaKey && !e.shiftKey && !e.altKey;
const announce = text => { const a = $('#announce'); if (a) a.textContent = text; };

let g = null, swallow = false;
export const isGhostDragging = () => g !== null;

/* What a pick-up carries: the song ids, a label for the ghost, and the elements to dim. */
export function payloadOf(el, transfer = false) {
 const up = el.closest('.uprow');
 if (up) {
  const key = Number(up.querySelector('.upbtn[data-key]')?.dataset.key);
  const selected = selectedEntries();
  const items = selected.some(e => e.key === key) ? selected : S.up.filter(e => e.key === key);
  return labelled(items.map(e => e.song), [up]);
 }
 const card = el.closest('.plcard[data-route="playlist"][data-id]') || el.closest('.findCard.playlist')?.querySelector('.findOpen[data-route="playlist"]');
 if (card) { const p = Lib.playlists.get(card.dataset.id); return p ? {ids: p.songIds.slice(), title: p.title, sub: plural(p.songIds.length, 'song', 'songs'), els: [card]} : null; }
 const row = el.closest(ROW);
 if (row) {
  if (!transfer && isReorderRow(row)) return null;
  return isSelected(row) ? labelled(selectedRows().map(r => r.dataset.song), drawnRows().filter(isSelected)) : labelled([row.dataset.song], [row]);
 }
 const songCard = el.closest('.card[data-song], .findCard[data-song]');
 if (songCard) return labelled([songCard.dataset.song], [songCard]);
 const open = el.closest('.card:not([data-song]), .findCard.album');
 const a = open && open.querySelector('[data-route="album"][data-id]');
 const al = a ? album(a.dataset.id) : null;
 return al ? {ids: al.songIds.slice(), title: al.title, sub: plural(al.songIds.length, 'song', 'songs'), els: [open]} : null;
}
function labelled(ids, els) {
 const s = song(ids[0]);
 if (!s) return null;
 return ids.length === 1 ? {ids, title: s.title, sub: artistName(s), els} : {ids, title: plural(ids.length, 'song', 'songs'), sub: s.title + ' and more', els};
}

/* ---------- Where it can go ---------- */
function targetAt(x, y) {
 const el = document.elementFromPoint(x, y);
 if (!el || !el.closest) return null;
 const row = el.closest('#pllist .plr[data-id], .plcard[data-route="playlist"][data-id]') ||
  el.closest('.findCard.playlist')?.querySelector('.findOpen[data-route="playlist"]');
 if (row && !row.classList.contains('gone')) {
  const p = Lib.playlists.get(row.dataset.id);
  return p && p.local ? {kind: 'playlist', id: p.id, title: p.title, el: row} : {kind: 'refuse', el: row};
 }
 if (el.closest('#plNewBtn')) return {kind: 'new', el: $('#plNewBtn')};
 const np = el.closest('#np');
 // With lyrics over the panel there is no queue there to drop on.
 if (np && !store.npLyrics) {
  const rows = $$('#np .uprow'), at = rows.findIndex(r => { const b = r.getBoundingClientRect(); return y < b.top + b.height / 2; });
  const i = at < 0 ? rows.length : at;
  const atIndex = A.canInsert() ? i : S.up.length;
  const anchor = rows[atIndex]?.querySelector('.upbtn[data-key]');
  const before = anchor ? Number(anchor.dataset.key) : S.up[atIndex]?.key ?? null;
  return {kind: 'queue', at: atIndex, before, row: rows[atIndex], rows, el: $('#np .uplist') || np};
 }
 return null;
}
export function eligible(t, ids) {
 if (t.kind === 'playlist' || t.kind === 'new') return ids.filter(id => playlistableSong(id) && !song(id).transient);
 if (t.kind === 'queue') return ids.filter(id => isSongPlayable(null, song(id)) && (!live || metaOf(id)));
 return [];
}
export function tipFor(t, ids) {
 if (!t) return '';
 if (t.kind === 'refuse') return 'Only your own playlists take songs';
 const ok = eligible(t, ids);
 if (!ok.length) return t.kind === 'queue' ? 'Nothing here can play' : 'These songs cannot go in a playlist';
 if (t.kind === 'playlist') return 'Add ' + plural(ok.length, 'song', 'songs') + ' to ' + t.title;
 if (t.kind === 'new') return 'New playlist with ' + plural(ok.length, 'song', 'songs');
 return live && (!A.canInsert() || t.before === null || t.at >= S.up.length) ? 'Add ' + plural(ok.length, 'song', 'songs') + ' to the end of the queue' : 'Add ' + plural(ok.length, 'song', 'songs') + ' to the queue here';
}
export const valid = (t, ids) => !!t && t.kind !== 'refuse' && eligible(t, ids).length > 0;

/* ---------- The ghost ---------- */
function build(p) {
 const ghost = document.createElement('div');
 ghost.className = 'dd-ghost' + (p.ids.length > 1 ? ' multi' : '');
 ghost.setAttribute('aria-hidden', 'true');
 const first = songCover(p.ids[0]);
 ghost.innerHTML = '<div class="dd-card">' + (first ? artHtml(first, '', {px: 40}) : '') + '<span class="dd-tx"><b>' + esc(p.title) + '</b><i>' + esc(p.sub || '') + '</i></span>' + (p.ids.length > 1 ? '<span class="dd-n">' + p.ids.length + '</span>' : '') + '</div><div class="dd-tip" hidden></div>';
 document.body.appendChild(ghost);
 return ghost;
}
const place = (ghost, x, y) => { const z = zoom(); ghost.style.transform = 'translate3d(' + Math.max(4, Math.min(x / z + 14, innerWidth / z - 276)) + 'px,' + Math.max(4, Math.min(y / z + 14, innerHeight / z - 136)) + 'px,0)'; };
function showLine(t) {
 let line = g.line;
 if (!t || t.kind !== 'queue') { if (line) line.hidden = true; return; }
 if (!line) { line = g.line = document.createElement('div'); line.className = 'dd-line'; line.setAttribute('aria-hidden', 'true'); document.body.appendChild(line); }
 const list = t.el, z = zoom();
 const lr = list ? list.getBoundingClientRect() : {left: 0, width: 200, top: 0};
 const r = t.row ? t.row.getBoundingClientRect() : t.rows.length ? t.rows[t.rows.length - 1].getBoundingClientRect() : lr;
 const y = t.row ? r.top - 4 : t.rows.length ? r.bottom + 4 : lr.top + 4;
 const yy = Math.max(lr.top, Math.min(lr.bottom - 2, y));
 line.hidden = false;
 line.style.width = lr.width / z + 'px';
 line.style.transform = 'translate3d(' + lr.left / z + 'px,' + yy / z + 'px,0)';
}
function mark(t) {
 if (g.over === (t && t.el)) return;
 if (g.over) g.over.classList.remove('dd-over', 'dd-refuse');
 g.over = t ? t.el : null;
 if (g.over) g.over.classList.add(t.kind === 'refuse' ? 'dd-refuse' : 'dd-over');
}
function update(x, y) {
 const t = targetAt(x, y);
 g.target = t;
 const ok = valid(t, g.p.ids);
 mark(t && (t.kind === 'queue' ? (ok ? t : null) : t));
 showLine(ok ? t : null);
 const tip = $('.dd-tip', g.ghost);
 const text = tipFor(t, g.p.ids);
 if (tip) { tip.hidden = !text; tip.textContent = text; tip.classList.toggle('no', !!text && !ok); }
 g.ghost.classList.toggle('over', ok);
 // Edge scrolling: the list or page under the pointer scrolls 8px a move within 40px of its edge.
 const under = [$('#pllist'), $('#np .uplist'), $('#main')].find(s => { if (!s) return false; const r = s.getBoundingClientRect(); return x >= r.left && x <= r.right && y >= r.top && y <= r.bottom; });
 if (under) edgeScroll(under, y, under.id === 'main' ? {top: $('#topbar') ? $('#topbar').getBoundingClientRect().height : 0} : {});
}

/* ---------- Finish ---------- */
function cleanup() {
 const d = g; g = null;
 announce('');
 window.removeEventListener('pointermove', d.move); window.removeEventListener('pointerup', d.up);
 window.removeEventListener('pointercancel', d.cancel); window.removeEventListener('keydown', d.key, true);
 for (const el of d.p.els) el.classList.remove('dd-src');
 if (d.over) d.over.classList.remove('dd-over', 'dd-refuse');
 if (d.line) d.line.remove();
 document.documentElement.classList.remove('dd-on');
 swallow = true; setTimeout(() => { swallow = false; }, 0);
 return d;
}
/* Ends the ghost: it shrinks into the target after a drop, or flies back to where it was picked up, over 200 ms with the sidebar
   drop's overshoot curve. Reduced motion removes it at once. */
function land(d, to) {
 const ghost = d.ghost, done = () => ghost.remove();
 if (motionReduced() || typeof ghost.animate !== 'function') { done(); return; }
 ghost.classList.add('landing');
 const from = ghost.style.transform, z = zoom();
 const keep = to ? [{transform: from + ' scale(1)', opacity: 1}, {transform: 'translate3d(' + (to.x / z - 60) + 'px,' + (to.y / z - 22) + 'px,0) scale(.3)', opacity: 0}]
  : [{transform: from + ' scale(1)', opacity: 1}, {transform: 'translate3d(' + (d.home.x / z) + 'px,' + (d.home.y / z) + 'px,0) scale(1)', opacity: .15}];
 const a = ghost.animate(keep, {duration: MOTION.drop, easing: to ? MOTION.ease : MOTION.dropEase, fill: 'forwards'});
 a.onfinish = done; a.oncancel = done;
 setTimeout(done, MOTION.drop + 60);
}
/* A row let go over another row of its own table was meant to move there. Says why it can't, when the list could be reordered
   but for its sorting, its filter or its length. */
function blockedMove({src, table}, x, y) {
 const over = document.elementFromPoint(x, y)?.closest?.(ROW);
 // In a long table the row that was picked up can have left the page, or be there again as a new element. An Apple Music row
 // says its place in data-fk, any other in data-i.
 const place = r => r.dataset.fk ?? r.dataset.i;
 return over && place(over) !== place(src) && over.closest('.tt') === table ? reorderBlock(over) : '';
}
function drop(ev) {
 const d = cleanup(), t = d.target, ids = d.p.ids;
 if (!valid(t, ids)) {
  land(d, null);
  const why = t ? (t.kind === 'refuse' ? 'Only your own playlists take songs.' : '') : blockedMove(d, ev.clientX, ev.clientY);
  if (why) toast(why);
  return;
 }
 const r = t.el.getBoundingClientRect();
 land(d, applyDrop(t, ids) ? {x: r.left + r.width / 2, y: r.top + r.height / 2} : null);
}
export function applyDrop(t, ids) {
 const ok = eligible(t, ids);
 if (!ok.length) return false;
 if (t.kind === 'playlist') {
  const r = addSongsToPlaylist(t.id, ok);
  if (!r) { toast('That playlist is no longer available.'); return false; }
  toast(addedText(r), r.added ? () => restorePlaylistSongs(t.id, r.before) : undefined);
 } else if (t.kind === 'new') {
  const p = newPlaylist(ok); if (p) announce('Created ' + p.title + ' with ' + plural(ok.length, 'song', 'songs'));
 } else {
  return A.queueAt(ok, t.at, t.before);
 }
 return true;
}
function chooseDestination(el, ids) {
 const targets = [];
 if (eligible({kind: 'playlist'}, ids).length) {
  targets.push({kind: 'new'});
  for (const p of store.playlists) targets.push({kind: 'playlist', id: p.id, title: p.title});
 }
 if (eligible({kind: 'queue'}, ids).length) {
  if (A.canInsert()) S.up.forEach((entry, at) => {
   targets.push({kind: 'queue', at, before: entry.key, label: (at + 1) + '. Before ' + (song(entry.song)?.title || 'song')});
  });
  targets.push({kind: 'queue', at: S.up.length, before: null, label: 'End of Up next'});
 }
 if (!targets.length) { toast('No songs to add.'); return; }
 const items = targets.map((t, i) => ({id: String(i), label: t.label || tipFor(t, ids)}));
 openMenu(el, items, {title: 'Add to a playlist or Up next', onPick: i => applyDrop(targets[i], ids)});
}
function keyboardDrop(e) {
 if (e.key !== 'Enter' || !e.shiftKey || !(e.ctrlKey || e.metaKey) || e.altKey || g) return;
 const src = e.target.closest?.(SOURCE + ', #np .uprow');
 if (!src) return;
 const p = payloadOf(src, true);
 if (!p) return;
 e.preventDefault();
 e.stopPropagation();
 chooseDestination(e.target, p.ids);
}
function abort() { const d = cleanup(); land(d, null); announce('Drag cancelled.'); }

/* ---------- Pointer wiring ---------- */
/* Rows of a long table that come into the page during a drag look like the others it carries. */
function dimNew(bodies) {
 if (!g?.p.els.some(el => el.matches?.(ROW) && isSelected(el))) return;
 for (const body of bodies) for (const row of body.rows) if (isSelected(row)) { row.classList.add('dd-src'); g.p.els.push(row); }
}
export function initDragDrop() {
 rowsDrawn.add(dimNew);
 document.addEventListener('keydown', keyboardDrop, true);
 // The browser's own image drag would cancel the pointer in the middle of a pick-up.
 document.addEventListener('dragstart', e => { if (e.target && e.target.closest && e.target.closest(SOURCE)) e.preventDefault(); }, true);
 document.addEventListener('click', e => { if (swallow) { e.preventDefault(); e.stopPropagation(); } }, true);
 document.addEventListener('pointerdown', e => {
  if (e.button !== 0 || e.pointerType === 'touch' || g || !noMods(e) || !e.target || !e.target.closest) return;
  const src = e.target.closest(SOURCE);
  if (!src || e.target.closest(OWN) || e.target.closest('#np, #pllist, #selbar')) return;
  const p = payloadOf(src);
  if (!p || !p.ids.length) return;
  followPointer(src, p, e);
 }, true);
}
export function transferRow(row, e) {
 const p = payloadOf(row, true);
 if (p?.ids.length && !g) followPointer(row, p, e, true);
}
function followPointer(src, p, e, immediate = false) {
  const x0 = e.clientX, y0 = e.clientY, b = src.getBoundingClientRect();
  let started = false;
  const state = {p, src, table: src.closest('.tt'), home: {x: b.left, y: b.top}};
  const move = ev => {
   if (!started) {
    if (!immediate && Math.hypot(ev.clientX - x0, ev.clientY - y0) < MOTION.dragThreshold) return;
    started = true;
    state.ghost = build(p);
    g = Object.assign(state, {move, up, cancel, key, over: null, line: null, target: null});
    for (const el of p.els) el.classList.add('dd-src');
    document.documentElement.classList.add('dd-on');
    if (typeof getSelection === 'function') { const s = getSelection(); if (s && s.removeAllRanges) s.removeAllRanges(); }
    announce('Dragging ' + p.title + '. Press Escape to cancel.');
   }
   place(g.ghost, ev.clientX, ev.clientY);
   update(ev.clientX, ev.clientY);
  };
  const detach = () => { window.removeEventListener('pointermove', move); window.removeEventListener('pointerup', up); window.removeEventListener('pointercancel', cancel); window.removeEventListener('keydown', key, true); };
  const up = ev => { if (!started) { detach(); return; } drop(ev); };
  const cancel = () => { if (!started) { detach(); return; } abort(); };
  const key = ev => { if (ev.key === 'Escape' && started) { ev.preventDefault(); ev.stopPropagation(); abort(); } };
  window.addEventListener('pointermove', move);
  window.addEventListener('pointerup', up);
  window.addEventListener('pointercancel', cancel);
  window.addEventListener('keydown', key, true);
  if (immediate) move(e);
}
