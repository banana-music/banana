import {parseColor, rgba} from '../logic/color.js';
import {serviceName} from '../logic/playlists.js';
import {normalizeListValue} from '../logic/listTools.js';
import {LONG, holdRows} from '../logic/rowWindow.js';
import {MAC_APPLE_SONG_NOTE} from '../logic/settingsModel.js';
import {fmt, fmtTotal, plural} from '../logic/util.js';
import {appleNotHere} from '../providers.js';
import {S, addonSong, albumTitle, artistName, isCurrentSong, isLocal, likeSlot, song, store, totalMs} from '../state.js';
import {artHtml, avatarSrc, fileCover, songCover} from '../ui/art.js';
import {$, esc} from '../ui/dom.js';
import {heartInner} from '../ui/heart.js';
import {MARK_SMALL, icon, serviceIcon} from '../ui/icons.js';
import {albumLinkHtml, artistLinkHtml} from '../ui/links.js';
import {isFavoriteOnly, isHearted, likesGoToApple, unlikesGoToApple} from '../appleFavorites.js';
import {arrangeListFor, listEmptyHtml, listHeadHtml, listToolbarHtml} from './listControls.js';

/* ---------- Rendering: shared pieces ---------- */
/* The one like rule for every surface: Banana can like local songs, Apple catalog songs and SoundCloud songs (saved on this
   PC), never a SoundCloud playlist, an Apple upload without a catalog id or a song only an add-on can play. */
export const likeableSong = s => !!s && (!!likeSlot(s) || (!s.sc && !s.apple && !s.providerSearch && !addonSong(s)));
/* What the heart of a streamed song does, for screen readers. A like stays on this PC, and a like or
   unlike of an Apple song also goes to Apple Music while it is connected. */
