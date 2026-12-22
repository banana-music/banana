// Play and Shuffle on a SoundCloud artist or release page start the first song and queue the rest as the queue runs low.
// The host here is a small stand-in: it answers every addSoundCloudLink the page sends and publishes the queue it would
// hold. All data is synthetic.
import test from 'node:test';
import assert from 'node:assert/strict';
import {installEnv} from './env.mjs';

const env = installEnv();
globalThis.innerWidth = 1366; globalThis.innerHeight = 900;
const {A, LIB: libraryPull, onBridge, SET: settingsPull, send, songStarts} = await import('../../ui/js/host.js');
const {onAddons, resetAddons} = await import('../../ui/js/addons.js');
const {setRoute} = await import('../../ui/js/router.js');
const {clearListQuery, setListQuery} = await import('../../ui/js/logic/listTools.js');
const {RUN_LOW, RUN_WINDOW, SC, cancelAdds, cancelRun, playLink, resetLink} = await import('../../ui/js/soundcloud.js');
const {playPage, queuePage} = await import('../../ui/js/scPlay.js');
const {viewScArtist} = await import('../../ui/js/views/scArtist.js');
const {viewScCollection} = await import('../../ui/js/views/scCollection.js');
const {S} = await import('../../ui/js/state.js');

const REF = 'https://soundcloud.com/uploader';
const SET = 'https://soundcloud.com/uploader/sets/night-ep';
const link = n => 'https://soundcloud.com/uploader/track-' + n;
const track = n => ({identity: {soundCloud: link(n)}, title: 'Track ' + n, artist: 'Uploader', durationMs: 180000});
const range = (from, to) => Array.from({length: to - from + 1}, (_, i) => track(from + i));
const linksOf = tracks => tracks.map(t => t.identity.soundCloud);

/* The host: one song playing, the rest in the tail. Every request the page sends is answered, then the queue is published. */
let nextId, current, tail, played, asked, request, widest;
const entry = (id, url) => ({entry: {id, track: {identity: {soundCloud: url}, title: 'T', artist: 'U', album: null, durationMs: null}, origin: {soundCloud: {}}}, availability: {state: 'confirmed'}});
const publish = () => onBridge({op: 'snapshot', payload: {state: 'open', rev: 1, current, picks: [], lane: [], tail, playing: true, positionMs: 0, shuffle: false, repeat: 'off', canNext: tail.length > 0, hasHistory: false}});
function settleHost() {
 for (let i = 0; i < 2000; i++) {
  const calls = env.take();
  if (!calls.length) return;
  for (const [op, payload] of calls) {
   if (op !== 'addSoundCloudLink') continue;
   const e = entry(++nextId, payload.permalink);
   if (payload.placement === 'now') { current = e; played.push(payload.permalink); } else tail.push(e);
   widest = Math.max(widest, tail.length);
   publish();
  }
 }
 throw new Error('the host never went quiet');
}
/* The song ends and the next one starts. */
function endSong() {
 current = tail.shift() || null;
 if (current) played.push(current.entry.track.identity.soundCloud);
 publish();
 settleHost();
}
const playToTheEnd = () => { for (let i = 0; i < 400 && current; i++) endSong(); };

