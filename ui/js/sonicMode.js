// Banana Sonic easter egg. Generated from the same source as the design board.
const SONIC_TIMING = {
  dashMs: 700, dashEase: 'cubic-bezier(.3,0,.2,1)',
  streakWidth: 96, streakPad: 20,
  spinEveryMs: 10000, spinMs: 1100, spinFrames: 48,
  ringRadius: 15, ringBarLength: 20, ringTilt: 35, ringTurns: 2,
  fadeMs: 200,
};
const SONIC_STREAK_HTML = '<div class="bn-streak__core"></div><div class="bn-streak__line bn-streak__line--a"></div><div class="bn-streak__line bn-streak__line--b"></div><div class="bn-streak__ball"><div class="bn-streak__sheen"></div></div>';

// A track counts as Sonic when its title or album says "Sonic the Hedgehog",
// or its album has "Sonic" plus "soundtrack" or "OST". Edit these two lines to change it.
const SONIC_ANYWHERE = /sonic\s+the\s+hedgehog/i;
const SONIC_ALBUM = /\bsonic\b.*\b(soundtrack|ost)\b|\b(soundtrack|ost)\b.*\bsonic\b/i;
function isSonicTrack(track) {
  if (!track) return false;
  const title = track.title || '', album = track.album || '';
  return SONIC_ANYWHERE.test(title) || SONIC_ANYWHERE.test(album) || SONIC_ALBUM.test(album);
}

// Wave spin: the bars curl into a ring, the ring spins, then the bars unfold back into the wave.
function sonicSpinFrames(rects) {
  const T = SONIC_TIMING, n = rects.length;
  const bars = rects.map(r => {
    const x = +r.getAttribute('x'), y = +r.getAttribute('y'), w = +r.getAttribute('width'), h = +r.getAttribute('height');
    return { cx: x + w / 2, cy: y + h / 2, h, top: y, bottom: y + h };
  });
  const cx = (Math.min(...bars.map(b => b.cx)) + Math.max(...bars.map(b => b.cx))) / 2;
  const cy = (Math.min(...bars.map(b => b.top)) + Math.max(...bars.map(b => b.bottom))) / 2;
  const clamp = v => Math.max(0, Math.min(1, v));
  const inOut = p => p < 0.5 ? 4 * p * p * p : 1 - Math.pow(-2 * p + 2, 3) / 2;
  const outBack = p => { const c1 = 1.70158, c3 = c1 + 1; return 1 + c3 * Math.pow(p - 1, 3) + c1 * Math.pow(p - 1, 2); };
  const r3 = v => Math.round(v * 1000) / 1000;
  return bars.map((b, i) => {
    let slot = -90 + i * 360 / n;
    if (slot > 180) slot -= 360;
    const frames = [];
    for (let k = 0; k <= T.spinFrames; k++) {
      const t = k / T.spinFrames;
      const pin = inOut(clamp((t - i * 0.025) / 0.2));
      const tout = clamp((t - (0.78 + i * 0.02)) / 0.2);
      const pout = tout === 0 ? 0 : outBack(tout);
      const m = pin * (1 - pout);
      const phi = T.ringTurns * 360 * inOut(clamp((t - 0.12) / 0.66));
      const a = (slot + phi) * Math.PI / 180;
      const rx = cx + T.ringRadius * Math.sin(a), ry = cy - T.ringRadius * Math.cos(a);
      const dx = (rx - b.cx) * m, dy = (ry - b.cy) * m;
      const rot = m * (slot + T.ringTilt) + phi;
      const s = 1 + (T.ringBarLength / b.h - 1) * m;
      frames.push({ transform: 'translate(' + r3(dx) + 'px,' + r3(dy) + 'px) rotate(' + r3(rot) + 'deg) scaleY(' + r3(s) + ')' });
    }
    return frames;
  });
}

