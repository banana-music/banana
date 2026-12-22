// Predictive hover: the pure pointer maths (ui/js/logic/pointerPredict.js) and the DOM controller (ui/js/hover.js),
// driven with plain-object stand-ins for the page, the pointer and the frame clock.
import { componentStyles } from './componentStyles.mjs';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { installEnv } from './env.mjs';

installEnv();   // hover.js reaches motion.js, which asks for matchMedia when it loads
const { createTracker, motionFor, speedNorm, CFG, MIN_K } = await import('../../ui/js/logic/pointerPredict.js');
const { createHover, SURFACES, BASE, HOLD_MS, LINGER_MS, ROW_LEAD, usable } = await import('../../ui/js/hover.js');
const { ROW } = await import('../../ui/js/slingshot.js');

const ui = f => readFileSync(new URL('../../ui/' + f, import.meta.url), 'utf8');

/* ---------------- pointer maths ---------------- */

// A pointer travelling along x at `speed` px/s, reporting every `dt` ms from t = 0 to `ms`.
function feed(tr, speed, ms, dt = 8, x0 = 100, y = 50) {
  let t = 0;
  for (; t <= ms; t += dt) tr.push(x0 + speed * t / 1000, y, t);
  return t - dt;
}

test('velocity and prediction follow a steady pointer, whatever the report rate', () => {
  for (const dt of [1, 2, 4, 8, 16]) {
    const tr = createTracker(), end = feed(tr, 1000, 200, dt);
    const p = tr.predict(end);
    assert.ok(Math.abs(p.speed - 1000) < 100, `speed at ${dt} ms reports: ${p.speed}`);
    assert.ok(p.look >= CFG.lookMin && p.look <= CFG.lookMax, `look-ahead ${p.look}`);
    assert.ok(p.x > 100 + 1000 * end / 1000, 'the predicted point is ahead of the pointer');
    assert.ok(Math.abs(p.y - 50) < 1e-6, 'and on the same line');
    assert.ok(p.dist > 0 && p.dist <= CFG.leadMax);
  }
});

test('a slow pointer is never predicted: its hover is the stock hover', () => {
  const tr = createTracker(), end = feed(tr, 150, 600);
  const p = tr.predict(end);
  assert.equal(p.look, 0);
  assert.equal(p.dist, 0);
  assert.deepEqual([p.x, p.y], [tr.state.x, tr.state.y]);
  assert.deepEqual(motionFor(p.speed), { k: 1, ease: null, n: 0 });
});

test('jitter under the dead zone adds no speed, but a slow drift still adds up', () => {
  const tr = createTracker();
  let t = 0;
  for (; t < 400; t += 8) tr.push(100 + (t / 8 % 2 ? 1 : 0), 50 + (t / 16 % 2 ? 1 : 0), t);   // shaking by a pixel
  assert.ok(tr.predict(t).speed < CFG.minSpeed / 4, 'a shaking hand is not an approach: ' + tr.predict(t).speed);
  assert.equal(tr.predict(t).look, 0);
  const sharp = createTracker();                                   // a 1000 Hz sensor flickering by 1.4 px: 350 px/s on paper, each way
  for (t = 0; t < 400; t += 4) sharp.push(100 + (t / 4 % 2 ? 1.4 : 0), 50, t);
  assert.equal(sharp.predict(t).look, 0, 'flicker is never an approach');
  assert.equal(sharp.reversals, 0, 'and never a reversal');
  const drift = createTracker();
  for (t = 0; t < 400; t += 8) drift.push(100 + t * 0.4, 50, t);    // 400 px/s, 3.2 px per report
  assert.ok(drift.predict(t).speed > 300, 'ordinary slow motion is seen');
});

test('a rapid reversal drops the old direction at once and waits for the new one to settle', () => {
  const tr = createTracker(), end = feed(tr, 1500, 200);
  const before = tr.predict(end);
  assert.ok(before.vx > 1000 && before.look > 40);
  let t = end, x = tr.state.x;
  for (let i = 0; i < 3; i++) { t += 8; x -= 12; tr.push(x, 50, t); }      // now travelling left at 1500 px/s
  const p = tr.predict(t);
  assert.ok(p.vx < 0, 'velocity points the new way, not a blend: ' + p.vx);
  assert.equal(tr.reversals, 1);
  assert.ok(p.look < before.look, 'trust restarts low after a reversal: ' + p.look);
  assert.ok(p.x <= x, 'and the predicted point is never ahead of the old direction');
  for (let i = 0; i < 20; i++) { t += 8; x -= 12; tr.push(x, 50, t); }
  assert.ok(tr.predict(t).look > p.look, 'steady travel the new way earns the look-ahead back');
});

test('a braking pointer is not projected past the point where it would stop', () => {
  const steady = createTracker(), end = feed(steady, 1500, 200);
  const brake = createTracker();
  let t = 0, x = 100, v = 1500;
  for (; t <= 200; t += 8) { brake.push(x, 50, t); x += v * 0.008; v = Math.max(300, v - 90); }   // sheds ~11 px/s per ms
  const a = steady.predict(end), b = brake.predict(t - 8);
  assert.ok(brake.state.dec > 0, 'deceleration is seen');
  assert.ok(b.dist < b.speed * b.look / 1000, 'distance is under a straight projection');
  assert.ok(b.dist < a.dist, 'braking projects less than cruising');
  // Braking hard: the look-ahead reaches past the stopping point, where the projection must stop and not turn back.
  const hard = createTracker(), hend = feed(hard, 1500, 200);
  hard.state.dec = 40000;                                  // (the state is open for tests) a stop in under 40 ms
  const hp = hard.predict(hend), stop = hp.speed * hp.speed / (2 * hard.state.dec);
  assert.ok(hp.look / 1000 > hp.speed / hard.state.dec, 'the look-ahead outlasts the stop');
  assert.ok(Math.abs(hp.dist - stop) < 0.5, 'it stops at ' + stop + ': ' + hp.dist);
});

