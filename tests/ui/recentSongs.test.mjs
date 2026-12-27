// Recently played from every source, switched on: Home's Jump back in holds what played in Banana, from this PC, Apple
// Music, SoundCloud and Spotify, newest first and each song once, and it is back after a restart. Nothing is asked of a
// service for it. Settings, Playback can pause it and clear it.
import test from 'node:test';
import assert from 'node:assert/strict';
import {registerHooks} from 'node:module';
import {installEnv, localId, localLibrary, onMac} from './env.mjs';

const env = installEnv();
const {RECENT_KEEP, RECENT_SONGS, readRecentSongs, recentEntry} = await import('../../ui/js/logic/recentSongs.js');
RECENT_SONGS.on = true;
// Each restart loads a fresh state.js whose saved.js answers like the desktop app does (as in listenerData.test.mjs).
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
const restart = (data, state = 'loaded', earlier = true) => { runs.push({state, data, earlier}); return import('../../ui/js/state.js?run=' + (runs.length - 1)); };

const {onBridge, played} = await import('../../ui/js/host.js');
const {resetAddons} = await import('../../ui/js/addons.js');
const {Lib, clearRecent, listenerDocument, loadLibrary, song, songFromMeta, store} = await import('../../ui/js/state.js');
const {accountId, madeUpId} = await import('../../ui/js/logic/listenerData.js');
const {viewHome} = await import('../../ui/js/views/home.js');
const {sectionHtml} = await import('../../ui/js/views/settings.js');
const {setRoute} = await import('../../ui/js/router.js');
const {measureCols} = await import('../../ui/js/views/shared.js');
env.el('#view').clientWidth = 1340;
measureCols();

const LINK = 'https://soundcloud.com/inoqx/deafheaven';
const spotifyId = n => 'spotify:track:' + String(n).padStart(22, 'A');
const spotify = (account = {state: 'signedIn', display: 'a'}) => ({
 id: 'spotify-librespot', name: 'Spotify (unofficial)', version: '0.1.1', kind: 'provider', source: 'spotify', official: true,
 capabilities: ['search', 'resolve', 'browse', 'account', 'play'], disclaimer: 'Unofficial.', state: 'on', account
});
const addons = list => onBridge({op: 'addons', payload: {addons: list}});
const saved = () => listenerDocument(id => !madeUpId(id) && !accountId(id));
const spotifySong = n => songFromMeta({identity: {addon: {source: 'spotify', id: spotifyId(n)}}, title: 'Spotify ' + n, artist: 'Someone', album: 'Album ' + n, durationMs: 200000});
function scSong(id, link = LINK) {
 Lib.songs.set(id, {id, title: 'DEAFHEAVEN', artistName: 'inoqx', albumName: '', durationMs: 1000, identity: {soundCloud: link}, transient: true, sc: {link, sound: null}, art: '/art/' + '1'.repeat(32) + '.jpg'});
 return id;
}
function appleSong(id, catalog = '1440818839') {
 Lib.songs.set(id, {id, title: 'Ivy', artistName: 'Frank Ocean', albumName: 'Blonde', durationMs: 249000, identity: {catalog}, transient: true, apple: true, artToken: 'tok'});
 return id;
}
function start() {
 setRoute({name: 'home'});
 store.recent = [];
 store.settings.keepRecent = true;
 resetAddons();
 loadLibrary(localLibrary([{id: 'al.one', size: 3}]));
}

