// The header of a Spotify or SoundCloud artist page: whose picture it shows, how long it waits, and that nothing goes to the
// host about Apple before the listener has said yes. The host data here is made up.
import test, {beforeEach} from 'node:test';
import assert from 'node:assert/strict';
import {installEnv} from './env.mjs';

const env = installEnv();
const {onAddons, resetAddons} = await import('../../ui/js/addons.js');
const {AM, syncArtistMotion} = await import('../../ui/js/appleArtistMotion.js');
const {HOLD_MS, LK, headerLook, lookQuestion} = await import('../../ui/js/artistLook.js');
const {onBridge} = await import('../../ui/js/host.js');
const {setRoute} = await import('../../ui/js/router.js');
const {H} = await import('../../ui/js/state.js');
const {markArtBroken} = await import('../../ui/js/ui/art.js');
const {viewScArtist} = await import('../../ui/js/views/scArtist.js');
const {HEAD_FADE_MS, fadeHeader} = await import('../../ui/js/views/artistHeader.js');
const {viewSpotifyArtist} = await import('../../ui/js/views/spotify.js');
const {providerArtistState} = await import('../../ui/js/addons.js');

const LINK = 'https://soundcloud.com/someone', BAND = '0OdUWJ0sBjDrqHygGUXeCF';
const art = (n, type = 'jpg') => '/art/' + String(n).padStart(32, '0') + '.' + type;
const video = '/media/' + '7'.repeat(32) + '.mp4';
const settings = look => onBridge({op: 'settings', payload: {mode: 'local', keepInTray: true, mediaKeys: true, volume: 50, muted: false, folders: [], scan: {state: 'idle', songs: 0, skipped: {}}, ...(look === undefined ? {} : {appleArtistLook: look})}});
const addon = (source, extra) => ({id: source, name: source, version: '1.0.0', kind: 'provider', source, official: true, capabilities: ['search', 'browse', 'account'], state: 'on', ...extra});
const track = i => ({identity: {soundCloud: LINK + '/s' + i}, title: 'Song ' + i, artist: 'Someone', album: null, durationMs: 180000 + i});

let id = 1000, asked;
const calls = op => asked.filter(call => call[0] === op).map(call => call[1]);
for (const op of ['providerArtist', 'artistLook', 'artistLookMotion', 'setSetting']) window.banana[op] = payload => { asked.push([op, payload]); return ++id; };

/* Opens the page and gives it the service's own answer: two songs, and a banner when `banner`. */
function open({look, banner = false, verified, name = 'Someone', songs = 2} = {}) {
 settings(look);
 onAddons({addons: [addon('soundcloud')]});
 setRoute({name: 'scArtist', id: LINK});
 viewScArtist(LINK);
 onBridge({op: 'providerArtist', payload: {source: 'soundcloud', query_id: id, failed: false,
  artist: {id: 'soundcloud:users:1', name, permalink: LINK, ...(banner ? {banner: true} : {}), ...(verified ? {verified} : {})}, tracks: [track(1), track(2)].slice(0, songs), collections: []}});
 return providerArtistState('soundcloud', LINK);
}
const answered = () => providerArtistState('soundcloud', LINK).answered;
const ownBanner = (path = art(9, 'webp')) => onBridge({op: 'providerBrowseArt', payload: {source: 'soundcloud', query_id: answered(), covers: [{index: 3, art_url: path}]}});
const lookId = () => [...LK.looks.values()].at(-1).request;
const answer = payload => onBridge({op: 'artistLook', payload: {request: lookId(), ...payload}});
const over = () => { LK.visit.until = performance.now() - 1; };
const mode = () => { const head = headerLook('soundcloud', LINK, providerArtistState('soundcloud', LINK)); return [head.mode, head.from].filter(Boolean).join(' '); };

beforeEach(() => {
 asked = [];
 setRoute({name: 'home'});
 syncArtistMotion({});
 LK.looks.clear(); LK.visit = null;
 resetAddons();
 H.settings = null;
 asked = [];
});