test('the pointer stopping fades its velocity out, then the track is inactive', () => {
  const tr = createTracker(), end = feed(tr, 1200, 200);
  assert.ok(tr.active(end));
  const full = tr.predict(end).speed;
  assert.equal(tr.predict(end + CFG.grace).speed, full, 'trusted for a frame or two');
  const mid = tr.predict(end + (CFG.grace + CFG.stale) / 2).speed;
  assert.ok(mid > 0 && mid < full, 'then fading');
  assert.equal(tr.predict(end + CFG.stale).speed, 0);
  assert.equal(tr.predict(end + CFG.stale).look, 0);
  assert.equal(tr.active(end + CFG.stale), false);
  const quiet = tr.predict(end + 60);
  assert.ok(quiet.dist <= tr.predict(end + CFG.grace).dist, 'a pointer that stopped reporting is not assumed to travel on');
});

test('a long pause restarts the track; out-of-order and 1000 Hz samples are tolerated', () => {
  const tr = createTracker();
  feed(tr, 1000, 100);
  tr.push(400, 60, 100 + CFG.maxGap + 50);           // after a pause
  assert.equal(tr.predict(100 + CFG.maxGap + 50).speed, 0, 'no velocity from a position across a pause');
  const t2 = createTracker();
  t2.push(0, 0, 100); t2.push(10, 0, 108); t2.push(20, 0, 116);
  const s = t2.predict(116).speed;
  t2.push(999, 0, 90);                               // older than the last sample: ignored
  assert.equal(t2.predict(116).speed, s);
  assert.equal(t2.state.x, 20);
  const fast = createTracker();
  for (let t = 0; t <= 120; t++) fast.push(t * 1.2, 0, t);           // 1000 Hz, 1200 px/s
  assert.ok(Math.abs(fast.predict(120).speed - 1200) < 120);
});

test('the projection never leaves more than leadMax from the pointer', () => {
  const tr = createTracker(), end = feed(tr, 6000, 200, 4);
  const p = tr.predict(end);
  assert.ok(p.dist <= CFG.leadMax && p.dist > CFG.leadMax - 1, 'a very fast pointer is capped: ' + p.dist);
  assert.ok(Math.hypot(p.x - tr.state.x, p.y - tr.state.y) <= CFG.leadMax + 1e-6);
});

test('speed-adaptive timing: quicker approach, shorter transition, firmer ease, never below the floor', () => {
  assert.equal(speedNorm(0), 0);
  assert.equal(speedNorm(CFG.minSpeed), 0);
  assert.equal(speedNorm(CFG.fullSpeed), 1);
  assert.equal(speedNorm(99999), 1);
  let prev = motionFor(CFG.minSpeed);
  assert.equal(prev.k, 1);
  for (const v of [400, 700, 1000, 1400, 1800, 5000]) {
    const m = motionFor(v);
    assert.ok(m.k <= prev.k, `k falls with speed at ${v}`);
    assert.ok(m.k >= MIN_K, 'and never below the floor');
    if (m.n === 0) assert.equal(m.ease, null, 'no ease override until the approach is quick');
    else assert.match(m.ease, /^cubic-bezier\(0?\.\d+,0?\.\d+,0?\.\d+,1\)$/);
    prev = m;
  }
  assert.equal(motionFor(5000).k, MIN_K);
  const slow = BASE.fast * motionFor(300).k, quick = BASE.fast * motionFor(5000).k;
  assert.ok(quick >= 0.07 && quick < slow + 1e-9, 'a quick hover is about half the stock time, not a blink');
});

/* ---------------- the controller ---------------- */

