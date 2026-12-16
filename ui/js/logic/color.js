import {hashHue} from './util.js';

export function fallbackCover(seed) { const h = hashHue(seed); return ['blank', 'hsl(' + h + ',38%,30%)', 'hsl(' + (h + 40) % 360 + ',55%,66%)', 'hsl(' + h + ',38%,22%)']; }
export function parseColor(c) {
 if (!c) return null;
 let m = /^#([0-9a-f]{6})$/i.exec(c); if (m) { const n = parseInt(m[1], 16); return [n >> 16 & 255, n >> 8 & 255, n & 255]; }
 m = /^rgb\((\d+),(\d+),(\d+)\)$/.exec(c.replace(/\s/g, '')); if (m) return [+m[1], +m[2], +m[3]];
 m = /^hsl\((\d+),(\d+)%,(\d+)%\)$/.exec(c.replace(/\s/g, '')); if (m) return hslToRgb(+m[1] / 360, +m[2] / 100, +m[3] / 100);
 return null;
}
export function rgbToHsl([r, g, b]) { r /= 255; g /= 255; b /= 255; const mx = Math.max(r, g, b), mn = Math.min(r, g, b), l = (mx + mn) / 2; if (mx === mn) return [0, 0, l]; const d = mx - mn, s = l > .5 ? d / (2 - mx - mn) : d / (mx + mn); const h = mx === r ? (g - b) / d + (g < b ? 6 : 0) : mx === g ? (b - r) / d + 2 : (r - g) / d + 4; return [h / 6, s, l]; }
export function hslToRgb(h, s, l) { if (!s) return [l * 255, l * 255, l * 255].map(Math.round); const q = l < .5 ? l * (1 + s) : l + s - l * s, p = 2 * l - q; const f = t => { t = (t + 1) % 1; return t < 1 / 6 ? p + (q - p) * 6 * t : t < .5 ? q : t < 2 / 3 ? p + (q - p) * (2 / 3 - t) * 6 : p; }; return [f(h + 1 / 3), f(h), f(h - 1 / 3)].map(v => Math.round(v * 255)); }
export const rgba = (rgb, a) => 'rgba(' + rgb.join(',') + ',' + a + ')';
export const lum = rgb => { const c = rgb.map(v => { v /= 255; return v <= .03928 ? v / 12.92 : ((v + .055) / 1.055) ** 2.4; }); return .2126 * c[0] + .7152 * c[1] + .0722 * c[2]; };
