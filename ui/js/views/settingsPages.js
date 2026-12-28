import {BLACKOUT} from '../logic/blackout.js';
import {cacheState} from '../artCache.js';
import {galleryButton, galleryHtml} from '../themeGallery.js';
import {activeTheme, canOpenThemesFolder, themeColor, themeLines, themeOptions, themeSwatch} from '../themes.js';
import {ZOOM, cleanZoom} from '../shellZoom.js';
import {isMacPlatform, shortcutGroups} from '../shortcuts.js';
import {hasOp} from '../host.js';
import {H} from '../state.js';
import {esc} from '../ui/dom.js';
import {MARK} from '../ui/icons.js';
import {UPDATE, checkResult, updateLine} from '../updates.js';
import {btnHtml, card, descAttr, dropHtml, ic, isDone, listOpen, lockHtml, markHtml, row, segHtml, setListOpen, sliderHtml, switchHtml} from './settingsKit.js';
import {isLocked, lockOf, valueOf} from './settings.js';

/* ---------- Settings: Appearance, Shortcuts and System ----------
   Built from settingsKit.js (docs/settings-rules.md). Integrations has a file of its own. */

/* The `info` mark of a setting: how it works, then why it can't change now. */
export const infoOf = (k, text = '') => {
 const words = [text, lockOf(k)?.note].filter(Boolean).join(' ');
 return words ? [{kind: 'info', text: words}] : [];
};
const switchRow = (k, lead, name, info) => {
 const marks = infoOf(k, info);
 return row({k, lead, name, marks, control: switchHtml(k, {on: valueOf(k), desc: marks.length, locked: isLocked(k)})});
};

/* ---------- Appearance ---------- */
const BANANA_YELLOW = '#FFD23F';
/* A round dot in one color. The page allows no style attributes, so the color is the circle's own. */
const dot = (color, size) => '<svg width="' + size + '" height="' + size + '" viewBox="0 0 16 16" aria-hidden="true"><circle cx="8" cy="8" r="8" fill="' + esc(color) + '"/></svg>';
function colorThemeRow() {
 const choices = themeOptions().map(([v, label]) => {
  const icon = v === BLACKOUT.id
   ? '<svg width="14" height="14" viewBox="0 0 16 16" aria-hidden="true"><circle cx="8" cy="8" r="7.5" fill="#000" stroke="#909090"/></svg>'
   : dot(themeSwatch(v) || BANANA_YELLOW, 14);
  return {v, label, icon, html: icon + '<span class="kddt">' + esc(label) + '</span>'};
 });
 const folder = canOpenThemesFolder() ? btnHtml('openThemesFolder', 'Open your themes folder', 'folder-open', {kind: 'bare'}) : '';
 return row({k: 'themePack', lead: 'palette', name: 'Color theme', lineHtml: themeLines().map(esc).join('<br>'), status: true, control: folder + galleryButton() + dropHtml('themePack', choices, {value: valueOf('themePack'), cls: 'w150'})});
}
function zoomRow() {
 const z = cleanZoom(valueOf('zoom'));
 const slider = sliderHtml('zoom', {min: ZOOM.min, max: ZOOM.max, step: ZOOM.step, value: z, id: 'zoomRange', cls: 'w160'});
 return row({k: 'zoom', lead: 'zoom-in', name: 'Zoom', control: btnHtml('zoomOut', 'Zoom out', 'minus', {disabled: z <= ZOOM.min}) + slider + btnHtml('zoomIn', 'Zoom in', 'plus', {disabled: z >= ZOOM.max}) + '<output class="kval kzoom" id="zoomOut" for="zoomRange">' + z + '%</output>'});
}
export function appearanceHtml() {
 const theme = infoOf('theme');
 return card('Look', [
  row({k: 'theme', lead: 'contrast', name: 'Theme', marks: theme, control: segHtml('theme', [{v: 'dark', name: 'Dark', icon: 'moon'}, {v: 'light', name: 'Light', icon: 'sun'}, {v: 'system', name: 'Match system', icon: 'monitor'}], {value: valueOf('theme'), locked: isLocked('theme'), desc: theme.length})}),
  colorThemeRow() + galleryHtml(),
  row({k: 'accent', lead: 'droplet', name: 'Accent color', control: segHtml('accent', [{v: 'banana', name: activeTheme() ? 'From the theme' : 'Banana yellow', html: dot(themeColor('--accent') || BANANA_YELLOW, 16)}, {v: 'art', name: 'From album art', icon: 'album'}], {value: valueOf('accent')})}),
  zoomRow()
 ]) + card('Layout and motion', [
  switchRow('showNowPlaying', 'panel-right', 'Show Now playing panel'),
  switchRow('reduceMotion', 'sparkles', 'Reduce animations')
 ]);
}

