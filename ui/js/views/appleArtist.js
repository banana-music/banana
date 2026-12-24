import {albumLinkHtml} from '../ui/links.js';
import {appleBusyLine, appleConnected, appleOn, appleStarting} from '../apple.js';
import {addingArtistSongs} from '../host.js';
import {appleArtistOf} from '../appleArtist.js';
import {AM, showsMotion} from '../appleArtistMotion.js';
import {ensureCol, reg} from '../appleBrowse.js';
import {ARTIST_LINES, BROWSE_LINES, artistSearchLabel} from '../logic/appleText.js';
import {fallbackCover} from '../logic/color.js';
import {fmt, longDate, plural} from '../logic/util.js';
import {S, Lib, isCurrentSong, store} from '../state.js';
import {artBroken, artHtml, coverTint, goneArt} from '../ui/art.js';
import {esc} from '../ui/dom.js';
import {icon} from '../ui/icons.js';
import {appleCard, appleMoreHtml, failureHtml} from './appleBrowse.js';
import {bigRowHtml, circleCols, ctxs, heartBtn, likeableSong, overflowBtn, setTint, shelfCols} from './shared.js';

/* ---------- Apple Music artist page ----------
   Drawn from the entry in appleArtist.js for the artist on screen, never from another one. Every state has a heading, so the
   page can take focus: not connected, loading, failed (with Try again unless Apple has no such artist), empty and done.
   The done page follows the HANDOFF's artist page without a banner (Apple's artist data has no banner image, so none is made
   up): a soft glow from the artist picture, the round avatar, the name and Shuffle, Play and Follow; then the latest release
   beside the top songs in two columns of big rows; then Albums, Singles and EPs, and Fans also like.
   Songs play through the same Apple route as search rows. An album card and the latest release open the album's page when the
   host issued a reference for them (the card has Play and More like the cards on Home); one without a reference only shows.
   Follow is a switch kept on this PC. A click on it also asks Apple Music to add or remove the artist as a favorite. */

export const SOURCE_KIND = 'appleArtist';
/* The big rows of Top songs: two columns of three. The rest of the page's songs still play after them. */
export const TOP_ROWS = 6;

function head(title) { setTint(null); return '<div class="pagehead"><div><h1>' + esc(title) + '</h1></div></div>'; }
const note = (text, cls = '') => '<div class="empty"><p' + (cls ? ' class="' + cls + '"' : '') + ' role="status">' + esc(text) + '</p></div>';

/* The picture drawn for an artist until Apple's arrives, and for one that has none: a person, in colours taken from the id. */
export const personCover = id => ['avatar', ...fallbackCover(id).slice(1)];

/* The local key of a followed Apple artist. */
export const followKey = id => 'apple.artist.' + id;

export function followButton(key, name = '') {
 const on = store.follows.has(key);
 return '<button class="btn ghost" data-act="follow" data-id="' + esc(key) + '"' + (name ? ' data-name="' + esc(name) + '"' : '') + ' aria-pressed="' + on + '">' + esc(on ? ARTIST_LINES.following : ARTIST_LINES.follow) + '</button>';
}

/* One big row of Top songs: the whole row plays the song. The Spotify artist page draws its songs with it too. */
export function topRow(sid, ctx, years) {
 const s = Lib.songs.get(sid);
 if (!s) return '';
 const year = years.get(s.identity && s.identity.catalog);
 const sub = [s.albumName ? albumLinkHtml(s) : '', esc(year || '')].filter(Boolean).join(' · ') || esc(s.artistName || '');
 const playing = isCurrentSong(sid);
 const heart = likeableSong(s) ? heartBtn(sid, 'topheart') : '';
 // The More button carries the song id itself: it sits beside the row button, so it can open the same song menu.
 const more = overflowBtn(s.title, 'topmore', ' data-song="' + esc(sid) + '"');
 const body = '<span class="bcov">' + artHtml({cover: fallbackCover(s.albumName || s.title || sid), art: s.art, token: s.artToken}) + '<span class="bplay" aria-hidden="true">' + icon('play') + '</span></span>' +
  '<span class="tx"><span class="tl ellipsis db">' + esc(s.title) + '</span><span class="ar ellipsis db">' + sub + '</span></span><span class="tm">' + fmt(s.durationMs) + '</span>';
 return '<div class="toprow' + (heart ? ' hearted' : '') + '" role="listitem">' + bigRowHtml({playing, act: 'data-act="playTop" data-ctx="' + esc(ctx.key) + '" data-id="' + esc(sid) + '"', id: sid, title: s.title, body}) + '<span class="topacts">' + heart + more + '</span></div>';
}

