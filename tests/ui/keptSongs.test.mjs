// A Spotify song that Recently played kept from an earlier run comes back with no add-on answer behind it, and the host
// plays an add-on song only once an add-on named it. Pressing it asks its add-on for that one song first, then plays the
// add-on's song; nothing is asked at start, and a song an answer named since plays at once.
import test from 'node:test';
import assert from 'node:assert/strict';
import {registerHooks} from 'node:module';
import {installEnv, localLibrary} from './env.mjs';

const env = installEnv();
const {RECENT_SONGS} = await import('../../ui/js/logic/recentSongs.js');
RECENT_SONGS.on = true;
// Each restart loads a fresh state.js whose saved.js answers like the desktop app does (as in recentSongs.test.mjs).
const runs = [];
registerHooks({
 resolve(specifier, context, next) {
  const found = next(specifier, context), run = /[?]run=(\d+)$/.exec(context.parentURL || '');
  return run && specifier === './saved.js' ? {...found, url: found.url + '?run=' + run[1]} : found;
 },
 load(url, context, next) {
  const run = /saved\.js[?]run=(\d+)$/.exec(url);
  if (!run) return next(url, context);
  return {format: 'module', shortCircuit: true, source: 'export const SAVED = ' + JSON.stringify(runs[+run[1]]) + ';'};
 }
});
const restart = data => { runs.push({state: 'loaded', data, earlier: true}); return import('../../ui/js/state.js?run=' + (runs.length - 1)); };

const {onBridge} = await import('../../ui/js/host.js');
const {resetAddons} = await import('../../ui/js/addons.js');
const {A} = await import('../../ui/js/host/commands.js');
const {resetKeptLookups} = await import('../../ui/js/keptSongs.js');
const {Lib, loadLibrary, song, songFromMeta, store} = await import('../../ui/js/state.js');
const {identKey} = await import('../../ui/js/logic/clean.js');

const REF = 'spotify:track:' + 'K'.repeat(22);
const KEPT = {spotify: REF, title: 'Long Road 3', artist: 'Paper Lanterns', album: 'Quiet Fire', durationMs: 180000};
const spotify = {
 id: 'spotify-librespot', name: 'Spotify (unofficial)', version: '0.2.0', kind: 'provider', source: 'spotify', official: true,
 capabilities: ['search', 'resolve', 'browse', 'account', 'play'], disclaimer: 'Unofficial.', state: 'on',
 account: {state: 'signedIn', display: 'a'}
};
const track = (title = KEPT.title) => ({identity: {addon: {source: 'spotify', id: REF}}, title, artist: KEPT.artist, album: KEPT.album, durationMs: 180000});
// The host's bridge numbers each message; a lookup's answer carries that number.
let next = 70;
window.banana.providerLookup = payload => { env.calls.push(['providerLookup', payload]); return ++next; };
const lookups = () => env.calls.filter(([op]) => op === 'providerLookup').map(([, payload]) => payload);
const playNows = () => env.calls.filter(([op]) => op === 'playNow').map(([, payload]) => payload.track);
const answer = payload => onBridge({op: 'providerLookup', payload: {source: 'spotify', query_id: next, ...payload}});

async function kept() {
 resetAddons();
 resetKeptLookups();
 loadLibrary(localLibrary([{id: 'al.one', size: 2}]));
 onBridge({op: 'addons', payload: {addons: [spotify]}});
 // A restart marks the kept song; the page's own state.js gets the same song as restoreRecent leaves it.
 const again = await restart({settings: {keepRecent: true}, recentSongs: [KEPT]});
 assert.equal(again.song(again.store.recent[0]).kept, true, 'no add-on has named it in this run');
 const id = songFromMeta(track());
 Object.assign(song(id), {kept: true, playedBefore: true});
 store.recent = [id];
 env.take();
 return id;
}

test('pressing a kept Spotify song asks its add-on for that one song, then plays the add-on\'s song', async () => {
 const id = await kept();
 assert.deepEqual(lookups(), [], 'nothing is asked before it is pressed');
 A.playSong(id);
 assert.deepEqual(lookups(), [{source: 'spotify', ref: REF}]);
 assert.deepEqual(playNows(), [], 'it waits for the answer');
 A.playSong(id);
 assert.equal(lookups().length, 1, 'a second press waits for the same answer');
 answer({track: track('Long Road 3 (Remastered)'), problem: null});
 assert.equal(playNows().length, 1);
 assert.equal(playNows()[0].identity.spotify ?? playNows()[0].identity.addon?.id, REF);
 assert.equal(song(id).kept, undefined, 'found: it plays at once from now on');
 env.take();
 A.playSong(id);
 assert.deepEqual(lookups(), [], 'no second lookup');
 assert.equal(playNows().length, 1);
});