test('nothing is asked of the host until the listener says yes, and a Banana without the Apple part never asks', () => {
 for (const look of [undefined, null, false]) {
  open({look});
  const html = viewScArtist(LINK);
  assert.deepEqual(calls('artistLook'), [], String(look));
  assert.equal(html.includes('class="lookask"'), look === null);
  assert.equal(lookQuestion(), look === null);
  assert.match(html, /<h1>Someone<\/h1>/);
  resetAddons(); LK.visit = null;
 }
});

test('yes sends the name and the songs of the artist on screen, once a visit, and the question goes', () => {
 open({look: true, verified: true});
 const html = viewScArtist(LINK);
 viewScArtist(LINK);
 assert.deepEqual(calls('artistLook'), [{source: 'soundcloud', artist: LINK, name: 'Someone', songs: [{title: 'Song 1', durationMs: 180001}, {title: 'Song 2', durationMs: 180002}], verified: true}]);
 assert.doesNotMatch(html, /lookask/);
});

test('verified goes to the host only as the service\'s own mark, and a page with one song asks nothing', () => {
 for (const verified of [undefined, false, 'true', 1]) {
  open({look: true, verified, name: 'Someone Official \u2713 (verified)'});
  viewScArtist(LINK);
  assert.equal('verified' in calls('artistLook').at(-1), false, String(verified));
  resetAddons(); LK.visit = null; LK.looks.clear();
 }
 asked = [];
 open({look: true, verified: true, songs: 1});
 viewScArtist(LINK);
 assert.deepEqual(calls('artistLook'), []);
 assert.equal(mode(), 'plain', 'so there is nothing to wait for');
});

test('nothing holds for one visit: the next one asks again, also when the first question was still open', () => {
 open({look: true});
 viewScArtist(LINK);
 answer({});
 viewScArtist(LINK);
 assert.equal(calls('artistLook').length, 1, 'not twice on one visit');
 const visit = () => { setRoute({name: 'home'}); setRoute({name: 'scArtist', id: LINK}); viewScArtist(LINK); };
 visit();
 assert.equal(calls('artistLook').length, 2);
 // Left before the answer and opened again: the host gave the old question up, and that answer is not the new one's.
 const old = lookId();
 visit();
 assert.equal(calls('artistLook').length, 3);
 onBridge({op: 'artistLook', payload: {request: old}});
 assert.equal(mode(), 'hold');
 answer({banner: art(1)});
 assert.equal(mode(), 'banner apple');
 visit();
 assert.equal(calls('artistLook').length, 3, 'a full answer is kept');
 assert.equal(mode(), 'banner apple');
});

test('the place of the header stays empty for a moment, then the page shows what it has', () => {
 open({look: true});
 const held = viewScArtist(LINK);
 // Only the heading is there, and the songs are not held up.
 assert.match(held, /<div class="arthead roomy"[^>]*><h1 class="sr">Someone<\/h1><\/div>/);
 assert.match(held, /Song 1/);
 over();
 const shown = viewScArtist(LINK);
 assert.match(shown, /class="arthead roomy"/);
 assert.match(shown, /class="art avatar"/);
 assert.ok(HOLD_MS <= 1500);
});

test('Apple comes first, whichever arrives first, and never gives way again', () => {
 open({look: true, banner: true});
 viewScArtist(LINK);
 ownBanner();
 assert.equal(mode(), 'hold', 'Apple may still answer');
 answer({banner: art(1), logo: art(2, 'png')});
 assert.equal(mode(), 'banner apple');
 over();
 assert.equal(mode(), 'banner apple');
 const html = viewScArtist(LINK);
 assert.match(html, new RegExp('class="heromedia"[^>]*>.*' + art(1).replace('.', '\\.')));
 assert.match(html, /<h1><span class="sr">Someone<\/span><span class="wordmark"/);
 assert.doesNotMatch(html, /class="art avatar"/);
});

test('a late Apple answer takes over from the service\'s own banner', () => {
 open({look: true, banner: true});
 viewScArtist(LINK);
 ownBanner();
 over();
 assert.equal(mode(), 'banner own');
 answer({banner: art(1)});
 assert.equal(mode(), 'banner apple');
});