/* ---------- Shortcuts ---------- */
const LIST_ICONS = {Playback: 'circle-play', 'Search and lists': 'search', 'Songs and selection': 'list-checks', Interface: 'app-window'};
const ARROWS = {'↑': ['arrow-up', 'Up arrow'], '↓': ['arrow-down', 'Down arrow'], '←': ['arrow-left', 'Left arrow'], '→': ['arrow-right', 'Right arrow']};
const keyId = title => 'keys-' + title.toLowerCase().replace(/ /g, '-');
setListOpen(keyId('Playback'), true);
/* The keys of one shortcut: arrows as icons, everything else in words, and a small "or" between two ways. */
function keycaps(ways) {
 const spoken = ways.map(w => w.spoken.map(k => ARROWS[k]?.[1] || k).join(' plus ')).join(' or ');
 const caps = ways.map(w => w.display.map(k => '<kbd class="kkey">' + (ARROWS[k] ? ic(ARROWS[k][0], 13) : esc(k)) + '</kbd>').join(''));
 return '<span class="kkeys" role="img" aria-label="' + esc(spoken) + '">' + caps.join('<span class="kor">or</span>') + '</span>';
}
function keyList(g) {
 const id = keyId(g.title), open = listOpen(id);
 const head = '<button type="button" class="kopen" data-kit="list" data-list="' + id + '" aria-expanded="' + open + '" aria-labelledby="lbl-' + id + '"><span class="klead">' + ic(LIST_ICONS[g.title]) + '</span><span id="lbl-' + id + '">' + esc(g.title) + '</span><span class="ksp"></span><span class="kval">' + g.items.length + '</span><span class="kopenarrow">' + ic('down', 18) + '</span></button>';
 if (!open) return head;
 return head + '<div class="kkeylist" role="list">' + g.items.map(it => '<div class="kkeyrow" role="listitem" data-shortcut="' + it.id + '"><span class="kkeyname">' + esc(it.label) + '</span>' + (it.desc ? markHtml({kind: 'info', text: it.desc}) : '') + '<span class="ksp"></span>' + keycaps(it.keys) + '</div>').join('') + '</div>';
}
export function shortcutsHtml() {
 return card('Media keys', [switchRow('mediaKeys', 'circle-play', 'Use keyboard media keys')]) +
  card('Keyboard shortcuts', shortcutGroups(isMacPlatform()).map(keyList));
}

/* ---------- System ---------- */
// The host opens exactly these two pages of the repository (external_link in config.rs).
const docLink = (file, name, icon) => '<a class="kib" href="https://github.com/banana-music/banana/blob/main/' + file + '" target="_blank" rel="noopener noreferrer" aria-label="' + name + '" data-tip>' + ic(icon) + '</a>';
function appVersionLabel() {
 const version = document.documentElement.getAttribute?.('data-app-version');
 return version ? 'Banana ' + version : 'Browser preview';
}
/* The version, what the last check found, and at most two buttons: Update (or the release page, when Banana can't install
   the update itself or it failed), then Check now. */
function versionRow() {
 const asks = hasOp('checkForUpdate') && typeof H.settings?.autoUpdate === 'boolean' && !H.settings.locked?.includes('autoUpdate');
 const st = UPDATE.state, busy = st === 'downloading' || st === 'installing';
 const current = asks && st === 'current';
 let update = '';
 if (asks && busy) update = btnHtml('installUpdate', st === 'installing' ? 'Installing' : 'Downloading ' + UPDATE.percent + '%', 'download', {state: 'working', keep: true});
 else if (asks && st === 'available' && hasOp('installUpdate')) update = btnHtml('installUpdate', 'Update', 'download', {dot: true});
 else if (asks && (st === 'available' || st === 'updateFailed')) update = btnHtml('openReleasePage', 'Open release page', 'external', {dot: true});
 const done = isDone('checkForUpdate');
 const check = !asks ? '' : st === 'checking' ? btnHtml('checkForUpdate', 'Checking', 'refresh-cw', {state: 'working', keep: true})
  : btnHtml('checkForUpdate', done ? checkResult() : 'Check now', 'refresh-cw', {state: done ? 'done' : ''});
 // The percent moves on the second line without being read out at each step.
 const line = asks && !current && st !== 'checking' ? updateLine() : '';
 return row({k: 'version', leadHtml: '<span class="klead kbanana">' + MARK + '</span>', name: appVersionLabel(), marks: current ? [{kind: 'ok', text: updateLine()}] : [], line, status: st !== 'downloading', control: update + check});
}
function cacheRow() {
 const real = !!H.settings && hasOp('clearArtCache'), scanning = H.settings?.scan?.state === 'scanning';
 const state = real ? cacheState(scanning) : '';
 const info = real ? 'Local artwork; rescanned when needed.' : 'Artwork and waveforms. Nothing is cached yet.';
 return row({k: 'cache', lead: 'hard-drive', name: 'Cache', marks: [{kind: 'info', text: info}], control: btnHtml('clearArtCache', state === 'done' ? 'Done' : 'Clear cache', 'brush-cleaning', {state, keep: true, disabled: !real || scanning && state !== 'working', attrs: descAttr('cache', [info])})});
}
/* Closing the window of a Mac app never ends it: a lock, and the reason in its mark. */
const keepPlayingRow = () => isMacPlatform() ? row({k: 'keepInTray', lead: 'music', name: 'Keep playing when closed', marks: infoOf('keepInTray'), control: lockHtml()})
 : switchRow('keepInTray', 'music', 'Keep playing in the tray when closed');
export function systemHtml() {
 return card('Window', [
  switchRow('openAtStartup', 'power', isMacPlatform() ? 'Open Banana when you log in' : 'Open Banana when Windows starts'),
  keepPlayingRow()
 ]) + card('About', [
  switchRow('autoUpdate', 'download', 'Check for updates automatically', 'Asks GitHub about once a day.'),
  versionRow(),
  cacheRow(),
  row({k: 'legal', lead: 'scale', name: 'Terms and privacy', control: docLink('TERMS.md', 'Terms of Service', 'file-text') + docLink('PRIVACY.md', 'Privacy Policy', 'shield')})
 ]);
}