test('a kept song that an answer named since plays at once', async () => {
 const id = await kept();
 assert.equal(songFromMeta(track()), id, 'Home or a search gave the same song');
 assert.equal(song(id).kept, undefined);
 A.playSong(id);
 assert.deepEqual(lookups(), []);
 assert.equal(playNows().length, 1);
});

test('a lookup that finds nothing says why in a calm line and plays nothing', async () => {
 const lines = {
  rateLimited: 'Spotify asked Banana to slow down. Try again in a few minutes.',
  signedOut: 'Sign in to Spotify in Settings to play this song.',
  off: 'Turn on the Spotify add-on in Settings to play this song.',
  notFound: 'This song can\'t play here.',
  offline: 'Couldn\'t reach Spotify. Check your connection.',
  timedOut: 'Spotify didn\'t answer in time. Try again.'
 };
 for (const [problem, line] of Object.entries(lines)) {
  const id = await kept();
  A.playSong(id);
  answer({track: null, problem});
  assert.deepEqual(playNows(), [], problem);
  const shown = env.el('#toast').innerHTML.replace(/&#39;|&#x27;|&apos;/g, '\'');
  assert.ok(shown.includes(line), problem + ': ' + shown);
  assert.equal(song(id).kept, true, problem + ': the next press asks again');
 }
 // An answer to a lookup the page never sent changes nothing.
 const id = await kept();
 onBridge({op: 'providerLookup', payload: {source: 'spotify', query_id: 9999, track: track(), problem: null}});
 assert.deepEqual(playNows(), []);
 assert.equal(song(id).kept, true);
});

// ---------- Apple Music ----------
let nextApple = 300;
window.banana.appleSearch = payload => { env.calls.push(['appleSearch', payload]); return ++nextApple; };
const appleSearches = () => env.calls.filter(([op]) => op === 'appleSearch').map(([, payload]) => payload.query);
const appleTrack = (catalog, title = 'Ivy') => ({identity: {catalog}, libraryId: null, title, artist: 'Frank Ocean', album: 'Blonde', durationMs: 249000});
const appleResults = tracks => onBridge({op: 'appleSearchResults', payload: {query_id: nextApple, tracks}});

async function keptApple(catalog) {
 resetKeptLookups();
 const again = await restart({settings: {keepRecent: true}, recentSongs: [{apple: catalog, title: 'Ivy', artist: 'Frank Ocean', album: 'Blonde', durationMs: 249000}]});
 assert.equal(again.song(again.store.recent[0]).kept, true, 'kept, as a Spotify song');
 // The page's own state gets the same song as restoreRecent leaves it: a catalog song no Apple answer named yet.
 const id = 'appleLike:' + catalog;
 Lib.songs.set(id, {id, title: 'Ivy', artistName: 'Frank Ocean', albumName: 'Blonde', durationMs: 249000, identity: {catalog}, transient: true, apple: true, kept: true});
 Lib.byIdent.set(identKey({catalog}), id);
 env.take();
 return id;
}

test('a kept Apple Music song is found with one Apple search for its title and artist, then plays', async () => {
 onBridge({op: 'appleStatus', payload: {state: 'connected'}});
 const id = await keptApple('1440818839');
 A.playSong(id);
 assert.deepEqual(appleSearches(), ['Ivy Frank Ocean']);
 assert.deepEqual(playNows(), [], 'it waits for the search');
 A.playSong(id);
 assert.equal(appleSearches().length, 1, 'a second press waits for the same search');
 appleResults([appleTrack('1440818839')]);
 assert.equal(playNows().length, 1);
 assert.equal(playNows()[0].identity.catalog, '1440818839');
 assert.equal(song(id).kept, undefined);

 // Apple has the song no more under that number: nothing plays, a calm line says so.
 const gone = await keptApple('1111111111');
 A.playSong(gone);
 appleResults([appleTrack('2222222222', 'Ivy (Live)')]);
 assert.deepEqual(playNows(), [], 'nothing plays');
 assert.ok(env.el('#toast').innerHTML.replace(/&#39;/g, '\'').includes('This song can\'t play here.'));

 // Not connected to Apple Music: nothing is asked.
 onBridge({op: 'appleStatus', payload: {state: 'signedOut'}});
 const away = await keptApple('3333333333');
 A.playSong(away);
 assert.deepEqual(appleSearches(), []);
 assert.ok(env.el('#toast').innerHTML.includes('Sign in to Apple Music in Settings to play this song.'));
});

// ---------- What else the listener does meanwhile ----------
const OTHER_REF = 'spotify:track:' + 'M'.repeat(22);
const otherTrack = () => ({identity: {addon: {source: 'spotify', id: OTHER_REF}}, title: 'Other Song', artist: 'Someone', album: 'Else', durationMs: 180000});
const queued = op => env.calls.filter(([o]) => o === op).map(([, payload]) => payload);

test('a play the listener starts while a kept song is looked up wins, and the late answer plays nothing', async () => {
 const id = await kept();
 A.playSong(id);
 assert.equal(lookups().length, 1);
 const local = songFromMeta({identity: {local: 'l.' + 'c'.repeat(32)}, title: 'On this PC', artist: 'Me', durationMs: 1000});
 A.playSong(local);
 assert.equal(playNows().length, 1, 'the newer choice plays');
 answer({track: track(), problem: null});
 assert.equal(playNows().length, 1, 'the late answer cuts nothing off');
 assert.equal(song(id).kept, undefined, 'but the add-on named it, so it plays at once next time');
});

test('pressing a second kept song while the first is looked up asks for it once that answer is in, and only it plays', async () => {
 const id = await kept();
 const second = songFromMeta(otherTrack());
 Object.assign(song(second), {kept: true, playedBefore: true});
 env.take();
 A.playSong(id);
 A.playSong(second);
 assert.equal(lookups().length, 1, 'one lookup at a time');
 assert.equal(env.el('#toast').innerHTML.includes('didn'), false, 'no line that it took too long');
 answer({track: track(), problem: null});
 assert.deepEqual(playNows(), [], 'the first answer plays nothing: the listener chose the second');
 assert.deepEqual(lookups().map(l => l.ref), [REF, OTHER_REF]);
 answer({track: otherTrack(), problem: null});
 assert.equal(playNows().length, 1);
 assert.equal(playNows()[0].title, 'Other Song');
});

test('an answer with another song plays that one, and the pressed song still asks next time', async () => {
 const id = await kept();
 A.playSong(id);
 answer({track: otherTrack(), problem: null});
 assert.equal(playNows().length, 1);
 assert.equal(playNows()[0].title, 'Other Song', 'the song the add-on gave, which the host allowed');
 assert.equal(song(id).kept, true, 'the host still knows the pressed one by no answer');
 env.take();
 A.playSong(id);
 assert.equal(lookups().length, 1, 'asked again');
});

test('Play next and Add to queue of a kept song wait for the same lookup, and a later play does not drop them', async () => {
 const id = await kept();
 A.queueNext([id]);
 assert.equal(lookups().length, 1);
 assert.deepEqual(queued('playNext'), [], 'nothing is queued before the answer');
 const local = songFromMeta({identity: {local: 'l.' + 'd'.repeat(32)}, title: 'Meanwhile', artist: 'Me', durationMs: 1000});
 A.playSong(local);
 answer({track: track(), problem: null});
 assert.equal(queued('playNext').length, 1, 'queued once the add-on gave it');
 const second = await kept();
 A.addToQueue([second]);
 assert.equal(lookups().length, 1);
 answer({track: null, problem: 'notFound'});
 assert.deepEqual(queued('addToEnd'), []);
 assert.ok(env.el('#toast').innerHTML.replace(/&#39;/g, '\'').includes('This song can\'t play here.'));
});

test('a kept Apple song whose search ends unanswered can be pressed again, and the newest of two with the same words wins', async () => {
 onBridge({op: 'appleStatus', payload: {state: 'connected'}});
 const id = await keptApple('4444444444');
 A.playSong(id);
 assert.equal(appleSearches().length, 1);
 // Apple signs out while the search is out: the search is dropped, and the song says why.
 onBridge({op: 'appleStatus', payload: {state: 'signedOut'}});
 assert.ok(env.el('#toast').innerHTML.includes('Sign in to Apple Music in Settings to play this song.'));
 onBridge({op: 'appleStatus', payload: {state: 'connected'}});
 env.take();
 A.playSong(id);
 assert.equal(appleSearches().length, 1, 'asked again, not stuck');
 appleResults([appleTrack('4444444444')]);
 assert.equal(playNows().length, 1);

 // Two kept songs with the same title and artist: the second press retires the first search.
 const first = await keptApple('5555555555');
 const second = 'appleLike:6666666666';
 Lib.songs.set(second, {id: second, title: 'Ivy', artistName: 'Frank Ocean', albumName: 'Blonde', durationMs: 249000, identity: {catalog: '6666666666'}, transient: true, apple: true, kept: true});
 Lib.byIdent.set(identKey({catalog: '6666666666'}), second);
 A.playSong(first);
 A.playSong(second);
 assert.equal(appleSearches().length, 2);
 assert.equal(env.el('#toast').innerHTML.includes('didn'), false, 'the first one gave way, quietly');
 appleResults([appleTrack('5555555555'), appleTrack('6666666666')]);
 assert.deepEqual(playNows().map(t => t.identity.catalog), ['6666666666'], 'only the newest choice plays');
});