function world({ reduced = false, rows = false, surfaces = [] } = {}) {
  const ops = [], listeners = [], boxes = [];
  const w = { ops, listeners, now: 0, hits: 0, frameRuns: 0, cancelled: 0, pending: null, reduced, enters: [], settled: 0, last: null };
  const el = (name, o = {}) => {
    const e = { name, parent: o.parent || null, isConnected: true, hovered: false, disabled: !!o.disabled, hidden: false, attrs: o.attrs || {}, cls: new Set(o.cls || []), surface: !!o.surface, row: !!o.row, vars: {} };
    e.classList = { add: c => { ops.push('w'); e.cls.add(c); }, remove: c => { ops.push('w'); e.cls.delete(c); }, contains: c => e.cls.has(c) };
    e.style = { setProperty: (k, v) => { ops.push('w'); e.vars[k] = v; }, removeProperty: k => { ops.push('w'); delete e.vars[k]; } };
    e.getAttribute = n => e.attrs[n] ?? null;
    e.closest = sel => {
      if (sel === SURFACES) { for (let x = e; x; x = x.parent) if (x.surface) return x; return null; }
      if (sel === ROW) { for (let x = e; x; x = x.parent) if (x.row) return x; return null; }
      if (sel === '[inert],[hidden]') { for (let x = e; x; x = x.parent) if (x.attrs.inert || x.hidden) return x; return null; }
      return null;
    };
    e.matches = s => s === ':hover' && e.hovered;
    e.contains = n => { for (let x = n; x; x = x.parent) if (x === e) return true; return false; };
    return e;
  };
  w.el = el;
  const bg = el('bg');
  const side = el('side');
  if (rows) boxes.push({ el: side, x0: 0, y0: 0, x1: 240, y1: 900 });   // the sidebar fills its column, under its rows
  const hl = el('hl');
  const sl = rows ? {
    st: { row: null },
    enter(row, y) { w.enters.push([row.name, Math.round(y)]); this.st.row = row; },
    settle() { w.settled++; this.st.row = null; }
  } : null;
  const doc = {
    visibilityState: 'visible',
    addEventListener(t, f, o) { listeners.push({ t, f, o }); },
    removeEventListener(t, f, o) { const i = listeners.findIndex(l => l.t === t && l.f === f && l.o === o); assert.ok(i >= 0, 'removed a listener that was added'); listeners.splice(i, 1); },
    querySelector: s => s === '.side' ? side : s === '.side .sling' ? hl : null,
    elementFromPoint(x, y) {
      ops.push('r'); w.hits++;
      for (let i = boxes.length - 1; i >= 0; i--) { const b = boxes[i]; if (x >= b.x0 && x < b.x1 && y >= b.y0 && y < b.y1) return b.el; }
      return bg;
    }
  };
  w.doc = doc; w.side = side; w.hl = hl; w.bg = bg; w.sl = sl;
  w.place = (e, x0, y0, x1, y1) => { boxes.push({ el: e, x0, y0, x1, y1 }); return e; };
  w.card = (name, x0, x1, o = {}) => w.place(el(name, { surface: true, ...o }), x0, 100, x1, 200);
  w.row = (name, y0, y1) => {
    const r = el(name, { row: true, parent: side });
    return w.place(r, 16, y0, 224, y1);
  };
  w.h = createHover({
    doc, now: () => w.now, reduced: () => w.reduced, getSling: () => sl,
    raf: f => { assert.equal(w.pending, null, 'one frame at a time'); w.pending = f; return 1; },
    caf: () => { w.pending = null; w.cancelled++; }
  });
  w.dispatch = (type, ev) => { for (const l of listeners.filter(l => l.t === type)) l.f(ev); };
  // The real hover follows the pointer (as the browser does), after the move.
  w.move = (x, y, t, extra = {}) => {
    w.now = t; w.last = { x, y };
    w.dispatch('pointermove', { pointerType: 'mouse', buttons: 0, clientX: x, clientY: y, timeStamp: t, ...extra });
    for (const b of boxes) {
      const inside = x >= b.x0 && x < b.x1 && y >= b.y0 && y < b.y1;
      if (inside && !b.el.hovered) { b.el.hovered = true; if (b.el === bg) continue; w.dispatch('pointerover', { pointerType: 'mouse', target: b.el, relatedTarget: bg }); if (b.el.row) side.hovered = true; }
      else if (!inside && b.el.hovered) { b.el.hovered = false; w.dispatch('pointerout', { pointerType: 'mouse', target: b.el, relatedTarget: bg }); }
    }
  };
  // One frame at time t: every elementFromPoint (read) must come before the first write.
  w.frame = t => {
    w.now = t;
    if (!w.pending) return false;
    const f = w.pending; w.pending = null; const n = ops.length; w.frameRuns++;
    const hits = w.hits;
    f(t);
    const seg = ops.slice(n), lastRead = seg.lastIndexOf('r'), firstWrite = seg.indexOf('w');
    if (lastRead >= 0 && firstWrite >= 0) assert.ok(lastRead < firstWrite, 'reads before writes in a frame: ' + seg.join(''));
    assert.ok(w.hits - hits <= 2, 'at most two hit tests per frame (the second only aims at the sidebar)');
    return true;
  };
  // Pointer events every 8 ms, a frame every 16: `pos(t)` is where the pointer is at t ms after t0.
  w.run = (t0, ms, pos, onFrame) => {
    for (let k = 0; k <= ms / 8; k++) {
      const t = t0 + k * 8, [x, y] = pos(k * 8);
      w.move(x, y, t);
      if (k % 2 && w.frame(t + 4) && onFrame) onFrame(t + 4, x);
    }
  };
  // Frames only, as after the pointer stops, until nothing is scheduled any more.
  w.settle = (t, step = 16, cap = 200) => { let n = 0; while (w.pending && n++ < cap) { t += step; w.frame(t); } return t; };
  w.armedCount = () => boxes.filter(b => b.el.cls.has('hv')).length;
  return w;
}
const right = (x0, speed, y = 150) => t => [x0 + speed * t / 1000, y];
const secsOf = v => parseFloat(v);