export const streamedLikeLabel = (s, on) => (on ? 'Unlike ' : 'Like ') + (s.title || '') + ((on ? unlikesGoToApple : likesGoToApple)(s) ? ' in Banana and on Apple Music' : ' in Banana');
/* Why a song in a list cannot play: a local file the scanner lists but the engine cannot play, or Apple Music on a Mac. */
export const unplayableNote = s => s && s.unplayable === 'opusSurround' ? 'Surround Opus files can\'t play yet' : appleNotHere(s) ? MAC_APPLE_SONG_NOTE : '';
/* Whether a list has a song for Play all and Shuffle: one with only Apple Music songs has none on a Mac. */
export const playsHere = ids => ids.some(id => !appleNotHere(song(id)));
export const heartLabel = (s, on) => isFavoriteOnly(s.id) ? 'Remove ' + (s.title || '') + ' from your Apple Music favorites' : streamedLikeLabel(s, on);
export function heartBtn(id, extra = '') {
 const s = song(id);
 if (!likeableSong(s)) return '';
 const on = isHearted(id);
 const slot = likeSlot(s);
 const key = slot ? ' data-like-key="' + esc(slot.name) + '"' : '';
 const label = slot ? esc(heartLabel(s, on)) : (on ? 'Remove ' : 'Like ') + esc(s ? s.title : '') + (on ? ' from liked songs' : '');
 return '<button class="heart ' + extra + '" data-act="like" data-id="' + esc(id) + '"' + key + ' aria-pressed="' + on + '" aria-label="' + label + '">' + heartInner() + '</button>';
}
export function overflowBtn(label, extra = '', attrs = '') {
 return '<button class="iconbtn' + (extra ? ' ' + extra : '') + '" data-act="rowMore"' + attrs + ' aria-haspopup="menu" aria-expanded="false" aria-label="More options for ' + esc(label) + '">' + icon('more') + '</button>';
}
export function trackTable(ids, ctx, opts = {}) {
 const covers = opts.covers !== false, showAlbum = opts.album !== false;
 const edit = opts.playlistEdit && typeof opts.playlistEdit.id === 'string' ? opts.playlistEdit : null;
 const key = opts.listKey || ctx.key;
 const fieldsOf = id => { const s = song(id); return {title: s ? s.title : '', artist: artistName(s), album: albumTitle(s), time: s && s.durationMs ? s.durationMs : 0}; };
 const textOf = id => { const s = song(id); return [s ? s.title : '', artistName(s), albumTitle(s)].join(' '); };
 // A saved list can hold ids the library no longer has. They get no row, number or place in the count; `ids` keeps them for the slots below.
 const info = arrangeListFor(key, ids.filter(id => song(id)), {textOf, fieldsOf});
 const visibleIds = info.items;
 // Map each visible row back to its slot in the playlist record so remove and reorder target the right track even
 // when this local playlist is sorted or filtered.
 const editSlots = new Map();
 if (edit) ids.forEach((id, k) => { if (!editSlots.has(id)) editSlots.set(id, []); editSlots.get(id).push(k); });
 const slots = edit ? visibleIds.map(id => editSlots.get(id)?.shift() ?? -1) : null;
 const total = visibleIds.length, long = total > LONG, cut = new Set(Array.isArray(opts.unavailable) ? opts.unavailable : []);
 /* What a row says about its song besides the names: its service logo, the note of a file that can't play and the hint of a service that isn't connected. */
 const marksOf = (id, s) => {
  const rawService = opts.serviceOf ? opts.serviceOf(id) : (typeof s.service === 'string' ? s.service : null);
  const service = serviceName(rawService) ? rawService : null, note = unplayableNote(s);
  const hint = !note && cut.has(id) ? 'Reconnect ' + (service ? serviceName(service) : 'this service') + ' to play' : '';
  return {from: s.sc ? 'soundcloud' : opts.serviceLogos ? service : null, note, hint};
 };
 const rowHtml = (id, i) => {
  const s = song(id); if (!s) return '';
  const playingRow = isCurrentSong(id);
  const {from, note, hint} = marksOf(id, s);
  const mark = from ? '<span class="tr-svc">' + serviceIcon(from, 'sm') + '<span class="sr">' + esc(serviceName(from)) + '</span></span>' : '';
  const artist = artistLinkHtml(s);
  const sub = mark + artist + (hint ? '<span class="reconnect">' + esc(hint) + '</span>' : '');
  const off = !!(hint || note);
  const rowClass = [playingRow ? 'playing' : '', off ? 'off' : ''].filter(Boolean).join(' ');
  const like = opts.likes === false ? '' : heartBtn(id);
  const more = overflowBtn(s.title);
  const slot = edit ? slots[i] : -1;
  const remove = edit ? '<button class="rowremove" data-act="removeFromPlaylist" data-id="' + esc(id) + '" data-playlist="' + esc(edit.id) + '" data-index="' + slot + '" aria-label="Remove ' + esc(s.title) + ' from ' + esc(edit.title) + '" title="Remove from playlist">' + icon('x', 2) + '</button>' : '';
  const acts = edit ? '<div class="rowacts">' + like + more + remove + '</div>' : (like || more ? '<span class="lkacts">' + like + more + '</span>' : '');
  return '<tr' + (long ? ' aria-rowindex="' + (i + 2) + '"' : '') + ' tabindex="' + (off ? '-1' : '0') + '" data-song="' + esc(id) + '" data-i="' + i + '"' + (edit ? ' data-playlist-index="' + slot + '"' : '') + (edit && edit.canReorder !== false ? ' aria-keyshortcuts="Alt+ArrowUp Alt+ArrowDown"' : '') + (off ? ' data-unavailable="true"' : '') + (rowClass ? ' class="' + rowClass + '"' : '') + '>' +
   '<td class="n"><span class="num">' + (i + 1) + '</span>' + MARK_SMALL + '<button class="rowplay" data-act="playRow" aria-label="Play ' + esc(s.title) + '"' + (off ? ' disabled' : '') + '>' + icon('play') + '</button></td>' +
   '<td><div class="ti">' + (covers ? artHtml(songCover(id), '', {lazy: true, px: 44}) : '') + '<div class="tx"><div class="tl ellipsis">' + esc(s.title) + '</div>' + (covers ? '<div class="ar ellipsis">' + sub + '</div>' : s.performer ? '<div class="ar ellipsis">' + artist + '</div>' : '') + (note ? '<div class="ar note">' + esc(note) + '</div>' : '') + '</div></div></td>' +
   (showAlbum ? '<td class="al"><div class="ellipsis">' + albumLinkHtml(s) + '</div></td>' : '') +
   '<td class="tm">' + (s.durationMs ? fmt(s.durationMs) : '') + '</td><td class="lk">' + acts + '</td></tr>';
 };
 const range = (from, to) => visibleIds.slice(from, to).map((id, k) => rowHtml(id, from + k)).join('');
 // A long table has only the rows near the window in the page; these say what the others hold (logic/rowWindow.js).
 const list = holdRows(ctx.key, key, {
  total, height: covers ? 64 : 52, html: range,
  row: i => { const id = visibleIds[i], s = song(id), m = s && marksOf(id, s); return {song: id, i: String(i), ...(edit ? {playlistIndex: String(slots[i])} : {}), ...(m && (m.hint || m.note) ? {unavailable: 'true'} : {})}; },
  // The same text as in the row's title and artist line, which typing a letter jumps by.
  label: i => { const id = visibleIds[i], s = song(id); if (!s) return ''; const {from, note, hint} = marksOf(id, s); return normalizeListValue(s.title + ' ' + (covers ? (from ? serviceName(from) : '') + artistName(s) + hint : s.performer ? artistName(s) : note)); }
 });
 const head = listHeadHtml(key, info.sort, showAlbum, opts.likes === false ? '' : 'Liked');
 const rows = list ? list.drawn.map(b => list.blockHtml(b)).join('') : '<tbody>' + range(0, total) + '</tbody>';
 // Play all, Shuffle, double click and a row's Play button all follow the visible filtered order.
 ctxs.set(ctx.key, {...ctx, ids: visibleIds});
 const toolbar = listToolbarHtml(key, opts.label || 'Songs', info, false, opts.counted);
 const body = visibleIds.length
  ? '<table class="tt' + (covers ? ' covers' : '') + '" data-ctx="' + esc(ctx.key) + '"' + (list ? ' data-long aria-rowcount="' + (total + 1) + '"' : '') + ' aria-label="' + esc(opts.label || 'Songs') + '">' + (list ? head.replace('<tr>', '<tr aria-rowindex="1">') : head) + rows + '</table>'
  : listEmptyHtml(key, info.query, opts.label || 'songs');
 return toolbar + body;
}
export const ctxs = new Map();
export function songCard(id) {
 const s = song(id); if (!s) return '';
 const openAct = s.albumId ? 'data-act="go" data-route="album" data-id="' + esc(s.albumId) + '"' : 'data-act="playSong" data-id="' + esc(id) + '"';
 return '<div class="card" data-song="' + esc(id) + '"><button class="open" ' + openAct + ' aria-label="Open ' + esc(albumTitle(s) || s.title) + '">' + artHtml(songCover(id), '', {px: cardPx}) + '</button><button class="hoverplay" data-act="playSong" data-id="' + esc(id) + '" aria-label="Play ' + esc(s.title) + '">' + icon('play') + '</button>' + (s.sc ? '' : overflowBtn(s.title, 'cardmore')) + '<span class="t">' + esc(s.title) + '</span><span class="s">' + artistLinkHtml(s) + '</span></div>';
}
/* `sub` is the card's second line as HTML. */
export function albumCard(a, sub) {
 return '<div class="card"><button class="open" data-act="go" data-route="album" data-id="' + esc(a.id) + '" aria-label="Open ' + esc(a.title) + '">' + artHtml(fileCover(a), '', {px: cardPx}) + '</button><button class="hoverplay" data-act="playAlbum" data-id="' + esc(a.id) + '" aria-label="Play ' + esc(a.title) + '">' + icon('play') + '</button><button class="t" data-act="go" data-route="album" data-id="' + esc(a.id) + '" tabindex="-1">' + esc(a.title) + '</button><span class="s">' + sub + '</span></div>';
}
/* A big Top songs row. It is one button, unless its second line holds a link: then the Play button lies under the row's
   content, because a button cannot hold another button. */
