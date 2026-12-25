import {AM} from './appleArtistMotion.js';
import {hasOp, send} from './host.js';
import {artPath} from './logic/clean.js';
import {route} from './router.js';
import {H} from './state.js';
import {artArrived, artBroken} from './ui/art.js';
import {renderView} from './views/index.js';

/* ---------- The picture at the top of a Spotify or SoundCloud artist page ----------
   Apple's video, else Apple's banner, else the service's own banner, else none (the round picture). Apple's logo stands in
   for the name on whichever of them shows.
   Apple is asked only while the listener's choice is on (`appleArtistLook` in the settings: null until they have answered,
   and not there at all in a Banana that has no Apple part). The page sends the artist's name and songs, and the host answers
   {request} alone when Apple has nothing, isn't sure whose it is or can't be reached, and also when a newer page was opened
   or the look took too long. So "nothing" holds for this visit only, and the next one asks again:
     artistLook {source, artist, name, songs: [{title, durationMs?}], verified?}   →  artistLook {request, banner?, logo?, motion}
     artistLookMotion {request?, wide, still}   →  artistLookMotion {request, still?, video?}   (appleArtistMotion.js)
   Nothing on the page may jump: for HOLD_MS after it opens the header's place stays empty, and after that the page shows what
   it has. What comes later fades over it once (views/artistHeader.js), and Apple's picture never gives way to the service's. */

export const HOLD_MS = 1000;
const KEPT = 24;
/* The host matches an artist by two songs at least, so a page with fewer has nothing to ask. */
const MIN_SONGS = 2, MAX_SONGS = 20, MAX_TEXT = 200;

/* `visit` is the time the page on screen was opened: a route is a new object each time one is opened. */
export const LK = {looks: new Map(), visit: null};

export const lookSetting = () => H.settings?.appleArtistLook;
export const lookOn = () => lookSetting() === true && hasOp('artistLook');
/* Nobody has answered yet, and this Banana can ask Apple. */
export const lookQuestion = () => lookSetting() === null && hasOp('artistLook') && hasOp('setSetting');
export function setArtistLook(on) { return send('setSetting', {key: 'appleArtistLook', value: on === true}); }

const keyOf = (source, ref) => source + '\u0000' + ref;
const text = v => typeof v === 'string' && v.trim() && v.trim().length <= MAX_TEXT ? v.trim() : '';

/* The artist page on screen, as `source` and the reference the host knows it by, or null. */
function shownArtist() {
 if (route.name === 'spotifyArtist') return {source: 'spotify', ref: 'spotify:artist:' + route.id};
 return route.name === 'scArtist' ? {source: 'soundcloud', ref: route.id} : null;
}

function visit(now) {
 if (LK.visit?.route !== route) {
  clearTimeout(LK.visit?.timer);
  LK.visit = {route, until: now + HOLD_MS, timer: 0, asked: false};
 }
 return LK.visit;
}
/* Draws the page again once its header has waited long enough. */
function endHold(at, now) {
 if (at.timer) return;
 at.timer = setTimeout(() => { at.timer = 0; if (LK.visit === at && route === at.route) renderView({keepFocus: true}); }, Math.max(0, at.until - now) + 5);
 at.timer.unref?.();
}

const empty = look => !look.motion && !look.banner && !look.logo;
const broken = look => (look.banner && artBroken(look.banner)) || (look.logo && artBroken(look.logo));

function ask(source, ref, entry) {
 const name = text(entry.artist.name);
 const songs = entry.tracks.flatMap(t => {
  const title = text(t?.title), ms = t?.durationMs;
  return title ? [{title, ...(Number.isSafeInteger(ms) && ms > 0 ? {durationMs: ms} : {})}] : [];
 }).slice(0, MAX_SONGS);
 const key = keyOf(source, ref), old = LK.looks.get(key);
 // `verified` is the mark the add-on read from the service itself, never something worked out here: anybody can take a name.
 const request = name && songs.length >= MIN_SONGS ? send('artistLook', {source, artist: ref, name, songs, ...(entry.artist.verified === true ? {verified: true} : {})}) : null;
 const look = {key, request, state: Number.isSafeInteger(request) ? 'waiting' : 'done', motion: false, banner: undefined, logo: undefined, shown: old?.shown === true};
 LK.looks.delete(key); LK.looks.set(key, look);
 while (LK.looks.size > KEPT) LK.looks.delete(LK.looks.keys().next().value);
 return look;
}

