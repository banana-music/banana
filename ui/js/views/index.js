import {ensureAppleSearch} from '../apple.js';
import {clearReg, ensureHome, restoreShelves, saveShelves, viewOn} from '../appleBrowse.js';
import {ensureAppleArtist} from '../appleArtist.js';
import {homeEditHolds, homeEditing, leaveHomeEdit} from '../homeEdit.js';
import {syncArtistMotion} from '../appleArtistMotion.js';
import {markPlaying} from '../player/nowplaying.js';
import {afterRender as selectionAfterRender} from '../selection.js';
import {backStack, fwdStack, route} from '../router.js';
import {coverTint, paleCovers, sampleImage, screenScale, smallCoverFits} from '../ui/art.js';
import {rowInFocus, settleRows} from '../listRows.js';
import {onArtError, scheduleDemand, syncDemand} from '../ui/artRegistry.js';
import {Lib} from '../state.js';
import {$, $$} from '../ui/dom.js';
import {focusKey, restoreFocus, textSelection} from '../ui/focus.js';
import {holdHeight} from '../ui/holdHeight.js';
import {afterPlaylistGenreRender, beginPlaylistGenreRender} from '../ui/playlistGenre.js';
import {viewAlbum} from './album.js';
import {tintAppleArtist, viewAppleArtist} from './appleArtist.js';
import {tintAppleList, viewAppleList} from './appleBrowse.js';
import {viewArtist} from './artist.js';
import {fadeHeader, shownHeader} from './artistHeader.js';
import {afterGenreRender, viewGenreGrid} from './genreTiles.js';
import {viewHome} from './home.js';
import {appendLibrarySongs, viewLibrary, viewLiked} from './library.js';
import {viewPlaylist} from './playlist.js';
import {tintScArtist, viewScArtist} from './scArtist.js';
import {tintScCollection, viewScCollection} from './scCollection.js';
import {viewScShelf} from './scHome.js';
import {tintSpotify, viewSpotifyAlbum, viewSpotifyArtist, viewSpotifyPlaylist} from './spotify.js';
import {dropHold, holdResults, holding, pageRefs} from './resultHold.js';
import {allowsApple, applySearchTopGlow, evictLeftSongs, searchCols, syncPillRow, syncSuggest, viewSearch} from './search.js';
import {cardPx, circleCols, ctxs, measureCols, setTint, shelfCols} from './shared.js';
import {cancelWithin} from './sidebarMotion.js';
import {renderNav, renderPlaylists} from './sidebar.js';

/* The control that has focus inside the view, by its data-fk key: a redraw (an answer arriving, a resize, a refresh) draws
   the same control again and focus goes back to it. A control without a data-fk key falls back to focus.js, which finds it by
   what it says it is. */
function fkOf(v) {
 const a = document.activeElement;
 if (!a || typeof v.contains !== 'function' || !v.contains(a) || !a.dataset) return null;
 return a.dataset.fk || null;
}
let composing = null, deferredView = null;

/* A playlist name being typed lives only in its heading until the field is left. A redraw of the same page keeps what was
   typed and where the cursor is. Taking the old heading away blurs it, which must not count as leaving the field. */
let keepingName = false;
export const keepingPlaylistName = () => keepingName;
function typedName(v) {
 const t = document.activeElement;
 if (!t || t.id !== 'plTitle' || !v.contains?.(t)) return null;
 const sel = getSelection();
 const offset = (node, at) => { if (!node || !t.contains(node)) return null; const r = document.createRange(); r.setStart(t, 0); r.setEnd(node, at); return r.toString().length; };
 return {id: t.dataset.id, text: t.textContent, anchor: offset(sel.anchorNode, sel.anchorOffset), focus: offset(sel.focusNode, sel.focusOffset)};
}
function restoreName(name) {
 const t = $('#plTitle');
 if (!t || t.dataset.id !== name.id) return;
 t.focus({preventScroll: true});
 t.textContent = name.text;
 const node = t.firstChild || t, at = n => Math.min(n ?? name.text.length, node.textContent.length);
 getSelection().setBaseAndExtent(node, at(name.anchor), node, at(name.focus));
}

export function beginViewComposition(el) {
 if ($('#view').contains?.(el) && textSelection(el)) composing = el;
}

