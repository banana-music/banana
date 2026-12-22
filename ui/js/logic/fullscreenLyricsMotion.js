// Banana fullscreen lyrics motion. Generated from the board "Banana fullscreen lyrics".
// This is the exact code the board runs. Use it as is; SPEC.md explains it.
// Banana fullscreen lyrics motion. One focused line at a time.
// Pure function of song time: the same inputs always give the same frame.
const FSL = {
  // letter wave (the sidebar's wave, scaled for 76px text)
  fillEnd: 0.92, waveEnd: 0.82, waveFadeLetters: 4, crestWidth: 2.8,
  crestLift: 9.6, restLift: 4.8, restRamp: 1.5, fillSoft: 60,
  sungColor: '#F5F1E6', unsungColor: 'rgba(245,241,230,0.5)',
  glowMin: 8, glowMax: 22, glowAlpha: 0.45,
  swellPx: 2.7, swellPeriod: 2.8, swellLetterPhase: 0.42, swellLinePhase: 0.9, swellEase: 0.1,
  // line change
  lead: 0.26,           // s: the next line starts coming in this long before it is sung...
  leadMaxShare: 0.08,   // ...but never more than 8% of the line before it (its fill is done by then)
  outDur: 0.32, outRise: 30, outBlur: 10, outScale: 0.96, outStagger: 0.004, outStaggerMax: 0.08,
  inDelay: 0.12, inDur: 0.6, inRise: 40, inBlur: 12, inScale: 0.92, inStagger: 0.014, inStaggerMax: 0.24,
  // entering lyrics mode: the first line waits for the player to clear
  modeInDelay: 0.22,
  // instrumental dots
  dotSize: 18, dotGap: 16,
};

const fslSm = (x) => { x = Math.max(0, Math.min(1, x)); return x * x * (3 - 2 * x); };
const fslClamp = (x) => Math.max(0, Math.min(1, x));

// lines: [{ text, start, end }] in song seconds, in order; text '' = instrumental gap.
// s: song position in seconds. modeOn / modeOff: song positions when lyrics mode was turned on / off
// (modeOff = null while it is on). reduce: prefers-reduced-motion.
// Returns the layers to draw, at most two: the line leaving and the line arriving.
function fslLayers(lines, s, modeOn, modeOff, reduce) {
  const M = FSL;
  const sw = (k) => {
    if (k <= 0) return lines[0].start;
    if (k >= lines.length) return Infinity;
    const prevDur = lines[k - 1].end - lines[k - 1].start;
    return lines[k].start - Math.min(M.lead, M.leadMaxShare * prevDur);
  };
  let i = 0;
  while (i + 1 < lines.length && s >= sw(i + 1)) i++;
  const off = modeOff == null ? Infinity : modeOff;
  const layers = [];
  for (const k of [i - 1, i]) {
    if (k < 0) continue;
    const L = lines[k];
    const enterAt = Math.max(sw(k) + M.inDelay, modeOn + M.modeInDelay);
    const exitAt = Math.min(sw(k + 1), off);
    if (enterAt >= exitAt) continue;
    const chars = [...L.text];
    const n = L.text ? chars.length : 3;
    const sOut = Math.min(M.outStagger, M.outStaggerMax / Math.max(1, n - 1));
    const sIn = Math.min(M.inStagger, M.inStaggerMax / Math.max(1, n - 1));
    const exitEnd = exitAt + M.outDur + (n - 1) * sOut;
    if (s < enterAt || s >= (reduce ? exitAt : exitEnd)) continue;
    const pRaw = (s - L.start) / (L.end - L.start);
    const p = fslClamp(pRaw);
    const samp = reduce ? 0 : fslSm(p / M.swellEase) * (1 - fslSm((p - (1 - M.swellEase)) / M.swellEase));
    // entry and exit for item j (letter or dot): extra rise, opacity, blur, scale
    const move = (j) => {
      if (reduce) return { dy: 0, op: 1, blur: 0, sc: 1 };
      const y = fslClamp((s - enterAt - j * sIn) / M.inDur);
      const eo = 1 - Math.pow(1 - y, 4);
      const x = s >= exitAt ? fslClamp((s - exitAt - j * sOut) / M.outDur) : 0;
      const xo = 1 - Math.pow(1 - x, 3);
      return {
        dy: M.inRise * (1 - eo) - M.outRise * xo,
        op: fslSm(y * 1.6) * (1 - fslSm(x * 1.6)),
        blur: M.inBlur * (1 - eo) * (1 - eo) + M.outBlur * x,
        sc: (M.inScale + (1 - M.inScale) * eo) * (1 - (1 - M.outScale) * xo),
      };
    };
    const swell = (j, phase) => samp * M.swellPx * Math.sin(2 * Math.PI * (s / M.swellPeriod) - j * phase - k * M.swellLinePhase);
    if (!L.text) {
      const dots = [0, 1, 2].map((j) => {
        const f = fslSm(p * 3 - j);
        const m = move(j);
        return {
          opacity: (0.25 + 0.75 * f) * m.op,
          scale: (reduce ? 1 : 1 + 0.3 * Math.sin(Math.PI * f)) * m.sc,
          ty: swell(j, 0.9) + m.dy,
          filter: m.blur > 0.05 ? `blur(${m.blur.toFixed(2)}px)` : 'none',
        };
      });
      layers.push({ index: k, kind: 'dots', dots, leaving: s >= exitAt });
      continue;
    }
    const pos = p / M.fillEnd >= 1 ? n : (p / M.fillEnd) * n;
    const wpos = reduce ? -99 : (pRaw / M.waveEnd) * n;
    const amp = 1 - fslSm((wpos - n) / M.waveFadeLetters);
    const letters = chars.map((ch, j) => {
      const e = Math.max(-M.fillSoft, Math.min(100 + M.fillSoft, (pos - j) * 100));
      const background = `linear-gradient(90deg, ${M.sungColor} ${(e - M.fillSoft).toFixed(0)}%, ${M.unsungColor} ${e.toFixed(0)}%)`;
      const crest = reduce ? 0 : amp * Math.exp(-Math.pow((j + 0.5 - wpos) / M.crestWidth, 2));
      const m = move(j);
      const ty = (reduce ? 0 : -M.restLift * fslSm((wpos - j) / M.restRamp)) - M.crestLift * crest + swell(j, M.swellLetterPhase) + m.dy;
      const f = [];
      if (m.blur > 0.05) f.push(`blur(${m.blur.toFixed(2)}px)`);
      if (crest > 0.05) f.push(`drop-shadow(0 0 ${(M.glowMin + (M.glowMax - M.glowMin) * crest).toFixed(1)}px rgba(245,241,230,${(M.glowAlpha * crest).toFixed(2)}))`);
      return { ch, background, ty, opacity: m.op, scale: m.sc, filter: f.length ? f.join(' ') : 'none' };
    });
    layers.push({ index: k, kind: 'text', text: L.text, letters, leaving: s >= exitAt });
  }
  return layers;
}

export { FSL, fslSm, fslClamp, fslLayers };
