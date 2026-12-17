import {ensureAppleSearch} from '../apple.js';
import {ensureAppleArtist} from '../appleArtist.js';
import {markPlaying} from '../player/nowplaying.js';
import {backStack, fwdStack, route} from '../router.js';
import {sampleImage} from '../ui/art.js';
import {$, $$} from '../ui/dom.js';
import {focusKey, restoreFocus} from '../ui/focus.js';
import {viewAlbum} from './album.js';
import {tintAppleArtist, viewAppleArtist} from './appleArtist.js';
import {viewArtist} from './artist.js';
import {viewHome} from './home.js';
import {viewLibrary, viewLiked} from './library.js';
import {viewPlaylist} from './playlist.js';
import {viewSearch} from './search.js';
import {circleCols, ctxs, measureCols, shelfCols} from './shared.js';
import {renderNav, renderPlaylists} from './sidebar.js';

export function renderView(opts = {}) {
 ctxs.clear(); measureCols();
 const v = $('#view');
 let html;
 switch (route.name) {
  case 'library': html = viewLibrary(); break;
  case 'liked': html = viewLiked(); break;
  case 'album': html = viewAlbum(route.id); break;
  case 'playlist': html = viewPlaylist(route.id); break;
  case 'artist': html = viewArtist(route.id); break;
  case 'appleArtist': ensureAppleArtist(route.id, !opts.keepFocus); html = viewAppleArtist(route.id); break;
  case 'search': ensureAppleSearch(route.q, !opts.keepFocus); html = viewSearch(route.q || ''); break;
  default: html = viewHome();
 }
 // A redraw for any reason other than going to a page keeps the focused control: a late cover must not drop the keyboard.
 const focused = opts.keepFocus ? focusKey(v, document.activeElement) : null;
 v.innerHTML = html;
 $$('[data-cols]', v).forEach(el => el.style.setProperty('--cols', el.dataset.cols));
 if (!opts.keepFocus) { v.style.animation = 'none'; void v.offsetWidth; v.style.animation = ''; }
 // A picture is read when it has loaded, which is after the page was drawn: the Apple artist page takes its glow from it then.
 const sampled = img => { sampleImage(img); if (route.name === 'appleArtist') tintAppleArtist(route.id); };
 $$('img[data-tint-src]', v).forEach(img => { if (img.complete) sampled(img); else img.addEventListener('load', () => { sampled(img); }, {once: true}); });
 $('#back').disabled = !backStack.length; $('#fwd').disabled = !fwdStack.length;
 if (focused) restoreFocus(v, focused);
 renderNav(); renderPlaylists(); markPlaying();
}

export let resizeRaf = 0, lastCols = '';
export function measureShelves() { cancelAnimationFrame(resizeRaf); resizeRaf = requestAnimationFrame(() => { measureCols(); const k = shelfCols + ':' + circleCols; if (k !== lastCols) { const first = !lastCols; lastCols = k; if (!first) renderView({keepFocus: true}); } const card = $('.card .art'); if (card) document.documentElement.style.setProperty('--cardw', card.offsetWidth + 'px'); }); }
