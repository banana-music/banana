export const clamp = (v, a, b) => Math.min(b, Math.max(a, v));
export const fmt = ms => { const s = Math.max(0, Math.floor((+ms || 0) / 1000)); return Math.floor(s / 60) + ':' + String(s % 60).padStart(2, '0'); };
export const fmtTotal = ms => { const m = Math.round((+ms || 0) / 60000); return m < 60 ? m + ' min' : Math.floor(m / 60) + ' hr ' + (m % 60) + ' min'; };
export const plural = (n, one, many) => n + ' ' + (n === 1 ? one : many);
export const field = (o, camel, snake) => o == null ? undefined : (o[camel] !== undefined ? o[camel] : o[snake]);
export const longDate = iso => { if (/^\d{4}$/.test(iso)) return iso; const d = new Date(iso + 'T12:00:00'); return isNaN(d) ? '' : d.toLocaleDateString('en-GB', {day: 'numeric', month: 'long', year: 'numeric'}); };
export const count = n => (+n || 0).toLocaleString('en-GB');
export const hashHue = s => [...String(s)].reduce((a, c) => (a * 31 + c.codePointAt(0)) % 360, 7);

export function shuffleArr(a) { a = a.slice(); for (let i = a.length - 1; i > 0; i--) { const j = Math.floor(Math.random() * (i + 1)); [a[i], a[j]] = [a[j], a[i]]; } return a; }
