import {addSongsToPlaylist, addedText, newPlaylist, playlistableSong, restorePlaylistSongs} from './actions.js';
import {A, live} from './host.js';
import {motionReduced} from './motion.js';
import {isReorderRow} from './reorder.js';
import {ROW, isSelected, selectedIds, count} from './selection.js';
import {Lib, album, artistName, song, store} from './state.js';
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
   Where it can go: a local playlist in the sidebar (adds the songs, skipping ones already there), the New playlist button
   (creates a playlist holding them), and Up next (the demo player inserts at the line shown; a live host has no insert
   command, so the songs join the end of the queue with its Add to queue command and the tip says so; the row arrows or a
   drag reorder them from there). Provider playlists never take songs: the tip says why.
   The keyboard equivalents are the batch bar (Add to queue, Add to playlist) and the row menus. */
const SOURCE = ROW + ', .card[data-song], .findCard[data-song], .plcard[data-route="playlist"], .card:not([data-song])';
const OWN = '.heart, .rowplay, .findNum, .findPlay, .hoverplay, .textlink, .cardmore, a[href], input, select, textarea, [role=slider], [contenteditable]';
const zoom = () => zoomFactor(store.settings.zoom) || 1;
const plural = (n, one, many) => n + ' ' + (n === 1 ? one : many);
const noMods = e => !e.ctrlKey && !e.metaKey && !e.shiftKey && !e.altKey;
const announce = text => { const a = $('#announce'); if (a) a.textContent = text; };

let g = null, swallow = false;
export const isGhostDragging = () => g !== null;

/* What a pick-up carries: the song ids, a label for the ghost, and the elements to dim. */
export function payloadOf(el) {
 const card = el.closest('.plcard[data-route="playlist"][data-id]');
 if (card) { const p = Lib.playlists.get(card.dataset.id); return p ? {ids: p.songIds.slice(), title: p.title, sub: plural(p.songIds.length, 'song', 'songs'), els: [card]} : null; }
 const row = el.closest(ROW);
 if (row) {
  if (isReorderRow(row)) return null;
  const group = isSelected(row) && count() > 1 ? selectedIds() : [row.dataset.song];
  const els = $$(ROW, $('#view')).filter(r => group.includes(r.dataset.song));
  return labelled(group, els);
 }
 const songCard = el.closest('.card[data-song], .findCard[data-song]');
 if (songCard) return labelled([songCard.dataset.song], [songCard]);
 const open = el.closest('.card:not([data-song])');
 const a = open && open.querySelector('.open[data-route="album"][data-id]');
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
 const row = el.closest('#pllist .plr[data-id]');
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
  // A live host has no insert command: the songs go to the end of the queue (Add to queue), so the line sits after the last row.
  return {kind: 'queue', at: live ? rows.length : i, row: live ? null : rows[i], rows, el: $('#np .uplist') || np};
 }
 return null;
}
export const eligible = (t, ids) => t.kind === 'playlist' || t.kind === 'new' ? ids.filter(playlistableSong) : t.kind === 'queue' ? ids.filter(id => song(id)) : [];
export function tipFor(t, ids) {
 if (!t) return '';
 if (t.kind === 'refuse') return 'Only your own playlists take songs';
 const ok = eligible(t, ids);
 if (!ok.length) return t.kind === 'queue' ? 'Nothing here can play' : 'These songs cannot go in a playlist';
 if (t.kind === 'playlist') return 'Add ' + plural(ok.length, 'song', 'songs') + ' to ' + t.title;
 if (t.kind === 'new') return 'New playlist with ' + plural(ok.length, 'song', 'songs');
 return live ? 'Add ' + plural(ok.length, 'song', 'songs') + ' to the end of the queue' : 'Add ' + plural(ok.length, 'song', 'songs') + ' to the queue here';
}
export const valid = (t, ids) => !!t && t.kind !== 'refuse' && eligible(t, ids).length > 0;

