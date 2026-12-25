// Play and Shuffle on a SoundCloud artist or release page send every song the page holds as one list, and the songs of later
// pages as they arrive. The host here is a small stand-in that shows the queue it would hold. All data is synthetic.
import test from 'node:test';
import assert from 'node:assert/strict';
import {installEnv} from './env.mjs';

const env = installEnv();
globalThis.innerWidth = 1366; globalThis.innerHeight = 900;
const {A, LIB: libraryPull, PLAY, onBridge, SET: settingsPull, send, songStarts} = await import('../../ui/js/host.js');
const {onAddons, resetAddons} = await import('../../ui/js/addons.js');
const {setRoute} = await import('../../ui/js/router.js');
const {clearListQuery, setListQuery} = await import('../../ui/js/logic/listTools.js');
const {RUN_AHEAD, SC, cancelAdds, cancelRun, playLink, resetLink} = await import('../../ui/js/soundcloud.js');
const {playPage, playPageFrom, queuePage} = await import('../../ui/js/scPlay.js');
const {viewScArtist} = await import('../../ui/js/views/scArtist.js');
const {viewScCollection} = await import('../../ui/js/views/scCollection.js');
const {S, song} = await import('../../ui/js/state.js');

const REF = 'https://soundcloud.com/uploader';
const SET = 'https://soundcloud.com/uploader/sets/night-ep';
const link = n => 'https://soundcloud.com/uploader/track-' + n;
const track = n => ({identity: {soundCloud: link(n)}, title: 'Track ' + n, artist: 'Uploader', durationMs: 180000});
const range = (from, to) => Array.from({length: to - from + 1}, (_, i) => track(from + i));
const linksOf = tracks => tracks.map(t => t.identity.soundCloud);

/* The host: the song that plays, the list behind it (the lane) and the songs added to the end (the tail). It answers what the
   page sends as the real one does, then shows the queue. `earlier` are the songs before a clicked one, which wait for Repeat all. `mix` stands in for its Shuffle. */
let nextId, current, lane, tail, earlier, list, laneSource, shuffle, played, asked, request;
const entry = (id, track, origin = {soundCloud: {}}) => ({entry: {id, track, origin}, availability: {state: 'confirmed'}});
const own = (id, url) => entry(id, {identity: {soundCloud: url}, title: 'T', artist: 'U', album: null, durationMs: null});
const listed = (track, source) => entry(++nextId, track, {source: {source, position: 0, laneSeq: nextId}});
const publish = () => onBridge({op: 'snapshot', payload: {state: 'open', rev: 1, current, picks: [], lane, tail, laneSource, playing: true, positionMs: 0, shuffle, repeat: 'off', canNext: lane.length + tail.length > 0, hasHistory: false}});
const linkAt = e => e.entry.track.identity.soundCloud;
const mix = entries => (shuffle ? entries.reverse() : entries);
let steps;
function settleHost() {
 for (let i = 0; i < 2000; i++) {
  const calls = env.take();
  if (!calls.length) return;
  for (const [op, payload] of calls) {
   if (op === 'setShuffle') shuffle = payload.on;
   else if (op === 'startList') {
    list = payload.list; laneSource = payload.source;
    const [first, ...rest] = payload.tracks.map(t => listed(t, laneSource));
    current = first; played.push(linkAt(first)); lane = mix(rest);
   } else if (op === 'extendList') { if (payload.earlier) earlier.push(...payload.tracks.map(t => t.identity.soundCloud)); else if (payload.list === list) lane = mix(lane.concat(payload.tracks.map(t => listed(t, laneSource)))); }
   else if (op === 'insertBefore') { assert.equal(payload.before, null); tail.push(...payload.tracks.map(t => entry(++nextId, t, 'queued'))); }
   else if (op === 'clearQueue') { lane = []; tail = []; list = null; }
   else if (op === 'addSoundCloudLink' && payload.placement === 'now') { current = own(++nextId, payload.permalink); played.push(payload.permalink); }
   else continue;
   steps.push([op, payload?.tracks?.length ?? 0]);
   publish();
  }
 }
 throw new Error('the host never went quiet');
}
/* The song ends and the next one starts. */
function endSong() {
 current = lane.shift() || tail.shift() || null;
 if (current) played.push(linkAt(current));
 publish();
 settleHost();
}
const playToTheEnd = () => { for (let i = 0; i < 400 && current; i++) endSong(); };
const laneLinks = () => lane.map(linkAt);
const tailLinks = () => tail.map(linkAt);
/* Something else plays now, as after a click on another song or list. */
function other() {
 send('playNow', {track: {}, origin: 'pick'}); env.take();
 current = own(++nextId, 'https://soundcloud.com/other/song'); lane = []; tail = []; list = null; laneSource = null;
 publish();
}

