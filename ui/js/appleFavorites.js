/* ---------- Likes that also go to Apple Music ----------
   A click that likes an Apple song in Banana also asks Apple Music to add it to the listener's favorites. The like shows at
   once. When Apple refuses it, the like is taken back with a message that offers to keep it in Banana.
   A click that unlikes a song asks Apple Music to remove the favorite. The song leaves Liked songs at once and stays out,
   whatever Apple answers; the message says what became of the favorite. Undo there likes the song again in both places.

   Only actions.js and batch.js call sendLikes and sendUnlikes, straight from a click on a heart, Unlike, Remove or Undo.
   Undo of a like removes nothing at Apple, because the favorite may be older than the click.
   Nothing here reads the saved list to find work: likes from before are never sent, and a like that is merely missing, after
   a sign-out, a lost library or a restart, never removes a favorite. Apple does not document the removal.
   A heart is also filled for a song that is only a favorite at Apple (isFavoriteOnly), wherever it shows. A click on it removes
   that favorite and nothing else; until Apple said yes, any other answer fills the heart again.
   Songs go one at a time, each once. The host checks once itself when Apple's answer does not come; Banana sends a song again
   only when the listener asks for it. */

import {isLikedSong, likeSlot, save, song, store} from './state.js';
import {appleConnected} from './apple.js';
import {rereadLater} from './appleLibraryWrites.js';
import {AB, colOf, likedLibraryOn, viewOn} from './browse/collections.js';
import {pageRegion} from './browse/pageUpdates.js';
import {drawHearts, setLiked} from './actions.js';
import {hasOp, send} from './host.js';
import {route} from './router.js';
import {WIRE, cleanFavorite} from './logic/appleWire.js';
import {plural} from './logic/util.js';
import {toast} from './ui/toast.js';

export const FAVORITE_TIMEOUT_MS = 60000;
/* The pause between two songs of one click, and the most songs that wait at once. */
export const FAVORITE_GAP_MS = 250;
export const FAVORITES_WAITING = 200;

/* waiting: songs not sent yet, as {id, catalog, on, like, group}, where on is false for an unlike; sent: the one song Apple is
   asked about, with its request id and timer. A group is one click: it says once, at its end, what became of its songs. */
export const FAV = {waiting: [], sent: null, timer: 0};

/* Changes with every lost connection and every account, so an old message cannot send likes to another account. */
let lost = 0;
export const likeSession = () => lost + ':' + AB.gen;

/* Whether a like of this song would go to Apple Music now. */
export const likesGoToApple = s => !!(s && s.apple && likeSlot(s) && appleConnected() && hasOp(WIRE.in.favorite));
/* The same for an unlike. */
export const unlikesGoToApple = s => !!(s && s.apple && likeSlot(s) && appleConnected() && hasOp(WIRE.in.libraryWrite));

/* Whether Apple's favorites, as last read, hold this song. Not while Apple is being asked to remove it. */
export function isAppleFavorite(s) {
 const catalog = s?.identity?.catalog;
 return !!AB.favorites?.has(catalog) && viewOn('favorites') && unlikesGoToApple(s) && ![FAV.sent, ...FAV.waiting].some(job => job && !job.on && job.catalog === catalog);
}

/* A favorite at Apple without a like in Banana. */
export const isFavoriteOnly = id => !isLikedSong(id) && isAppleFavorite(song(id));
/* What every heart, menu and shortcut goes by: liked in Banana, or known as a favorite at Apple. */
export const isHearted = id => isLikedSong(id) || isAppleFavorite(song(id));

/* Sends the likes just made with one click. Returns how many go to Apple Music. `quiet` leaves out the message that all went
   well, so the click's own message keeps its Undo. */
export function sendLikes(ids, {quiet = false} = {}) {
 const jobs = [];
 const group = {on: true, left: 0, added: 0, kept: 0, back: [], unsure: [], unsent: [], why: null, quiet, session: likeSession()};
 for (const id of ids) {
  const s = song(id);
  if (!likesGoToApple(s) || !isLikedSong(id)) continue;
  if (FAV.waiting.length + jobs.length >= FAVORITES_WAITING) { group.kept++; group.why = 'tooMany'; continue; }
  const catalog = s.identity.catalog;
  jobs.push({id, catalog, on: true, like: store.appleLikes[catalog], group});
 }
 group.left = jobs.length;
 FAV.waiting.push(...jobs);
 next();
 return jobs.length;
}