test('a song from every source joins Jump back in, newest first, and a song held twice by the page shows once', () => {
 start();
 const sp = spotifySong(1), sc = scSong('q1'), ap = appleSong('x-apple');
 for (const id of [localId(1), sp, sc, ap, localId(2)]) played(id);
 assert.deepEqual(store.recent, [localId(2), ap, sc, sp, localId(1)]);
 // The same SoundCloud song again, now held under another page id (a search row, a liked song): it moves up, once.
 played(scSong('scSearch:1'));
 assert.deepEqual(store.recent, ['scSearch:1', localId(2), ap, sp, localId(1)]);
 const home = viewHome();
 assert.match(home, /<h2>Jump back in<\/h2>/, 'service songs make it the row above every section');
 for (const id of ['scSearch:1', ap, sp, localId(2)]) assert.ok(home.includes('data-song="' + id + '"'), id);
 assert.equal(store.songPlays[ap] ?? 0, 0, 'play counts stay with songs on this PC');
});

test('local songs and service songs each keep their own 50', () => {
 start();
 for (let i = 1; i <= 3; i++) played(localId(i));
 for (let i = 1; i <= RECENT_KEEP + 5; i++) played(spotifySong(100 + i));
 assert.equal(store.recent.length, RECENT_KEEP + 3);
 assert.deepEqual(store.recent.slice(-3), [localId(3), localId(2), localId(1)], 'a long Spotify evening leaves the songs on this PC');
});

test('what is saved: a local song by its id, a service song by what plays it again and its card words, nothing else', () => {
 start();
 const sp = spotifySong(2), sc = scSong('q2'), ap = appleSong('x-apple2');
 for (const id of [localId(1), sp, sc, ap]) played(id);
 const doc = saved();
 assert.deepEqual(doc.recent, [localId(1)], '`recent` keeps the songs on this PC, as before');
 assert.deepEqual(doc.recentSongs, [
  {apple: '1440818839', title: 'Ivy', artist: 'Frank Ocean', album: 'Blonde', durationMs: 249000},
  {soundcloud: LINK, title: 'DEAFHEAVEN', artist: 'inoqx', durationMs: 1000},
  {spotify: spotifyId(2), title: 'Spotify 2', artist: 'Someone', album: 'Album 2', durationMs: 200000},
  localId(1)
 ]);
 assert.doesNotMatch(JSON.stringify(doc.recentSongs), /\/art\/|tok|x-apple|q2/, 'no cover, art token or id made up for this run');
});

test('after a restart the same songs are back in the same order, ready to play without asking any service', async () => {
 start();
 const sp = spotifySong(3), sc = scSong('q3'), ap = appleSong('x-apple3');
 for (const id of [localId(1), sp, sc, ap]) played(id);
 const again = await restart(saved());
 const back = again.store.recent.map(id => again.song(id));
 assert.equal(back.length, 4);
 assert.deepEqual(back.slice(0, 3).map(s => s.title), ['Ivy', 'DEAFHEAVEN', 'Spotify 3']);
 assert.equal(again.store.recent[3], localId(1));
 const [apple, sound, spot] = back;
 assert.deepEqual([apple.apple, apple.identity], [true, {catalog: '1440818839'}]);
 assert.deepEqual([sound.sc.link, sound.artistName], [LINK, 'inoqx']);
 assert.deepEqual([spot.identity, spot.service, spot.albumName], [{addon: {source: 'spotify', id: spotifyId(3)}}, 'spotify', 'Album 3']);
 assert.equal(spot.art, undefined, 'a Spotify cover is not saved, and none is asked for');
 // And saved again just as it came.
 assert.deepEqual(again.listenerDocument(id => !madeUpId(id) && !accountId(id)).recentSongs, saved().recentSongs);
});

