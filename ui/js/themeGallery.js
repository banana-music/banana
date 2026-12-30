import {hasOp, send} from './host.js';
import {GALLERY} from './installedThemes.js';
import {isMacPlatform} from './shortcuts.js';
import {store} from './state.js';
import {$} from './ui/dom.js';
import {cleanGallery, galleryGroup} from './logic/themeGallery.js';
import {refreshSettings, setSetting} from './views/settings.js';
import {btnHtml} from './views/settingsKit.js';

/* ---------- The theme gallery, under Settings > Appearance ----------
   The host downloads the list and writes the files. The page asks, and draws what comes back. Nothing is asked for before
   the listener opens it. */
let gallery = null;
/* The install or remove that was asked and not answered yet. */
let busy = null;

const redraw = () => { if ($('#settings').open) refreshSettings(); };
let shown = false;
const offered = on => on && hasOp('requestThemeGallery');
/* The button in the Color theme row, and the themes that open right under that row. */
export const galleryButton = (on = GALLERY) => offered(on) ? btnHtml('themeGallery', 'Browse more color themes', 'store', {kind: 'bare', state: shown && gallery?.status === 'loading' ? 'working' : '', keep: true, attrs: ' aria-expanded="' + shown + '"'}) : '';
export const galleryHtml = (on = GALLERY) => offered(on) && shown && gallery ? galleryGroup(gallery, busy, isMacPlatform() ? 'macOS' : 'Windows') : '';

/* Opens the list, and asks for it again each time; closes it when it's open. */
export function toggleGallery() {
 if (gallery?.status === 'loading') return false;
 if (!shown) return openGallery();
 shown = false;
 redraw();
 return true;
}

export function openGallery() {
 if (gallery?.status === 'loading' || !hasOp('requestThemeGallery')) return false;
 shown = true;
 gallery = {status: 'loading', themes: gallery?.themes || [], answered: null};
 send('requestThemeGallery');
 redraw();
 return true;
}

function ask(op, id) {
 if (busy || !hasOp(op) || !gallery?.themes.some(t => t.id === id)) return false;
 busy = {op, id};
 send(op, {id});
 redraw();
 return true;
}
export const installTheme = id => ask('installTheme', id);
export const removeTheme = id => ask('removeTheme', id);

export function onThemeGallery(p) {
 const next = cleanGallery(p);
 if (!next) return;
 // A list that only finished loading leaves an install that is still on its way alone.
 if (busy && next.answered?.id === busy.id) {
  // A removed theme that was in use leaves Banana's own colors chosen, not a theme that is gone.
  if (busy.op === 'removeTheme' && !next.answered.problem && store.settings.themePack === busy.id) setSetting('themePack', '');
  busy = null;
 }
 gallery = next;
 redraw();
}