/* Asks Apple Music to remove the favorites of the songs just unliked with one click. Returns the click's group for
   likeAgain, or null when nothing goes to Apple Music. `ids` are all songs of the click, also those that stay in Banana, so
   Undo on the closing message can like every one of them again; `after` runs then. `favoritesOnly`: none of them had a like in
   Banana, so the messages speak of the favorites only. */
export function sendUnlikes(ids, {after = null, favoritesOnly = false} = {}) {
 const group = {on: false, ids: [...ids], left: 0, jobs: [], over: 0, session: likeSession(), after, favoritesOnly};
 for (const id of ids) {
  const s = song(id);
  if (!unlikesGoToApple(s) || isLikedSong(id)) continue;
  const catalog = s.identity.catalog;
  if (FAV.waiting.length + group.jobs.length >= FAVORITES_WAITING) { group.over++; continue; }
  group.jobs.push({id, catalog, on: false, group, result: null});
 }
 if (!group.jobs.length) return null;
 group.left = group.jobs.length;
 FAV.waiting.push(...group.jobs);
 next();
 for (const job of group.jobs) drawHearts(job.catalog);
 return group;
}
/* Undo of an unlike: the likes come back in Banana, and Apple Music is asked only for the songs it was asked to remove. One
   that has not been sent just stays a favorite (its job ends unsent, because the song is liked again). */
export function likeAgain(ids, group) {
 const back = ids.filter(id => setLiked(id, true, {render: false}));
 if (!group || group.session !== likeSession()) return;
 const reached = id => group.jobs.some(job => job.id === id && (FAV.sent === job || job.result === 'removed' || job.result === 'unconfirmed'));
 sendLikes(back.filter(reached));
}

/* The like this job was made for: not one that was taken back, or taken back and made again. For an unlike: the song is
   still not liked. */
const stillWanted = job => store.appleLikes[job.catalog] === (job.on ? job.like : undefined);

function next() {
 if (FAV.sent || FAV.timer) return;
 while (FAV.waiting.length) {
  const job = FAV.waiting.shift();
  // Unliked, or liked again, before its turn: there is nothing to send.
  if (!stillWanted(job)) { done(job, null); continue; }
  let request = null;
  try { request = job.on ? send(WIRE.in.favorite, {song: job.catalog}) : send(WIRE.in.libraryWrite, {action: 'unfavoriteSong', song: job.catalog}); } catch { request = null; }
  if (!Number.isSafeInteger(request) || request < 0) { settle(job, 'appleUnavailable'); continue; }
  job.request = request;
  job.timer = setTimeout(() => { if (FAV.sent === job) { FAV.sent = null; settle(job, 'unconfirmed'); later(); } }, FAVORITE_TIMEOUT_MS);
  FAV.sent = job;
  return;
 }
}
function later() {
 if (!FAV.waiting.length || FAV.timer) return;
 FAV.timer = setTimeout(() => { FAV.timer = 0; next(); }, FAVORITE_GAP_MS);
}

export function onAppleFavorite(p) { answered(p, true); }
/* An unlike goes as a library change, so its answer comes as one. */
export function onAppleUnlike(p) { answered(p, false); }
function answered(p, on) {
 const m = cleanFavorite(p), job = FAV.sent;
 if (!m || !job || job.on !== on || m.request !== job.request) return;
 clearTimeout(job.timer);
 FAV.sent = null;
 settle(job, m.result);
 later();
}

function settle(job, result) {
 // Apple wants fewer requests, does not answer, or nobody is signed in any more: the songs behind this one are not tried
 // either. Those of one account must not reach the next one.
 const rest = result === 'appleBusy' || result === 'appleUnavailable' || result === 'unconfirmed' ? FAV.waiting.splice(0) : [];
 done(job, result);
 // An answer that did not come says nothing about the songs behind it: they were never sent.
 for (const j of rest) done(j, result === 'unconfirmed' ? 'notSent' : result);
}
/* The connection is gone. The song Apple was asked about may be there, and the others were never sent. */
export function dropFavorites() {
 lost++;
 clearTimeout(FAV.timer); FAV.timer = 0;
 const job = FAV.sent, rest = FAV.waiting.splice(0);
 FAV.sent = null;
 if (job) { clearTimeout(job.timer); done(job, 'unconfirmed'); }
 for (const j of rest) done(j, 'appleUnavailable');
}
/* A song can leave the page while Apple answers. Its like is then changed in the saved list itself. */
function takeBack(job) { if (!setLiked(job.id, false)) { delete store.appleLikes[job.catalog]; save(); } }
function keep(job) { if (!isLikedSong(job.id) && !setLiked(job.id, true)) { store.appleLikes[job.catalog] = job.like; save(); } }
/* Liked songs also lists the favorites Apple Music has. After a change it reads them again: soon while it is open, else the next
   time it opens. The library list shows them too: after an unlike its hearts wait for what Apple really has. */