function setup({feed = true, tracks = range(1, 8), pages = []} = {}) {
 resetAddons(); cancelAdds(); resetLink(); cancelRun();
 // The fake host has already delivered its library and settings, so bridge messages here never add catch-up requests to
 // the calls these tests check.
 libraryPull.got = true; settingsPull.got = true;
 SC.random = Math.random;
 nextId = 100; current = null; lane = []; tail = []; earlier = []; list = null; laneSource = null; shuffle = false; played = []; steps = []; asked = []; request = 900;
 env.take();
 const bridge = globalThis.window.banana;
 bridge.providerArtist = () => ++request;
 bridge.providerCollection = () => ++request;
 bridge.providerArtistTracks = payload => { asked.push(payload); return ++request; };
 bridge.addSoundCloudLink = payload => { env.calls.push(['addSoundCloudLink', payload]); return 1; };
 onAddons({addons: [{id: 'soundcloud-web', name: 'SoundCloud (unofficial)', source: 'soundcloud', capabilities: ['search', 'resolve', 'browse', ...(feed ? ['browseTracks'] : [])], state: 'on'}]});
 publish(); env.take(); played = [];
 setRoute({name: 'scArtist', id: REF});
 viewScArtist(REF);
 onBridge({op: 'providerArtist', payload: {source: 'soundcloud', query_id: request, failed: false, artist: {id: 'soundcloud:users:42', name: 'Uploader', permalink: REF, trackCount: 76}, tracks, collections: []}});
 viewScArtist(REF);
 const answer = (payload) => onBridge({op: 'providerArtistTracks', payload: {source: 'soundcloud', query_id: request, failed: false, ...payload}});
 return {answer, pages};
}

test('Play on an artist page puts every song in Up next in one step: top songs, then the list, each once', () => {
 const {answer} = setup({tracks: range(1, 8)});
 // The first page of the list is asked for as the page opens.
 assert.equal(asked.length, 1);
 answer({tracks: range(1, 50), next: 'p2'});
 assert.equal(playPage('artist', REF, false), true);
 assert.deepEqual(env.calls.map(([op]) => op), ['startList'], 'one message, no link is looked up');
 const {source, tracks} = env.calls[0][1];
 assert.deepEqual(source, {kind: 'artist', id: REF, title: 'Uploader'});
 assert.deepEqual(tracks[0], {identity: {soundCloud: link(1)}, title: 'Track 1', artist: 'Uploader', album: null, durationMs: null});
 assert.deepEqual(linksOf(tracks), linksOf(range(1, 50)));
 assert.equal(PLAY.bounded, true, 'nothing unrelated follows an artist');
 settleHost();
 assert.equal(linkAt(current), link(1));
 assert.deepEqual(laneLinks(), linksOf(range(2, 50)));
 // Few songs wait, so the last page is asked for at once and joins the list.
 assert.deepEqual(asked[1], {source: 'soundcloud', ref: REF, cursor: 'p2'});
 answer({tracks: range(51, 76)});
 settleHost();
 assert.deepEqual(steps, [['startList', 50], ['extendList', 26]]);
 assert.deepEqual(laneLinks(), linksOf(range(2, 76)), 'all 76 are there before the first song ends');
 assert.equal(SC.run, null, 'nothing is left to wait for');
 playToTheEnd();
 assert.deepEqual(played, linksOf(range(1, 76)), 'every song played once, in list order');
});

test('a long catalog is asked for one page at a time, and goes on as its songs play', () => {
 const {answer} = setup({tracks: range(1, 8)});
 answer({tracks: range(1, 50), next: 'p2'});
 playPage('artist', REF, false);
 settleHost();
 publish(); publish();
 assert.equal(asked.length, 2, 'one page at a time');
 answer({tracks: range(51, 100), next: 'p3'});
 settleHost();
 assert.equal(asked.length, 3, '99 songs wait');
 answer({tracks: range(101, 150), next: 'p4'});
 settleHost();
 assert.equal(lane.length, 149);
 assert.equal(asked.length, 3, 'enough songs wait');
 while (lane.length >= RUN_AHEAD) endSong();
 assert.equal(asked.length, 4, 'the next page comes before the songs run out');
 answer({tracks: range(151, 170)});
 playToTheEnd();
 assert.deepEqual(played, linksOf(range(1, 170)));
});

