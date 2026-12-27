import {send} from './host.js';
import {hslToRgb, lum, parseColor, rgbToHsl, rgba} from './logic/color.js';
import {applyMotion} from './motion.js';
import {setPanelShown} from './panelMotion.js';
import {renderBar} from './player/bar.js';
import {settleSongPlace} from './player/songTransition.js';
import {syncNPShown} from './player/nowplaying.js';
import {zoomedViewport} from './shellZoom.js';
import {curSong, store} from './state.js';
import {activeTheme, paintTheme, themeColor} from './themes.js';
import {coverTint, loadingCover, songCover} from './ui/art.js';
import {$} from './ui/dom.js';
import {syncMarks} from './ui/playingMark.js';
import {measureShelves, renderView} from './views/index.js';

export const mqDark = matchMedia('(prefers-color-scheme: dark)');
let lastFrame = null;
export function applySettings() {
 const st = store.settings, root = document.documentElement;
 // A color theme from the listener's PC brings its own base and leaves the choice under Theme for later.
 const pack = activeTheme();
 const light = pack ? pack.light : st.theme === 'light' || (st.theme === 'system' && !mqDark.matches);
 const wasLight = root.classList.contains('light');
 root.classList.toggle('light', light);
 const repainted = paintTheme(root);
 const frame = pack?.black ? 'black' : pack?.christmas ? 'christmas' : light ? 'light' : 'dark';
 if (lastFrame !== frame) {
  lastFrame = frame;
  // The window frame follows the app's theme. Older hosts simply do not expose this local op.
  // Christmas also puts its logo on the title bar, the taskbar button and the tray.
  send('windowTheme', frame === 'black' ? {light, black: true} : frame === 'christmas' ? {light, christmas: true} : {light});
 }
 applyMotion();
 applyZoom();
 setPanelShown(!!st.showNowPlaying);
 if (!st.showNowPlaying) settleSongPlace('np');
 // Now playing shown again: its cover is drawn again and asks for its large form only now.
 syncNPShown();
 applyAccent();
 if (wasLight !== light || repainted) renderView({keepFocus: true});
 renderBar(); measureShelves();
 syncMarks();
}
/* Appearance zoom scales the whole page with CSS zoom on <html>. The app box is sized to the logical viewport
   (window size / zoom), so at 90-120% it still fills the window with no scrollbars or clipped edges. */
export function applyZoom() {
 const root = document.documentElement;
 const box = zoomedViewport(store.settings.zoom, Number(window.innerWidth) || 0, Number(window.innerHeight) || 0);
 root.style.setProperty('--ui-zoom', String(box.zoom));
 if (box.width > 0) root.style.setProperty('--ui-view-w', box.width + 'px');
 if (box.height > 0) root.style.setProperty('--ui-view-h', box.height + 'px');
}
let zoomBound = false;
export function initShellZoom() {
 if (!zoomBound) {
  zoomBound = true;
  if (typeof window !== 'undefined' && typeof window.addEventListener === 'function') window.addEventListener('resize', applyZoom);
 }
 applyZoom();
}
/* The marks that bounce keep the color they were drawn in until they are told (ui/playingMark.js). */
const accentLoaded = () => { applyAccent(); syncMarks(); };
export function applyAccent() {
 const root = document.documentElement.style, light = document.documentElement.classList.contains('light');
 const s = curSong();
 const src = s && store.settings.accent === 'art' ? songCover(s.id) : null, tint = coverTint(src);
 // The cover of a song that just started may still be loading: the colors on screen stay until it is there.
 const late = src && !tint ? loadingCover(src) : null;
 if (late) { late.addEventListener('load', accentLoaded, {once: true}); return; }
 const c = parseColor(tint);
 if (!c) { ['--accent', '--on-accent', '--accent-text', '--accent-soft'].forEach(p => { const own = themeColor(p); if (own) root.setProperty(p, own); else root.removeProperty(p); }); return; }
 let [h, sat] = rgbToHsl(c); sat = Math.max(sat, .5);
 const fill = hslToRgb(h, sat, .66), text = hslToRgb(h, sat, light ? .3 : .7);
 root.setProperty('--accent', 'rgb(' + fill.join(',') + ')');
 root.setProperty('--on-accent', lum(fill) > .3 ? '#1A1813' : '#FFFFFF');
 root.setProperty('--accent-text', 'rgb(' + text.join(',') + ')');
 root.setProperty('--accent-soft', rgba(fill, light ? .22 : .13));
}