test('a fast approach starts the card\'s hover before the pointer arrives, shorter and with a firmer ease', () => {
  const w = world(), card = w.card('card', 300, 400);
  let armedAt = null, arrivedAt = null, singles = true;
  w.run(0, 220, right(100, 1500), (t, x) => {
    if (card.cls.has('hv') && armedAt == null) { armedAt = t; w.armedX = x; }
    if (card.hovered && arrivedAt == null) arrivedAt = t;
    singles &&= w.armedCount() <= 1;
  });
  assert.ok(armedAt != null && arrivedAt != null);
  assert.ok(w.armedX < 300, 'armed while the pointer was still outside: x = ' + w.armedX);
  assert.ok(arrivedAt - armedAt >= 20, `armed ${arrivedAt - armedAt} ms before the pointer arrives`);
  assert.ok(singles);
  assert.ok(secsOf(card.vars['--t-fast']) < BASE.fast && secsOf(card.vars['--t-fast']) >= BASE.fast * MIN_K - 1e-9, 'a shorter fast token: ' + card.vars['--t-fast']);
  assert.ok(secsOf(card.vars['--t']) < BASE.t, 'a shorter main token: ' + card.vars['--t']);
  assert.match(card.vars['--ease'], /^cubic-bezier\(/);
  // The real pointer then lands: :hover takes over from the early class and the timing stays for the leave
  assert.equal(card.cls.has('hv'), false, 'the early class is gone once the real hover holds');
  assert.ok(card.vars['--t-fast'], 'the adapted timing stays on the surface while it is hovered');
});

test('a slow approach is left to the stock CSS hover', () => {
  const w = world(), card = w.card('card', 300, 400);
  let ever = false;
  w.run(0, 1500, right(100, 150), () => { ever ||= card.cls.has('hv') || Object.keys(card.vars).length > 0; });
  assert.equal(ever, false, 'no early class and no timing override at 150 px/s');
  assert.ok(card.hovered);
});

test('a pointer that stops short releases the early hover and leaves nothing behind', () => {
  const w = world(), card = w.card('card', 300, 400);
  let t = 0, seen = false;
  w.run(0, 120, right(100, 1500), () => { seen ||= card.cls.has('hv'); });     // stops at x = 280... then nothing
  const stop = 120;
  assert.ok(!card.hovered);
  t = w.settle(stop + 4, 16);
  assert.ok(seen, 'it was armed on the way');
  assert.equal(card.cls.has('hv'), false, 'released once the pointer had stopped');
  assert.deepEqual(card.vars, {}, 'and the timing override is gone after the linger');
  assert.equal(w.pending, null, 'the frame loop ends: no rAF leak');
  assert.ok(t - stop <= CFG.stale + LINGER_MS + 80, 'within about a stale period plus the linger: ' + (t - stop));
});

test('reversing away from the target releases it within the hold', () => {
  const w = world(), card = w.card('card', 300, 400);
  w.run(0, 120, right(100, 1500), () => {});
  assert.ok(card.cls.has('hv'), 'armed on the approach');
  let cleared = null;
  w.run(128, 200, t => [100 + 1500 * 0.12 - 1500 * t / 1000, 150], (t) => { if (!card.cls.has('hv') && cleared == null) cleared = t; });
  assert.ok(cleared != null, 'released');
  assert.ok(cleared - 128 <= 64 + HOLD_MS, 'after the reversal and no later than a hold: ' + (cleared - 128));
});

test('a wobble over a gap is held, a longer miss releases, and only one surface is ever armed', () => {
  const w = world(), a = w.card('a', 300, 340), b = w.card('b', 360, 400);
  let max = 0, order = [];
  w.run(0, 260, right(100, 1500), () => { max = Math.max(max, [a, b].filter(e => e.cls.has('hv')).length); for (const e of [a, b]) if (e.cls.has('hv') && order.at(-1) !== e.name) order.push(e.name); });
  assert.equal(max, 1, 'never two at once');
  assert.deepEqual(order, ['a', 'b'], 'the second target replaces the first');
  const g = world(), c = g.card('c', 300, 340);
  let on = false;
  g.run(0, 130, right(100, 1500), () => { on ||= c.cls.has('hv'); });
  assert.ok(on);
  g.run(136, 60, () => [300, 400], () => {});          // the pointer swerves off the row: the prediction now lands in the background
  assert.equal(c.cls.has('hv'), false);
});

test('disabled, aria-disabled, off, data-hv=off and inert surfaces are never armed', () => {
  const cases = [
    { disabled: true }, { attrs: { 'aria-disabled': 'true' } }, { cls: ['off'] }, { attrs: { 'data-hv': 'off' } }, { attrs: { inert: true } }
  ];
  for (const [i, o] of cases.entries()) {
    const w = world(), card = w.card('x' + i, 300, 400, o);
    let ever = false;
    w.run(0, 220, right(100, 1500), () => { ever ||= card.cls.has('hv'); });
    assert.equal(ever, false, JSON.stringify(o));
    assert.equal(usable(card), false);
  }
  const ok = world().card('ok', 0, 1);
  assert.equal(usable(ok), true);
});

test('touch pointers and held buttons never start anything; a drag in progress ends it', () => {
  const w = world(), card = w.card('card', 300, 400);
  for (let t = 0; t < 120; t += 8) w.move(100 + 1.5 * t, 150, t, { pointerType: 'touch' });
  assert.equal(w.pending, null, 'touch schedules no frame');
  assert.equal(card.cls.has('hv'), false);
  const d = world(), c2 = d.card('card', 300, 400);
  for (let t = 0; t < 120; t += 8) d.move(100 + 1.5 * t, 150, t, { buttons: 1 });     // a seek or drag
  assert.equal(d.pending, null);
  assert.equal(c2.cls.has('hv'), false);
  const e = world(), c3 = e.card('card', 300, 400);
  e.run(0, 120, right(100, 1500), () => {});
  assert.ok(c3.cls.has('hv'));
  e.move(280, 150, 130, { buttons: 1 });                       // the button goes down mid-approach
  assert.equal(c3.cls.has('hv'), false, 'a held button cancels the early hover');
  assert.equal(e.pending, null);
  const pen = world(), c4 = pen.card('card', 300, 400);
  for (let t = 0; t <= 140; t += 8) pen.move(100 + 1.5 * t, 150, t, { pointerType: 'pen' });
  assert.ok(pen.pending, 'a hovering pen counts as a pointer');
  pen.frame(144);
});

test('pointerdown, pointercancel, a key, the wheel, a scroll, blur and leaving the window all cancel at once', () => {
  const events = [['pointerdown', {}], ['pointercancel', {}], ['keydown', { key: 'Tab' }], ['wheel', {}], ['scroll', {}], ['pointerout', { pointerType: 'mouse', target: null, relatedTarget: null }]];
  for (const [type, ev] of events) {
    const w = world(), card = w.card('card', 300, 400);
    w.run(0, 120, right(100, 1500), () => {});
    assert.ok(card.cls.has('hv') && w.pending, type + ': armed first');
    w.dispatch(type, ev);
    assert.equal(card.cls.has('hv'), false, type);
    assert.deepEqual(card.vars, {}, type + ': timing override gone');
    assert.equal(w.pending, null, type + ': no frame left');
    assert.equal(w.h.tracker.state.has, false, type + ': the track restarts');
  }
});

test('reduced motion: nothing is armed, no frame runs, and turning it on mid-flight cancels', () => {
  const w = world({ reduced: true }), card = w.card('card', 300, 400);
  w.run(0, 220, right(100, 1500), () => assert.fail('no frames'));
  assert.equal(card.cls.has('hv'), false);
  assert.deepEqual(card.vars, {});
  assert.equal(w.frameRuns, 0);
  const m = world(), c2 = m.card('card', 300, 400);
  m.run(0, 120, right(100, 1500), () => {});
  assert.ok(c2.cls.has('hv'));
  m.reduced = true;                                      // the setting flips while the pointer is moving
  m.move(250, 150, 130);
  assert.equal(c2.cls.has('hv'), false);
  assert.equal(m.pending, null);
  const t = world(), c3 = t.card('card', 300, 400);      // flips between a move and its frame
  t.run(0, 120, right(100, 1500), () => {});
  t.reduced = true; t.frame(140);
  assert.equal(c3.cls.has('hv'), false);
  assert.equal(t.pending, null);
});

test('keyboard focus is never touched: the controller has no focus or click path at all', () => {
  const src = ui('js/hover.js');
  assert.doesNotMatch(src, /\.focus\(|\.blur\(|\.click\(|dispatchEvent|preventDefault|stopPropagation/);
  const w = world(), card = w.card('card', 300, 400);
  card.focus = () => { throw new Error('a hover must never move focus'); };
  card.click = () => { throw new Error('a hover must never click'); };
  w.run(0, 220, right(100, 1500), () => {});
  w.dispatch('keydown', { key: 'Enter' });
  assert.equal(card.cls.has('hv'), false);
});

test('destroy removes every listener, cancels the frame and clears every class and override', () => {
  const w = world(), card = w.card('card', 300, 400);
  w.run(0, 120, right(100, 1500), () => {});
  assert.ok(w.listeners.length >= 7);
  assert.ok(card.cls.has('hv') && Object.keys(card.vars).length && w.pending);
  w.h.destroy();
  assert.equal(w.listeners.length, 0, 'every addEventListener has its removeEventListener');
  assert.equal(w.pending, null);
  assert.equal(card.cls.has('hv'), false);
  assert.deepEqual(card.vars, {});
  w.move(150, 150, 400);
  assert.equal(w.pending, null, 'and moving afterwards does nothing');
});

test('hit tests only run on a fast pointer, once per frame, and not for a pointer that has stopped', () => {
  const w = world(); w.card('card', 300, 400);
  w.run(0, 40, right(100, 100), () => {});
  assert.equal(w.hits, 0, 'a slow pointer never hit-tests');
  const f = world(); f.card('card', 300, 400);
  f.run(0, 120, right(100, 1500), () => {});
  const during = f.hits;
  assert.ok(during > 0 && during <= f.frameRuns, `${during} hit tests in ${f.frameRuns} frames`);
  f.settle(130, 16);
  const after = f.hits - during;
  assert.ok(after <= Math.ceil(CFG.stale / 16), `only while its speed still counts, then none: ${after}`);
  const settled = f.hits; f.move(500, 500, 900); f.settle(900, 16);
  assert.equal(f.hits, settled, 'a stopped pointer is never hit-tested');
});

test('the real pointer landing on a surface that was not armed adapts its timing to the approach speed', () => {
  const w = world(), card = w.card('card', 300, 400);
  w.dispatch('pointermove', { pointerType: 'mouse', buttons: 0, clientX: 0, clientY: 150, timeStamp: 0 });
  // A very quick last stretch: the pointer arrives with the surface never predicted (it appeared under it).
  for (let t = 8; t <= 160; t += 8) { w.now = t; w.dispatch('pointermove', { pointerType: 'mouse', buttons: 0, clientX: 2 * t, clientY: 150, timeStamp: t }); }
  card.hovered = true; w.dispatch('pointerover', { pointerType: 'mouse', target: card, relatedTarget: w.bg });
  assert.ok(card.vars['--t-fast'], 'timing set by the pointer\'s speed at arrival');
  const s = world(), c2 = s.card('card', 300, 400);
  for (let t = 0; t <= 160; t += 8) { s.now = t; s.dispatch('pointermove', { pointerType: 'mouse', buttons: 0, clientX: 0.1 * t, clientY: 150, timeStamp: t }); }
  c2.hovered = true; s.dispatch('pointerover', { pointerType: 'mouse', target: c2, relatedTarget: s.bg });
  assert.deepEqual(c2.vars, {}, 'a slow arrival keeps the stock timing');
});

test('leaving a surface keeps its timing for the leave transition, then clears it without a loop left behind', () => {
  const w = world(), card = w.card('card', 300, 400);
  w.run(0, 170, right(100, 1500), () => {});
  assert.ok(card.hovered && card.vars['--t-fast']);
  w.run(178, 200, t => [100 + 1500 * 0.178 + 1500 * t / 1000, 150], () => {});   // carries on past the card
  assert.equal(card.hovered, false);
  assert.ok(card.vars['--t-fast'], 'still set right after leaving');
  w.settle(400, 16);
  assert.deepEqual(card.vars, {}, 'cleared after the linger');
  assert.equal(w.pending, null);
});

test('sidebar rows: the predicted row is entered early, kept when it is reached, and put back when it is not', () => {
  const w = world({ rows: true });
  const a = w.row('a', 100, 144);
  w.side.hovered = true;
  let first = null;
  w.run(0, 56, t => [100, 10 + 1500 * t / 1000], (t) => { if (w.enters.length && first == null) first = [t, w.last.y]; });
  assert.ok(first, 'the highlight went to a row early');
  assert.equal(w.enters[0][0], 'a');
  assert.ok(first[1] < 100 && first[1] >= 100 - ROW_LEAD, 'within a row of it, before the pointer reached it: y = ' + first[1]);
  assert.ok(secsOf(w.hl.vars['--t-throw']) < BASE.throw && secsOf(w.hl.vars['--t-trail']) < BASE.trail, 'its throw and trail are shorter too');
  w.run(64, 24, t => [100, 10 + 1500 * (64 + t) / 1000], () => {});     // the pointer now reaches row a
  assert.ok(a.hovered);
  assert.equal(w.enters.filter(e => e[0] === 'a').length, 1, 'row a was entered once, early; reaching it adds nothing');
  assert.equal(w.settled, 0);
  w.settle(200, 16);
  assert.equal(w.pending, null, 'and the loop ends');
  // a miss: the pointer stops short of the row it was predicted onto
  const m = world({ rows: true }); m.row('a', 100, 144); m.side.hovered = true;
  m.run(0, 40, t => [100, 10 + 1500 * t / 1000], () => {});
  assert.ok(m.enters.length >= 1, 'predicted early');
  assert.ok(m.hl.vars['--t-throw'] && m.hl.vars['--t-trail'], 'its times were shortened for the approach');
  m.settle(48, 16);
  assert.ok(m.settled >= 1, 'the highlight is put back (hidden) when the pointer stopped short');
  assert.deepEqual(m.hl.vars, {}, 'and the stock throw and trail times come back with it, not on some later exit');
  assert.equal(m.sl.st.row, null);
  assert.equal(m.pending, null);
});

test('sidebar rows: a row more than a row away is not entered yet, however fast the pointer is', () => {
  const w = world({ rows: true });
  w.row('a', 400, 444); w.side.hovered = true;
  w.run(0, 56, t => [100, 10 + 2500 * t / 1000], () => {});     // y reaches 150: the projection reaches the row, the pointer is 250 px from it
  assert.deepEqual(w.enters, []);
  assert.equal(w.settled, 0);
});

test('sidebar rows: a reversal returns the highlight to the row under the pointer, and a slow move predicts nothing', () => {
  const w = world({ rows: true });
  const a = w.row('a', 100, 144), b = w.row('b', 144, 230);
  w.side.hovered = true; a.hovered = true; w.sl.st.row = a;      // the pointer is on a, which holds the highlight
  w.dispatch('pointerover', { pointerType: 'mouse', target: a, relatedTarget: w.bg });
  w.run(0, 64, t => [100, 105 + 300 * t / 1000], () => {});
  assert.deepEqual(w.enters, [], 'a slow move inside a row predicts nothing');
  const q = world({ rows: true });
  const qa = q.row('a', 100, 144), qb = q.row('b', 144, 230);
  q.side.hovered = true; qa.hovered = true; q.sl.st.row = qa;
  q.dispatch('pointerover', { pointerType: 'mouse', target: qa, relatedTarget: q.bg });
  q.run(0, 24, t => [100, 100 + 1500 * t / 1000], () => {});     // quick, heading for b
  assert.ok(q.enters.some(e => e[0] === 'b'), 'the next row is entered early: ' + JSON.stringify(q.enters));
  assert.equal(q.sl.st.row, qb);
  q.run(32, 24, t => [100, 136 - 1500 * t / 1000], () => {});     // and straight back, still inside a
  q.settle(150, 16);
  assert.ok(qa.hovered);
  assert.equal(q.sl.st.row, qa, 'the highlight is back on the row the pointer is on');
  assert.equal(q.pending, null);
});

test('sidebar rows: a miss that restores the previous row, then a leave from a gap, leaves no shortened times', () => {
  const w = world({ rows: true }), a = w.row('a', 100, 144), b = w.row('b', 200, 244);
  w.sl.st.row = a;                                                   // the highlight sits on a; the pointer is in the gap below it
  w.run(0, 16, t => [100, 150 + 1500 * t / 1000], () => {});         // quick, heading for b
  assert.ok(w.enters.some(e => e[0] === 'b') && w.hl.vars['--t-throw'] && w.hl.vars['--t-trail'], 'b was entered early with shortened times');
  assert.equal(a.hovered, false);
  w.settle(40, 16);                                                  // it stops short of b: a gets the highlight back
  assert.equal(w.sl.st.row, a, 'the previous row is restored, not hidden');
  assert.equal(w.settled, 0);
  assert.deepEqual(w.hl.vars, {}, 'the stock times come back with the restore');
  w.move(600, 400, 400);                                             // out of the sidebar from the gap: no row exit fires
  w.settle(400, 16);
  assert.deepEqual(w.hl.vars, {}, 'and nothing is left after the exit');
  assert.equal(w.pending, null);
});

test('cancelling also clears the adapted timing of the surface the pointer is really on', () => {
  for (const type of ['scroll', 'wheel', 'keydown', 'pointerdown', 'pointercancel']) {
    const w = world(), card = w.card('card', 300, 400);
    w.run(0, 190, right(100, 1500), () => {});
    assert.ok(card.hovered && card.vars['--t-fast'], type + ': hovered with adapted timing');
    w.dispatch(type, {});
    assert.deepEqual(card.vars, {}, type + ': its timing override is gone');
    assert.ok(card.hovered, type + ': the hover itself is the browser\'s and stays');
    assert.equal(w.h.state().hot, 0, type + ': nothing is tracked any more');
    w.settle(300, 16);
    assert.equal(w.pending, null);
  }
});

test('a control inside a card: leaving both clears both, leaving only the control leaves the card as it was', () => {
  const w = world(), card = w.card('card', 300, 400), child = w.place(w.el('child', { surface: true, parent: card }), 320, 120, 360, 160);
  w.run(0, 80, right(100, 1500), () => {});                                         // quick: the timing gets adapted
  const enter = (target, to) => w.dispatch('pointerover', { pointerType: 'mouse', target, relatedTarget: to });
  const leave = (target, to) => w.dispatch('pointerout', { pointerType: 'mouse', target, relatedTarget: to });
  enter(card, w.bg); card.hovered = true;
  assert.ok(card.vars['--t-fast']);
  leave(card, child); enter(child, card); child.hovered = true;                     // into the control: the card is not left
  assert.ok(card.vars['--t-fast'] && child.vars['--t-fast']);
  assert.equal(w.h.state().hot, 2, 'both are tracked');
  leave(child, card); child.hovered = false;                                          // back onto the card: only the control is left
  assert.equal(w.h.state().hot, 1);
  assert.ok(card.vars['--t-fast'], 'the card is still hovered and keeps its timing');
  enter(child, card); child.hovered = true;
  leave(child, w.bg); child.hovered = false; card.hovered = false;                    // straight out of both
  assert.equal(w.h.state().hot, 0, 'nothing is left tracked');
  w.settle(100, 16);
  assert.deepEqual(card.vars, {}, 'the card does not keep its shortened timing');
  assert.deepEqual(child.vars, {});
  assert.equal(w.pending, null);
  // the same, entering the control from outside the card and leaving it through the card
  const v = world(), c2 = v.card('card', 300, 400), k2 = v.place(v.el('child', { surface: true, parent: c2 }), 320, 120, 360, 160);
  v.run(0, 80, right(100, 1500), () => {});
  v.dispatch('pointerover', { pointerType: 'mouse', target: k2, relatedTarget: v.bg }); k2.hovered = true;
  v.dispatch('pointerout', { pointerType: 'mouse', target: k2, relatedTarget: c2 });
  v.dispatch('pointerout', { pointerType: 'mouse', target: c2, relatedTarget: v.bg });
  v.settle(100, 16);
  assert.deepEqual(k2.vars, {});
  assert.equal(v.h.state().hot, 0);
});

test('a surface the page removes under the pointer is forgotten', () => {
  const w = world(), card = w.card('card', 300, 400);
  w.run(0, 190, right(100, 1500), () => {});
  assert.equal(w.h.state().hot, 1);
  card.isConnected = false;
  w.move(350, 150, 300); w.frame(304);
  assert.equal(w.h.state().hot, 0);
});

test('the sidebar highlight\'s shortened times are cleared by every way out', () => {
  const run = then => {
    const w = world({ rows: true }); w.row('a', 100, 144); w.side.hovered = true;
    w.run(0, 56, t => [100, 10 + 1500 * t / 1000], () => {});
    assert.ok(w.hl.vars['--t-throw'] && w.hl.vars['--t-trail'], 'adapted while the row is being entered');
    then(w);
    return w;
  };
  for (const type of ['scroll', 'wheel', 'keydown', 'pointerdown', 'visibilitychange']) {
    const w = run(x => { if (type === 'visibilitychange') x.doc.visibilityState = 'hidden'; x.dispatch(type, {}); });
    assert.deepEqual(w.hl.vars, {}, type);
  }
  // reached the row for real, then left the sidebar altogether
  const w = world({ rows: true }), a = w.row('a', 100, 144); w.side.hovered = true;
  w.run(0, 80, t => [100, 10 + 1500 * t / 1000], () => {});
  assert.ok(a.hovered && w.hl.vars['--t-throw']);
  w.settle(120, 16);
  w.move(600, 400, 400);                                                              // out of the sidebar
  w.settle(400, 16);
  assert.deepEqual(w.hl.vars, {}, 'leaving the sidebar clears them');
  assert.equal(w.pending, null);
});

test('a hidden document releases the early hover and cancels the queued frame; a visible one does not', () => {
  const w = world(), card = w.card('card', 300, 400);
  w.run(0, 120, right(100, 1500), () => {});
  assert.ok(card.cls.has('hv') && w.pending && card.vars['--t-fast']);
  w.dispatch('visibilitychange', {});                                                 // still visible: nothing happens
  assert.ok(card.cls.has('hv') && w.pending);
  w.doc.visibilityState = 'hidden';
  w.dispatch('visibilitychange', {});
  assert.equal(card.cls.has('hv'), false, 'the early class does not survive a hidden page');
  assert.deepEqual(card.vars, {});
  assert.equal(w.pending, null, 'and no frame is left queued');
  assert.equal(w.h.tracker.state.has, false);
  assert.ok(w.cancelled >= 1);
  assert.ok(w.listeners.some(l => l.t === 'visibilitychange'));
  w.h.destroy();
  assert.equal(w.listeners.length, 0);
});

test('the page wiring: surfaces, preloads, one start-up call, and no layout or style attribute use', () => {
  const html = ui('index.html'), main = ui('js/main.js'), src = ui('js/hover.js'), maths = ui('js/logic/pointerPredict.js');
  assert.match(html, /<link rel="modulepreload" href="\/js\/hover\.js">/);
  assert.match(html, /<link rel="modulepreload" href="\/js\/logic\/pointerPredict\.js">/);
  assert.match(main, /initSlingshot\(\);\ninitHover\(\);\n/, 'hover starts after the slingshot it feeds');
  assert.match(main, /import \{initHover\} from '\.\/hover\.js';/);
  for (const s of ['.card', '.circ', '.iconbtn', '.circle', '.btn', '.roundbtn', '.ctl', '.plcard', '.bigrow', '.srctab', '.pilltab', '.heart', '[data-hv]']) assert.ok(SURFACES.split(',').includes(s), s + ' is a hover surface');
  assert.doesNotMatch(src + maths, /getBoundingClientRect|offsetWidth|offsetHeight|offsetTop|offsetLeft|clientWidth|clientHeight|getComputedStyle|scrollTop|scrollHeight/, 'no layout reads: it only hit-tests');
  assert.doesNotMatch(src + maths, /\.style\.(?!setProperty|removeProperty)\w+|setAttribute\(|innerHTML|fetch\(|XMLHttpRequest|import\(|http/, 'custom properties only; no markup, no network');
  for (const m of src.matchAll(/setProperty\('([^']+)'/g)) assert.match(m[1], /^--(t-fast|t|ease|t-throw|t-trail)$/, 'only the motion tokens are written');
});

test('every hover rule of a surface lists its .hv twin, so an early hover looks exactly like the real one', () => {
  const css = [componentStyles, ui('styles/player.css')].join('\n').replace(/\/\*[\s\S]*?\*\//g, '');
  const lists = css.split('}').map(r => r.split('{')[0].trim()).filter(Boolean).map(l => l.split(',').map(p => p.trim()));
  // A selector that says :hover on a surface must have the same selector with .hv in its list. These do not,
  // on purpose: text links and controls that are not hover surfaces (no early hover), the player and sidebar
  // cover arrows (the cover enlargement), the sidebar rows (the slingshot draws them) and row-level hovers of the table.
  const noTwin = new Set(['.navitem:hover', '.plrow:hover', '.pllist::-webkit-scrollbar-thumb:hover', '.uplist::-webkit-scrollbar-thumb:hover', '.uplist:hover::-webkit-scrollbar-thumb', '.uplist:hover', '.plgenreoptions:hover', '.plgenreoptions:hover::-webkit-scrollbar-thumb', '.plgenreoptions::-webkit-scrollbar-thumb:hover', '.card button.t:hover', '.card .s button:hover', '.cardmore:hover',
    '.linkbtn:hover', 'button.byline:hover', '.textlink:hover', '.latest button.t:hover', '.tt tbody tr:hover td', '.sclogo:hover', '.toast button:hover', '.plsyncbtn:hover',
    '.plsyncbtn.primary:hover', '.plconnectbtn:hover', '.plfilterx:hover', '.upbtn:hover .tl', '.menu [role^="menuitem"]:hover',
    '.tt tr:hover .n .num', '.tt tr:hover .n .rowplay', '.tt tr.playing:hover .n .bn-np', '.tt tr:hover .lk .iconbtn', '.tt tbody tr.off:hover .n .rowplay', '.tt tbody tr.off:hover .n .num',
    '.sling-on .navitem:hover:not([aria-current])', '.sling-on .plrow:hover:not([aria-current])', '.plrow:hover .svc-stack .svc-dot', '.barcover:hover>.coverarrow', '.sidecover:hover>.coverarrow',
    'input[type=range]:hover::-webkit-slider-thumb']);
  const missing = [];
  for (const list of lists) for (const part of list) {
    if (!part.includes(':hover') || noTwin.has(part)) continue;
    const twin = part.replace(':hover', '.hv');
    if (!list.includes(twin)) missing.push(part);
  }
  assert.deepEqual(missing, [], 'a surface hover rule without its .hv twin');
  for (const need of ['.iconbtn.hv', '.card.hv .open .art', '.card.hv .hoverplay', '.card.hv .cardmore', '.card.hv .open .hoverplay', '.ctl.hv:not(:disabled)', '.ctl.big.hv:not(:disabled)', '.btn.primary.hv', '.circ.hv .open .art', '.plcard.hv', '.bigrow.hv .bplay', '.topbar .gear.hv:not(:disabled)']) assert.ok(lists.flat().includes(need), need);
  // The twins are appended: every selector that was there before is still there, in front of them.
  assert.ok(lists.some(l => l[0] === '.card:hover .cardmore' && l[1] === '.card:focus-within .cardmore'));
  assert.match(css, /\.sling-on \.navitem:hover:not\(\[aria-current\]\)/);
  assert.match(ui('styles/motion.css'), /\.reduce-motion \*,\.reduce-motion \*::before,\.reduce-motion \*::after\{animation:none!important;transition:none!important\}/);
});