test('a song that is in Top songs and in the list is queued once, and top songs come first', () => {
 const {answer} = setup({tracks: [track(40), track(3), track(2), track(1), track(7), track(9), track(10)]});
 answer({tracks: range(1, 12)});
 playPage('artist', REF, false);
 settleHost();
 playToTheEnd();
 assert.deepEqual(played, linksOf([track(40), track(3), track(2), track(1), track(7), track(9), ...[4, 5, 6, 8, 10, 11, 12].map(track)]));
});

test('Play starts at once while the song list is still loading, and the songs that arrive join it', () => {
 const {answer} = setup({tracks: range(1, 8)});
 playPage('artist', REF, false);
 settleHost();
 assert.equal(played[0], link(1));
 assert.deepEqual(laneLinks(), linksOf(range(2, 6)), 'the top songs are queued while the list loads');
 answer({tracks: range(1, 20)});
 settleHost();
 assert.deepEqual(laneLinks(), linksOf(range(2, 20)));
});

test('a page of songs that fails keeps the songs already queued and ends the run', () => {
 const {answer} = setup({tracks: range(1, 6)});
 answer({tracks: range(7, 12), next: 'p2'});
 playPage('artist', REF, false);
 settleHost();
 answer({tracks: [], failed: true});
 assert.equal(SC.run, null);
 playToTheEnd();
 assert.deepEqual(played, linksOf(range(1, 12)), 'everything that was loaded still plays');
});

test('the run asks for nothing more once the listener starts something else or takes the list back', () => {
 for (const [name, leave] of [['another song', other], ['Undo', () => { lane = []; laneSource = null; publish(); }]]) {
  const {answer} = setup({tracks: range(1, 8)});
  answer({tracks: range(1, 40), next: 'p2'});
  playPage('artist', REF, false);
  settleHost();
  assert.equal(asked.length, 2, name);
  leave();
  assert.equal(SC.run, null, name);
  answer({tracks: range(41, 80), next: 'p3'});
  assert.equal(asked.length, 2, name);
  assert.deepEqual(env.take(), [], name + ': nothing more is sent');
 }
});

test('Shuffle turns Shuffle on, starts on a random song and sends every other one, also later pages', () => {
 const {answer} = setup({tracks: range(1, 8)});
 SC.random = () => 0.5;
 answer({tracks: range(1, 30), next: 'p2'});
 playPage('artist', REF, true);
 assert.deepEqual(env.calls.map(([op]) => op), ['setShuffle', 'startList']);
 assert.deepEqual(env.calls[0][1], {on: true});
 settleHost();
 assert.equal(played[0], link(16));
 answer({tracks: range(31, 50)});
 settleHost();
 playToTheEnd();
 assert.equal(played.length, 50);
 assert.deepEqual([...played].sort(), linksOf(range(1, 50)).sort(), 'no song twice');
 // With Shuffle on already it is not sent again.
 playPage('artist', REF, true);
 assert.deepEqual(env.calls.map(([op]) => op), ['startList']);
});

test('an add-on that cannot list every song plays what the artist answer held', () => {
 setup({feed: false, tracks: range(1, 32)});
 assert.equal(asked.length, 0);
 playPage('artist', REF, false);
 settleHost();
 assert.deepEqual(steps, [['startList', 32]]);
 assert.equal(asked.length, 0);
 assert.deepEqual([linkAt(current), ...laneLinks()], linksOf(range(1, 32)));
});

test('Play and Shuffle on a release queue every song it holds', () => {
 setup({tracks: []});
 for (const [kind, sent] of [['ep', 'album'], ['playlist', 'playlist']]) {
  const ref = SET + '-' + kind;
  setRoute({name: 'scCollection', id: ref});
  viewScCollection(ref);
  onBridge({op: 'providerCollection', payload: {source: 'soundcloud', query_id: request, failed: false, collection: {id: 'soundcloud:playlists:7', title: 'Night EP', kind, artist: 'Uploader', permalink: ref, trackCount: 12}, tracks: range(1, 12)}});
  const html = viewScCollection(ref);
  assert.match(html, /data-act="scRun" data-kind="collection"[^>]*>[^<]*<svg[\s\S]*?Play</);
  assert.match(html, /data-shuffle="1"[^>]*>[\s\S]*?Shuffle</);
  assert.equal(playPage('collection', ref, false), true);
  assert.deepEqual(env.calls[0][1].source, {kind: sent, id: ref, title: 'Night EP'});
  assert.equal(PLAY.bounded, true);
  settleHost();
  assert.deepEqual(laneLinks(), linksOf(range(2, 12)));
  played = [];
  playPage('collection', ref, true);
  settleHost();
  playToTheEnd();
  assert.equal(new Set(played).size, 12);
  shuffle = false; publish();
 }
});