export function endViewComposition(el) {
 if (composing !== el) return;
 composing = null;
 const request = deferredView;
 if (!request) return;
 // Give the composition's final input event a chance to update state first.
 setTimeout(() => { if (deferredView === request) renderView(request); }, 0);
}

export function renderView(opts = {}) {
 const v = $('#view'), active = document.activeElement;
 if (opts.keepFocus && composing && active === composing && v.contains?.(composing)) {
  deferredView = opts;
  return;
 }
 if (homeEditing() && route.name !== 'home') leaveHomeEdit();
 if (opts.keepFocus && homeEditHolds()) return;
 if (composing !== active || !opts.keepFocus) composing = null;
 deferredView = null;
 const before = route.name === 'search' && !opts.now ? pageRefs() : null;
 if (!before) dropHold();
 ctxs.clear(); clearReg(); measureCols();
 beginPlaylistGenreRender();
 let html;
 // Until the host's library is here, the pages made from it say so instead of looking empty.
 const loading = Lib.data?.loading && ['home', 'library', 'liked'].includes(route.name);
 switch (loading ? 'loading' : route.name) {
  case 'loading': html = '<p class="libloading" role="status">' + (Lib.data.failed ? 'Banana could not load your library. Restart Banana to try again.' : 'Loading your library…') + '</p>'; break;
  case 'appleList': html = viewAppleList(route); break;
  case 'appleGenres': html = viewGenreGrid(); break;
  case 'library': html = viewLibrary(route); break;
  case 'liked': html = viewLiked(route); break;
  case 'album': html = viewAlbum(route.id); break;
  case 'playlist': html = viewPlaylist(route.id); break;
  case 'artist': html = viewArtist(route.id); break;
  case 'appleArtist': ensureAppleArtist(route.id, !opts.keepFocus); html = viewAppleArtist(route.id); break;
  case 'scArtist': html = viewScArtist(route.id); break;
  case 'scCollection': html = viewScCollection(route.id); break;
  case 'scShelf': html = viewScShelf(route.id); break;
  case 'spotifyArtist': html = viewSpotifyArtist(route.id); break;
  case 'spotifyAlbum': html = viewSpotifyAlbum(route.id); break;
  case 'spotifyPlaylist': html = viewSpotifyPlaylist(route.id); break;
  case 'search': if (allowsApple() && !opts.typing && !viewOn('search')) ensureAppleSearch(route.q, !opts.keepFocus);
   if (!opts.keepFocus) {
    $('#q').value = route.q || '';
    $('#qClear').hidden = !route.q;
    $('#qk').hidden = !!route.q;
   }
   html = viewSearch(route.q || ''); break;
  default: ensureHome(); html = viewHome();
 }
 // New search results wait for their covers out of sight (resultHold.js). `now` is for what the listener picks in the results.
 const ready = before ? holdResults(html, before, nodes => paint(v, {keepFocus: true}, nodes), quiet => paint(v, opts, quiet)) : null;
 if (ready !== true) paint(v, opts, ready || html);
}

/* Puts the page, as HTML or as nodes laid out before, on screen. */
function paint(v, opts, page) {
 const active = document.activeElement;
 // A drag holding rows of the page that is about to be redrawn would act on rows that are gone.
 cancelWithin(v);
 const fk = fkOf(v);
 const text = opts.keepFocus && !opts.resetText && v.contains?.(active) ? textSelection(active) : null;
 // A redraw for any reason other than going to a page keeps the focused control: a late cover must not drop the keyboard.
 const focused = opts.keepFocus ? focusKey(v, document.activeElement) : null;
 saveShelves(v);
 const name = opts.keepFocus ? typedName(v) : null;
 keepingName = !!name;
 const header = opts.keepFocus ? shownHeader(v) : null, row = opts.keepFocus ? rowInFocus() : null;
 // A page that is drawn again where it stands stays there.
 const release = opts.keepFocus ? holdHeight(v) : null;
 if (typeof page === 'string') v.innerHTML = page; else v.replaceChildren(...page);
 settleRows(!!opts.keepFocus, row);
 keepingName = false;
 if (name) restoreName(name);
 evictLeftSongs();
 if (route.name === 'search') { applySearchTopGlow(v); syncPillRow(); }
 syncSuggest();
 const kept = fk && restoreFocus(v, '[data-fk="' + CSS.escape(fk) + '"]', text);
 $$('[data-cols]', v).forEach(el => el.style.setProperty('--cols', el.dataset.cols));
 afterGenreRender(v);
 afterPlaylistGenreRender(v);
 restoreShelves(v);
 release?.();
 syncArtistMotion(v);
 fadeHeader(v, header);
 if (!opts.keepFocus) { v.style.animation = 'none'; void v.offsetWidth; v.style.animation = ''; }
 $$('img[data-tint-src]', v).forEach(watchCover);
 $('#back').disabled = !backStack.length; $('#fwd').disabled = !fwdStack.length;
 if (focused && !kept) restoreFocus(v, focused, text);
 renderNav(); renderPlaylists(); markPlaying();
 scheduleDemand();
 selectionAfterRender(route);
}

