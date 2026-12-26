import {applySettings} from './appearance.js';
import {setChristmas} from './christmas.js';
import {hasOp, send} from './host.js';
import {THEMES} from './installedThemes.js';
import {allThemes, cleanThemes, themeChoices, themesNote} from './logic/themes.js';
import {store} from './state.js';
import {$} from './ui/dom.js';
import {toast} from './ui/toast.js';
import {refreshSettings} from './views/settings.js';

/* ---------- Color themes: Blackout, Christmas and the ones from the listener's PC ----------
   A theme is a set of values for the variables in tokens.css, set on <html> like the accent from the album cover. Its base,
   dark or light, decides everything it leaves out, and what the window frame shows. */
let found = cleanThemes(THEMES);
const chosen = () => typeof store.settings.themePack === 'string' ? store.settings.themePack : '';
/* The theme in use: null for Banana's own, also while the chosen one is missing or refused. The choice itself is kept, so a
   folder that comes back is used again. */
export const activeTheme = () => allThemes(found).find(t => t.id === chosen()) || null;
export const themeColor = name => activeTheme()?.colors.find(([k]) => k === name)?.[1] || null;

let painted = [], key = '';
/* Changes with every other set of colors, for what the page draws itself. */
export const themeKey = () => key;
/* Sets the active theme's colors and takes the last one's away. Says whether anything changed. */
export function paintTheme(root) {
 const t = activeTheme(), next = t ? JSON.stringify([t.light, !!t.black, !!t.christmas, t.colors]) : '';
 if (next === key) return false;
 for (const name of painted) root.style.removeProperty(name);
 painted = t ? t.colors.map(([name]) => name) : [];
 for (const [name, value] of t ? t.colors : []) root.style.setProperty(name, value);
 // For the few colors in the stylesheets that are no variable (themes.css).
 root.classList.toggle('themed', !!t);
 root.classList.toggle('blackout', !!t?.black);
 root.classList.toggle('christmas', !!t?.christmas);
 setChristmas(t?.christmas);
 key = next;
 return true;
}

/* Why a theme can't be used. */
export const themeLines = () => themesNote(found, chosen());
/* The accent a theme in the picker has, if it sets one. */
export const themeSwatch = id => allThemes(found).find(t => t.id === id)?.colors.find(([k]) => k === '--accent')?.[1] || null;
export const themeOptions = () => themeChoices(found, chosen());

/* A chosen theme with a color that is too hard to see would be gone with only a line in Settings to say why. So the line is
   also shown as it happens, once. */
let told = '';
export function tellRefusedTheme() {
 const refused = found.refused.some(r => r.folder === chosen() && r.problem === 'lowContrast');
 const line = refused ? themeLines()[0] : '';
 if (line && line !== told) toast(line, undefined, undefined, undefined, 12000);
 told = line;
}

export function onThemes(p) {
 const next = cleanThemes(p);
 if (JSON.stringify(next) === JSON.stringify(found)) return;
 found = next;
 applySettings();
 tellRefusedTheme();
 if ($('#settings').open) refreshSettings();
}
/* The folder is the app's own; the page only asks for it. */
export const canOpenThemesFolder = () => hasOp('openThemesFolder');
export function openThemesFolder() {
 if (!canOpenThemesFolder()) return false;
 send('openThemesFolder');
 return true;
}
/* A theme is added, changed or removed in another window, so coming back to Banana is the time to look. */
const LOOK_GAP_MS = 1000;
let looked = -Infinity;
export function lookForThemes() {
 const now = performance.now();
 if (!hasOp('requestThemes') || now - looked < LOOK_GAP_MS) return;
 looked = now;
 send('requestThemes');
}