export function bigRowHtml({playing, act, id, title, body}) {
 const cls = 'bigrow' + (playing ? ' playing' : '');
 const press = act + ' aria-label="Play ' + esc(title) + '"';
 return body.includes('class="textlink"')
  ? '<div class="' + cls + ' linked" data-song="' + esc(id) + '"><button class="bighit" ' + press + '></button>' + body + '</div>'
  : '<button class="' + cls + '" ' + press.replace(' aria-label=', ' data-song="' + esc(id) + '" aria-label=') + '>' + body + '</button>';
}
export function artistCircle(a) { return '<div class="circ"><button class="open" data-act="go" data-route="artist" data-id="' + esc(a.id) + '" aria-label="Open ' + esc(a.name) + '">' + artHtml(avatarSrc(a), '', {px: 140}) + '</button><span class="t ellipsis">' + esc(a.name) + '</span></div>'; }
export function yearOf(a) { return String(a.released || '').slice(0, 4); }

/* Shelves show exactly one row, sized to the main area */
const shelfWidth = () => $('#view').clientWidth - 2 * parseFloat(getComputedStyle($('#view')).paddingLeft || 40);
export function colsFor(min, gap = 20) { return Math.max(2, Math.floor((shelfWidth() + gap) / (min + gap))); }
export let shelfCols = 6, circleCols = 7, cardPx;
// At most the HANDOFF's 6 cards and 7 artists a row: with the panel off, wide windows grow the cards
// instead of opening columns that a short shelf would leave empty.
export const SHELF_MAX = 6, CIRCLE_MAX = 7;
export function measureCols() { shelfCols = Math.min(SHELF_MAX, colsFor(176)); circleCols = Math.min(CIRCLE_MAX, colsFor(150)); cardPx = (shelfWidth() + 20) / shelfCols - 20; }

