import {AM} from '../appleArtistMotion.js';
import {headerLook, lookQuestion} from '../artistLook.js';
import {ARTIST_LOOK_LINES} from '../logic/appleText.js';
import {motionReduced} from '../motion.js';
import {route} from '../router.js';
import {artHtml} from '../ui/art.js';
import {esc} from '../ui/dom.js';

/* ---------- The header of an Apple Music, Spotify or SoundCloud artist page ----------
   Two forms. Wide: a video or a banner fills it edge to edge, with the name and the buttons at its bottom left. Plain: the
   round picture, the name and the buttons, one under the other. `hold` is the place of the header while its picture is still
   on the way: only the heading is there, for assistive technology and for focus.
     media    the picture of a wide header (motionMedia or bannerMedia), '' for a plain one
     logo     {art, token?} of Apple's wordmark, which stands in for the name
     avatar   the round picture; meta the line of facts; actions the buttons; status a line under them
     look     names what the header shows, so a change of it can be faded (fadeHeader) */
export function artistHeader({name, attrs = '', media = '', motion = false, hold = false, roomy = false, look = '', logo = null, avatar = '', meta = '', actions = '', status = ''}) {
 const open = cls => '<div class="arthead' + cls + '"' + (look ? ' data-look="' + esc(look) + '"' : '') + attrs + '>';
 if (hold) return open(' roomy') + '<h1 class="sr">' + esc(name) + '</h1></div>';
 // The wordmark replaces the typed name only inside a heading that still carries the name for assistive technology.
 const title = logo ? '<span class="sr">' + esc(name) + '</span><span class="wordmark" aria-hidden="true">' + artHtml(logo, '', {tint: false}) + '</span>' : esc(name);
 const heading = '<h1>' + title + '</h1>', facts = meta ? '<div class="artmeta">' + meta + '</div>' : '', acts = '<div class="artacts">' + actions + '</div>';
 if (!media) return open(roomy ? ' roomy' : '') + avatar + heading + facts + acts + status + '</div>';
 // In the wide header the buttons sit beside the name; in the plain one they sit under it.
 return open(' wide' + (motion ? ' motion' : '')) + media + '<div class="heroline">' + heading + acts + '</div>' + facts + status + '</div>';
}

/* The motion artwork: the still frame at once, and over it the place the video element is put (appleArtistMotion.js). */
export function motionMedia(key) {
 const still = AM.artist === key && AM.still ? '<img alt="" src="' + esc(AM.still) + '">' : '';
 return '<div class="heromedia" aria-hidden="true">' + still + '<div class="motionslot"></div></div>';
}
export function bannerMedia(src, cls = '') {
 const picture = src.art ? artHtml(src, 'heroart', {tint: false}) : '';
 return '<div class="heromedia' + cls + '" aria-hidden="true">' + picture + '</div>';
}

/* The header of a Spotify or SoundCloud page: Apple's picture, the service's own or none (artistLook.js). `parts` are the
   parts above that the page fills itself. */
export function serviceArtistHeader(source, ref, entry, parts) {
 const head = headerLook(source, ref, entry), key = source + '\u0000' + ref;
 const media = head.mode === 'motion' ? motionMedia(key) : head.mode === 'banner' ? bannerMedia({art: head.banner}, head.from === 'own' ? ' own' : '') : '';
 return {
  plain: head.mode === 'plain',
  html: artistHeader({...parts, media, motion: head.mode === 'motion', hold: head.mode === 'hold', roomy: head.roomy, logo: head.logo ? {art: head.logo} : null, look: [ref, head.mode, head.from, head.logo ? 'logo' : ''].join(' ')}) + questionHtml()
 };
}

/* Asked in the page until the listener has answered, and never again: may Banana ask Apple about the artists they open? */
function questionHtml() {
 if (!lookQuestion()) return '';
 const button = (act, label) => '<button class="btn ghost" data-act="' + act + '" data-fk="' + act + '">' + esc(label) + '</button>';
 return '<div class="lookask" role="group" aria-label="' + esc(ARTIST_LOOK_LINES.label) + '"><p>' + esc(ARTIST_LOOK_LINES.question) + '</p><div class="lookacts">' + button('artistLookYes', ARTIST_LOOK_LINES.yes) + button('artistLookNo', ARTIST_LOOK_LINES.no) + '</div></div>';
}

/* A header that shows something else than a moment ago fades over once: the old one lies on the new one and goes. The page
   may be drawn again meanwhile, so the fade goes on where it was. */
export const HEAD_FADE_MS = 420;
let fade = null;
/* The header on screen of a page whose picture may still change. */
export const shownHeader = v => (route.name === 'spotifyArtist' || route.name === 'scArtist') && typeof v.querySelector === 'function' ? v.querySelector('.arthead[data-look]') : null;
export function fadeHeader(v, old, now = performance.now()) {
 const head = shownHeader(v), artist = el => el.dataset.look.split(' ')[0];
 if (fade && (!head || fade.look !== head.dataset.look || now - fade.at >= HEAD_FADE_MS)) fade = null;
 if (head && old && old !== head && old.dataset.look !== head.dataset.look && artist(old) === artist(head)) fade = {node: old, look: head.dataset.look, at: now};
 if (!fade || motionReduced()) { fade = null; return; }
 const node = fade.node, since = -Math.round(now - fade.at) + 'ms';
 // Nothing to lie on top when the header's place was empty: the new one comes in.
 if (!node.querySelector('.artacts')) { head.classList.add('arriving'); head.style.animationDelay = since; return; }
 node.querySelector('.leaving')?.remove();
 node.classList.add('leaving');
 node.setAttribute('aria-hidden', 'true'); node.inert = true;
 node.style.animationDelay = since;
 // What finds the page's own parts by name must not find the old ones.
 for (const el of [node, ...node.querySelectorAll('[data-scart],[data-act],[data-fk],h1')]) for (const name of ['data-look', 'data-scart', 'data-act', 'data-fk', 'data-artist-name']) el.removeAttribute(name);
 node.querySelector('.motionslot')?.remove();
 node.addEventListener('animationend', () => node.remove(), {once: true});
 head.append(node);
}
