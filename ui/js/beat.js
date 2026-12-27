/* ---------- One beat for all that keeps moving ----------
   While a song plays, some things never stop: the playing marks, the line being sung. The computer pays for every frame it
   shows, and hardly less for a mark the size of a word than for a page of lyrics. So all of it moves in the same frames, and in
   no more of them than it takes to look smooth: a screen that shows 180 a second gets a fraction of those.

   A mover is called with the time of the frame and answers how many milliseconds may pass until its next turn, or nothing when
   it has come to rest. The mover in the greatest hurry sets the beat, and the others take their turn in the frame nearest to
   theirs. */

const movers = new Map();
/* How long the screen shows one frame: the shortest time seen between two. It is found out again now and then, because the
   window may have moved to another screen. */
const LONGEST = 50, FORGET_MS = 5000;
let screen = LONGEST, last = 0, known = -Infinity;
let request = 0, wait = 0;

const ask = () => { request = requestAnimationFrame(frame); };
const hurried = () => [...movers.values()].reduce((a, b) => b.every < a.every ? b : a);
/* A mover that fails comes to rest, and the others go on. The error shows up in the console as it would without this. */
function take(fn, now) { try { return fn(now); } catch (error) { setTimeout(() => { throw error; }, 0); } }

function frame(now) {
 request = 0;
 const gap = now - last;
 last = now;
 if (gap > 1 && gap < screen) screen = gap;
 const first = hurried(), near = first.every / 2;
 // While it is busy, the browser answers within the frame that is on screen already. A turn there would come a frame too soon.
 const early = now < first.due - Math.min(screen, first.every) / 2;
 for (const [fn, turn] of early ? [] : [...movers]) {
  if (now < turn.due - near) continue;
  const every = take(fn, now);
  if (every) { turn.every = every; turn.due = now + every; } else if (movers.get(fn) === turn) movers.delete(fn);
 }
 if (movers.size && !request) next(now);
}
function next(now) {
 if (now - known > FORGET_MS) { known = now; screen = LONGEST; ask(); return; }
 const frames = Math.round((hurried().due - now) / screen);
 if (frames < 2) { ask(); return; }
 // A frame in which nothing moves still costs the page a turn, so the next one is asked for just after the last of those.
 wait = setTimeout(() => { wait = 0; ask(); }, now + (frames - 1) * screen + 1 - performance.now());
}

/* `fn` moves from the next frame on. One that moves already gets its next turn there. */
export function move(fn) {
 movers.set(fn, {every: 1, due: 0});
 if (request) return;
 clearTimeout(wait);
 wait = 0;
 ask();
}
/* Whether `fn` still gets turns. */
export const moves = fn => movers.has(fn);
export function rest(fn) {
 if (!movers.delete(fn) || movers.size) return;
 cancelAnimationFrame(request);
 clearTimeout(wait);
 request = wait = 0;
}
