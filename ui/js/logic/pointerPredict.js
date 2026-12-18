// Pointer prediction: pure maths, no DOM. hover.js feeds it the pointer's samples and asks where the pointer will be a
// few tens of milliseconds from now and how fast it is travelling. All times are milliseconds, distances CSS px,
// speeds px/s.
//
// Why this exists: a hover transition that starts when the pointer lands always shows up late by its own duration.
// Shortening it makes it look hurried. Knowing where the pointer is heading lets the page start the transition a
// little before the pointer arrives and, when the approach is quick, run it somewhat shorter with a softer landing.
//
// Model: a time-constant (exponential) filter on the velocity, so the result does not depend on the mouse's report
// rate, with a dead zone against jitter, a snap on reversals, a steadiness score for how consistent the direction
// has been, and a deceleration term so a pointer that is braking on a target is not projected past it.
export const CFG = Object.freeze({
 tau: 40,          // velocity smoothing time constant
 steadyTau: 60,    // how fast the steadiness score follows the direction consistency
 minDt: 4,         // samples closer than this are folded into the next one (1000 Hz mice)
 maxGap: 120,      // a longer pause between samples restarts the track
 dead: 1.5,        // steps smaller than this (from the last anchor) are jitter and never change the velocity
 grace: 24,        // the velocity is trusted this long after the last real step ...
 stale: 72,        // ... and has faded to nothing by here
 minSpeed: 220,    // below this nothing is predicted: a slow pointer lands when it lands
 fullSpeed: 1800,  // at and above this an approach counts as fast
 lookMin: 20,      // look ahead at least this far once predicting ...
 lookMax: 64,      // ... and at most this far, at full speed and steady direction
 leadMax: 96       // never project further than this from the last sample
});

const clamp = (v, lo, hi) => v < lo ? lo : v > hi ? hi : v;
export const smooth = n => { const x = clamp(n, 0, 1); return x * x * (3 - 2 * x); };
/* 0 at minSpeed or less, 1 at fullSpeed or more, eased between. */
export const speedNorm = (speed, cfg = CFG) => smooth((speed - cfg.minSpeed) / (cfg.fullSpeed - cfg.minSpeed));

export function createTracker(cfg = CFG) {
 const s = {};
 const reset = () => {
  Object.assign(s, {
   has: false, x: 0, y: 0, t: 0,        // the latest position and its time
   ax: 0, ay: 0, at: 0,                 // the anchor: where the last velocity step started
   moved: 0,                            // time of the last step that counted (not jitter)
   vx: 0, vy: 0, seeded: false, steady: 0, dec: 0, reversals: 0
  });
 };
 reset();

 function push(x, y, t) {
  if (!s.has) { Object.assign(s, {has: true, x, y, t, ax: x, ay: y, at: t, moved: t}); return; }
  if (t <= s.t) return;                              // out of order or a repeat
  const dt = t - s.at;
  if (t - s.t > cfg.maxGap) { const keep = s.reversals; reset(); s.reversals = keep; Object.assign(s, {has: true, x, y, t, ax: x, ay: y, at: t, moved: t}); return; }
  s.x = x; s.y = y; s.t = t;
  if (dt < cfg.minDt) return;
  const dx = x - s.ax, dy = y - s.ay, dist = Math.hypot(dx, dy);
  // Jitter: the hand shaking a pixel does not count as travel. The anchor stays, so a slow drift still adds up.
  if (dist < cfg.dead && dt < cfg.stale) return;
  const ivx = dx / dt * 1000, ivy = dy / dt * 1000, is = Math.hypot(ivx, ivy), prev = Math.hypot(s.vx, s.vy);
  const dot = ivx * s.vx + ivy * s.vy;
  if (!s.seeded) { s.vx = ivx; s.vy = ivy; s.seeded = true; s.steady = 0.6; }
  else if (dot < 0 && is > cfg.minSpeed && prev > cfg.minSpeed) {
   // A rapid reversal: the old velocity is wrong now. Take the new one and wait for the direction to settle.
   s.vx = ivx; s.vy = ivy; s.steady = 0; s.dec = 0; s.reversals++;
  } else {
   const a = 1 - Math.exp(-dt / cfg.tau);
   s.vx += (ivx - s.vx) * a; s.vy += (ivy - s.vy) * a;
   const cos = prev > 0 && is > 0 ? dot / (prev * is) : 0;
   const b = 1 - Math.exp(-dt / cfg.steadyTau);
   s.steady += (Math.max(0, cos) - s.steady) * b;
   const accel = (Math.hypot(s.vx, s.vy) - prev) / dt * 1000;   // px/s², negative while braking
   s.dec += ((accel < 0 ? -accel : 0) - s.dec) * a;
  }
  s.ax = x; s.ay = y; s.at = t; s.moved = t;
 }

 /* How much of the velocity is still believed `now`: whole for a moment after the last step, then fading to none. */
 const trust = now => {
  const age = now - s.moved;
  return age <= cfg.grace ? 1 : age >= cfg.stale ? 0 : 1 - (age - cfg.grace) / (cfg.stale - cfg.grace);
 };
 const speedAt = now => (s.seeded ? Math.hypot(s.vx, s.vy) : 0) * trust(now);
 /* True while there is any believable motion: the caller keeps its frame loop alive only then. */
 const active = now => s.has && s.seeded && trust(now) > 0;

 /* Where the pointer will be `look` ms after the frame at `now`. `look` itself comes from speed and steadiness. */
 function predict(now) {
  const f = trust(now), speed = f ? Math.hypot(s.vx, s.vy) * f : 0;
  const age = Math.max(0, now - s.t);
  const out = {x: s.x, y: s.y, vx: s.vx * f, vy: s.vy * f, speed, steady: s.steady, look: 0, dist: 0, age};
  if (!s.has || !s.seeded || speed < cfg.minSpeed) return out;
  const look = (cfg.lookMin + (cfg.lookMax - cfg.lookMin) * speedNorm(speed, cfg)) * s.steady;
  out.look = look;
  // The horizon runs from the last sample: the time elapsed since it (while a sample can still be one frame late;
  // after that the pointer has stopped reporting and is not assumed to travel on) plus the look-ahead.
  let h = Math.min(age, cfg.grace) + look;
  // Braking: v - dec*t reaches zero at s/dec; the pointer never travels past where it would stop.
  const dec = s.dec;
  if (dec > 0) h = Math.min(h, speed / dec * 1000);
  const sec = h / 1000;
  let d = speed * sec - 0.5 * dec * sec * sec;
  d = clamp(d, 0, cfg.leadMax);
  out.dist = d;
  out.x = s.x + s.vx * f / speed * d; out.y = s.y + s.vy * f / speed * d;
  return out;
 }

 return {push, predict, speedAt, active, reset, get reversals() { return s.reversals; }, get state() { return s; }};
}

// Speed-adaptive timing. A quick approach gets shorter transitions and a firmer ease-out, so the control lands softly
// instead of looking sped up. A slow approach keeps the stock timing untouched (k = 1, no ease override).
export const MIN_K = 0.5;
export function motionFor(speed, cfg = CFG) {
 const n = Math.round(speedNorm(speed, cfg) * 10) / 10;       // tenths: few distinct values, so few style changes
 if (n === 0) return {k: 1, ease: null, n};
 const r = v => Math.round(v * 100) / 100;
 return {k: r(1 - (1 - MIN_K) * n), ease: 'cubic-bezier(' + r(0.2 - 0.06 * n) + ',' + r(0.7 + 0.16 * n) + ',' + r(0.2 + 0.08 * n) + ',1)', n};
}