test('a broken or foreign saved list is read without harm', () => {
 const keep = id => /^l\./.test(id);
 assert.equal(readRecentSongs({}, keep), null);
 const many = Array.from({length: RECENT_KEEP + 10}, (_, i) => ({spotify: spotifyId(i), title: 'S' + i}));
 assert.equal(readRecentSongs(many, keep).length, RECENT_KEEP);
 assert.deepEqual(readRecentSongs([
  'x1', 'apple:1', localId(1), localId(1),
  {apple: 'c006', title: 'Demo'}, {apple: '12', title: ''}, {apple: '12', title: ' A '.repeat(200), artist: 5},
  {soundcloud: 'https://soundcloud.com/a/sets/b', title: 'Set', artist: 'a'}, {soundcloud: 'https://evil.example/a/b', title: 'X', artist: 'a'},
  {soundcloud: LINK, title: 'No uploader'}, {spotify: 'spotify:album:' + 'A'.repeat(22), title: 'Album'}, [], null, 7
 ], keep), [localId(1), {apple: '12', title: ' A '.repeat(200).slice(0, 256).trim(), artist: '', album: '', durationMs: 0}]);
 assert.equal(recentEntry({title: 'Demo', apple: true, identity: {catalog: 'c006'}}), null, 'the demo is never kept');
 assert.equal(recentEntry({title: 'Row', service: 'spotify', identity: {spotify: 'abc'}}), null, 'nor a song of an account\'s own list');
});

test('with the service songs off, they show for this run only and local songs go on as before; Clear and Undo', () => {
 start();
 const sp = spotifySong(4);
 played(localId(1));
 played(sp);
 store.settings.keepRecent = false;
 played(localId(2));
 assert.deepEqual(store.recent, [localId(2), sp, localId(1)]);
 assert.deepEqual([saved().recent, saved().recentSongs], [[localId(2), localId(1)], [localId(2), localId(1)]], 'no service song saved');
 store.settings.keepRecent = true;
 assert.equal(saved().recentSongs[1].spotify, spotifyId(4), 'a later Yes saves what played in this run');
 const settings = sectionHtml('playback');
 assert.match(settings, /id="lbl-keepRecent">Remember recently played<\/span>/);
 assert.match(settings, /data-set="keepRecent" aria-checked="true"/);
 // Clear asks once before it clears.
 assert.match(settings, /aria-label="Clear recently played" data-tip data-ask="clearRecent\|\{\}">/);
 const undo = clearRecent();
 assert.deepEqual([store.recent, saved().recentSongs, saved().recent], [[], [], []]);
 assert.doesNotMatch(viewHome(), /Jump back in/);
 assert.match(sectionHtml('playback'), /aria-label="Clear recently played" data-tip disabled data-ask="clearRecent\|\{\}">/, 'nothing left to clear');
 played(localId(3));
 undo();
 assert.deepEqual(store.recent, [localId(3), localId(2), sp, localId(1)]);
});

test('saved Spotify songs go when Spotify signs out, is off or gone, also when it is found so at the start', async () => {
 start();
 addons([spotify()]);
 played(spotifySong(5));
 played(localId(1));
 addons([spotify({state: 'signedOut'})]);
 assert.deepEqual(store.recent, [localId(1)]);
 assert.deepEqual(saved().recentSongs, [localId(1)]);

 for (const found of [spotify({state: 'signedOut'}), {...spotify(), state: 'off', account: undefined}, null]) {
  start();
  played(spotifySong(6));
  played(scSong('q6'));
  addons(found ? [found] : []);
  assert.deepEqual(store.recent, ['q6'], 'first list: ' + (found ? found.state + ' ' + (found.account?.state || '') : 'not installed'));
 }
 // Starting, or still checking the sign-in, is no answer yet: the songs stay.
 for (const wait of [{...spotify(), state: 'starting', account: undefined}, spotify({state: 'checking'})]) {
  start();
  const id = spotifySong(7);
  played(id);
  addons([wait]);
  assert.ok(store.recent.includes(id), wait.state + ' ' + (wait.account?.state || ''));
  addons([spotify()]);
  assert.ok(store.recent.includes(id));
 }
 resetAddons();
});

