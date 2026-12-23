import {arrangeList, sortStateOf} from '../logic/listTools.js';
import {store} from '../state.js';
import {esc} from '../ui/dom.js';
import {icon} from '../ui/icons.js';

/* Read-only helpers shared by the local track table and the Apple track table. Sorting and filtering changes live in
   listActions.js; both tables render the same header controls and filter toolbar. */

export const listSortFor = (key) => sortStateOf(store.listSort, key);
export const arrangeListFor = (key, items, opts = {}) => arrangeList(key, items, store.listSort, opts);

const ariaSort = (sort, fields) => fields.includes(sort.key) ? (sort.dir === 'desc' ? 'descending' : 'ascending') : 'none';

function sortButton(key, field, label, sort) {
  const on = sort.key === field;
  const arrow = on ? '<span class="sortind" aria-hidden="true">' + (sort.dir === 'desc' ? '▼' : '▲') + '</span>' : '';
  return '<button class="listsortbtn' + (on ? ' on' : '') + '" data-act="listSort" data-list="' + esc(key) + '" data-sort="' + field + '" data-fk="listSort:' + esc(key) + ':' + field + '">' + label + arrow + '</button>';
}

/* Columns: number, a shared Title/Artist header with a sort control for each, Album when the table has one, Time and
   the trailing likes or More column. aria-sort is set on every sortable header. */
export function listHeadHtml(key, sort, showAlbum, lastLabel = '') {
  return '<thead><tr><th class="n" scope="col">#</th>' +
    '<th scope="col" aria-sort="' + ariaSort(sort, ['title', 'artist']) + '"><span class="listheadpair">' +
    sortButton(key, 'title', 'Title', sort) + '<span class="listheadsep" aria-hidden="true">/</span>' + sortButton(key, 'artist', 'Artist', sort) +
    '</span></th>' +
    (showAlbum ? '<th class="al" scope="col" aria-sort="' + ariaSort(sort, ['album']) + '">' + sortButton(key, 'album', 'Album', sort) + '</th>' : '') +
    '<th class="tm" scope="col" aria-sort="' + ariaSort(sort, ['time']) + '">' + sortButton(key, 'time', 'Time', sort) + '</th>' +
    '<th class="lk" scope="col">' + (lastLabel ? '<span class="sr">' + esc(lastLabel) + '</span>' : '') + '</th></tr></thead>';
}

/* `partial`: more songs exist than are loaded, and the filter and the sort only know the loaded ones. */
export const listCountText = (info, partial) => info.filtered
    ? 'Showing ' + info.shown + ' of ' + info.total + (partial ? ' loaded' : '') + (info.total === 1 ? ' song' : ' songs')
    : info.total + (info.total === 1 ? ' song' : ' songs') + (partial ? ' loaded' : '');
/* `counted`: the page already shows how many songs there are, so the count here is only for screen readers until a
   filter is on. */
export function listToolbarHtml(key, label, info, partial = false, counted = false) {
  const named = label || 'songs';
  const query = info.query || '';
  return '<div class="listtools" data-list="' + esc(key) + '" role="group" aria-label="' + esc(named) + ' list tools">' +
    '<div class="listfield">' + icon('search') +
    '<input class="listq" type="search" data-list-filter="' + esc(key) + '" data-fk="listFilter:' + esc(key) + '" value="' + esc(query) + '" placeholder="Filter songs" autocomplete="off" spellcheck="false" aria-label="Filter ' + esc(named) + '">' +
    (query ? '<button class="listclear" data-act="listClearFilter" data-list="' + esc(key) + '" data-fk="listClear:' + esc(key) + '" aria-label="Clear filter for ' + esc(named) + '">' + icon('x', 2) + '</button>' : '') +
    '</div>' +
    '<span class="listcount' + (counted && !info.filtered ? ' sr' : '') + '" role="status" aria-live="polite">' + esc(listCountText(info, partial)) + '</span>' +
    (info.sort && info.sort.key ? '<button class="linkbtn listreset" data-act="listSortReset" data-list="' + esc(key) + '" data-fk="listReset:' + esc(key) + '">Original order</button>' : '') +
    '</div>';
}

export function listEmptyHtml(key, query) {
  const q = String(query || '').trim();
  return '<div class="listempty" role="status"><p class="listempty-t">' + (q ? 'No songs match "' + esc(q) + '".' : 'No songs to show.') + '</p>' +
    (q ? '<button class="btn ghost" data-act="listClearFilter" data-list="' + esc(key) + '" data-fk="listEmptyClear:' + esc(key) + '">Clear filter</button>' : '') +
    '</div>';
}
