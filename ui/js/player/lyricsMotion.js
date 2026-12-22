// Banana lyrics motion: flowing lines with a letter wave.
// Generated from the design board "Banana lyrics motion", artboard "E Flowing lines, letter wave".
// Every number here is the board's number. Use this file as is; the SPEC explains it.

export const LYRICS_MOTION = {
  fillEnd: 0.92,        // the fill reaches the last letter at 92% of the line's time, then holds
  waveEnd: 0.82,        // the wave crest's clock: it reaches the last letter at 82% and keeps going past it
  waveFadeLetters: 4,   // after the last letter the crest fades out over this many letters
  crestWidth: 2.8,      // gaussian width of the crest, in letters
  crestLift: 3.2,       // px the crest lifts a letter, on top of the rest lift
  restLift: 1.6,        // px every sung letter stays lifted
  restRamp: 1.5,        // letters over which a letter eases up to its rest lift
  fillSoft: 60,         // % of a letter's width used as the soft edge of the fill
  sungColor: '#F5F1E6',
  unsungColor: 'rgba(245,241,230,0.58)', // the current line before it is sung
  futureColor: '#A39C8A',               // lines that are still to come
  swellPx: 0.9,         // the current line's constant swell, px either way
  swellPeriod: 2.8,     // seconds per swell cycle
  swellLetterPhase: 0.42,
  swellLinePhase: 0.9,
  swellEase: 0.1,       // the swell eases in over the first 10% of the line and out over the last 10%
  activeScale: 1.1,
  pastOpacityNear: 0.32, pastOpacityFar: 0.12, futureOpacity: 0.55,
  pastBlur: 'blur(2px)', futureBlur: 'blur(0.4px)',
  futureExtraGap: 8,    // px of extra space before every upcoming line
  lineMoveMs: 900, lineEase: 'cubic-bezier(.33,1,.68,1)', lineStaggerMs: 70,
  lineFadeMs: 700,
};

const M = LYRICS_MOTION;
export const smoothstep = (x) => { x = Math.max(0, Math.min(1, x)); return x * x * (3 - 2 * x); };

// p: 0..1 progress through the current line. t: seconds (any running clock, used only by the swell).
// lineIndex: the line's index in the song (shifts the swell phase per line).
// state: 'active' | 'past' | 'future'. Returns one entry per character, spaces included.
export function letterFrames(text, { p = 0, t = 0, lineIndex = 0, state = 'future' }) {
  const chars = [...text];
  const n = chars.length;
  const active = state === 'active', past = state === 'past';
  const samp = active ? smoothstep(p / M.swellEase) * (1 - smoothstep((p - (1 - M.swellEase)) / M.swellEase)) : 0;
  const pos = active ? Math.min(1, p / M.fillEnd) * n : (past ? n : 0);
  const wpos = active ? (p / M.waveEnd) * n : -99;
  const amp = 1 - smoothstep((wpos - n) / M.waveFadeLetters);
  return chars.map((ch, j) => {
    let background, ty = 0, filter = 'none';
    if (active) {
      const e = Math.max(-M.fillSoft, Math.min(100 + M.fillSoft, (pos - j) * 100));
      background = `linear-gradient(90deg, ${M.sungColor} ${(e - M.fillSoft).toFixed(0)}%, ${M.unsungColor} ${e.toFixed(0)}%)`;
      const crest = amp * Math.exp(-Math.pow((j + 0.5 - wpos) / M.crestWidth, 2));
      ty = -M.restLift * smoothstep((wpos - j) / M.restRamp) - M.crestLift * crest;
      if (crest > 0.05) filter = `drop-shadow(0 0 ${(3 + 6 * crest).toFixed(1)}px rgba(245,241,230,${(0.5 * crest).toFixed(2)}))`;
    } else {
      const c = past ? M.sungColor : M.futureColor;
      background = `linear-gradient(90deg, ${c}, ${c})`;
      ty = past ? -M.restLift : 0;
    }
    ty += samp * M.swellPx * Math.sin(2 * Math.PI * (t / M.swellPeriod) - j * M.swellLetterPhase - lineIndex * M.swellLinePhase);
    return { ch, ty, background, filter };
  });
}

// Instrumental gap: three dots. Same p, t, lineIndex, state as above.
export function dotFrames({ p = 0, t = 0, lineIndex = 0, state = 'future' }) {
  const active = state === 'active', past = state === 'past';
  const samp = active ? smoothstep(p / M.swellEase) * (1 - smoothstep((p - (1 - M.swellEase)) / M.swellEase)) : 0;
  return [0, 1, 2].map((k) => {
    const f = active ? smoothstep(p * 3 - k) : (past ? 1 : 0);
    return {
      opacity: 0.25 + 0.75 * f,
      scale: 1 + 0.3 * Math.sin(Math.PI * f),
      ty: samp * M.swellPx * Math.sin(2 * Math.PI * (t / M.swellPeriod) - k * 0.9 - lineIndex * M.swellLinePhase),
    };
  });
}

// The whole line's look. offset = lineIndex - currentIndex.
export function lineStyle(offset) {
  const active = offset === 0, past = offset < 0;
  return {
    scale: active ? M.activeScale : 1,
    opacity: active ? 1 : (past ? (offset === -1 ? M.pastOpacityNear : M.pastOpacityFar) : M.futureOpacity),
    filter: active ? 'none' : (past ? M.pastBlur : M.futureBlur),
    extraGapBefore: offset > 0 ? M.futureExtraGap : 0,
    delayMs: Math.max(0, offset) * M.lineStaggerMs,
    transition: `transform ${M.lineMoveMs}ms ${M.lineEase} DELAYms, opacity ${M.lineFadeMs}ms ease DELAYms, filter ${M.lineFadeMs}ms ease`.replaceAll('DELAY', String(Math.max(0, offset) * M.lineStaggerMs)),
  };
}