test('a played Apple Music song stays when the list that showed it leaves, or Apple Music only restarts', async () => {
 const {AB, purgeSongs} = await import('../../ui/js/browse/collections.js');
 start();
 const ap = appleSong('x-apple8', '222'), other = appleSong('x-apple9', '333');
 AB.songs.add(ap); AB.songs.add(other);
 played(ap);
 purgeSongs(new Set([ap, other]));
 assert.ok(song(ap), 'played: kept when its list is evicted');
 assert.equal(song(other), undefined, 'not played: goes as before');
 for (const state of ['starting', 'recovering', 'unavailable']) onBridge({op: 'appleStatus', payload: {state}});
 assert.deepEqual([store.recent, song(ap)?.title], [[ap], 'Ivy'], 'a passing Apple state keeps it');
 assert.equal(saved().recentSongs[0].apple, '222');
});

test('a page id made for a service song is never saved as a local song once its song is gone', () => {
 start();
 played(localId(1));
 store.recent.unshift('appleLike:222', 'scLike:' + LINK, 'sc.7');
 const doc = saved();
 assert.deepEqual([doc.recent, doc.recentSongs], [[localId(1)], [localId(1)]]);
 // A local song whose library has not arrived yet keeps its place.
 store.recent.unshift(localId(9));
 Lib.songs.delete(localId(9));
 assert.deepEqual(saved().recent, [localId(9), localId(1)]);
});

test('its Apple Music songs go, saved ones too, when Apple Music is signed out or not set up', () => {
 for (const state of ['signedOut', 'notSetUp', 'notInstalled']) {
  start();
  onBridge({op: 'appleStatus', payload: {state: 'connected'}});
  played(appleSong('x-apple10', '444'));
  played(localId(1));
  onBridge({op: 'appleStatus', payload: {state}});
  assert.deepEqual([store.recent, saved().recentSongs], [[localId(1)], [localId(1)]], state);
 }
 // Signed out with the backup connection: the earlier sign-in is kept, so the songs stay.
 start();
 onBridge({op: 'appleStatus', payload: {state: 'connected'}});
 const ap = appleSong('x-apple11', '555');
 played(ap);
 onBridge({op: 'appleStatus', payload: {state: 'signedOut', reason: 'backupSignIn'}});
 assert.deepEqual([store.recent, saved().recentSongs[0]?.apple], [[ap], '555'], 'backupSignIn');
});

test('Undo after Clear leaves out the songs of a service that stopped in between', () => {
 start();
 addons([spotify()]);
 const sp = spotifySong(9);
 played(localId(1));
 played(sp);
 const undo = clearRecent();
 addons([spotify({state: 'signedOut'})]);
 undo();
 assert.deepEqual([store.recent, saved().recentSongs], [[localId(1)], [localId(1)]]);
 resetAddons();
});

test('a first start keeps the service songs from the start; an update, a damaged file or a doubt asks first', async () => {
 const first = await restart(null, 'fresh', false);
 assert.equal(first.store.settings.keepRecent, true, 'nothing of an earlier run: on from the start');
 assert.equal(first.recentChoiceUnsaved(), true, 'and the first save holds it');
 const cases = [
  ['an update from 0.1.1', {settings: {theme: 'dark'}, recent: [localId(1)]}, 'loaded', true],
  ['no document, but an earlier run left its files', null, 'fresh', true],
  ['a host that does not say', null, 'fresh', undefined],
  ['a damaged document read from the backup', {settings: {}}, 'recovered', true],
  ['a lost document', null, 'lost', false],
  ['a choice that is not yes or no', {settings: {keepRecent: 'yes'}}, 'loaded', true]
 ];
 for (const [what, data, state, earlier] of cases) {
  const run = await restart(data, state, earlier);
  assert.equal(run.store.settings.keepRecent, undefined, what + ': asked, not kept');
  assert.equal(run.recentChoiceUnsaved(), false, what);
 }
 assert.equal((await restart({settings: {keepRecent: false}})).store.settings.keepRecent, false, 'a No stays a No');
 assert.equal((await restart({settings: {keepRecent: true}})).store.settings.keepRecent, true, 'a Yes stays a Yes');
});

