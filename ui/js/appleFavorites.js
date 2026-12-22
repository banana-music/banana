/* ---------- Likes that also go to Apple Music ----------
   A click that likes an Apple song in Banana also asks Apple Music to add it to the listener's favorites. The like shows at
   once. When Apple refuses it, the like is taken back with a message that offers to keep it in Banana.

   Only actions.js and batch.js call sendLikes, straight from a click. Likes from before are never sent: nothing here reads
   the saved list to find work. An unlike stays in Banana, because Apple documents no request that takes a favorite back.
   Songs go one at a time, each once. The host checks once itself when Apple's answer does not come; Banana sends a song again
   only when the listener asks for it. */

import {isLikedSong, likeSlot, save, song, store} from './state.js';
import {appleConnected} from './apple.js';
import {AB} from './browse/collections.js';
import {setLiked} from './actions.js';
import {hasOp, send} from './host.js';
import {WIRE, cleanFavorite} from './logic/appleWire.js';
import {plural} from './logic/util.js';
import {toast} from './ui/toast.js';

export const FAVORITE_TIMEOUT_MS = 60000;
/* The pause between two songs of one click, and the most songs that wait at once. */
export const FAVORITE_GAP_MS = 250;
export const FAVORITES_WAITING = 200;

/* waiting: songs not sent yet, as {id, catalog, like, group}; sent: the one song Apple is asked about, with its request
   id and timer. A group is one click: it says once, at its end, what became of its songs. */
export const FAV = {waiting: [], sent: null, timer: 0};

/* Changes with every lost connection and every account, so an old message cannot send likes to another account. */
let lost = 0;
const session = () => lost + ':' + AB.gen;

/* Whether a like of this song would go to Apple Music now. */
export const likesGoToApple = s => !!(s && s.apple && likeSlot(s) && appleConnected() && hasOp(WIRE.in.favorite));

/* Sends the likes just made with one click. Returns how many go to Apple Music. `quiet` leaves out the message that all went
   well, so the click's own message keeps its Undo. */
export function sendLikes(ids, {quiet = false} = {}) {
 const jobs = [];
 const group = {left: 0, added: 0, kept: 0, back: [], unsure: [], unsent: [], why: null, quiet, session: session()};
 for (const id of ids) {
  const s = song(id);
  if (!likesGoToApple(s) || !isLikedSong(id)) continue;
  if (FAV.waiting.length + jobs.length >= FAVORITES_WAITING) { group.kept++; group.why = 'tooMany'; continue; }
  const catalog = s.identity.catalog;
  jobs.push({id, catalog, like: store.appleLikes[catalog], group});
 }
 group.left = jobs.length;
 FAV.waiting.push(...jobs);
 next();
 return jobs.length;
}

/* The like this job was made for: not one that was taken back, or taken back and made again. */
const stillLiked = job => store.appleLikes[job.catalog] === job.like;

function next() {
 if (FAV.sent || FAV.timer) return;
 while (FAV.waiting.length) {
  const job = FAV.waiting.shift();
  // Unliked before its turn: there is nothing to send.
  if (!stillLiked(job)) { done(job, null); continue; }
  let request = null;
  try { request = send(WIRE.in.favorite, {song: job.catalog}); } catch { request = null; }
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

export function onAppleFavorite(p) {
 const m = cleanFavorite(p), job = FAV.sent;
 if (!m || !job || m.request !== job.request) return;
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
function done(job, result) {
 const g = job.group;
 if (result === 'added') g.added++;
 else if (result && stillLiked(job)) {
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
  toast(text, () => { for (const job of back) keep(job); }, undefined, 'Keep in Banana');
 } else if (g.unsure.length) {
  const again = [...g.unsure, ...g.unsent];
  const text = single ? 'Liked in Banana. Apple Music did not confirm it.'
   : 'Your likes stay in Banana. Apple Music did not confirm ' + plural(g.unsure.length, 'song', 'songs') + (g.kept ? ', and ' + plural(g.kept, 'song was', 'songs were') + ' not sent.' : '.');
  if (g.session !== session()) { toast(text); return; }
  toast(text, () => { if (g.session !== session() || !sendLikes(again)) toast('Nothing was sent, because the connection to Apple Music changed.'); }, undefined, 'Try again');
 } else if (g.kept) {
  toast(g.why === 'tooMany' ? plural(g.kept, 'song is', 'songs are') + ' liked in Banana only. Up to ' + FAVORITES_WAITING + ' likes go to Apple Music at a time.' : g.why === 'notListed'
   ? n(g.kept, 'Liked in Banana only. To add it to Apple Music, find the song in search and like it there.', ' are liked in Banana only.')
   : n(g.kept, 'Liked in Banana only. Apple Music isn\'t connected.', ' are liked in Banana only.'));
 } else if (!g.quiet) toast(single ? 'Added to Liked songs and your Apple Music favorites' : 'Added ' + plural(g.added, 'song', 'songs') + ' to your Apple Music favorites');
}

export function resetFavorites() {
 if (FAV.sent) clearTimeout(FAV.sent.timer);
 clearTimeout(FAV.timer);
 FAV.waiting = []; FAV.sent = null; FAV.timer = 0;
}