/* An album of this page as the card item the Apple browse cards use, so its Open, Play and More work as they do on Home. */
const albumItem = (a, artist) => ({kind: 'card', ref: a.ref, title: a.name, subtitle: [artist, a.year].filter(Boolean).join(' · '), trackCount: a.trackCount, art: a.art, artToken: a.artToken});

function latestHtml(a, artist, key) {
 const date = a.released ? longDate(a.released) : a.year ? String(a.year) : '';
 const cover = artHtml({cover: fallbackCover(a.id), art: a.art, token: a.artToken});
 const head = '<section class="latest" aria-label="' + esc(ARTIST_LINES.latest) + '"><div class="sechead"><h2>' + esc(ARTIST_LINES.latest) + '</h2></div>';
 const tail = (date ? '<div class="d">' + esc(date) + '</div>' : '');
 const count = a.trackCount ? '<div class="s">' + esc(plural(a.trackCount, 'song', 'songs')) + '</div>' : '';
 if (!a.ref) return head + '<span class="cv">' + cover + '</span>' + tail + '<div class="t">' + esc(a.name) + '</div>' + count + '</section>';
 // With a reference the cover and the title open the album's page.
 const x = reg({item: albumItem(a, artist), entry: null}), fk = esc(key);
 return head + '<button class="open" data-act="appleOpen" data-ai="' + x + '" data-fk="' + fk + ':o" aria-label="Open ' + esc(a.name) + '">' + cover + '</button>' + tail +
  '<button class="t" data-act="appleOpen" data-ai="' + x + '" data-fk="' + fk + ':t">' + esc(a.name) + '</button>' + count + '</section>';
}

/* One album card: opens the album's page when the host issued a reference for it, else it only shows. */
function albumCardHtml(a, artist, key) {
 const sub = [artist, a.year].filter(Boolean).join(' · ');
 if (a.ref) return appleCard(albumItem(a, artist), null, esc(key));
 // Its full name is its tooltip and the label of the group.
 return '<div class="card" role="group" aria-label="' + esc(a.name + ', ' + sub) + '"><span class="cv">' + artHtml({cover: fallbackCover(a.id), art: a.art, token: a.artToken}) + '</span><span class="t two" title="' + esc(a.name) + '">' + esc(a.name) + '</span><span class="s">' + esc(sub) + '</span></div>';
}

const shelfHtml = (title, body) => '<section class="sec" aria-label="' + esc(title) + '"><div class="sechead"><h2>' + esc(title) + '</h2></div>' + body + '</section>';
const cardsHtml = cards => '<div class="shelf" data-cols="' + shelfCols + '">' + cards.join('') + '</div>';

/* Singles and EPs are a read of their own, asked for once the rest of the page is on screen, so nothing above waits for them.
   Until they are here, and for an artist with none, there is no shelf. A release already under Albums is not shown twice.
   A card keeps its place in the read as its focus key, so Load more lands on the first new one. */
function singlesHtml(e, entry) {
 if (!entry || entry.state === 'loading' || entry.state === 'idle') return '';
 if (entry.state === 'failed') return entry.error === 'notFound' ? '' : shelfHtml(ARTIST_LINES.singles, failureHtml([entry], BROWSE_LINES.listFailed(ARTIST_LINES.singles)));
 const albums = new Set(e.albums.map(a => a.id));
 const cards = entry.items.map((it, i) => ({it, i})).filter(x => !albums.has(x.it.catalogId)).sort((x, y) => (y.it.year || 0) - (x.it.year || 0))
  .map(({it, i}) => appleCard({...it, subtitle: [it.subtitle || e.name, it.year].filter(Boolean).join(' · ')}, entry, 'i' + i));
 // A first page that only repeats the albums still has its Load more, or the singles after it could not be reached.
 if (!cards.length && !entry.cursor) return '';
 return shelfHtml(ARTIST_LINES.singles, (cards.length ? cardsHtml(cards) : '') + appleMoreHtml(entry, ARTIST_LINES.singles));
}

/* "Appears on": albums by other artists, each card naming the album's own artist. It is read after the singles, so that a
   release already in one of the shelves above is not shown again. Play and Shuffle of the artist do not include them. */