/* ---------- Views ---------- */
export function setTint(color, mode) {
 const t = $('#tint'), rgb = parseColor(color);
 t.classList.toggle('active', !!rgb);
 if (!rgb) { t.style.background = 'none'; return; }
 const light = document.documentElement.classList.contains('light');
 // Fitted to the HANDOFF stills: one soft glow from the top left, about 285px deep, fading out
 // linearly. Artist pages use the same shape, softer, from the avatar colour.
 const a = (light ? .26 : .45) * (mode === 'glow' ? .7 : 1);
 t.style.background = 'radial-gradient(54% 46% at 21% 0%,' + rgba(rgb, a) + ',' + rgba(rgb, 0) + ' 100%)';
}
/* `emptyButton` is HTML for a button under the empty text. */
export function listPage(title, ids, ctxKey, src, emptyText, emptyButton = '') {
 setTint(null);
 const total = totalMs(ids), meta = plural(ids.length, 'song', 'songs') + (total ? ' · ' + fmtTotal(total) : '');
 return '<div class="pagehead"><div><h1>' + esc(title) + '</h1><div class="meta">' + meta + '</div></div>' + (playsHere(ids) ? '<div class="acts"><button class="btn primary" data-act="playCtx" data-ctx="' + ctxKey + '">' + icon('play') + 'Play all</button><button class="btn ghost" data-act="shuffleCtx" data-ctx="' + ctxKey + '">' + icon('shuffle') + 'Shuffle</button></div>' : '') + '</div>' +
  (ids.length ? trackTable(ids, {key: ctxKey, ids, src}, {label: title, counted: true}) : '<div class="empty"><p>' + esc(emptyText) + '</p>' + (emptyButton ? '<p>' + emptyButton + '</p>' : '') + '</div>');
}
/* Puts the cursor in the search field. */
export const SEARCH_BUTTON = '<button class="btn primary" data-act="focusSearch">' + icon('search') + 'Search</button>';
// In Local mode every song in your folders is already in the library, so there is nothing to add.
export function libButton(ids) {
 if (isLocal()) return '';
 const all = ids.length > 0 && ids.every(id => store.library.has(id));
 return '<button class="btn ghost" data-act="libToggle" aria-pressed="' + all + '">' + icon(all ? 'check' : 'plus') + (all ? 'In library' : 'Add to library') + '</button>';
}
export function notFound() { setTint(null); return '<div class="empty"><h2>This page is gone</h2><p>It may have been removed from your library.</p></div>'; }
export function ctxFromEl(el) { const t = el.closest('[data-ctx]'); return t ? ctxs.get(t.dataset.ctx) : null; }