/* What the host knows of this artist, asked for once on each visit unless a full answer is held. A question from an earlier
   visit is asked again too: the host may have given it up for the page that came in between. */
function lookOf(source, ref, entry, at) {
 if (!lookOn()) return null;
 const look = LK.looks.get(keyOf(source, ref));
 if (look && at.asked) return look;
 at.asked = true;
 return !look || look.state === 'waiting' || empty(look) || broken(look) ? ask(source, ref, entry) : look;
}

/* The place of the service's own banner among an artist answer's pictures: after its releases. */
export const bannerIndex = entry => entry.artist?.banner === true ? 1 + (entry.tracks || []).length + (entry.collections || []).length : -1;

/* The header of the artist page on screen, whose `entry` has loaded:
     mode    'hold' (its place, still empty), 'motion', 'banner' or 'plain' (the round picture)
     from    whose picture it is, 'apple' or 'own'
     banner  the picture's path (mode 'banner')
     logo    Apple's logo
     roomy   a plain header that may have waited or may still give way to a picture, which has a wide one's height */
export function headerLook(source, ref, entry, now = performance.now()) {
 const at = visit(now), look = lookOf(source, ref, entry, at), held = now < at.until;
 const ownAt = bannerIndex(entry), own = ownAt < 0 ? undefined : artPath(entry.art?.[ownAt]);
 const logo = look?.logo && !artBroken(look.logo) ? look.logo : undefined, roomy = !!look || ownAt >= 0 || lookQuestion();
 const apple = head => { look.shown = true; return {from: 'apple', logo, roomy, ...head}; };
 const wait = () => { endHold(at, now); return {mode: 'hold', roomy}; };
 if (look?.motion && !(AM.artist === look.key && AM.failed)) {
  // The still frame is here, or this artist's video was on screen before: nothing else may take its place.
  if (AM.artist === look.key && (AM.still || AM.video)) return apple({mode: 'motion'});
  if (held) return wait();
  if (look.shown) return apple({mode: 'motion'});
 } else if (look?.banner && !artBroken(look.banner)) return apple({mode: 'banner', banner: look.banner});
 if (look?.state === 'waiting' && held) return wait();
 if (own && !artBroken(own)) return {mode: 'banner', from: 'own', banner: own, logo, roomy};
 if (ownAt >= 0 && !own && held) return wait();
 return {mode: 'plain', logo, roomy};
}

/* The video of the artist on screen for appleArtistMotion.js, or null when Apple has none for this page. */
export function lookMotion() {
 const at = shownArtist(), look = at && lookOn() ? LK.looks.get(keyOf(at.source, at.ref)) : null;
 if (!look || look.state !== 'done' || !look.motion) return null;
 return {
  key: look.key, state: 'done', motion: true,
  ask: want => send('artistLookMotion', {request: look.request, ...want}),
  drop: () => send('artistLookMotion', {wide: false, still: false})
 };
}

const record = p => !!p && typeof p === 'object' && !Array.isArray(p);
/* The host's answer for an artist. True when it changed the page on screen. */
export function onArtistLook(p) {
 if (!record(p) || !Number.isSafeInteger(p.request) || !lookOn()) return false;
 const look = [...LK.looks.values()].find(one => one.request === p.request);
 if (!look || look.state !== 'waiting') return false;
 look.state = 'done';
 look.motion = p.motion === true;
 look.banner = artPath(p.banner); look.logo = artPath(p.logo);
 for (const path of [look.banner, look.logo]) if (path) artArrived(path);
 const at = shownArtist();
 return !!at && keyOf(at.source, at.ref) === look.key;
}

/* The listener's choice changed. Off, everything of Apple's leaves the page and its memory. On, the artist on screen is
   asked for now. */
export function lookSettingChanged() {
 if (!lookOn()) LK.looks.clear();
 if (LK.visit) LK.visit.asked = false;
 if (shownArtist()) renderView({keepFocus: true});
}