test('the question on Home: only while unanswered and the row holds a service song; Yes saves, No never asks again', () => {
 start();
 delete store.settings.keepRecent;
 played(localId(1));
 assert.doesNotMatch(viewHome(), /recentAsk/, 'only songs on this PC: nothing to ask');
 const sc = scSong('q12');
 played(sc);
 const home = viewHome();
 assert.match(home, /<h2>Jump back in<\/h2>(?:<button class="linkbtn"[^<]*<\/button>)?<\/div><div class="amsg recentask" role="group" aria-labelledby="recentAsk"><p id="recentAsk">Remember songs from Apple Music, SoundCloud and Spotify here too\?<\/p><span class="askbtns"><button class="btn ghost" data-act="recentAsk" data-val="yes">Yes<\/button><button class="btn ghost" data-act="recentAsk" data-val="no">No thanks<\/button><\/span><\/div><div class="shelf"/);
 assert.deepEqual(saved().recentSongs, [localId(1)], 'unanswered: the SoundCloud song is not saved');
 assert.match(sectionHtml('playback'), /data-set="keepRecent" aria-checked="false"/, 'Settings shows the same choice, not yet on');
 store.settings.keepRecent = false;
 assert.doesNotMatch(viewHome(), /recentAsk/, 'after No it never comes back');
 assert.deepEqual(saved().recentSongs, [localId(1)]);
 store.settings.keepRecent = true;
 assert.doesNotMatch(viewHome(), /recentAsk/);
 assert.equal(saved().recentSongs[0].soundcloud, LINK, 'after Yes it is saved');
});

test('the question and the setting name no PC on a Mac', () => {
 start();
 delete store.settings.keepRecent;
 played(scSong('q13'));
 for (const [draw, sentence] of [[viewHome, 'Remember songs from Apple Music, SoundCloud and Spotify here too?</p>'], [() => sectionHtml('playback'), 'Shown on Home under Jump back in.<']]) {
  const mac = onMac(draw);
  assert.ok(mac.includes(sentence), sentence);
  assert.doesNotMatch(mac, /\bPC\b/);
 }
});

test('a Spotify song kept from an earlier day does not choose Home\'s More from until it plays again', async () => {
 const {homeArtists} = await import('../../ui/js/views/spotifyHome.js');
 start();
 addons([spotify()]);
 const again = await restart({settings: {keepRecent: true}, recentSongs: [{spotify: spotifyId(20), title: 'Old', artist: 'Earlier'}]});
 const old = again.store.recent[0];
 assert.equal(again.song(old).playedBefore, true);
 // In this page's own state: the same song, with its artist known.
 const id = spotifySong(21);
 song(id).addonArtists = [{id: 'spotify:artist:' + 'B'.repeat(22), name: 'Earlier'}];
 song(id).playedBefore = true;
 store.recent = [id];
 assert.deepEqual(homeArtists(), [], 'played on an earlier day: not asked for');
 played(id);
 assert.equal(homeArtists()[0]?.name, 'Earlier', 'played again in this run: its artist is followed');
 resetAddons();
});

test('two services that stop in one message both leave recently played', () => {
 start();
 const sc = {id: 'soundcloud-web', name: 'SoundCloud', version: '0.4.2', kind: 'provider', source: 'soundcloud', official: true, capabilities: ['search', 'browse', 'play'], state: 'on', account: {state: 'signedIn', display: 'b'}};
 const other = {...spotify(), id: 'other-addon', source: 'othersource', name: 'Other'};
 addons([spotify(), other, sc]);
 const sp = spotifySong(30);
 const ot = songFromMeta({identity: {addon: {source: 'othersource', id: 'o:1'}}, title: 'Other 1', artist: 'O', durationMs: 1000});
 played(sp); played(ot); played(localId(1));
 addons([spotify({state: 'signedOut'}), {...other, account: {state: 'signedOut'}}, sc]);
 assert.deepEqual(store.recent, [localId(1)]);
 resetAddons();
});