/* ---------- The ghost ---------- */
function build(p) {
 const ghost = document.createElement('div');
 ghost.className = 'dd-ghost' + (p.ids.length > 1 ? ' multi' : '');
 ghost.setAttribute('aria-hidden', 'true');
 const first = songCover(p.ids[0]);
 ghost.innerHTML = '<div class="dd-card">' + (first ? artHtml(first) : '') + '<span class="dd-tx"><b>' + esc(p.title) + '</b><i>' + esc(p.sub || '') + '</i></span>' + (p.ids.length > 1 ? '<span class="dd-n">' + p.ids.length + '</span>' : '') + '</div><div class="dd-tip" hidden></div>';
 document.body.appendChild(ghost);
 return ghost;
}
const place = (ghost, x, y) => { const z = zoom(); ghost.style.transform = 'translate3d(' + (x / z + 14) + 'px,' + (y / z + 14) + 'px,0)'; };
function showLine(t) {
 let line = g.line;
 if (!t || t.kind !== 'queue') { if (line) line.hidden = true; return; }
 if (!line) { line = g.line = document.createElement('div'); line.className = 'dd-line'; line.setAttribute('aria-hidden', 'true'); document.body.appendChild(line); }
 const list = $('#np .uplist'), z = zoom();
 const lr = list ? list.getBoundingClientRect() : {left: 0, width: 200, top: 0};
 const r = t.row ? t.row.getBoundingClientRect() : t.rows.length ? t.rows[t.rows.length - 1].getBoundingClientRect() : lr;
 const yy = t.row ? r.top - 4 : t.rows.length ? r.bottom + 4 : lr.top + 4;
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
function drop() {
 const d = cleanup(), t = d.target, ids = d.p.ids;
 if (!valid(t, ids)) { land(d, null); if (t && t.kind === 'refuse') toast('Only your own playlists take songs.'); return; }
 const ok = eligible(t, ids);
 if (t.kind === 'playlist') {
  const r = addSongsToPlaylist(t.id, ok);
  if (r) { toast(addedText(r), r.added ? () => restorePlaylistSongs(t.id, r.before) : undefined); announce(addedText(r)); }
 } else if (t.kind === 'new') {
  const p = newPlaylist(ok); if (p) announce('Created ' + p.title + ' with ' + plural(ok.length, 'song', 'songs'));
 } else {
  A.queueAt(ok, t.at);
  announce(live ? plural(ok.length, 'song', 'songs') + ' added to the end of the queue' : plural(ok.length, 'song', 'songs') + ' added to the queue');
 }
 const r = t.el.getBoundingClientRect();
 land(d, {x: r.left + r.width / 2, y: r.top + r.height / 2});
}
function abort() { const d = cleanup(); land(d, null); }

/* ---------- Pointer wiring ---------- */
export function initDragDrop() {
 // The browser's own image drag would cancel the pointer in the middle of a pick-up.
 document.addEventListener('dragstart', e => { if (e.target && e.target.closest && e.target.closest(SOURCE)) e.preventDefault(); }, true);
 document.addEventListener('click', e => { if (swallow) { e.preventDefault(); e.stopPropagation(); } }, true);
 document.addEventListener('pointerdown', e => {
  if (e.button !== 0 || e.pointerType === 'touch' || g || !noMods(e) || !e.target || !e.target.closest) return;
  const src = e.target.closest(SOURCE);
  if (!src || e.target.closest(OWN) || e.target.closest('#np, #pllist, #selbar')) return;
  const p = payloadOf(src);
  if (!p || !p.ids.length) return;
  const x0 = e.clientX, y0 = e.clientY, b = src.getBoundingClientRect();
  let started = false;
  const state = {p, home: {x: b.left, y: b.top}};
  const move = ev => {
   if (!started) {
    if (Math.hypot(ev.clientX - x0, ev.clientY - y0) < MOTION.dragThreshold) return;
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
  const up = () => { if (!started) { detach(); return; } drop(); };
  const cancel = () => { if (!started) { detach(); return; } abort(); };
  const key = ev => { if (ev.key === 'Escape' && started) { ev.preventDefault(); ev.stopPropagation(); abort(); } };
  window.addEventListener('pointermove', move);
  window.addEventListener('pointerup', up);
  window.addEventListener('pointercancel', cancel);
  window.addEventListener('keydown', key, true);
 }, true);
}
