// A made-up screen for what moves on the page's beat (ui/js/beat.js): frames come at the screen's own pace, timers when due.
// Install it before the module under test asks for its first frame.
const clock = value => Object.defineProperty(performance, 'now', { configurable: true, writable: true, value });
export function installScreen() {
 let now = performance.now() + 1e6, frames = new Map(), timers = new Map(), id = 0;
 const real = {now: performance.now, raf: globalThis.requestAnimationFrame, caf: globalThis.cancelAnimationFrame, set: globalThis.setTimeout, clear: globalThis.clearTimeout};
 const screen = {
  /* The frames the page asked for: each of them costs. */
  turns: 0,
  get now() { return now; },
  get waiting() { return frames.size + timers.size; },
  /* `busy`: the browser answers a request between two frames at once, with the time of the frame that is on screen already, as
     Chromium does while its own part of the work goes on. */
  run(ms, hz, {busy = false} = {}) {
   const every = 1000 / hz, end = now + ms;
   const show = at => { const due = [...frames.values()]; frames = new Map(); if (due.length) screen.turns++; for (const f of due) f(at); };
   for (let k = Math.floor(now / every + 1e-6) + 1; k * every <= end; k++) {
    const vsync = k * every;
    for (const [key, t] of [...timers].sort((a, b) => a[1].at - b[1].at)) if (t.at <= vsync) { timers.delete(key); now = Math.max(now, t.at); t.f(); if (busy) show((k - 1) * every); }
    now = vsync;
    show(now);
   }
   now = end;
  },
  remove() { clock(real.now); globalThis.requestAnimationFrame = real.raf; globalThis.cancelAnimationFrame = real.caf; globalThis.setTimeout = real.set; globalThis.clearTimeout = real.clear; }
 };
 clock(() => now);
 globalThis.requestAnimationFrame = f => { frames.set(++id, f); return id; };
 globalThis.cancelAnimationFrame = k => { frames.delete(k); };
 globalThis.setTimeout = (f, ms) => { timers.set(++id, {f, at: now + Math.max(0, Math.trunc(ms))}); return id; };
 globalThis.clearTimeout = k => { timers.delete(k); };
 return screen;
}