function setup({feed = true, tracks = range(1, 8), pages = []} = {}) {
 resetAddons(); cancelAdds(); resetLink(); cancelRun();
 // The fake host has already delivered its library and settings, so bridge messages here never add catch-up requests to
 // the calls these tests check.
 libraryPull.got = true; settingsPull.got = true;
 SC.random = Math.random;
 nextId = 100; current = null; tail = []; played = []; asked = []; widest = 0; request = 900;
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
const sentLinks = () => env.calls.filter(([op]) => op === 'addSoundCloudLink').map(([, p]) => p.permalink);

test('Play on an artist page starts the first top song and queues the rest: top songs, then every song, each once', () => {
 const {answer} = setup({tracks: range(1, 8)});
 // The first page of the list is asked for as the page opens.
 assert.equal(asked.length, 1);
 answer({tracks: range(1, 30), next: 'p2'});
 assert.equal(playPage('artist', REF, false), true);
 assert.deepEqual(env.calls.map(([op, p]) => [op, p.placement]), [['addSoundCloudLink', 'now']]);
 assert.equal(env.calls[0][1].permalink, link(1), 'the first song plays at once');
 assert.equal(asked.length, 1, 'thirty songs wait, so the next page is not asked for yet');
 settleHost();
 assert.equal(current.entry.track.identity.soundCloud, link(1));
 assert.deepEqual(tail.map(e => e.entry.track.identity.soundCloud), linksOf(range(2, 7)), 'Up next is filled, in order');

 // Songs play; the queue is topped up when it runs low, and the list asks for its next page when the run runs low.
 for (let i = 0; i < 24; i++) endSong();
 assert.equal(asked.length, 2, 'the next page is asked for once the waiting songs run out');
 assert.deepEqual(asked[1], {source: 'soundcloud', ref: REF, cursor: 'p2'});
 answer({tracks: range(31, 60), next: 'p3'});
 for (let i = 0; i < 30; i++) endSong();
 answer({tracks: range(61, 76)});
 playToTheEnd();
 assert.deepEqual(played, linksOf(range(1, 76)), 'every song played once, in list order');
 assert.ok(widest <= RUN_LOW + RUN_WINDOW, 'the host never holds the whole list: ' + widest);
 assert.equal(SC.run, null, 'the run is over');
});

test('a song that is in Top songs and in the list is queued once, and top songs come first', () => {
 const {answer} = setup({tracks: [track(40), track(3), track(2), track(1), track(7), track(9), track(10)]});
 answer({tracks: range(1, 12)});
 playPage('artist', REF, false);
 settleHost();
 playToTheEnd();
 assert.deepEqual(played, linksOf([track(40), track(3), track(2), track(1), track(7), track(9), ...[4, 5, 6, 8, 10, 11, 12].map(track)]));
});

test('Play starts at once while the song list is still loading, and the songs that arrive are queued behind it', () => {
 const {answer} = setup({tracks: range(1, 8)});
 playPage('artist', REF, false);
 settleHost();
 assert.equal(played[0], link(1));
 assert.deepEqual(tail.map(e => e.entry.track.identity.soundCloud), linksOf(range(2, 6)), 'the top songs are queued while the list loads');
 // The first page arrives after the run began: its songs follow the top songs.
 answer({tracks: range(1, 20)});
 playToTheEnd();
 assert.deepEqual(played, linksOf(range(1, 20)));
});

test('a page of songs that fails keeps the songs already queued and ends the run quietly', () => {
 const {answer} = setup({tracks: range(1, 6)});
 answer({tracks: range(7, 12), next: 'p2'});
 playPage('artist', REF, false);
 settleHost();
 for (let i = 0; i < 5; i++) endSong();
 answer({tracks: [], failed: true});
 playToTheEnd();
 assert.deepEqual(played, linksOf(range(1, 12)), 'everything that was loaded still plays');
 assert.equal(SC.run, null);
});

test('the run stops adding songs when the listener starts something else', () => {
 const {answer} = setup({tracks: range(1, 8)});
 answer({tracks: range(1, 40), next: 'p2'});
 playPage('artist', REF, false);
 settleHost();
 const before = [link(1), ...tail.map(e => e.entry.track.identity.soundCloud)];
 // The listener plays a song of their own: the core starts it and drops the rest of the queue it held.
 current = entry(++nextId, 'https://soundcloud.com/other/song');
 tail = [];
 publish();
 settleHost();
 assert.equal(SC.run, null, 'the run is cancelled');
 assert.deepEqual(env.take(), [], 'nothing more is sent');
 assert.deepEqual(before, linksOf(range(1, 7)));
 assert.equal(S.up.length, 0);
});

test('Shuffle mixes every song once, also the ones that arrive later', () => {
 const {answer} = setup({tracks: range(1, 8)});
 let seed = 7;
 SC.random = () => (seed = (seed * 48271) % 2147483647) / 2147483647;
 answer({tracks: range(1, 30), next: 'p2'});
 playPage('artist', REF, true);
 settleHost();
 for (let i = 0; i < 25; i++) endSong();
 answer({tracks: range(31, 50)});
 playToTheEnd();
 assert.equal(played.length, 50);
 assert.equal(new Set(played).size, 50, 'no song twice');
 assert.deepEqual([...played].sort(), linksOf(range(1, 50)).sort());
 assert.notDeepEqual(played, linksOf(range(1, 50)), 'the order is mixed');
 assert.notDeepEqual(played.slice(0, 6), linksOf(range(1, 6)));
});

test('an add-on that cannot list every song plays what the artist answer held', () => {
 setup({feed: false, tracks: range(1, 9)});
 assert.equal(asked.length, 0);
 playPage('artist', REF, false);
 settleHost();
 playToTheEnd();
 assert.deepEqual(played, linksOf(range(1, 9)));
});

test('Play and Shuffle on a release queue every song it holds, in order or mixed', () => {
 setup({tracks: []});
 setRoute({name: 'scCollection', id: SET});
 viewScCollection(SET);
 onBridge({op: 'providerCollection', payload: {source: 'soundcloud', query_id: request, failed: false, collection: {id: 'soundcloud:playlists:7', title: 'Night EP', kind: 'ep', artist: 'Uploader', permalink: SET, trackCount: 12}, tracks: range(1, 12)}});
 const html = viewScCollection(SET);
 assert.match(html, /data-act="scRun" data-kind="collection"[^>]*>[^<]*<svg[\s\S]*?Play</);
 assert.match(html, /data-shuffle="1"[^>]*>[\s\S]*?Shuffle</);
 assert.equal(playPage('collection', SET, false), true);
 settleHost();
 assert.deepEqual(tail.map(e => e.entry.track.identity.soundCloud), linksOf(range(2, 7)));
 playToTheEnd();
 assert.deepEqual(played, linksOf(range(1, 12)));

 playPage('collection', SET, true);
 settleHost();
 playToTheEnd();
 assert.equal(new Set(played.slice(12)).size, 12);
 assert.equal(played.length, 24);
});

test('the artist page offers Play and Shuffle, also when it has releases and a song list but no top songs', () => {
 const {answer} = setup({tracks: []});
 let html = viewScArtist(REF);
 assert.match(html, /aria-label="Shuffle Uploader"/);
 assert.match(html, /aria-label="Play Uploader"/);
 assert.match(html, /data-act="scRun" data-kind="artist"[^>]*data-shuffle="1"/);
 answer({tracks: range(1, 3)});
 assert.equal(playPage('artist', REF, false), true);
 settleHost();
 playToTheEnd();
 assert.deepEqual(played, linksOf(range(1, 3)));
 html = viewScArtist(REF);
 assert.match(html, /aria-label="Songs"/);
});

test('songs the listener already queued play first and do not stop the run from going on', () => {
 const {answer} = setup({tracks: range(1, 8)});
 answer({tracks: range(1, 30), next: 'p2'});
 const old = n => entry(++nextId, 'https://soundcloud.com/other/old-' + n);
 current = old(0); tail = [1, 2, 3, 4, 5, 6].map(old); publish(); env.take(); played = [];
 assert.equal(playPage('artist', REF, false), true);
 settleHost();
 assert.equal(played[0], link(1));
 // The six songs queued before sit ahead of the page's songs, so the run has to count only its own.
 assert.equal(tail.length, 6 + RUN_WINDOW, 'the page songs were added behind them');
 for (let i = 0; i < 6 + RUN_WINDOW; i++) endSong();
 assert.ok(SC.run, 'the run lives on while a song queued before it plays');
 assert.deepEqual(played.slice(1, 7), [1, 2, 3, 4, 5, 6].map(n => 'https://soundcloud.com/other/old-' + n));
 assert.deepEqual(played.slice(7), linksOf(range(2, 7)));
 while (asked.length < 2 && current) endSong();
 assert.equal(asked.length, 2, 'the next page of the list is asked for once the run runs low');
 answer({tracks: range(31, 40)});
 playToTheEnd();
 const page = played.filter(l => l.includes('/track-'));
 assert.deepEqual(page, linksOf(range(1, 40)), 'every page song played once, in order, after the older ones');
});

/* With words in the page's filter box, Play and Shuffle play the songs that box lists and no others. */
test('Play with a filter active plays the filtered list, from every page, and not the top songs', () => {
 const {answer} = setup({tracks: range(1, 8)});
 answer({tracks: range(1, 30), next: 'p2'});
 setListQuery('scSongs:' + REF, 'track 2');
 const wanted = n => String(n).includes('2');
 assert.equal(playPage('artist', REF, false), true);
 assert.equal(env.calls[0][1].permalink, link(2), 'the first match plays, not the first top song');
 settleHost();
 while (asked.length < 2 && current) endSong();
 assert.equal(asked.length, 2, 'the catalog is searched: the next page is asked for while matches are short');
 answer({tracks: range(31, 50)});
 playToTheEnd();
 assert.deepEqual(played, linksOf(range(1, 50).filter(t => wanted(+t.title.slice(6)))), 'every match, in list order, each once');
 assert.ok(!played.includes(link(1)) && !played.includes(link(3)), 'nothing that does not match');
 clearListQuery('scSongs:' + REF);
});

test('Shuffle with a filter active mixes only the songs that match', () => {
 const {answer} = setup({tracks: range(1, 8)});
 let seed = 11;
 SC.random = () => (seed = (seed * 48271) % 2147483647) / 2147483647;
 answer({tracks: range(1, 30)});
 setListQuery('scSongs:' + REF, 'track 1');
 assert.equal(playPage('artist', REF, true), true);
 settleHost();
 playToTheEnd();
 // "track 1" needs a 1 in the title: 1, 10 to 19 and 21.
 const matching = linksOf(range(1, 30).filter(t => /1/.test(t.title)));
 assert.equal(matching.length, 12);
 assert.deepEqual([...played].sort(), [...matching].sort(), 'the matches, once each');
 assert.notDeepEqual(played, matching, 'in a mixed order');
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

test('Play on a release of 74 songs starts at once on the 50 it holds and keeps loading the rest, in order, as the queue runs low', () => {
 const {answerPage} = setupRelease();
 assert.equal(asked.length, 1, 'the first page is asked for as the page opens');
 assert.equal(playPage('collection', SET, false), true);
 // The first song does not wait for any page.
 assert.deepEqual(env.calls.map(([op, p]) => [op, p.permalink, p.placement]), [['addSoundCloudLink', link(1), 'now']]);
 settleHost();
 assert.deepEqual(tail.map(e => e.entry.track.identity.soundCloud), linksOf(range(2, 7)), 'Up next is filled from the songs it holds');
 // The first page arrives with the same songs again: they are not queued twice.
 answerPage({tracks: range(1, 50), next: 'set~50'});
 while (asked.length < 2 && current) endSong();
 assert.deepEqual(asked[1], {source: 'soundcloud', ref: SET, cursor: 'set~50'}, 'the next page is asked for once the run runs low');
 answerPage({tracks: range(51, 74)});
 playToTheEnd();
 assert.deepEqual(played, linksOf(range(1, 74)), 'all 74, each once, in the release\'s order');
 assert.ok(widest <= RUN_LOW + RUN_WINDOW, 'the host never holds the whole list: ' + widest);
 assert.equal(SC.run, null);
});

test('Shuffle on a release mixes all 74 songs, also the ones that came on a later page', () => {
 const {answerPage} = setupRelease();
 let seed = 5;
 SC.random = () => (seed = (seed * 48271) % 2147483647) / 2147483647;
 answerPage({tracks: range(1, 50), next: 'set~50'});
 assert.equal(playPage('collection', SET, true), true);
 settleHost();
 while (asked.length < 2 && current) endSong();
 answerPage({tracks: range(51, 74)});
 playToTheEnd();
 assert.equal(played.length, 74);
 assert.deepEqual([...played].sort(), linksOf(range(1, 74)).sort(), 'every song once');
 assert.notDeepEqual(played, linksOf(range(1, 74)), 'in a mixed order');
});

test('a page of a release that fails keeps the songs already queued, and playing something else stops the run', () => {
 let {answerPage} = setupRelease();
 answerPage({tracks: range(1, 50), next: 'set~50'});
 playPage('collection', SET, false);
 settleHost();
 while (asked.length < 2 && current) endSong();
 answerPage({tracks: [], failed: true});
 playToTheEnd();
 assert.deepEqual(played, linksOf(range(1, 50)), 'what was loaded still plays, quietly');
 assert.equal(SC.run, null);

 ({answerPage} = setupRelease());
 answerPage({tracks: range(1, 50), next: 'set~50'});
 playPage('collection', SET, false);
 settleHost();
 songStarts.n++;
 current = entry(++nextId, 'https://soundcloud.com/other/song'); tail = []; publish();
 settleHost();
 assert.equal(SC.run, null, 'the run is cancelled');
 const before = asked.length;
 answerPage({tracks: range(1, 50), next: 'set~50'});
 assert.equal(asked.length, before, 'no page is asked for after the listener moved on');
 assert.deepEqual(env.take(), [], 'and nothing more is sent');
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
 while (asked.length < 2 && current) endSong();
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
 assert.equal(env.calls[0][1].permalink, link(1));
 assert.equal(env.calls[0][1].placement, 'now');
 settleHost();
 playToTheEnd();
 assert.deepEqual(played, linksOf(range(1, 9)));
});

test('a press that waits for the first page is dropped when the listener plays something else or no song comes', () => {
 let {answer} = setup({tracks: []});
 playPage('artist', REF, false);
 songStarts.n++;
 current = entry(++nextId, 'https://soundcloud.com/other/song'); publish(); env.take();
 answer({tracks: range(1, 5)});
 assert.equal(SC.run, null);
 assert.deepEqual(env.take(), [], 'the later choice stands');

 ({answer} = setup({tracks: []}));
 playPage('artist', REF, false);
 answer({tracks: [], failed: true});
 assert.equal(SC.run, null);
 assert.deepEqual(env.take(), []);
});

test('playing something else while a song of the run is being read stops the rest from being sent', () => {
 const {answer} = setup({tracks: range(1, 8)});
 answer({tracks: range(1, 30), next: 'p2'});
 playPage('artist', REF, false);
 // The first song starts; the run asks for the second, which the host is still reading.
 env.take();
 current = entry(++nextId, link(1)); publish();
 assert.deepEqual(env.take().map(([op, p]) => [op, p.permalink, p.placement]), [['addSoundCloudLink', link(2), 'end']]);
 // The listener plays a song of their own now.
 songStarts.n++;
 current = entry(++nextId, 'https://soundcloud.com/other/song'); tail = []; publish();
 assert.equal(SC.run, null);
 // The host finishes reading the second song: nothing after it is asked for.
 tail.push(entry(++nextId, link(2))); publish();
 settleHost();
 assert.deepEqual(sentLinks(), [], 'no further song is sent');
});

const tailLinks = () => tail.map(e => e.entry.track.identity.soundCloud);
/* Answers one request the page has sent, so a test can act between two songs of a batch. */
function readOne() {
 const calls = env.take().filter(([op]) => op === 'addSoundCloudLink');
 assert.equal(calls.length, 1, 'one link is read at a time');
 tail.push(entry(++nextId, calls[0][1].permalink)); publish();
}

test('Add to queue on a release of 74 songs adds the 50 it holds, then the rest in order as pages arrive', () => {
 const {answerPage} = setupRelease();
 queuePage(SET);
 assert.deepEqual(env.calls.map(([op, p]) => [op, p.permalink, p.placement]), [['addSoundCloudLink', link(1), 'end']]);
 settleHost();
 assert.deepEqual(tailLinks(), linksOf(range(1, 50)));
 // The first page holds the same songs again: none is added twice, and the page after it is asked for.
 answerPage({tracks: range(1, 50), next: 'set~50'});
 assert.deepEqual(asked[1], {source: 'soundcloud', ref: SET, cursor: 'set~50'});
 assert.deepEqual(env.take(), []);
 answerPage({tracks: range(51, 74)});
 settleHost();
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
 for (const [stop, name] of [[() => send('playNow', {}), 'another song'], [() => send('startCollection', {}), 'another list'], [() => send('startList', {}), 'another list of the page'],
  [() => playLink('https://soundcloud.com/other/song'), 'a SoundCloud song'], [() => playPage('collection', SET, false), 'Play']]) {
  setupRelease();
  queuePage(SET);
  send('next'); send('jump', {});
  readOne();
  assert.equal(env.calls.filter(([op]) => op === 'addSoundCloudLink').at(-1)[1].permalink, link(2), 'skipping does not stop it');
  stop();
  // The host's next word, as after any choice: the song it was reading is queued and nothing after it is asked for.
  settleHost();
  publish();
  assert.ok(!tailLinks().includes(link(10)) || name === 'Play', name + ' stops the songs not sent yet');
  assert.ok(!SC.batch.includes(link(50)) || name === 'Play', name);
  if (name === 'Play') { cancelRun(); assert.ok(!tailLinks().includes(link(50)), 'Play replaces the add'); }
  assert.equal(SC.state === 'adding', false, name);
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
  assert.deepEqual(env.take().map(([op]) => op), ['clearQueue'], name);
  tail = [];
  publish();
  answerPage({tracks: range(1, 50), next: 'set~50'});
  answerPage({tracks: range(51, 74)});
  settleHost();
  assert.deepEqual(tailLinks(), [], name);
 }
});
