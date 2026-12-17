import {plural} from '../logic/util.js';
import {route} from '../router.js';
import {syncSling} from '../slingshot.js';
import {Lib, store} from '../state.js';
import {artHtml} from '../ui/art.js';
import {$, esc} from '../ui/dom.js';
import {icon} from '../ui/icons.js';

export function renderDemoNote() { const d = $('#demo'); d.hidden = !(Lib.data && Lib.data.demo === true); d.innerHTML = d.hidden ? '' : icon('info') + '<span>Silent demo, fictional songs</span>'; }
/* ---------- Rendering: sidebar ---------- */
export function renderNav() {
 const items = [['home', 'Home', 'home'], ['library', 'Library', 'library'], ['liked', 'Liked songs', 'heart']];
 $('#nav').innerHTML = items.map(([r, label, ic]) => '<button class="navitem" data-act="go" data-route="' + r + '"' + (route.name === r ? ' aria-current="page"' : '') + '>' + (ic === 'heart' ? icon(ic).replace('<svg', '<svg class="ic-sm"') : icon(ic)) + '<span>' + label + '</span></button>').join('');
 syncSling();
}
export const PLS = {filter: '', open: false};
export function sortedPlaylists() {
 const list = [...Lib.playlists.values()];
 if (store.plSort === 'name') list.sort((a, b) => a.title.localeCompare(b.title));
 else if (store.plSort === 'songs') list.sort((a, b) => b.songIds.length - a.songIds.length);
 else list.sort((a, b) => (store.plPlayed[b.id] || 0) - (store.plPlayed[a.id] || 0));
 return list;
}
export function renderPlaylists() {
 const f = PLS.filter.trim().toLowerCase();
 const list = sortedPlaylists().filter(p => !f || p.title.toLowerCase().includes(f));
 $('#pllist').innerHTML = list.length ? list.map(p => '<button class="plrow" role="listitem" data-act="go" data-route="playlist" data-id="' + esc(p.id) + '"' + (route.name === 'playlist' && route.id === p.id ? ' aria-current="page"' : '') + '>' + artHtml({cover: p.cover, art: p.art}) + '<span class="ellipsis"><span class="t ellipsis db">' + esc(p.title) + '</span><span class="s db">' + plural(p.songIds.length, 'song', 'songs') + '</span></span></button>').join('') : '<div class="plempty">' + (f ? 'No playlists match.' : 'No playlists yet.') + '</div>';
 const sb = $('#plSortBtn'); sb.classList.toggle('on', store.plSort !== 'recent');
 syncSling();
}
export function renderPlSearch() {
 const btn = $('#plSearchBtn'); btn.setAttribute('aria-pressed', PLS.open);
 $('#plSearchRow').innerHTML = PLS.open ? '<div class="plsearch">' + icon('search') + '<input id="plq" type="text" placeholder="Find a playlist" aria-label="Find a playlist" autocomplete="off" spellcheck="false" value="' + esc(PLS.filter) + '"><button class="iconbtn" data-act="plSearchClose" aria-label="Close playlist search">' + icon('x', 2) + '</button></div>' : '';
 syncSling();
}