test('a cover the host gives a queued song shows on it', () => {
 setup({tracks: range(1, 3), feed: false});
 playPage('artist', REF, false);
 settleHost();
 const art = '/art/0123456789abcdef0123456789abcdef.jpg';
 lane[0].artUrl = art; lane[1].artUrl = 'https://i1.sndcdn.com/artworks-x.jpg';
 publish();
 assert.deepEqual(S.up.map(e => song(e.song).art), [art, undefined]);
});

test('the artist page offers Play and Shuffle once it has a song to play, also when it has no top songs', () => {
 const {answer} = setup({tracks: []});
 let html = viewScArtist(REF);
 assert.doesNotMatch(html, /data-act="scRun"/, 'no song is known yet');
 answer({tracks: range(1, 3)});
 html = viewScArtist(REF);
 assert.match(html, /aria-label="Shuffle Uploader"/);
 assert.match(html, /aria-label="Play Uploader"/);
 assert.match(html, /data-act="scRun" data-kind="artist"[^>]*data-shuffle="1"/);
 assert.equal(playPage('artist', REF, false), true);
 settleHost();
 playToTheEnd();
 assert.deepEqual(played, linksOf(range(1, 3)));
 html = viewScArtist(REF);
 assert.match(html, /aria-label="Songs"/);
});

/* With words in the page's filter box, Play and Shuffle play the songs that box lists and no others. */
test('Play with a filter active plays the filtered list, from every page, and not the top songs', () => {
 const {answer} = setup({tracks: range(1, 8)});
 answer({tracks: range(1, 30), next: 'p2'});
 setListQuery('scSongs:' + REF, 'track 2');
 const wanted = n => String(n).includes('2');
 assert.equal(playPage('artist', REF, false), true);
 assert.equal(linkAt({entry: {track: env.calls[0][1].tracks[0]}}), link(2), 'the first match plays, not the first top song');
 settleHost();
 assert.equal(asked.length, 2, 'the catalog is searched: the next page is asked for while matches are short');
 answer({tracks: range(31, 50)});
 playToTheEnd();
 assert.deepEqual(played, linksOf(range(1, 50).filter(t => wanted(+t.title.slice(6)))), 'every match, in list order, each once');
 assert.ok(!played.includes(link(1)) && !played.includes(link(3)), 'nothing that does not match');
 clearListQuery('scSongs:' + REF);
});

test('Shuffle with a filter active mixes only the songs that match', () => {
 const {answer} = setup({tracks: range(1, 8)});
 answer({tracks: range(1, 30)});
 setListQuery('scSongs:' + REF, 'track 1');
 assert.equal(playPage('artist', REF, true), true);
 settleHost();
 playToTheEnd();
 // "track 1" needs a 1 in the title: 1, 10 to 19 and 21.
 const matching = linksOf(range(1, 30).filter(t => /1/.test(t.title)));
 assert.equal(matching.length, 12);
 assert.deepEqual([...played].sort(), [...matching].sort(), 'the matches, once each');
 clearListQuery('scSongs:' + REF);
});

test('a filter with no match plays nothing, and the artist\'s own name is not a match', () => {
 const {answer} = setup({tracks: range(1, 8)});
 answer({tracks: range(1, 10)});
 setListQuery('scSongs:' + REF, 'no such song');
 assert.equal(playPage('artist', REF, false), false);
 assert.deepEqual(env.take(), []);
 setListQuery('scSongs:' + REF, 'uploader');
 assert.equal(playPage('artist', REF, false), false, 'the uploader is on every song, so it is not searched');
 assert.deepEqual(env.take(), []);
 clearListQuery('scSongs:' + REF);
});

test('the words that were in the filter box when Play was pressed stay with that run', () => {
 const {answer} = setup({tracks: range(1, 8)});
 answer({tracks: range(1, 30)});
 setListQuery('scSongs:' + REF, 'track 2');
 playPage('artist', REF, false);
 settleHost();
 clearListQuery('scSongs:' + REF);
 playToTheEnd();
 assert.deepEqual(played, linksOf(range(1, 30).filter(t => /2/.test(t.title))));
});

