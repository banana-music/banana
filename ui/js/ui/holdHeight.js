import {isMacPlatform} from '../shortcuts.js';

/* On a Mac, `el` keeps its height until what is put in it now is laid out. #main and the player column of Full screen scroll and
   are size containers. When something leaves one, WebKit lays it out once without that and before it sees what came instead, so
   what is scrolled there is pulled up, a whole page to its top. Gives back what lets the height go. A drawing that fails before
   that lets it go as well, at its end. */
export function holdHeight(el) {
 if (!el || !isMacPlatform()) return () => {};
 // offsetHeight would round it, and a part of a pixel moves the end of the page.
 el.style.minHeight = getComputedStyle(el).height;
 void el.offsetHeight;
 let held = true;
 const release = () => { if (!held) return; held = false; void el.offsetHeight; el.style.minHeight = ''; };
 queueMicrotask(release);
 return release;
}
