/* A long song table draws its first rows and adds the rest as they are needed. This holds how far each list has been
   drawn, so a redraw shows as much as before, and how to make the rows still to come. */
export const ROW_STEP = 200;
let counts = new Map();
const rest = new Map();
export const drawnCount = (key, total) => Math.min(total, Math.max(ROW_STEP, counts.get(key) || 0));
/* `render(from, to)` returns the rows of that range. It is asked for each range once, in order. */
export function holdRows(ctxKey, key, from, total, render) {
 if (from < total) rest.set(ctxKey, {key, from, total, render});
 else rest.delete(ctxKey);
}
/* The next rows of a table, or all that are left. Null when it is complete. */
export function takeRows(ctxKey, all = false) {
 const r = rest.get(ctxKey);
 if (!r) return null;
 const to = all ? r.total : Math.min(r.total, r.from + ROW_STEP);
 const html = r.render(r.from, to);
 r.from = to;
 counts.set(r.key, to);
 const done = to >= r.total;
 if (done) rest.delete(ctxKey);
 return {html, done};
}
export const forgetRows = key => { counts.delete(key); };
/* Each page in Back and Forward keeps its own depth, so going back finds the row it left. */
export const rowDepths = () => new Map(counts);
export function useRowDepths(saved) { counts = new Map(saved); }
