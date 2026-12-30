import {esc} from '../ui/dom.js';
import {askHtml, btnHtml, endHtml, ic, row} from '../views/settingsKit.js';

/* What the theme gallery shows. The host has checked every theme; the page still takes only what it can draw safely. */
const ID = /^[a-z0-9]+(-[a-z0-9]+)*$/, COLOR = /^#[0-9a-f]{6}$/;
const PARTS = ['bg', 'side', 'bar', 'card', 'text', 'text2', 'accent'];
const STATUSES = ['loading', 'ready', 'unreachable', 'failed', 'newer'];
const STATES = ['available', 'installed', 'update', 'own', 'broken', 'newer'];
const text = v => typeof v === 'string' ? v.slice(0, 120) : '';
const preview = p => p && typeof p === 'object' && PARTS.every(k => typeof p[k] === 'string' && COLOR.test(p[k])) ? p : null;

export function cleanGallery(p) {
 if (!p || typeof p !== 'object' || !STATUSES.includes(p.status) || !Array.isArray(p.themes)) return null;
 return {
  status: p.status,
  themes: p.themes.filter(t => t && typeof t.id === 'string' && t.id.length <= 40 && ID.test(t.id) && STATES.includes(t.state))
   .map(t => ({id: t.id, name: text(t.name) || t.id, author: text(t.author), state: t.state, preview: preview(t.preview)})),
  answered: p.answered && typeof p.answered.id === 'string' ? {id: p.answered.id, problem: typeof p.answered.problem === 'string' ? p.answered.problem : ''} : null
 };
}

/* A small picture of Banana in the theme's colors, drawn here so that no picture is downloaded. */
export function previewSvg(c) {
 if (!c) return '<span class="gprev none" aria-hidden="true"></span>';
 const r = (x, y, w, h, fill, rx = 0) => '<rect x="' + x + '" y="' + y + '" width="' + w + '" height="' + h + '" rx="' + rx + '" fill="' + fill + '"/>';
 return '<svg class="gprev" viewBox="0 0 120 76" aria-hidden="true">' + r(0, 0, 120, 76, c.bg) + r(0, 0, 30, 62, c.side)
  + r(6, 8, 18, 3, c.text, 1.5) + r(6, 16, 14, 3, c.text2, 1.5) + r(6, 24, 16, 3, c.text2, 1.5)
  + r(38, 8, 34, 4, c.text, 2) + [38, 65, 92].map(x => r(x, 18, 21, 21, c.card, 3)).join('')
  + [38, 65, 92].map(x => r(x, 42, 17, 2.5, c.text, 1.25) + r(x, 47, 12, 2.5, c.text2, 1.25)).join('')
  + r(0, 62, 120, 14, c.bar) + r(8, 66, 6, 6, c.card, 1) + '<circle cx="60" cy="69" r="4" fill="' + c.accent + '"/>'
  + r(72, 68, 36, 2, c.text2, 1) + r(72, 68, 16, 2, c.accent, 1) + '</svg>';
}

const TROUBLE = {
 unreachable: 'Can\'t reach GitHub. Check your connection.',
 failed: 'The gallery sent something Banana can\'t read.',
 newer: 'Update Banana to see the gallery.'
};
const NOTES = {own: 'In your themes folder', broken: 'Can\'t be used', newer: 'Needs a newer Banana'};

/* One row per theme: its picture, its name, who made it, and what can be done with it. */
export function galleryGroup(g, busy, system = 'Windows') {
 const problems = {full: 'Your themes folder is full.', notWritten: system + ' would not change the themes folder.'};
 const wrap = rows => '<div class="ksub kgal" role="group" aria-label="Theme gallery" tabindex="-1">' + rows + '</div>';
 const line = (name, control = '') => '<div class="krow tall gline"><span class="ktx"><span class="klb" role="status">' + esc(name) + '</span></span>' + endHtml(control) + '</div>';
 const working = (act, id, name) => btnHtml(act, name, 'download', {state: 'working', keep: true, data: {gid: id}});

 const theme = t => {
  const doing = busy?.id === t.id ? busy.op : '', off = !!busy, data = {gid: t.id};
  const remove = () => askHtml('removeTheme', 'Remove ' + t.name, 'Remove', 'trash-2', data, {data, disabled: off});
  const install = (word, dot) => btnHtml('installTheme', word + ' ' + t.name, 'download', {data, dot, disabled: off});
  const controls = doing ? working(doing, t.id, (doing === 'removeTheme' ? 'Removing' : t.state === 'update' ? 'Updating' : 'Installing') + ' ' + t.name)
   : t.state === 'available' ? install('Install', false)
   : t.state === 'update' ? install('Update', true) + remove()
   : t.state === 'installed' ? remove()
   : '';
  const note = g.answered?.id === t.id && Object.hasOwn(problems, g.answered.problem) ? problems[g.answered.problem] : NOTES[t.state];
  const under = [t.author ? 'by ' + t.author : '', note || ''].filter(Boolean).join(' · ');
  return row({k: 'theme-' + t.id, leadHtml: previewSvg(t.preview), name: t.name, line: under, tile: true, cls: 'gtheme', marks: t.state === 'installed' ? [{kind: 'ok', text: 'Installed'}] : [], control: controls});
 };

 const head = g.status === 'loading' ? (g.themes.length ? '' : '<div class="krow gline"><span class="klead">' + ic('refresh-cw').replace('<svg', '<svg class="spin"') + '</span><span class="ksm" role="status">Loading…</span></div>')
  : TROUBLE[g.status] ? line(TROUBLE[g.status], g.status === 'newer' ? '' : btnHtml('retryThemeGallery', 'Try again', 'rotate-cw'))
  : g.themes.length ? '' : line('No themes yet');
 return wrap(head + g.themes.map(theme).join(''));
}