/* More of the Apple Music library has arrived: only its new rows are drawn when the page allows it. */
export function drawMoreSongs(entry, from) {
 if (entry.view !== 'librarySongs' || composing || !appendLibrarySongs(entry, from)) return false;
 $$('.atable tbody tr', $('#view')).slice(from).forEach(row => $$('img[data-tint-src]', row).forEach(watchCover));
 markPlaying();
 scheduleDemand();
 selectionAfterRender(route);
 return true;
}

/* What a picture changes on the page when it has loaded, which is after the page was drawn: a Top pick has its words shaded for
   it, and a page takes its glow or its tint from the picture in its head. Only those are sampled. One that failed before
   anything listened is reported like any other (ui/artRegistry.js). */
function coverLoaded(img) {
 const cover = img.closest?.('.pickart > .art');
 if (cover) { sampleImage(img); cover.closest('.card').classList.toggle('pale', paleCovers.has(img.getAttribute('src'))); }
 if (route.name === 'appleArtist') tintAppleArtist(route.id);
 else if (route.name === 'appleList') tintAppleList(route);
 else if (route.name === 'scArtist') tintScArtist(route.id);
 else if (route.name === 'scCollection') tintScCollection(route.id);
 else if (route.name === 'spotifyArtist' || route.name === 'spotifyAlbum' || route.name === 'spotifyPlaylist') tintSpotify(route);
 else if (route.name === 'search') applySearchTopGlow($('#view'));
 else if (img.closest?.('.colhead > .cover, .arthead > .avatar')) setTint(coverTint({art: img.getAttribute('src')}), route.name === 'artist' ? 'glow' : '');
}
export function watchCover(img) {
 if (!img) return;
 if (img.complete) { if (img.naturalWidth === 0) onArtError({target: img}); else coverLoaded(img); return; }
 img.addEventListener('load', () => { coverLoaded(img); }, {once: true});
}

/* Pictures that fail together are redrawn once. Results nobody sees yet are drawn again without that pause. */
let artFailTimer = 0;
export function artFailed() {
 if (artFailTimer || namedTimer) return;
 artFailTimer = setTimeout(() => { artFailTimer = 0; renderView({keepFocus: true}); }, holding() ? 0 : 150);
}

/* The host names the covers of a page right after the page itself. The page is drawn again with their names within about a
   frame, so the names that come in several messages share one drawing, and the covers in view are asked for at once: until
   then none of them downloads. */
export const NAMED_MS = 16;
let namedTimer = 0;
export function artNamed() {
 if (namedTimer) return;
 clearTimeout(artFailTimer); artFailTimer = 0;
 namedTimer = setTimeout(() => { namedTimer = 0; renderView({keepFocus: true}); syncDemand(); }, holding() ? 0 : NAMED_MS);
}

export let resizeRaf = 0, lastCols = '';
/* The page is drawn again when its shelves get other columns, and when its cards grow past what their small covers can fill. */
export function measureShelves() { cancelAnimationFrame(resizeRaf); resizeRaf = requestAnimationFrame(() => { measureCols(); const k = [shelfCols, circleCols, searchCols(), smallCoverFits(cardPx), screenScale()].join(':'); if (k !== lastCols) { const first = !lastCols; lastCols = k; if (!first) renderView({keepFocus: true}); } const card = $('.card:not(.pick) .art'); if (card) document.documentElement.style.setProperty('--cardw', card.offsetWidth + 'px'); }); }
/* A window that moves to a screen with another scale keeps its size on the page, so nothing else tells. */
export function watchScale() { matchMedia('(resolution: ' + (globalThis.devicePixelRatio || 1) + 'dppx)').addEventListener('change', () => { watchScale(); measureShelves(); }, {once: true}); }