function appearsOnHtml(e, entry, single) {
 if (!entry || entry.state === 'loading' || entry.state === 'idle') return '';
 if (entry.state === 'failed') return entry.error === 'notFound' ? '' : shelfHtml(ARTIST_LINES.appearsOn, failureHtml([entry], BROWSE_LINES.listFailed(ARTIST_LINES.appearsOn)));
 const shown = new Set([...e.albums.map(a => a.id), ...(single?.items || []).map(it => it.catalogId)]);
 const cards = [];
 entry.items.forEach((it, i) => {
  if (shown.has(it.catalogId)) return;
  shown.add(it.catalogId);
  cards.push({it, i});
 });
 if (!cards.length && !entry.cursor) return '';
 cards.sort((x, y) => (y.it.year || 0) - (x.it.year || 0));
 const html = cards.map(({it, i}) => appleCard({...it, subtitle: [it.subtitle, it.year].filter(Boolean).join(' · ')}, entry, 'o' + i));
 return shelfHtml(ARTIST_LINES.appearsOn, (html.length ? cardsHtml(html) : '') + appleMoreHtml(entry, ARTIST_LINES.appearsOn));
}

/* The wide header holds Apple's motion artwork, else Apple's banner. The page knows from the start that a banner is coming,
   so it never draws the round picture first; a banner that cannot be had or drawn gives the centred page back. */
const showsBanner = e => !showsMotion(e) && !!(e.hasBanner || e.banner) && !(e.banner && artBroken(e.banner)) && !goneArt.has(e.bannerToken);

/* The motion artwork: the still frame at once, and over it the place the video element is put (appleArtistMotion.js). */
function motionMedia(e) {
 const still = AM.artist === e.key && AM.still ? '<img alt="" src="' + esc(AM.still) + '">' : '';
 return '<div class="heromedia" aria-hidden="true">' + still + '<div class="motionslot"></div></div>';
}
function bannerMedia(e) {
 const picture = e.banner ? artHtml({art: e.banner, token: e.bannerToken}, 'heroart', {tint: false}) : '';
 return '<div class="heromedia" aria-hidden="true">' + picture + '</div>';
}

/* The glow takes its colour from the artist's picture once the picture has been read, which is after the page was drawn: this
   paints it then, without drawing the page again. */
export function tintAppleArtist(id) {
 const e = appleArtistOf(id);
 if (e && e.state === 'done' && !showsMotion(e) && !showsBanner(e)) setTint(coverTint({cover: personCover(id), art: e.art}), 'glow');
}