test('Play on a release with a filter active plays the matching songs, an uploader counts there', () => {
 setup({tracks: []});
 setRoute({name: 'scCollection', id: SET});
 viewScCollection(SET);
 const other = n => ({...track(n), artist: 'Guest Star'});
 onBridge({op: 'providerCollection', payload: {source: 'soundcloud', query_id: request, failed: false, collection: {id: 'soundcloud:playlists:7', title: 'Night EP', kind: 'ep', artist: 'Uploader', permalink: SET, trackCount: 12}, tracks: [...range(1, 9), other(10), other(11), other(12)]}});
 viewScCollection(SET);
 setListQuery('scCollection:' + SET, 'guest');
 assert.equal(playPage('collection', SET, false), true);
 settleHost();
 playToTheEnd();
 assert.deepEqual(played, linksOf([track(10), track(11), track(12)]));
 played = [];
 setListQuery('scCollection:' + SET, 'track 3');
 playPage('collection', SET, true);
 settleHost();
 playToTheEnd();
 assert.deepEqual(played, [link(3)]);
 clearListQuery('scCollection:' + SET);
});

/* A release of `total` songs whose answer holds the first `held`, on an add-on that pages releases (`feed`). `answerPage` replies to
   the newest page request. */
function setupRelease({total = 74, held = 50, feed = true} = {}) {
 setup({feed, tracks: []});
 setRoute({name: 'scCollection', id: SET});
 viewScCollection(SET);
 asked.length = 0;
 onBridge({op: 'providerCollection', payload: {source: 'soundcloud', query_id: request, failed: false, collection: {id: 'soundcloud:playlists:7', title: 'Long Mix', kind: 'playlist', artist: 'Uploader', permalink: SET, trackCount: total}, tracks: range(1, held)}});
 viewScCollection(SET);
 return {answerPage: payload => onBridge({op: 'providerArtistTracks', payload: {source: 'soundcloud', query_id: request, failed: false, ...payload}})};
}

test('Play on a release of 74 songs starts at once with the 50 it holds and the rest join them, in order', () => {
 const {answerPage} = setupRelease();
 assert.equal(asked.length, 1, 'the first page is asked for as the page opens');
 assert.equal(playPage('collection', SET, false), true);
 settleHost();
 assert.deepEqual(laneLinks(), linksOf(range(2, 50)), 'nothing waits for a page');
 // The first page arrives with the same songs again: they are not queued twice.
 answerPage({tracks: range(1, 50), next: 'set~50'});
 publish();
 assert.deepEqual(asked[1], {source: 'soundcloud', ref: SET, cursor: 'set~50'});
 answerPage({tracks: range(51, 74)});
 settleHost();
 assert.deepEqual(steps, [['startList', 50], ['extendList', 24]]);
 assert.equal(SC.run, null);
 playToTheEnd();
 assert.deepEqual(played, linksOf(range(1, 74)), 'all 74, each once, in the release\'s order');
});

test('with an add-on that cannot page a release Play queues the 50 songs the answer holds and asks for no page', () => {
 setupRelease({feed: false});
 assert.equal(asked.length, 0);
 assert.equal(playPage('collection', SET, false), true);
 settleHost();
 playToTheEnd();
 assert.deepEqual(played, linksOf(range(1, 50)));
 assert.equal(asked.length, 0);
});

test('Play on a release with a filter active plays the matching songs of every page', () => {
 const {answerPage} = setupRelease();
 answerPage({tracks: range(1, 50), next: 'set~50'});
 setListQuery('scCollection:' + SET, 'track 6');
 assert.equal(playPage('collection', SET, false), true);
 settleHost();
 answerPage({tracks: range(51, 74)});
 playToTheEnd();
 const wanted = range(1, 74).filter(t => /6/.test(t.title.slice(6)));
 assert.deepEqual(played, linksOf(wanted), 'the matches of both pages, in the release\'s order');
 clearListQuery('scCollection:' + SET);
});

test('Play pressed before the first page arrives starts with the first song that does', () => {
 const {answer} = setup({tracks: []});
 assert.equal(playPage('artist', REF, false), true, 'the press is kept, not lost');
 assert.deepEqual(env.take(), []);
 assert.ok(SC.run);
 answer({tracks: range(1, 9)});
 assert.deepEqual(env.calls.map(([op]) => op), ['startList']);
 settleHost();
 playToTheEnd();
 assert.deepEqual(played, linksOf(range(1, 9)));
});