test('an answer with nothing leaves the service\'s own banner, or the page as it was', () => {
 open({look: true, banner: true});
 viewScArtist(LINK);
 answer({});
 assert.equal(mode(), 'hold', 'its own banner is still on the way');
 ownBanner();
 assert.equal(mode(), 'banner own');
 LK.visit = null; resetAddons();
 open({look: true});
 viewScArtist(LINK);
 answer({});
 assert.equal(mode(), 'plain', 'nothing left to wait for');
});

test('Apple\'s logo sits on the service\'s own banner', () => {
 open({look: true, banner: true});
 viewScArtist(LINK);
 ownBanner();
 answer({logo: art(2, 'png')});
 assert.equal(mode(), 'banner own');
 assert.match(viewScArtist(LINK), /class="wordmark"/);
});

test('the service\'s own banner needs no yes, and one that never comes leaves the round picture', () => {
 open({look: false, banner: true});
 assert.equal(mode(), 'hold');
 over();
 assert.equal(mode(), 'plain');
 ownBanner();
 assert.equal(mode(), 'banner own');
 markArtBroken(art(9, 'webp'));
 assert.equal(mode(), 'plain');
 assert.deepEqual(calls('artistLook'), []);
});

test('the video: its first picture ends the wait, one that cannot be had gives the page back, and leaving drops it', () => {
 const view = {querySelector: () => null};
 open({look: true, banner: true});
 viewScArtist(LINK);
 ownBanner();
 answer({motion: true});
 syncArtistMotion({querySelector: s => s === '.arthead' ? {clientWidth: 1200, querySelector: () => null} : null});
 const motion = calls('artistLookMotion');
 assert.deepEqual(motion, [{request: lookId(), wide: false, still: false}]);
 assert.equal(mode(), 'hold');
 over();
 assert.equal(mode(), 'banner own', 'the video is late');
 onBridge({op: 'artistLookMotion', payload: {request: AM.request, still: art(4)}});
 assert.equal(mode(), 'motion apple');
 onBridge({op: 'artistLookMotion', payload: {request: AM.request, still: art(4), video}});
 const html = viewScArtist(LINK);
 assert.match(html, /class="arthead wide motion"/);
 assert.match(html, /class="motionslot"/);
 setRoute({name: 'home'});
 syncArtistMotion(view);
 assert.deepEqual(calls('artistLookMotion').at(-1), {wide: false, still: false});
 // The next visit: Apple's picture was shown here, so nothing else is shown in its place while it loads again.
 setRoute({name: 'scArtist', id: LINK});
 viewScArtist(LINK);
 over();
 assert.equal(mode(), 'motion apple');
 syncArtistMotion({querySelector: s => s === '.arthead' ? {clientWidth: 1200, querySelector: () => null} : null});
 onBridge({op: 'artistLookMotion', payload: {request: AM.request}});
 assert.equal(mode(), 'banner own');
});

test('no turns everything of Apple\'s off at once, and an answer from before is not taken', () => {
 open({look: true, banner: true});
 viewScArtist(LINK);
 ownBanner();
 const request = lookId();
 answer({banner: art(1), logo: art(2, 'png')});
 assert.equal(mode(), 'banner apple');
 settings(false);
 assert.equal(mode(), 'banner own');
 assert.doesNotMatch(viewScArtist(LINK), /wordmark/);
 onBridge({op: 'artistLook', payload: {request, banner: art(1)}});
 assert.equal(mode(), 'banner own');
});

test('only the app\'s own picture paths are drawn, and only the answer that was asked for counts', () => {
 open({look: true});
 viewScArtist(LINK);
 onBridge({op: 'artistLook', payload: {request: lookId() + 1, banner: art(1)}});
 over();
 assert.equal(mode(), 'plain');
 answer({banner: 'https://evil.test/a.jpg', logo: '"><img src=x>'});
 assert.equal(mode(), 'plain');
 for (const bad of [null, 'x', [], {}, {request: 'x'}]) onBridge({op: 'artistLook', payload: bad});
 assert.equal(mode(), 'plain');
});