function rereadFavorites(g) {
 const e = g.session === likeSession() ? colOf('favorites') : null;
 if (!e) return;
 e.askedAt = 0;
 const songs = colOf('librarySongs');
 if ((route.name === 'liked' && !likedLibraryOn()) || (!g.on && songs && pageRegion(songs) !== null)) rereadLater(() => [colOf('favorites')]);
}
function done(job, result) {
 if (AB.favorites && job.group.session === likeSession()) {
  if (result === 'added') AB.favorites.add(job.catalog);
  if (result === 'removed') AB.favorites.delete(job.catalog);
 }
 tally(job, result);
 drawHearts(job.catalog);
}
function tally(job, result) {
 const g = job.group;
 if (result === 'added' || result === 'removed' || result === 'unconfirmed') g.changed = true;
 if (g.left === 1 && g.changed) rereadFavorites(g);
 if (!g.on) {
  // Liked again meanwhile: what Apple said about the unlike no longer matters.
  if (result && stillWanted(job)) job.result = UNLIKE_RESULTS.includes(result) ? result : 'unconfirmed';
  if (--g.left === 0) sayRemoved(g);
  return;
 }
 if (result === 'added') g.added++;
 else if (result && stillWanted(job)) {
  if (result === 'refused' || result === 'appleBusy') { takeBack(job); g.back.push(job); g.why = result; }
  else if (result === 'unconfirmed') g.unsure.push(job.id);
  else {
   g.kept++;
   if (g.why === null || g.why === 'tooMany') g.why = result;
   if (result !== 'notListed') g.unsent.push(job.id);
  }
 }
 if (--g.left === 0) say(g);
}

/* One message for one click, about the outcome that matters most to the listener. */
function say(g) {
 const total = g.added + g.kept + g.back.length + g.unsure.length;
 if (!total) return;
 const single = total === 1, n = (list, a, b) => single ? a : plural(list, 'song', 'songs') + b;
 if (g.back.length) {
  const back = g.back;
  const text = g.why === 'appleBusy'
   ? n(back.length, 'Apple Music is busy, so the like was taken back. Try again in a moment.', ' could not be liked because Apple Music is busy. Try again in a moment.')
   : n(back.length, 'Apple Music did not accept this like, so it was taken back.', ' could not be liked because Apple Music did not accept them.');
  // The message has one button, and it is about the likes taken back; the others stay liked and are only named.
  const open = g.unsure.length + g.unsent.length;
  toast(text + (open ? ' ' + plural(open, 'other song is', 'other songs are') + ' liked in Banana, but not confirmed by Apple Music.' : ''), () => { for (const job of back) keep(job); }, undefined, 'Keep in Banana');
 } else if (g.unsure.length) {
  const again = [...g.unsure, ...g.unsent];
  const text = single ? 'Liked in Banana. Apple Music did not confirm it.'
   : 'Your likes stay in Banana. Apple Music did not confirm ' + plural(g.unsure.length, 'song', 'songs') + (g.kept ? ', and ' + plural(g.kept, 'song was', 'songs were') + ' not sent.' : '.');
  if (g.session !== likeSession()) { toast(text); return; }
  toast(text, () => { if (g.session !== likeSession() || !sendLikes(again)) toast('Nothing was sent, because the connection to Apple Music changed.'); }, undefined, 'Try again');
 } else if (g.kept) {
  toast(g.why === 'tooMany' ? plural(g.kept, 'song is', 'songs are') + ' liked in Banana only. Up to ' + FAVORITES_WAITING + ' likes go to Apple Music at a time.' : g.why === 'notListed'
   ? n(g.kept, 'Liked in Banana only. To add it to Apple Music, find the song in search and like it there.', ' are liked in Banana only.')
   : n(g.kept, 'Liked in Banana only. Apple Music isn\'t connected.', ' are liked in Banana only.'));
 } else if (!g.quiet) toast(single ? 'Added to Liked songs and your Apple Music favorites' : 'Added ' + plural(g.added, 'song', 'songs') + ' to your Apple Music favorites');
}

/* The same for a click that unliked songs. The likes are gone in Banana in every case, so each line says what Apple Music did.
   This message replaces the click's own, so for several songs its button is always Undo of the whole click, with the songs
   that never go to Apple Music. A single song can be liked again with its heart, so there the button can be Try again. */
