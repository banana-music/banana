/* ---------- Selection and reorder rules (pure) ----------
   The model behind multi-select (js/selection.js draws it) and behind every drag or keyboard reorder (js/reorder.js).
   Rows are described by an ordered list of ids (the song ids on screen, top to bottom) and a row index. */

/* The next selection after a click on row `at`. `sel` is {ids: Set, anchor: index | -1}.
   - plain click: only that row;
   - Ctrl or Cmd click: toggles that row and keeps the others; it becomes the anchor;
   - Shift click: every row from the anchor to that row (the anchor stays); with Ctrl or Cmd as well, added to the selection;
   - a Shift click with no anchor selects just that row. */
export function clickSelect(sel, rowIds, at, {ctrl = false, shift = false} = {}) {
 if (at < 0 || at >= rowIds.length) return sel;
 const id = rowIds[at];
 if (shift) {
  const from = sel.anchor >= 0 && sel.anchor < rowIds.length ? sel.anchor : at;
  const [a, b] = from < at ? [from, at] : [at, from];
  const ids = ctrl ? new Set(sel.ids) : new Set();
  for (let i = a; i <= b; i++) ids.add(rowIds[i]);
  return {ids, anchor: from};
 }
 if (ctrl) {
  const ids = new Set(sel.ids);
  if (ids.has(id)) ids.delete(id); else ids.add(id);
  return {ids, anchor: at};
 }
 return {ids: new Set([id]), anchor: at};
}
/* Shift+Arrow from row `from` to its neighbour: the range between the anchor and the new row. */
export function extendSelect(sel, rowIds, from, delta) {
 const to = from + delta;
 if (to < 0 || to >= rowIds.length) return null;
 const anchor = sel.anchor >= 0 && sel.anchor < rowIds.length && sel.ids.size ? sel.anchor : from;
 const [a, b] = anchor < to ? [anchor, to] : [to, anchor];
 const ids = new Set();
 for (let i = a; i <= b; i++) ids.add(rowIds[i]);
 return {sel: {ids, anchor}, to};
}
export const selectAll = rowIds => ({ids: new Set(rowIds), anchor: rowIds.length ? 0 : -1});
/* "1 song selected", "3 songs selected". */
export const countLabel = n => n + (n === 1 ? ' song selected' : ' songs selected');

/* Moves the item at `from` so it ends at index `to`. With `group` (a Set of indices that includes `from`, more than one) every
   grouped item gathers at the drop: they keep their own order and are inserted where the dragged item landed among the
   ones that are not grouped. Returns the new array and, for a group, the indices the group now has. */
export function moveItems(list, from, to, group) {
 const idx = list.map((_, i) => i);
 const [x] = idx.splice(from, 1);
 idx.splice(to, 0, x);
 if (!group || group.size < 2 || !group.has(from)) return {list: idx.map(i => list[i]), at: [to]};
 const rest = idx.filter(i => !group.has(i));
 const at = idx.slice(0, to).filter(i => !group.has(i)).length;
 const block = [...group].sort((a, b) => a - b);
 const out = rest.slice(0, at).concat(block, rest.slice(at));
 return {list: out.map(i => list[i]), at: block.map((_, k) => at + k)};
}
/* One step by the keyboard: the item (or the whole group) one place up or down. A group moves past the neighbour of its
   first (up) or last (down) member. Returns null at the ends. */
export function stepItems(list, from, delta, group) {
 if (!group || group.size < 2 || !group.has(from)) {
  const to = from + delta;
  return to < 0 || to >= list.length ? null : moveItems(list, from, to);
 }
 const members = [...group].sort((a, b) => a - b);
 const edge = delta < 0 ? members[0] : members[members.length - 1];
 const next = edge + delta;
 if (next < 0 || next >= list.length) return null;
 // Hop the neighbour over the group, which is the same as the group landing one place beyond it.
 const rest = list.map((_, i) => i).filter(i => !group.has(i));
 const before = rest.filter(i => i < edge).length;
 const at = Math.max(0, Math.min(rest.length, before + (delta < 0 ? -1 : 1)));
 const out = rest.slice(0, at).concat(members, rest.slice(at));
 return {list: out.map(i => list[i]), at: members.map((_, k) => at + k)};
}