test('a Spotify page has the same header, with its Follow button', () => {
 settings(true);
 onAddons({addons: [addon('spotify', {account: {state: 'signedIn', display: 'someone'}})]});
 setRoute({name: 'spotifyArtist', id: BAND});
 viewSpotifyArtist(BAND);
 onBridge({op: 'providerArtist', payload: {source: 'spotify', query_id: id, failed: false,
  artist: {id: 'spotify:artist:' + BAND, name: 'Band', permalink: 'https://open.spotify.com/artist/' + BAND},
  tracks: [{identity: {addon: {source: 'spotify', id: 'spotify:track:2TpxZ7JUBn3uw46aR7qd6V'}}, title: 'One', artist: 'Band', album: 'First', durationMs: 200000},
   {identity: {addon: {source: 'spotify', id: 'spotify:track:3TpxZ7JUBn3uw46aR7qd6V'}}, title: 'Two', artist: 'Band', album: 'First', durationMs: 210000}], credits: [[], []], collections: []}});
 viewSpotifyArtist(BAND);
 assert.deepEqual(calls('artistLook'), [{source: 'spotify', artist: 'spotify:artist:' + BAND, name: 'Band', songs: [{title: 'One', durationMs: 200000}, {title: 'Two', durationMs: 210000}]}]);
 answer({banner: art(1), logo: art(2, 'png')});
 const html = viewSpotifyArtist(BAND);
 assert.match(html, /class="arthead wide"[^>]*data-artist-source="spotify"/);
 assert.match(html, /class="heroline"><h1>.*wordmark.*data-act="follow"/s);
});

/* As much of a header as a fade touches. */
function header(look, cls, filled = true) {
 const classes = new Set(['arthead', ...cls]), style = {};
 return {
  dataset: {look}, children: [], gone: false, attrs: {}, inert: false, classes,
  classList: {add: (...names) => names.forEach(n => classes.add(n)), remove: (...names) => names.forEach(n => classes.delete(n)), contains: n => classes.has(n)},
  style: {setProperty(k, v) { style[k] = v; }, removeProperty(k) { delete style[k]; }, all: style},
  querySelector: s => s === '.artacts' && filled ? {} : null, querySelectorAll: () => [],
  setAttribute(k, v) { this.attrs[k] = v; }, removeAttribute() {}, addEventListener(name, f) { this.ended = f; },
  append(node) { this.children.push(node); }, remove() { this.gone = true; }
 };
}
const shown = head => ({querySelector: () => head});

test('a header that changes fades over once, and the old one goes even while it was still coming in', () => {
 setRoute({name: 'scArtist', id: LINK});
 const hold = header(LINK + ' hold', ['roomy'], false), plain = header(LINK + ' plain', ['roomy']);
 fadeHeader(shown(plain), hold, 1000);
 assert.ok(plain.classes.has('arriving'), 'nothing was there, so the new one only comes in');
 assert.equal(plain.children.length, 0);
 const wide = header(LINK + ' banner apple', ['wide']);
 fadeHeader(shown(wide), plain, 1200);
 assert.deepEqual(wide.children, [plain]);
 assert.ok(plain.classes.has('leaving') && !plain.classes.has('arriving'));
 assert.equal(plain.style.all['--since'], undefined);
 assert.ok(plain.inert && plain.attrs['aria-hidden'] === 'true');
 assert.ok(wide.classes.has('swapping'), 'the name moves, so it waits for the old one to go');
 // The page is drawn again on the way: the same fade goes on, and it is over when its time is.
 const again = header(LINK + ' banner apple', ['wide']);
 fadeHeader(shown(again), wide, 1300);
 assert.equal(again.style.all['--since'], '-100ms');
 assert.deepEqual(again.children, [plain]);
 const later = header(LINK + ' banner apple', ['wide']);
 fadeHeader(shown(later), again, 1200 + HEAD_FADE_MS);
 assert.equal(later.children.length, 0);
});

test('another artist\'s header, or another page, does not fade over', () => {
 setRoute({name: 'scArtist', id: LINK});
 const other = header('https://soundcloud.com/other plain', ['roomy']), wide = header(LINK + ' banner own', ['wide']);
 fadeHeader(shown(wide), other, 5000);
 assert.equal(wide.children.length, 0);
 setRoute({name: 'home'});
 fadeHeader(shown(wide), header(LINK + ' plain', ['roomy']), 5000);
 assert.equal(wide.children.length, 0);
});