export function viewAppleArtist(id) {
 if (appleStarting()) return head(ARTIST_LINES.title) + note(appleBusyLine());
 if (!appleOn() || !appleConnected()) {
  return head(ARTIST_LINES.title) + '<div class="empty"><p>' + esc(ARTIST_LINES.notConnected) + ' <button class="textlink" data-act="appleSettings">' + esc(ARTIST_LINES.openSettings) + '</button></p></div>';
 }
 const e = appleArtistOf(id);
 if (!e || e.state === 'loading') return head(e?.known || ARTIST_LINES.title) + note(ARTIST_LINES.loading);
 if (e.state === 'failed') {
  const text = ARTIST_LINES[e.error] || ARTIST_LINES.unavailable;
  const button = (act, value, label) => '<p><button class="btn ghost" data-act="' + act + '" data-id="' + esc(value) + '">' + esc(label) + '</button></p>';
  // Asking again for an artist the host does not hold gets the same answer, so that failure searches for the name instead.
  const action = e.error === 'notListed' ? (e.known ? button('findArtist', e.known, artistSearchLabel(e.known)) : '')
   : e.error === 'notFound' ? '' : button('appleArtistRetry', id, ARTIST_LINES.retry);
  return head(e.known || ARTIST_LINES.title) + '<div class="empty"><p class="warn" role="status">' + esc(text) + '</p>' + action + '</div>';
 }
 const src = {cover: personCover(id), art: e.art, token: e.artToken};
 // With motion artwork or a banner the header is wide and the picture fills it: no glow and no round picture.
 const motion = showsMotion(e), banner = showsBanner(e), hero = motion || banner;
 setTint(hero ? null : coverTint(src), 'glow');
 const ids = e.songs;
 const ctx = {key: 'appleArtist:' + id, ids, src: ids.length ? {kind: SOURCE_KIND, id, title: e.name} : null};
 ctx.playIds = e.playSongs || ids;
 ctxs.set(ctx.key, ctx);
 const shuffle = ids.length ? '<button class="roundbtn" data-act="shuffleCtx" data-ctx="' + esc(ctx.key) + '" aria-label="Shuffle ' + esc(e.name) + '">' + icon('shuffle') + '</button>' : '';
 const play = ctx.playIds.length ? '<button class="roundbtn play" data-act="playCtx" data-ctx="' + esc(ctx.key) + '" aria-label="Play ' + esc(e.name) + '">' + icon('play') + '</button>' : '';
 // Apple's wordmark replaces the typed name only inside a heading that still carries the name for assistive technology.
 // One whose local path failed to load gives way to the visible artist name, never a placeholder in place of the name.
 const logoOk = !!e.logo && !artBroken(e.logo);
 const title = logoOk
  ? '<span class="sr">' + esc(e.name) + '</span><span class="wordmark" aria-hidden="true">' + artHtml({art: e.logo, token: e.logoToken}) + '</span>'
  : esc(e.name);
 const named = '<h1>' + title + '</h1><div class="artacts">' + shuffle + play + followButton(followKey(id), e.name) + '</div>';
 // In the wide header the buttons sit beside the name; in the centred one they sit under it.
 const top = motion ? motionMedia(e) + '<div class="heroline">' + named + '</div>'
  : banner ? bannerMedia(e) + '<div class="heroline">' + named + '</div>'
  : artHtml(src, 'avatar') + named;
 let html = '<div class="arthead' + (hero ? ' wide' : '') + (motion ? ' motion' : '') + '">' + top + (addingArtistSongs(id) ? '<p role="status">Adding more songs</p>' : '') + '</div>';
 const single = e.singles ? ensureCol('artistSingles', e.singles) : null, singles = singlesHtml(e, single);
 const singlesSettled = !e.singles || !single || single.state === 'done' || single.state === 'failed';
 const appears = e.appearsOn && singlesSettled ? ensureCol('artistAppearsOn', e.appearsOn) : null, appearsOn = appearsOnHtml(e, appears, single);
 // The empty state is for a page with nothing at all: similar artists alone still make a page with links to open.
 if (!ids.length && !e.albums.length && !e.latest && !e.similar.length) return html + (singles + appearsOn || note(single?.state === 'loading' || appears?.state === 'loading' ? ARTIST_LINES.loading : ARTIST_LINES.empty));
 const latest = e.latest ? latestHtml(e.latest, e.name, 'appleArtist:' + id + ':latest') : '';
 const rows = ids.slice(0, TOP_ROWS).map(sid => topRow(sid, ctx, e.years)).join('');
 const songs = '<section aria-label="' + esc(ARTIST_LINES.songs) + '"><div class="sechead"><h2>' + esc(ARTIST_LINES.songs) + '</h2></div>' + (rows ? '<div class="topsongs" role="list">' + rows + '</div>' : '<p class="scmsg">' + esc(ARTIST_LINES.noSongs) + '</p>') + '</section>';
 // Songs and the latest release are the main block; a page of similar artists alone goes straight to them.
 if (ids.length || latest || e.albums.length) html += '<div class="artgrid' + (latest ? '' : ' solo') + '">' + latest + songs + '</div>';
 if (e.albums.length) {
  const cards = e.albums.map(a => albumCardHtml(a, e.name, 'appleArtist:' + id + ':album:' + a.id));
  html += shelfHtml(ARTIST_LINES.albums, cardsHtml(cards));
 }
 html += singles + appearsOn;
 // Fans also like: only what the host named, one row. Each circle opens that artist's page.
 const fans = e.similar.slice(0, circleCols);
 if (fans.length) {
  const circles = fans.map(o => '<div class="circ"><button class="open" data-act="go" data-route="appleArtist" data-id="' + esc(o.id) + '" aria-label="Open ' + esc(o.name) + '">' + artHtml({cover: personCover(o.id), art: o.art, token: o.artToken}) + '</button><span class="t ellipsis" title="' + esc(o.name) + '">' + esc(o.name) + '</span>' + overflowBtn(o.name, 'cardmore') + '</div>').join('');
  html += '<section class="sec" aria-label="' + esc(ARTIST_LINES.fans) + '"><div class="sechead"><h2>' + esc(ARTIST_LINES.fans) + '</h2></div><div class="shelf" data-cols="' + circleCols + '">' + circles + '</div></section>';
 }
 return html;
}