test('a press that waits for the first page is dropped when the listener plays something else or no song comes', () => {
 let {answer} = setup({tracks: []});
 playPage('artist', REF, false);
 other();
 answer({tracks: range(1, 5)});
 assert.equal(SC.run, null);
 assert.deepEqual(env.take(), [], 'the later choice stands');

 ({answer} = setup({tracks: []}));
 playPage('artist', REF, false);
 answer({tracks: [], failed: true});
 assert.equal(SC.run, null);
 assert.deepEqual(env.take(), []);
 assert.match(document.querySelector('#toast').innerHTML, /Couldn&#39;t load the songs\.|Couldn't load the songs\./, 'the press is answered');
});

test('a run over pages of held back songs asks for one a second after the first few, and says when none can play', t => {
 t.mock.timers.enable({apis: ['setTimeout', 'Date'], now: 1e6});
 const {answer} = setup({tracks: []});
 setRoute({name: 'home'});
 playPage('artist', REF, false);
 for (let page = 1; page <= 6; page++) {
  const before = asked.length;
  answer({tracks: [], next: 'p' + (page + 1)});
  if (page > 3) {
   t.mock.timers.tick(999);
   assert.equal(asked.length, before, 'page ' + (page + 1) + ' waits');
   t.mock.timers.tick(1);
  }
  assert.equal(asked.length, before + 1);
 }
 answer({tracks: []});
 assert.equal(SC.run, null);
 assert.deepEqual(env.take(), []);
 assert.match(document.querySelector('#toast').innerHTML, /No songs here can play\./);
});

test('songs that play are followed by later ones past held back pages, without a burst', t => {
 t.mock.timers.enable({apis: ['setTimeout', 'Date'], now: 1e6});
 const {answer} = setup({tracks: range(1, 3)});
 setRoute({name: 'home'});
 playPage('artist', REF, false);
 settleHost();
 for (let page = 1; page <= 8; page++) {
  const before = asked.length;
  answer({tracks: [], next: 'p' + (page + 1)});
  if (page > 3) {
   t.mock.timers.tick(999);
   assert.equal(asked.length, before, 'page ' + (page + 1) + ' waits');
   t.mock.timers.tick(1);
  }
  assert.equal(asked.length, before + 1);
 }
 answer({tracks: range(4, 6)});
 settleHost();
 playToTheEnd();
 assert.deepEqual(played, linksOf(range(1, 6)));
});

test('Undo of Add to queue also stops the songs still loading', () => {
 const {answerPage} = setupRelease();
 queuePage(SET);
 settleHost();
 onBridge({op: 'notice', payload: {id: 1, kind: {kind: 'inserted', count: 50, position: 1}, undo: 7}});
 document.querySelector('#toast')._undo();
 assert.deepEqual(env.take(), [['undo', {scope: {kind: 'notice', token: 7}}]]);
 answerPage({tracks: range(1, 50), next: 'set~50'});
 assert.equal(asked.length, 1, 'no further page is asked for');
 assert.deepEqual(env.take(), []);
});

test('Add to queue on a release of 74 songs adds the 50 it holds in one step, then the rest in order as pages arrive', () => {
 const {answerPage} = setupRelease();
 queuePage(SET);
 assert.deepEqual(env.calls.map(([op, p]) => [op, p.before, p.tracks.length]), [['insertBefore', null, 50]]);
 settleHost();
 // The first page holds the same songs again: none is added twice, and the page after it is asked for.
 answerPage({tracks: range(1, 50), next: 'set~50'});
 assert.deepEqual(asked[1], {source: 'soundcloud', ref: SET, cursor: 'set~50'});
 assert.deepEqual(env.take(), []);
 answerPage({tracks: range(51, 74)});
 settleHost();
 assert.deepEqual(steps, [['insertBefore', 50], ['insertBefore', 24]]);
 assert.deepEqual(tailLinks(), linksOf(range(1, 74)));
 assert.deepEqual(played, [], 'nothing started by itself');
});

test('Add to queue keeps what it added when a page fails', () => {
 const {answerPage} = setupRelease();
 queuePage(SET);
 settleHost();
 answerPage({tracks: range(1, 50), next: 'set~50'});
 answerPage({tracks: [], failed: true});
 settleHost();
 assert.deepEqual(tailLinks(), linksOf(range(1, 50)));
 // The add is over: a later answer brings nothing more in.
 answerPage({tracks: range(51, 74)});
 assert.deepEqual(env.take(), []);
});

test('Add to queue goes on while the listener skips through the queue, and stops when they start something else', () => {
 for (const [stop, name] of [[() => { send('next'); send('jump', {}); }, null], [() => send('playNow', {}), 'another song'], [() => send('startCollection', {}), 'another list'],
  [() => send('startList', {tracks: [track(90)], list: 9, source: {}}), 'another list of the page'], [() => playLink('https://soundcloud.com/other/song'), 'a SoundCloud song'], [() => playPage('collection', SET, false), 'Play']]) {
  const {answerPage} = setupRelease();
  queuePage(SET);
  stop();
  settleHost();
  resetLink();
  answerPage({tracks: range(1, 50), next: 'set~50'});
  if (asked.length > 1) answerPage({tracks: range(51, 74)});
  settleHost();
  assert.equal(tail.length, name ? 50 : 74, name || 'skipping');
  cancelRun();
 }
});

test('Add to queue on a release with a filter active adds the matching songs of every page', () => {
 const {answerPage} = setupRelease();
 answerPage({tracks: range(1, 50), next: 'set~50'});
 setListQuery('scCollection:' + SET, 'track 6');
 queuePage(SET);
 settleHost();
 answerPage({tracks: range(51, 74)});
 settleHost();
 assert.deepEqual(tailLinks(), linksOf(range(1, 74).filter(t => /6/.test(t.title.slice(6)))));
 clearListQuery('scCollection:' + SET);
});

test('Clear ends a long Add to queue or Play, so Up next stays empty', () => {
 for (const [start, name] of [[() => queuePage(SET), 'Add to queue'], [() => playPage('collection', SET, false), 'Play']]) {
  const {answerPage} = setupRelease();
  start();
  settleHost();
  A.clear();
  assert.deepEqual(env.calls.map(([op]) => op), ['clearQueue'], name);
  settleHost();
  answerPage({tracks: range(1, 50), next: 'set~50'});
  answerPage({tracks: range(51, 74)});
  assert.deepEqual(env.take(), [], name);
  assert.deepEqual([...laneLinks(), ...tailLinks()], [], name);
 }
});

/* What a row's button says, as main.js reads it. */
const rowOf = (html, n, top = false, copy = 0) => {
 const tag = [...html.matchAll(/<button class="(?:findNum|bigrow)[^>]*data-act="scBrowsePlay"[^>]*>/g)].map(m => m[0]).filter(t => t.includes('data-link="' + link(n) + '"') && t.includes('data-top="1"') === top)[copy];
 const at = name => (new RegExp('data-' + name + '="([^"]*)"').exec(tag) || [])[1];
 return [at('kind'), at('id'), at('link'), at('top') === '1', +at('place') || 0];
};

test('a song clicked in the list of an artist plays, the songs below it follow, and no page is read for it', () => {
 const {answer} = setup({tracks: range(1, 8)});
 answer({tracks: range(20, 69), next: 'p2'});
 playPageFrom(...rowOf(viewScArtist(REF), 30));
 settleHost();
 assert.equal(linkAt(current), link(30));
 assert.deepEqual(laneLinks(), linksOf(range(31, 69)), 'the list as shown, without the top songs above it');
 playToTheEnd();
 assert.equal(asked.length, 1, 'only the page that the artist page itself asked for');
 assert.deepEqual(earlier, linksOf(range(20, 29)), 'the ones above it wait for Repeat all');
});

test('a click in Top songs goes on with the other top songs only', () => {
 const {answer} = setup({tracks: range(1, 8)});
 answer({tracks: range(20, 25)});
 playPageFrom(...rowOf(viewScArtist(REF), 5, true));
 settleHost();
 assert.equal(linkAt(current), link(5));
 assert.deepEqual(laneLinks(), linksOf([track(6)]));
});

test('with words in the filter box a click plays on through the songs that match', () => {
 const {answer} = setup({tracks: range(1, 2)});
 answer({tracks: range(10, 29)});
 setListQuery('scSongs:' + REF, 'track 2');
 try {
  playPageFrom(...rowOf(viewScArtist(REF), 25));
  settleHost();
  assert.equal(linkAt(current), link(25));
  assert.deepEqual(laneLinks(), linksOf(range(26, 29)));
 } finally { clearListQuery('scSongs:' + REF); }
});

test('with Shuffle on, a clicked song plays first and the songs above it are in the mix', () => {
 const {answer} = setup({tracks: []});
 answer({tracks: range(1, 5)});
 shuffle = true; publish(); env.take();
 playPageFrom(...rowOf(viewScArtist(REF), 3));
 settleHost();
 assert.equal(linkAt(current), link(3));
 assert.deepEqual(laneLinks().sort(), linksOf([track(1), track(2), track(4), track(5)]));
});

test('a song the page does not hold any more plays by itself', () => {
 const {answer} = setup({tracks: range(1, 2)});
 answer({tracks: range(1, 5)});
 playPageFrom('artist', REF, link(99), false);
 assert.deepEqual(env.calls.map(([op, payload]) => [op, payload.permalink]), [['addSoundCloudLink', link(99)]]);
});

test('the second copy of a song in a playlist plays on from its own row', () => {
 const {answerPage} = setupRelease({total: 9, held: 4});
 // Songs 1 2 3 1 4 2 5: the list as the page shows it once its pages came, longer than the answer held.
 const listed = [1, 2, 3, 1, 4, 2, 5].map(track);
 answerPage({tracks: listed});
 playPageFrom(...rowOf(viewScCollection(SET), 1, false, 1));
 settleHost();
 assert.equal(linkAt(current), link(1));
 assert.deepEqual(laneLinks(), linksOf([4, 2, 5].map(track)), 'not songs 2 and 3 between the copies first');
 assert.deepEqual(earlier, [link(3)], 'a song that only stands above waits for Repeat all');
 // The first copy goes on as before, each song once.
 playPageFrom(...rowOf(viewScCollection(SET), 1));
 settleHost();
 assert.deepEqual(laneLinks(), linksOf([2, 3, 4, 5].map(track)));
 // With words in the filter box the place counts in the list they leave.
 setListQuery('scCollection:' + SET, 'track');
 try {
  playPageFrom(...rowOf(viewScCollection(SET), 2, false, 1));
  settleHost();
  assert.equal(linkAt(current), link(2));
  assert.deepEqual(laneLinks(), [link(5)]);
 } finally { clearListQuery('scCollection:' + SET); }
});

test('a song clicked on a release plays on through the release', () => {
 setup();
 viewScCollection(SET);
 onBridge({op: 'providerCollection', payload: {source: 'soundcloud', query_id: request, failed: false, collection: {id: 'soundcloud:playlists:7', title: 'Night EP', kind: 'playlist', artist: 'Uploader', permalink: SET, trackCount: 5}, tracks: range(1, 5)}});
 playPageFrom(...rowOf(viewScCollection(SET), 2));
 assert.deepEqual(env.calls.find(([op]) => op === 'startList')[1].source, {kind: 'playlist', id: SET, title: 'Night EP'});
 settleHost();
 assert.equal(linkAt(current), link(2));
 assert.deepEqual(laneLinks(), linksOf(range(3, 5)));
});

test('a long playlist is read to its end, one page a second, from Play, Shuffle or a clicked song', t => {
 t.mock.timers.enable({apis: ['setTimeout', 'Date'], now: 1e6});
 for (const start of [() => playPage('collection', SET, false), () => playPage('collection', SET, true), () => playPageFrom('collection', SET, link(3))]) {
  const {answerPage} = setupRelease();
  // The fixture's release says it has 74 songs, but its pages go on.
  start();
  settleHost();
  const page = n => answerPage({tracks: range(n * 50 + 1, n * 50 + 50), ...(n < 5 && {next: 'set~' + n})});
  page(0); publish(); settleHost();
  for (let n = 1; n <= 5; n++) {
   if (asked.length === n) t.mock.timers.tick(999);
   if (n > 3) assert.equal(asked.length, n, 'page ' + n + ' waits its second');
   t.mock.timers.tick(1001);
   assert.equal(asked.length, n + 1);
   page(n); settleHost();
  }
  t.mock.timers.tick(5000);
  assert.equal(asked.length, 6);
  assert.equal(SC.run, null);
  assert.equal(new Set([linkAt(current), ...laneLinks(), ...earlier]).size, 300, 'every song of the playlist');
 }
 // Something else that plays ends the reading.
 const {answerPage} = setupRelease();
 playPage('collection', SET, false); settleHost();
 answerPage({tracks: range(1, 50), next: 'a'}); publish();
 answerPage({tracks: range(51, 100), next: 'b'}); settleHost();
 const before = asked.length;
 other();
 t.mock.timers.tick(9000);
 assert.equal(asked.length, before);
});