function createSonicMode(brand, opts) {
  const o = Object.assign({ reducedMotion: () => window.matchMedia('(prefers-reduced-motion: reduce)').matches }, opts || {});
  const T = SONIC_TIMING;
  const base = brand.querySelector('.bn-brand__layer');
  let blue = brand.querySelector('.bn-brand__layer--blue');
  if (!blue) {
    blue = base.cloneNode(true);
    blue.classList.add('bn-brand__layer--blue');
    blue.setAttribute('aria-hidden', 'true');
    brand.appendChild(blue);
  }
  let streak = brand.querySelector('.bn-streak');
  if (!streak) {
    streak = document.createElement('div');
    streak.className = 'bn-streak';
    streak.setAttribute('aria-hidden', 'true');
    streak.innerHTML = SONIC_STREAK_HTML;
    brand.appendChild(streak);
  }
  let state = 'off', target = false, busy = false, spinTimer = null, anims = [];

  function spin() {
    if (o.reducedMotion()) return;
    const mark = blue.querySelector('.bn-brand__mark');
    if (!mark) return;
    const rects = Array.from(mark.querySelectorAll('rect'));
    sonicSpinFrames(rects).forEach((frames, i) => rects[i].animate(frames, { duration: T.spinMs, easing: 'linear' }));
  }
  function startSpins() { stopSpins(); spin(); spinTimer = setInterval(spin, T.spinEveryMs); }
  function stopSpins() { if (spinTimer) clearInterval(spinTimer); spinTimer = null; }

  function dash(toBlue) {
    const bw = brand.offsetWidth, W = T.streakWidth, P = T.streakPad;
    const from = toBlue ? -P : bw + P;
    const to = toBlue ? bw + W + P : -(W + P);
    const tx = h => toBlue ? h - W : h;
    const flip = toBlue ? '' : ' scaleX(-1)';
    const timing = { duration: T.dashMs, easing: T.dashEase, fill: 'forwards' };
    blue.style.opacity = '1';
    base.style.opacity = '1';
    // The ball spins only while it crosses: an endless spin on the unseen streak costs processor time all day.
    streak.setAttribute('data-flying', '1');
    const a1 = streak.animate([
      { transform: 'translateX(' + tx(from) + 'px)' + flip, opacity: 0 },
      { transform: 'translateX(' + (tx(from) + (tx(to) - tx(from)) * 0.15) + 'px)' + flip, opacity: 1, offset: 0.15 },
      { transform: 'translateX(' + (tx(from) + (tx(to) - tx(from)) * 0.8) + 'px)' + flip, opacity: 1, offset: 0.8 },
      { transform: 'translateX(' + tx(to) + 'px)' + flip, opacity: 0 },
    ], timing);
    // The blue copy shows left of the streak's head and the normal brand right of it, so they never overlap.
    const a2 = blue.animate([
      { clipPath: 'inset(-40px ' + (bw - from) + 'px -40px -40px)' },
      { clipPath: 'inset(-40px ' + (bw - to) + 'px -40px -40px)' },
    ], timing);
    const a3 = base.animate([
      { clipPath: 'inset(-40px -40px -40px ' + from + 'px)' },
      { clipPath: 'inset(-40px -40px -40px ' + to + 'px)' },
    ], timing);
    return [a1, a2, a3];
  }
  function fade(toBlue) {
    blue.style.clipPath = ''; base.style.clipPath = '';
    const t = { duration: T.fadeMs, easing: 'ease', fill: 'forwards' };
    return [
      blue.animate([{ opacity: toBlue ? 0 : 1 }, { opacity: toBlue ? 1 : 0 }], t),
      base.animate([{ opacity: toBlue ? 1 : 0 }, { opacity: toBlue ? 0 : 1 }], t),
    ];
  }
  function step() {
    const want = target ? 'on' : 'off';
    if (busy || state === want) return;
    busy = true;
    if (!target) stopSpins();
    anims.forEach(a => a.cancel());
    anims = o.reducedMotion() ? fade(target) : dash(target);
    Promise.all(anims.map(a => a.finished)).then(() => {
      state = want; busy = false;
      anims.forEach(a => a.cancel()); anims = [];
      streak.setAttribute('data-flying', '0');
      blue.style.clipPath = ''; base.style.clipPath = '';
      blue.style.opacity = want === 'on' ? '1' : '0';
      base.style.opacity = want === 'on' ? '0' : '1';
      if (want === 'on') startSpins();
      step();
      o.onSettle?.();
    }, () => { busy = false; });
  }
  return {
    set(on) { target = !!on; step(); },
    get state() { return state; },
    get busy() { return busy; },
    destroy() { stopSpins(); anims.forEach(a => a.cancel()); streak.setAttribute('data-flying', '0'); },
  };
}

export { SONIC_TIMING, isSonicTrack, createSonicMode, sonicSpinFrames };
