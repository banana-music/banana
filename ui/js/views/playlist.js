import {fmtTotal, plural} from '../logic/util.js';
import {Lib, totalMs} from '../state.js';
import {artHtml, coverTint} from '../ui/art.js';
import {esc} from '../ui/dom.js';
import {icon} from '../ui/icons.js';
import {libButton, notFound, setTint, trackTable} from './shared.js';

export function viewPlaylist(id) {
 const p = Lib.playlists.get(id); if (!p) return notFound();
 setTint(coverTint({cover: p.cover, art: p.art}));
 const ctx = {key: 'playlist:' + id, ids: p.songIds, src: {kind: 'playlist', id, title: p.title}};
 return '<div class="colhead">' + artHtml({cover: p.cover, art: p.art}, 'cover') + '<div class="info"><div class="kind">Playlist</div>' +
  (p.local ? '<h1><span class="sr">Playlist name</span><span id="plTitle" contenteditable="plaintext-only" spellcheck="false" role="textbox" aria-label="Playlist name" data-id="' + esc(id) + '">' + esc(p.title) + '</span></h1>' : '<h1>' + esc(p.title) + '</h1>') +
  '<div class="madeby">Made by you</div><div class="chips"><span class="chip">' + plural(p.songIds.length, 'song', 'songs') + '</span>' + (p.songIds.length ? '<span class="chip">' + fmtTotal(totalMs(p.songIds)) + '</span>' : '') + '</div>' +
  '<div class="colacts"><button class="btn primary" data-act="playCtx" data-ctx="' + esc(ctx.key) + '"' + (p.songIds.length ? '' : ' disabled') + '>' + icon('play') + 'Play</button><button class="btn ghost" data-act="shuffleCtx" data-ctx="' + esc(ctx.key) + '"' + (p.songIds.length ? '' : ' disabled') + '>' + icon('shuffle') + 'Shuffle</button><span class="spacer"></span>' + (p.songIds.length ? libButton(p.songIds) : '') + '<button class="roundbtn" data-act="more" data-kind="playlist" data-id="' + esc(id) + '" aria-haspopup="menu" aria-expanded="false" aria-label="More options for ' + esc(p.title) + '">' + icon('more') + '</button></div></div></div>' +
  (p.songIds.length ? trackTable(p.songIds, ctx, {label: p.title + ' songs'}) : '<div class="empty"><p>This playlist is empty. Right-click a song anywhere and choose Add to ' + esc(p.title) + '.</p></div>');
}
