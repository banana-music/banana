import {appleConnected, appleOn} from './apple.js';
import {appleArtistOf} from './appleArtist.js';
import {lookMotion} from './artistLook.js';
import {live, send} from './host.js';
import {WIRE, cleanArtistMotion} from './logic/appleWire.js';
import {motionReduced, whenMotionReduced} from './motion.js';
import {fsOpen} from './player/fullscreen.js';
import {route} from './router.js';

/* ---------- Apple's motion header ----------
   An artist page whose artist has one asks the host for it while it is on screen: the still frame first, then the clip,
   which the host holds in memory and drops when the page is left. The Apple Music page asks for its own artist, and a
   Spotify or SoundCloud page for the one Apple's catalog was matched with (artistLook.js). One silent looping video element is kept across redraws
   of the page, so a late cover never restarts it. It pauses when it is scrolled away, the window is hidden or the full
   screen player is over it. With reduced motion only the still frame is asked for and shown. */

export const AM = {artist: null, drop: null, request: null, still: undefined, video: undefined, failed: false, stillOnly: false, player: null, seen: true, watcher: null};

/* The page draws the motion header for this artist: Apple has one and the host has not said it cannot be had. */
export const showsMotion = entry => !!entry && entry.state === 'done' && !!entry.motion && !(AM.artist === entry.key && AM.failed);

function dropPlayer() {
 if (AM.watcher) { AM.watcher.disconnect(); AM.watcher = null; }
 const v = AM.player;
 AM.player = null; AM.seen = true;
 if (!v) return;
 v.pause(); v.removeAttribute('src'); v.load(); v.remove();
}

/* Plays only while someone can see it: the full screen player covers the page (player/fullscreen.js calls this). */
export function playMotion() {
 const v = AM.player;
 if (!v) return;
 if (AM.seen && !document.hidden && !fsOpen()) { const started = v.play(); if (started && started.catch) started.catch(() => {}); }
 else v.pause();
}

function ask({key, ask: request, drop}, head) {
 dropPlayer();
 const stillOnly = motionReduced();
 const width = ((head && head.clientWidth) || 0) * (globalThis.devicePixelRatio || 1);
 AM.artist = key; AM.drop = drop; AM.still = undefined; AM.video = undefined; AM.failed = false; AM.stillOnly = stillOnly;
 AM.request = request({wide: width > 1280, still: stillOnly});
}

function leave() {
 if (AM.artist === null) return;
 dropPlayer();
 const drop = AM.drop;
 AM.artist = null; AM.drop = null; AM.request = null; AM.still = undefined; AM.video = undefined; AM.failed = false;
 drop();
}

function mount(head) {
 const slot = head.querySelector('.motionslot');
 if (!slot || !AM.video || motionReduced()) return;
 let v = AM.player;
 if (!v) {
  // Turning reduced motion on drops the video at once and leaves the still frame.
  whenMotionReduced(dropPlayer);
  v = document.createElement('video');
  v.muted = true; v.loop = true; v.playsInline = true; v.disablePictureInPicture = true; v.tabIndex = -1;
  v.src = AM.video;
  AM.player = v;
 }
 slot.appendChild(v);
 if (typeof IntersectionObserver === 'function') {
  if (AM.watcher) AM.watcher.disconnect();
  AM.watcher = new IntersectionObserver(seen => { AM.seen = seen[seen.length - 1].isIntersecting; playMotion(); });
  AM.watcher.observe(slot);
 }
 playMotion();
}

const appleMotion = entry => entry && {
 key: entry.key, state: entry.state, motion: entry.motion,
 ask: want => send(WIRE.in.artistMotion, {[WIRE.field.artist]: entry.key, ...want}),
 drop: () => send(WIRE.in.artistMotion, {wide: false, still: false})
};

/* Run after every draw of the view: asks for the header of the artist page on screen, or lets go of it on any other page. */
export function syncArtistMotion(view) {
 if (!live) return;
 const apple = route.name === 'appleArtist', entry = apple ? appleOn() && appleConnected() ? appleMotion(appleArtistOf(route.id)) : null : lookMotion();
 // A Spotify or SoundCloud page shows another header until the still frame is here, so its header may not be this one yet.
 const head = entry && entry.motion && typeof view.querySelector === 'function' ? view.querySelector(apple ? '.arthead.motion' : '.arthead') : null;
 // A page still loading again (Try again, a new visit) keeps what it has until its answer says.
 if (entry && entry.state === 'loading' && AM.artist === entry.key) return;
 if (!showsMotion(entry)) { if (!(AM.artist !== null && entry && AM.artist === entry.key)) leave(); else dropPlayer(); return; }
 if (!head) return;
 if (AM.artist !== entry.key || (AM.stillOnly && !motionReduced())) { ask(entry, head); return; }
 mount(head);
}

/* True when the message changed what the page shows. */
export function onArtistMotion(p) {
 const m = cleanArtistMotion(p);
 if (!m || AM.artist === null || m.request !== AM.request) return false;
 AM.still = m.still; AM.video = m.video;
 AM.failed = !m.still && !m.video;
 return true;
}

if (typeof document !== 'undefined' && typeof document.addEventListener === 'function') document.addEventListener('visibilitychange', playMotion);