const UNLIKE_RESULTS = ['removed', 'refused', 'appleBusy', 'appleUnavailable', 'notListed', 'notSent'];
function sayRemoved(g) {
 const count = (...results) => g.jobs.filter(job => results.includes(job.result)).length;
 if (!g.jobs.some(job => job.result)) return;
 const current = g.session === likeSession();
 // A favorite that Apple kept needs no way back.
 const back = g.favoritesOnly ? g.jobs.filter(job => job.result === 'removed' || job.result === 'unconfirmed').map(job => job.id) : g.ids;
 const undo = back.length ? () => { likeAgain(back, g); g.after?.(); } : undefined;
 if (g.ids.length === 1) {
  const result = g.jobs[0].result;
  const again = () => { if (g.session !== likeSession() || !sendUnlikes(g.ids, {after: g.after, favoritesOnly: g.favoritesOnly})) toast('Nothing was sent, because the connection to Apple Music or your likes changed.'); };
  if (g.favoritesOnly) {
   if (result === 'removed') toast('Removed from your Apple Music favorites', undo);
   else if (result === 'refused') toast('Apple Music did not accept the change, so the song stays in your favorites.');
   else if (result === 'notListed') toast('Banana could not remove this favorite. Remove it in Apple Music.');
   else if (result === 'appleUnavailable') toast('Nothing was changed. Apple Music isn\'t connected.');
   else {
    const text = result === 'unconfirmed' ? 'Apple Music did not confirm that the song left your favorites.' : 'Nothing was changed. ' + (result === 'notSent' ? 'It was not sent to Apple Music.' : 'Apple Music is busy.');
    if (current) toast(text, again, undefined, 'Try again'); else toast(text);
   }
  } else if (result === 'removed') toast('Removed from Liked songs and your Apple Music favorites', undo);
  else if (result === 'refused') toast('Removed from Liked songs in Banana. Apple Music did not accept the change, so your favorites there stay as they are.', undo);
  else if (result === 'appleUnavailable') toast('Removed from Liked songs in Banana only. Apple Music isn\'t connected.', undo);
  else if (result === 'notListed') toast('Removed from Liked songs in Banana only. If it is an Apple Music favorite, remove it there too.', undo);
  else {
   const text = result === 'unconfirmed' ? 'Removed from Liked songs in Banana. Apple Music did not confirm it.'
    : 'Removed from Liked songs in Banana only. ' + (result === 'notSent' ? 'It was not sent to Apple Music.' : 'Apple Music is busy.');
   if (current) toast(text, again, undefined, 'Try again'); else toast(text);
  }
  return;
 }
 const songs = n => plural(n, 'song', 'songs'), were = n => songs(n) + (n === 1 ? ' was' : ' were');
 const removed = count('removed'), refused = count('refused'), unsure = count('unconfirmed'), off = count('appleUnavailable');
 const unsent = count('appleBusy', 'notSent') + g.over, unknown = count('notListed');
 const lead = 'Removed ' + songs(g.ids.length) + ' from Liked songs';
 if (removed === g.ids.length) { toast(g.favoritesOnly ? 'Removed ' + songs(removed) + ' from your Apple Music favorites' : lead + ' and your Apple Music favorites', undo); return; }
 const lines = g.favoritesOnly ? removed ? [were(removed) + ' removed from your Apple Music favorites.'] : [] : [lead + '.'];
 const said = lines.length;
 if (refused) lines.push('Apple Music did not accept the change for ' + songs(refused) + '.');
 if (unsure) lines.push('Apple Music did not confirm ' + songs(unsure) + '.');
 if (unsent) lines.push(were(unsent) + ' not sent to Apple Music' + (count('appleBusy') ? ', because it is busy.' : g.over ? ', which takes up to ' + FAVORITES_WAITING + ' at a time.' : '.'));
 if (off) lines.push('Apple Music isn\'t connected, so ' + were(off) + ' not removed there.');
 if (unknown) lines.push('Banana could not remove ' + songs(unknown) + ' from Apple Music.');
 if (lines.length === said) lines.push(were(removed) + ' removed from your Apple Music favorites too.');
 // Songs over the limit would be left out again, so they get no such hint.
 if (current && undo && (unsure || count('appleBusy', 'notSent'))) lines.push('To try again, undo and remove them again.');
 toast(lines.join(' '), undo);
}

export function resetFavorites() {
 if (FAV.sent) clearTimeout(FAV.sent.timer);
 clearTimeout(FAV.timer);
 FAV.waiting = []; FAV.sent = null; FAV.timer = 0;
}
