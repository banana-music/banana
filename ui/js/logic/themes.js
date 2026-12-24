import {BLACKOUT} from './blackout.js';
import {CHRISTMAS} from './christmas.js';

/* ---------- Color themes from the listener's PC (docs/themes.md) ----------
   The host reads the themes folder and checks every file. The page still takes nothing but variable names and hex colors. */
const ID = /^[a-z0-9]+(-[a-z0-9]+)*$/, NAME = /^--[a-z0-9-]{1,30}$/, COLOR = /^#([0-9a-f]{6}|[0-9a-f]{8})$/;
const text = (v, max) => typeof v === 'string' ? v.slice(0, max) : '';
const list = v => Array.isArray(v) ? v.filter(x => x && typeof x === 'object') : [];

export const NO_THEMES = {themes: [], refused: [], more: false};
export function cleanThemes(p) {
 if (!p || typeof p !== 'object') return NO_THEMES;
 return {
  themes: list(p.themes).filter(t => typeof t.id === 'string' && t.id.length <= 40 && ID.test(t.id)).map(t => ({
   id: t.id, name: text(t.name, 120) || t.id, author: text(t.author, 120), light: t.base === 'light',
   colors: Object.entries(t.colors && typeof t.colors === 'object' ? t.colors : {}).filter(([k, v]) => NAME.test(k) && typeof v === 'string' && COLOR.test(v))
  })),
  refused: list(p.refused).map(r => ({folder: text(r.folder, 80), problem: text(r.problem, 40), detail: text(r.detail, 80)})),
  more: p.more === true
 };
}

/* Every theme there is: Banana's own Blackout and Christmas, then the ones from the folder. */
export const allThemes = found => [BLACKOUT, CHRISTMAS, ...found.themes];

const PROBLEMS = {
 badId: () => 'the folder name can only have small letters, digits and single hyphens',
 noFile: () => 'it has no theme.json that Banana can open',
 tooLarge: () => 'theme.json is larger than 16 KB',
 badFile: () => 'theme.json is not a valid theme file',
 wrongId: () => 'the id in theme.json is not the folder name',
 badText: d => 'its ' + (d || 'name') + ' is empty, too long or has characters that can\'t be used',
 unknownVariable: d => (d || 'a name') + ' is not a color a theme can set',
 badColor: d => (d || 'a color') + ' is not a hex color it can use',
 lowContrast: d => 'text would be too hard to read (' + (d || 'contrast') + ')'
};
export const problemText = r => (Object.hasOwn(PROBLEMS, r.problem) ? PROBLEMS[r.problem] : () => 'Banana can\'t use it')(r.detail);

export const THEMES_FOLDER = '%LOCALAPPDATA%\\Banana\\themes';
const SHOWN = 3;
/* What Settings says under the picker: how to add a theme, why the chosen one is not on, and which folders were passed over. */
export function themesNote(found, chosen) {
 const lines = ['Add your own in ' + THEMES_FOLDER + '.'];
 const missing = chosen && !allThemes(found).some(t => t.id === chosen), broken = missing && found.refused.find(r => r.folder === chosen);
 if (missing) lines.push('Banana\'s own colors are on, because ' + (broken ? 'the theme "' + chosen + '" can\'t be used: ' + problemText(broken) : 'the theme "' + chosen + '" is not in that folder any more') + '.');
 const others = found.refused.filter(r => r !== broken);
 for (const r of others.slice(0, SHOWN)) lines.push('Can\'t use "' + r.folder + '": ' + problemText(r) + '.');
 if (others.length > SHOWN) lines.push('And ' + (others.length - SHOWN) + ' more that can\'t be used.');
 if (found.more) lines.push('Only the first 24 folders are read.');
 return lines;
}
/* The picker's choices. A chosen theme that is gone stays in the list, so the listener sees what was picked and can leave it. */
export function themeChoices(found, chosen) {
 const twice = name => found.themes.filter(t => t.name === name).length > 1 || name === 'Banana' || name === BLACKOUT.name || name === CHRISTMAS.name;
 const out = [['', 'Banana'], [BLACKOUT.id, BLACKOUT.name], [CHRISTMAS.id, CHRISTMAS.name], ...found.themes.map(t => [t.id, twice(t.name) ? t.name + ' (' + t.id + ')' : t.name])];
 if (chosen && !allThemes(found).some(t => t.id === chosen)) out.push([chosen, chosen + ' (not available)']);
 return out;
}
