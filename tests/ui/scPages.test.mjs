import test from 'node:test';
import assert from 'node:assert/strict';
import {installEnv} from './env.mjs';

installEnv();
const {onAddons, providerArtistState, requestProviderArtistTracks, resetAddons} = await import('../../ui/js/addons.js');
const {songMenuItems} = await import('../../ui/js/actions.js');
const {onBridge} = await import('../../ui/js/host.js');
const {routeValid, setRoute} = await import('../../ui/js/router.js');
const {artistMenuItems} = await import('../../ui/js/rowMenus.js');
const {SC, onLinkError, onLinkQueued, playLink, queueLinks, resetLink, scArtistFromTrack, scSetLink, scUserLink} = await import('../../ui/js/soundcloud.js');
const {Lib} = await import('../../ui/js/state.js');
const {clearListQuery, setListQuery} = await import('../../ui/js/logic/listTools.js');
const {clearListFilter, listFilterKey} = await import('../../ui/js/listActions.js');
const {resolveShortcut, shortcutContext} = await import('../../ui/js/shortcuts.js');
const {viewScArtist} = await import('../../ui/js/views/scArtist.js');
const {viewScCollection} = await import('../../ui/js/views/scCollection.js');

async function withBridge(overrides, fn) {
 const bridge = globalThis.window.banana;
 const saved = new Map();
 for (const [k, v] of Object.entries(overrides)) {
  saved.set(k, {had: Object.prototype.hasOwnProperty.call(bridge, k), value: bridge[k]});
  bridge[k] = v;
 }
 try {
  return await fn();
 } finally {
  for (const [k, {had, value}] of saved) {
   if (had) bridge[k] = value; else delete bridge[k];
  }
 }
}

test('SoundCloud user and set permalink helpers canonicalize valid URLs and reject invalid ones', () => {
 assert.equal(scUserLink('https://www.soundcloud.com/Uploader_1/?si=abc'), 'https://soundcloud.com/Uploader_1');
 assert.equal(scUserLink('https://soundcloud.com/discover'), null);
 assert.equal(scUserLink('https://soundcloud.com/uploader/track'), null);
 assert.equal(scSetLink('https://m.soundcloud.com/uploader/sets/night-ep/'), 'https://soundcloud.com/uploader/sets/night-ep');
 assert.equal(scSetLink('https://soundcloud.com/uploader/night-ep'), null);
 assert.equal(scArtistFromTrack('https://soundcloud.com/uploader/night-drive'), 'https://soundcloud.com/uploader');
 assert.equal(routeValid({name: 'scArtist', id: 'https://soundcloud.com/uploader'}), true);
 assert.equal(routeValid({name: 'scArtist', id: 'https://evil.test/x'}), false);
 assert.equal(routeValid({name: 'scCollection', id: 'https://soundcloud.com/uploader/sets/night-ep'}), true);
 assert.equal(routeValid({name: 'scCollection', id: 'https://soundcloud.com/uploader/track'}), false);
});

test('SoundCloud artist and collection pages render standard layout with attribution rules and context menu links', async () => {
 resetAddons();
 const sent = [];
 let nextId = 500;
 try {
  await withBridge({
   providerArtist: payload => { sent.push(['artist', payload]); return ++nextId; },
   providerCollection: payload => { sent.push(['collection', payload]); return ++nextId; },
   addSoundCloudLink: () => 999
  }, () => {
   // Without the add-on enabled, pages show a calm Settings prompt.
   assert.match(viewScArtist('https://soundcloud.com/uploader'), /Turn on the SoundCloud add-on in Settings/);
   assert.match(viewScCollection('https://soundcloud.com/uploader/sets/night-ep'), /Turn on the SoundCloud add-on in Settings/);

   onAddons({
    addons: [{
     id: 'soundcloud-web',
     name: 'SoundCloud (unofficial)',
     version: '0.1.2',
     kind: 'provider',
     source: 'soundcloud',
     capabilities: ['search', 'resolve', 'browse'],
     disclaimer: 'Use at your own risk.',
     state: 'on'
    }]
   });

   setRoute({name: 'scArtist', id: 'https://soundcloud.com/uploader'});
   const loadingArtist = viewScArtist('https://soundcloud.com/uploader');
   assert.match(loadingArtist, /Loading SoundCloud artist\.\.\./);
   const artistQueryId = nextId;
   assert.deepEqual(sent[0], ['artist', {source: 'soundcloud', ref: 'https://soundcloud.com/uploader'}]);

   onBridge({
    op: 'providerArtist',
    payload: {
     source: 'soundcloud',
     query_id: artistQueryId,
     artist: {
      id: 'soundcloud:users:42',
      name: 'Uploader',
      permalink: 'https://soundcloud.com/uploader',
      location: 'Warsaw, PL',
      followersCount: 1200,
      trackCount: 3
     },
     tracks: [{
      identity: {soundCloud: 'https://soundcloud.com/uploader/night-drive'},
      title: 'Night Drive',
      artist: 'Uploader',
      durationMs: 215000
     }],
     collections: [
      {
       id: 'soundcloud:playlists:7',
       title: 'Night EP',
       kind: 'ep',
       artist: 'Uploader',
       permalink: 'https://soundcloud.com/uploader/sets/night-ep',
       releaseYear: '2025',
       trackCount: 4
      },
      {
       id: 'soundcloud:playlists:8',
       title: 'Late Mix',
       kind: 'playlist',
       artist: 'Uploader',
       permalink: 'https://soundcloud.com/uploader/sets/late-mix',
       trackCount: 10
      }
     ],
     failed: false
    }
   });
   const artistHtml = viewScArtist('https://soundcloud.com/uploader');
   assert.match(artistHtml, /<h1>Uploader<\/h1>/);
   assert.match(artistHtml, /aria-label="SoundCloud"/);
   assert.match(artistHtml, /Night Drive/);
   assert.match(artistHtml, /data-route="scCollection" data-id="https:\/\/soundcloud\.com\/uploader\/sets\/night-ep"/);
   assert.match(artistHtml, /aria-label="Singles and EPs"/);
   assert.doesNotMatch(artistHtml, /aria-label="Albums"/, 'an artist with no album has no empty shelf');
   assert.match(artistHtml, /Playlists/);
   // Attribution rules: no repeated "Uploaded by" and no visible "Open on SoundCloud" link.
   assert.doesNotMatch(artistHtml, /Uploaded by/i);
   assert.doesNotMatch(artistHtml, /Open on SoundCloud/i);
   assert.doesNotMatch(artistHtml, /href=/i);

   // Song context menu offers "Go to artist" and "Open on SoundCloud".
   const songId = 'sc.browse.https://soundcloud.com/uploader/night-drive';
   assert.ok(Lib.songs.has(songId));
   const songItems = songMenuItems(songId);
   assert.ok(songItems.some(i => i.id === 'artist' && i.label === 'Go to artist'));
   assert.ok(songItems.some(i => i.id === 'open' && i.label === 'Open on SoundCloud'));

   // Artist context menu offers "Open on SoundCloud" (and "Go to artist" when not already on that artist page).
   setRoute({name: 'search', q: 'night'});
   const menuOffPage = artistMenuItems({kind: 'artist', source: 'soundcloud', name: 'Uploader', ref: 'https://soundcloud.com/uploader'});
   assert.ok(menuOffPage.some(i => i.id === 'open' && i.label === 'Go to artist'));
   assert.ok(menuOffPage.some(i => i.id === 'openExternal' && i.label === 'Open on SoundCloud'));

   // Collection page renders album header, artist link, tracks, and obeys attribution rules.
   setRoute({name: 'scCollection', id: 'https://soundcloud.com/uploader/sets/night-ep'});
   const loadingCol = viewScCollection('https://soundcloud.com/uploader/sets/night-ep');
   assert.match(loadingCol, /Loading from SoundCloud\.\.\./);
   const colQueryId = nextId;
   onBridge({
    op: 'providerCollection',
    payload: {
     source: 'soundcloud',
     query_id: colQueryId,
     collection: {
      id: 'soundcloud:playlists:7',
      title: 'Night EP',
      kind: 'ep',
      artist: 'Uploader',
      artistPermalink: 'https://soundcloud.com/uploader',
      permalink: 'https://soundcloud.com/uploader/sets/night-ep',
      releaseYear: '2025',
      trackCount: 1
     },
     tracks: [{
      identity: {soundCloud: 'https://soundcloud.com/uploader/night-drive'},
      title: 'Night Drive',
      artist: 'Uploader',
      durationMs: 215000
     }],
     failed: false
    }
   });
   const colHtml = viewScCollection('https://soundcloud.com/uploader/sets/night-ep');
   assert.match(colHtml, /<h1>Night EP<\/h1>/);
   assert.match(colHtml, /data-route="scArtist" data-id="https:\/\/soundcloud\.com\/uploader"/);
   assert.match(colHtml, /Night Drive/);
   assert.match(colHtml, /3:35/);
   assert.doesNotMatch(colHtml, /Uploaded by/i);
   assert.doesNotMatch(colHtml, /Open on SoundCloud/i);
   assert.doesNotMatch(colHtml, /href=/i);
  });
 } finally {
  setRoute({name: 'home'});
  resetAddons();
 }
});

test('Collection Add to queue queues every playable SoundCloud track in collection order', async () => {
 resetAddons();
 resetLink();
 const queued = [];
 try {
  await withBridge({
   addSoundCloudLink: payload => { queued.push(payload); return queued.length; }
  }, () => {
   const links = [
    'https://soundcloud.com/uploader/track-1',
    'https://soundcloud.com/uploader/track-2',
    'https://soundcloud.com/uploader/track-3'
   ];
   assert.equal(queueLinks(links), true);
   assert.deepEqual(queued, [{permalink: links[0], placement: 'end'}]);

   // Track 1 arrives in queue -> track 2 is sent next.
   onLinkQueued([{id: 1, track: {identity: {soundCloud: links[0]}}}]);
   assert.deepEqual(queued, [
    {permalink: links[0], placement: 'end'},
    {permalink: links[1], placement: 'end'}
   ]);

   // Even if track 2 lookup fails, track 3 is still queued.
   assert.equal(onLinkError('lookupFailed'), true);
   assert.deepEqual(queued, [
    {permalink: links[0], placement: 'end'},
    {permalink: links[1], placement: 'end'},
    {permalink: links[2], placement: 'end'}
   ]);

   onLinkQueued([
    {id: 1, track: {identity: {soundCloud: links[0]}}},
    {id: 2, track: {identity: {soundCloud: links[2]}}}
   ]);
   assert.equal(queued.length, 3);
  });
 } finally {
  resetLink();
  resetAddons();
 }
});

test('A single-track Play now during an in-progress collection batch runs next and resumes the remaining collection tracks', async () => {
 resetAddons();
 resetLink();
 const queued = [];
 try {
  await withBridge({
   addSoundCloudLink: payload => { queued.push(payload); return queued.length; }
  }, () => {
   const links = [
    'https://soundcloud.com/uploader/col-1',
    'https://soundcloud.com/uploader/col-2',
    'https://soundcloud.com/uploader/col-3'
   ];
   const solo = 'https://soundcloud.com/other/play-now';
   assert.equal(queueLinks(links), true);
   assert.deepEqual(queued, [{permalink: links[0], placement: 'end'}]);

   // Intervening Play now while track 1 is still resolving runs next without dropping tracks 2 and 3.
   playLink(solo);
   onLinkQueued([{id: 10, track: {identity: {soundCloud: links[0]}}}]);
   assert.deepEqual(queued, [
    {permalink: links[0], placement: 'end'},
    {permalink: solo, placement: 'now'}
   ]);

   // Once Play now settles, the remaining collection tracks resume in order.
   onLinkQueued([
    {id: 11, track: {identity: {soundCloud: solo}}},
    {id: 10, track: {identity: {soundCloud: links[0]}}}
   ]);
   assert.deepEqual(queued[2], {permalink: links[1], placement: 'end'});

   onLinkQueued([
    {id: 11, track: {identity: {soundCloud: solo}}},
    {id: 10, track: {identity: {soundCloud: links[0]}}},
    {id: 12, track: {identity: {soundCloud: links[1]}}}
   ]);
   assert.deepEqual(queued[3], {permalink: links[2], placement: 'end'});
   onLinkQueued([
    {id: 11, track: {identity: {soundCloud: solo}}},
    {id: 10, track: {identity: {soundCloud: links[0]}}},
    {id: 12, track: {identity: {soundCloud: links[1]}}},
    {id: 13, track: {identity: {soundCloud: links[2]}}}
   ]);
   assert.equal(queued.length, 4);
  });
 } finally {
  clearTimeout(SC.timer);
  SC.state = 'idle';
  resetLink();
  resetAddons();
 }
});

test('Queueing two 50-track collections before the first lookup finishes preserves every track in order', async () => {
 resetAddons();
 resetLink();
 const queued = [];
 try {
  await withBridge({
   addSoundCloudLink: payload => { queued.push(payload); return queued.length; }
  }, () => {
   const first = Array.from({length: 50}, (_, i) => `https://soundcloud.com/uploader/first-${i + 1}`);
   const second = Array.from({length: 50}, (_, i) => `https://soundcloud.com/uploader/second-${i + 1}`);
   const expected = [...first, ...second];

   assert.equal(queueLinks(first), true);
   assert.equal(queueLinks(second), true);
   assert.equal(queued.length, 1);
   assert.equal(SC.batch.length, 99);

   const entries = [];
   for (let i = 0; i < expected.length; i++) {
    assert.deepEqual(queued[i], {permalink: expected[i], placement: 'end'});
    entries.push({id: 100 + i, track: {identity: {soundCloud: expected[i]}}});
    onLinkQueued(entries);
   }
   assert.equal(queued.length, 100);
   assert.equal(SC.batch.length, 0);
  });
 } finally {
  clearTimeout(SC.timer);
  SC.state = 'idle';
  resetLink();
  resetAddons();
 }
});

/* Opens the artist page with `extra` in the host's answer and returns a way to draw it again. */
/* `feed` is an add-on that lists every track a page at a time (`browseTracks`): `asked` holds each page request the page sent, and
   `answer` replies to the newest. An older add-on has neither. */
async function withArtist(extra, fn, {feed = false} = {}) {
 resetAddons();
 let request = 900;
 const asked = [];
 try {
  await withBridge({providerArtist: () => ++request, providerCollection: () => ++request, providerArtistTracks: payload => { asked.push({...payload, query: request + 1}); return ++request; }, addSoundCloudLink: () => 1}, () => {
   onAddons({addons: [{id: 'soundcloud-web', name: 'SoundCloud (unofficial)', source: 'soundcloud', capabilities: ['search', 'resolve', 'browse', ...(feed ? ['browseTracks'] : [])], state: 'on'}]});
   const ref = 'https://soundcloud.com/uploader';
   setRoute({name: 'scArtist', id: ref});
   viewScArtist(ref);
   onBridge({op: 'providerArtist', payload: {source: 'soundcloud', query_id: request, failed: false,
    artist: {id: 'soundcloud:users:42', name: 'Uploader', permalink: ref, trackCount: 76, followersCount: 8041},
    tracks: [], collections: [], ...extra}});
   fn({ref, query: request, asked, draw: () => viewScArtist(ref),
    answer: (payload) => onBridge({op: 'providerArtistTracks', payload: {source: 'soundcloud', query_id: asked[asked.length - 1].query, failed: false, ...payload}})});
  });
 } finally {
  setRoute({name: 'home'});
  resetAddons();
 }
}

const scTrack = n => ({identity: {soundCloud: 'https://soundcloud.com/uploader/track-' + n}, title: 'Track ' + n, artist: 'Uploader', durationMs: 180000});
const scSet = (n, kind, releaseYear) => ({id: 'soundcloud:playlists:' + n, title: 'Set ' + n, kind, artist: 'Uploader', permalink: 'https://soundcloud.com/uploader/sets/set-' + n, releaseYear, trackCount: 3});
const art = n => '/art/' + String(n).padStart(32, '0') + '.jpg';
const latestOf = html => /<section class="latest"[\s\S]*?<\/section>/.exec(html)?.[0] || '';

test('the SoundCloud artist page has no Follow button, and the newest release is never a playlist when there are tracks', async () => {
 await withArtist({tracks: [scTrack(1)], collections: [scSet(1, 'playlist'), scSet(2, 'album', '2023'), scSet(3, 'ep', '2025')]}, ({draw}) => {
  const html = draw();
  assert.doesNotMatch(html, /Follow</);
  assert.doesNotMatch(html, /data-act="follow"/);
  assert.match(latestOf(html), /Latest release/);
  assert.match(latestOf(html), /Set 3/);
 });
 await withArtist({tracks: [scTrack(1)], collections: [scSet(1, 'playlist')]}, ({draw}) => {
  const html = draw();
  assert.equal(latestOf(html), '');
  assert.match(html, /<h2>Playlists<\/h2>/);
 });
 // With nothing else, a playlist stands in, is called one, and is not listed twice.
 await withArtist({collections: [scSet(1, 'playlist')]}, ({draw}) => {
  const html = draw();
  assert.match(latestOf(html), /<h2>Playlist<\/h2>/);
  assert.doesNotMatch(html, /Latest release|<h2>Playlists<\/h2>/);
 });
});

const songRows = html => [...html.matchAll(/<div class="findRow[^"]*" data-song="[^"]*">/g)].length;
const songsOf = html => /<section class="sec scall" aria-label="Songs">[\s\S]*?<\/section>/.exec(html)?.[0] || '';
const numbered = (from, count) => Array.from({length: count}, (_, i) => scTrack(from + i));

test('an add-on that cannot list every track keeps the artist answer in a Songs list and says when that is not all of them', async () => {
 const tracks = numbered(1, 9);
 await withArtist({tracks}, ({asked, draw}) => {
  const html = draw();
  assert.equal([...html.matchAll(/class="toprow/g)].length, 6);
  assert.equal(songRows(songsOf(html)), 9);
  assert.match(songsOf(html), /Showing 9 of 76 tracks\./);
  assert.doesNotMatch(html, /scArtistSongs|Show all/);
  assert.deepEqual(asked, [], 'an add-on that did not say browseTracks is never asked for a page');
 });
 // Six songs are all in Top songs already.
 await withArtist({tracks: tracks.slice(0, 6)}, ({draw}) => assert.equal(songsOf(draw()), ''));
});

test('every track of an artist comes below the playlists, a page at a time, newest first', async () => {
 await withArtist({tracks: numbered(1, 3), collections: [scSet(1, 'playlist')]}, ({ref, asked, draw, answer}) => {
  // The first page is asked for as the page opens, once, however often it is drawn.
  let html = draw();
  draw();
  assert.deepEqual(asked.map(({query, ...ask}) => ask), [{source: 'soundcloud', ref}]);
  assert.match(songsOf(html), /Loading songs\.\.\./);
  assert.ok(html.indexOf('<h2>Playlists</h2>') < html.indexOf('aria-label="Songs"'), 'the songs come after the playlists');

  answer({tracks: numbered(100, 50), next: 'page-2'});
  html = draw();
  assert.equal(songRows(songsOf(html)), 50);
  assert.match(songsOf(html), /Showing 50 of 76 tracks\./);
  assert.match(songsOf(html), /data-act="scArtistSongs"[^>]*>Show more songs</);
  assert.equal(asked.length, 1, 'the next page waits for the click');

  // The click asks with the cursor the page named, and a second answer is added under the first.
  assert.equal(requestProviderArtistTracks('soundcloud', ref).state, 'loading');
  assert.deepEqual(asked.map(({query, ...ask}) => ask)[1], {source: 'soundcloud', ref, cursor: 'page-2'});
  html = draw();
  assert.match(songsOf(html), /Loading more songs\.\.\./);
  assert.equal(requestProviderArtistTracks('soundcloud', ref).state, 'loading');
  assert.equal(asked.length, 2, 'a page already on its way is not asked for twice');
  answer({tracks: numbered(200, 26)});
  html = draw();
  assert.equal(songRows(songsOf(html)), 76);
  assert.match(songsOf(html), /<span>76<\/span>/, 'the numbers go on from the first page');
  assert.doesNotMatch(songsOf(html), /Show more songs|Showing/);
  requestProviderArtistTracks('soundcloud', ref);
  assert.equal(asked.length, 2, 'the last page names no next one, so none is asked for');
 }, {feed: true});
});

test('a page of songs that fails keeps the ones already shown and can be tried again; an empty page with a cursor still offers more', async () => {
 await withArtist({tracks: numbered(1, 8)}, ({ref, asked, draw, answer}) => {
  // The first page fails: the page falls back to what the artist answer held, and says it could not load the rest.
  draw();
  answer({tracks: [], failed: true});
  let html = draw();
  assert.equal(songRows(songsOf(html)), 8);
  assert.match(songsOf(html), /Could not load all songs\. <button[^>]*data-act="scArtistSongs"/);
  assert.equal(asked.length, 1, 'a failed first page is not asked for again until the user tries again');
  requestProviderArtistTracks('soundcloud', ref);
  assert.equal(asked.length, 2);
  answer({tracks: numbered(100, 20), next: 'page-2'});
  assert.equal(songRows(songsOf(draw())), 20);
  // A later page fails: what loaded stays.
  requestProviderArtistTracks('soundcloud', ref);
  answer({tracks: [], failed: true});
  html = draw();
  assert.equal(songRows(songsOf(html)), 20);
  assert.match(songsOf(html), /Could not load more songs\. <button/);
  requestProviderArtistTracks('soundcloud', ref);
  assert.deepEqual(asked[asked.length - 1].cursor, 'page-2', 'trying again asks for the same page');
  // SoundCloud's own pages are often empty, so a page with no songs and a cursor is not the end: the button asks again.
  answer({tracks: [], next: 'page-3'});
  html = draw();
  assert.equal(songRows(songsOf(html)), 20);
  assert.match(songsOf(html), /Show more songs/);
  requestProviderArtistTracks('soundcloud', ref);
  assert.equal(asked[asked.length - 1].cursor, 'page-3');
  // Only a page without a cursor ends it.
  answer({tracks: numbered(300, 2)});
  html = draw();
  assert.equal(songRows(songsOf(html)), 22);
  assert.doesNotMatch(songsOf(html), /Show more songs/);
 }, {feed: true});
});

test('a failure of the song list never takes the artist page away', async () => {
 await withArtist({tracks: numbered(1, 2)}, ({draw, answer}) => {
  draw();
  answer({tracks: [], failed: true});
  const html = draw();
  assert.match(html, /<h1>Uploader<\/h1>/);
  assert.match(html, /aria-label="Top songs"/);
  assert.match(songsOf(html), /Could not load all songs\./);
 }, {feed: true});
});

test('an artist with releases but no top songs still asks for the song list, and a failed first page keeps its Try again', async () => {
 await withArtist({collections: [scSet(1, 'album', '2023')]}, ({ref, asked, draw, answer}) => {
  let html = draw();
  assert.equal(asked.length, 1, 'the list is asked for although the overview holds no songs');
  assert.match(songsOf(html), /Loading songs\.\.\./);
  answer({tracks: [], failed: true});
  html = draw();
  assert.match(songsOf(html), /Could not load all songs\. <button[^>]*data-act="scArtistSongs"/);
  requestProviderArtistTracks('soundcloud', ref);
  answer({tracks: numbered(1, 5)});
  assert.equal(songRows(songsOf(draw())), 5);
 }, {feed: true});
 // Nothing at all: the song list alone makes the page, and an empty one says so.
 await withArtist({}, ({draw, answer}) => {
  assert.match(draw(), /Loading songs\.\.\./);
  answer({tracks: numbered(1, 3)});
  const html = draw();
  assert.doesNotMatch(html, /No public tracks or releases/);
  assert.equal(songRows(songsOf(html)), 3);
 }, {feed: true});
 await withArtist({}, ({draw, answer}) => {
  draw();
  answer({tracks: []});
  assert.match(draw(), /SoundCloud doesn't let these songs play here\./);
 }, {feed: true});
});

test('an artist whose songs are all held back says so, without controls or a total, and an artist with none keeps the old line', async t => {
 t.mock.timers.enable({apis: ['setTimeout']});
 await withArtist({}, ({asked, draw, answer}) => {
  draw();
  // Empty pages with a next one are read on: the first few at once, the others one a second. No button is offered meanwhile.
  for (let page = 1; page <= 6; page++) {
   assert.equal(asked.length, page);
   answer({tracks: [], next: 'page-' + (page + 1)});
   const html = draw();
   draw();
   assert.match(songsOf(html), /Loading songs\.\.\./);
   assert.doesNotMatch(html, /data-act="scRun"|Show more songs/);
   if (page < 4) continue;
   t.mock.timers.tick(999);
   assert.equal(asked.length, page, 'page ' + (page + 1) + ' waits its second');
   t.mock.timers.tick(1);
  }
  answer({tracks: []});
  const html = draw();
  assert.match(html, /SoundCloud doesn't let these songs play here\./);
  assert.match(html, /8,041 followers/);
  assert.doesNotMatch(html, /data-act="scRun"|76 tracks|Show more songs|<h2>Songs/);
 }, {feed: true});
 // A page that fails stops the reading on and claims nothing.
 await withArtist({}, ({asked, draw, answer}) => {
  draw();
  answer({tracks: [], next: 'page-2'});
  draw();
  answer({tracks: [], failed: true});
  const html = draw();
  draw();
  assert.equal(asked.length, 2);
  assert.match(html, /Try again/);
  assert.doesNotMatch(html, /doesn't let/);
 }, {feed: true});
 await withArtist({artist: {id: 'soundcloud:users:42', name: 'Uploader', permalink: 'https://soundcloud.com/uploader', trackCount: 0}}, ({draw, answer}) => {
  draw();
  answer({tracks: []});
  assert.match(draw(), /No public tracks or releases found/);
 }, {feed: true});
});

test('a long list of held back songs ends at the page limit with the same line, also below an artist\'s releases', async t => {
 t.mock.timers.enable({apis: ['setTimeout']});
 const artist = {id: 'soundcloud:users:42', name: 'Uploader', permalink: 'https://soundcloud.com/uploader', trackCount: 3000, followersCount: 8041};
 for (const collections of [[], [scSet(1, 'album', '2023')]]) {
  await withArtist({artist, collections}, ({asked, draw, answer}) => {
   draw();
   for (let page = 1; page <= 40; page++) {
    assert.equal(asked.length, page);
    answer({tracks: [], next: 'page-' + (page + 1)});
    draw();
    t.mock.timers.tick(1000);
   }
   assert.equal(asked.length, 40);
   const html = draw();
   assert.equal(html.split('SoundCloud doesn\'t let these songs play here.').length, 2, 'said once');
   assert.doesNotMatch(html, /data-act="scRun"|Showing the first|Show more songs|3,?000/);
   assert.equal(/<h2>Songs<\/h2>/.test(html), collections.length > 0);
  }, {feed: true});
 }
});

test('the reading on stops when the page is left and goes on when it is opened again', async t => {
 t.mock.timers.enable({apis: ['setTimeout']});
 await withArtist({}, ({ref, asked, draw, answer}) => {
  draw();
  for (let page = 1; page <= 4; page++) { answer({tracks: [], next: 'page-' + (page + 1)}); draw(); }
  setRoute({name: 'home'});
  t.mock.timers.tick(5000);
  assert.equal(asked.length, 4);
  setRoute({name: 'scArtist', id: ref});
  draw();
  t.mock.timers.tick(1000);
  assert.equal(asked.length, 5);
 }, {feed: true});
});

test('an artist with some songs held back gets Play, Shuffle and the list with the first song that can play', async t => {
 t.mock.timers.enable({apis: ['setTimeout']});
 await withArtist({}, ({asked, draw, answer}) => {
  draw();
  for (let page = 1; page <= 5; page++) { answer({tracks: [], next: 'page-' + (page + 1)}); draw(); t.mock.timers.tick(1000); }
  assert.equal(asked.length, 6);
  assert.doesNotMatch(draw(), /data-act="scRun"/);
  answer({tracks: numbered(1, 3), next: 'page-7'});
  const html = draw();
  assert.equal(html.match(/data-act="scRun"/g).length, 2);
  assert.equal(songRows(songsOf(html)), 3);
  assert.match(songsOf(html), /Show more songs/);
  assert.doesNotMatch(html, /doesn't let/);
  t.mock.timers.tick(5000);
  assert.equal(asked.length, 6, 'from here the next page waits for a click');
 }, {feed: true});
});

test('a release with no playable song says why it is empty, and a playlist claims no songs it may not have', async () => {
 for (const [kind, line] of [['album', /SoundCloud doesn't let these songs play here\./], ['playlist', /No songs here can play\./]]) {
  await withArtist({}, () => {
   setRoute({name: 'scCollection', id: RELEASE});
   let query = 0;
   window.banana.providerCollection = () => (query = 5000);
   viewScCollection(RELEASE);
   onBridge({op: 'providerCollection', payload: {source: 'soundcloud', query_id: query, failed: false, collection: {id: 'soundcloud:playlists:7', title: 'Held', kind, artist: 'Uploader', permalink: RELEASE, trackCount: 0}, tracks: []}});
   const html = viewScCollection(RELEASE);
   assert.match(html, line);
   assert.doesNotMatch(html, /data-act="scRun"|No public tracks found/);
  });
 }
});

test('a song list that was cut short says so, and no button asks for more that cannot come', async () => {
 // The add-on or the host left songs out and named no next page.
 await withArtist({tracks: numbered(1, 2)}, ({draw, answer}) => {
  draw();
  answer({tracks: numbered(100, 20), partial: true});
  const html = songsOf(draw());
  assert.equal(songRows(html), 20);
  assert.match(html, /Some songs could not be listed\./);
  assert.doesNotMatch(html, /Show more songs|scmore/);
 }, {feed: true});
 // The page limit: 40 pages, and a cursor after the last one.
 await withArtist({tracks: numbered(1, 2)}, ({ref, asked, draw, answer}) => {
  draw();
  for (let page = 0; page < 40; page++) {
   if (page) requestProviderArtistTracks('soundcloud', ref);
   answer({tracks: numbered(100 + page * 3, 3), next: 'page-' + (page + 2)});
  }
  const html = songsOf(draw());
  assert.equal(asked.length, 40);
  assert.equal(songRows(html), 120);
  assert.doesNotMatch(html, /Show more songs|scArtistSongs|scmore/, 'no button that would send nothing');
  assert.match(html, /Showing the first 120 of 76 songs|Showing the first 120 songs\.</);
  requestProviderArtistTracks('soundcloud', ref);
  assert.equal(asked.length, 40, 'nothing is sent past the limit');
 }, {feed: true});
});

test('the song list has a filter box that looks through every song, asking for the rest of the pages while words are typed', async () => {
 await withArtist({tracks: numbered(1, 2)}, ({ref, asked, draw, answer}) => {
  draw();
  answer({tracks: numbered(100, 10), next: 'page-2'});
  let html = songsOf(draw());
  assert.match(html, /class="listq" type="search" data-list-filter="scSongs:/);
  assert.match(html, /placeholder="Filter songs"/);
  assert.match(html, /10 songs/);
  assert.equal(asked.length, 1);

  setListQuery('scSongs:' + ref, 'track 103');
  html = songsOf(draw());
  assert.equal(asked.length, 2, 'a word typed asks for the next page');
  assert.deepEqual(asked.map(({query, ...ask}) => ask)[1], {source: 'soundcloud', ref, cursor: 'page-2'});
  assert.equal(songRows(html), 1, 'only the songs that match are listed');
  assert.match(html, /Showing 1 of 10 songs/);
  assert.match(html, /Loading more songs/);
  answer({tracks: numbered(110, 10), next: 'page-3'});
  html = songsOf(draw());
  assert.equal(asked.length, 3, 'and the next, until the list ends');
  answer({tracks: numbered(120, 10)});
  html = songsOf(draw());
  assert.equal(asked.length, 3);
  assert.equal(songRows(html), 1, 'only Track 103 matches');
  setListQuery('scSongs:' + ref, 'no such song');
  html = songsOf(draw());
  assert.match(html, /No songs match "no such song"/);
  assert.equal(songRows(html), 0);
  clearListQuery('scSongs:' + ref);
  assert.equal(songRows(songsOf(draw())), 30);
 }, {feed: true});
});

test('the filter matches the title, ignores case and accents, and counts an uploader only when it is not the artist', async () => {
 const song = (n, title, artist) => ({...scTrack(n), title, artist});
 await withArtist({tracks: numbered(1, 2)}, ({ref, draw, answer}) => {
  draw();
  answer({tracks: [song(1, 'Café Noir', 'Uploader'), song(2, 'Sunrise', 'Guest Star'), song(3, 'Moonlight', 'Uploader')]});
  const key = 'scSongs:' + ref;
  const rowsFor = words => { setListQuery(key, words); return songRows(songsOf(draw())); };
  assert.equal(rowsFor('CAFE'), 1, 'case and accents do not matter');
  assert.equal(rowsFor('café'), 1);
  assert.equal(rowsFor('guest'), 1, 'an uploader that is not the artist is searched');
  assert.equal(rowsFor('sunrise guest'), 1, 'every word has to match');
  assert.equal(rowsFor('uploader'), 0, 'the artist\'s own name matches no song: it is on every one');
  assert.match(songsOf(draw()), /No songs match "uploader"/);
  assert.equal(rowsFor('  '), 3, 'blank words list everything');
  clearListQuery(key);
 }, {feed: true});
});

test('while words are typed, an add-on that cannot list every song says only the songs it holds are searched', async () => {
 await withArtist({tracks: numbered(1, 9)}, ({ref, draw}) => {
  assert.match(songsOf(draw()), /Showing 9 of 76 tracks\./);
  setListQuery('scSongs:' + ref, 'track 3');
  const html = songsOf(draw());
  assert.equal(songRows(html), 1);
  assert.match(html, /Only 9 of 76 songs can be searched here\./);
  assert.doesNotMatch(html, /Showing 9 of 76 tracks/);
  clearListQuery('scSongs:' + ref);
 });
});

test('the filter field is a normal field: Tab reaches it, typing in it fires no shortcut, and Esc or the clear button empties it', async () => {
 await withArtist({tracks: numbered(1, 2)}, ({ref, draw, answer}) => {
  draw();
  answer({tracks: numbered(100, 10)});
  const key = 'scSongs:' + ref;
  let html = songsOf(draw());
  const field = /<input class="listq"[^>]*>/.exec(html)[0];
  assert.doesNotMatch(field, /tabindex/, 'nothing takes it out of the Tab order');
  assert.match(field, /placeholder="Filter songs"/);
  assert.doesNotMatch(html, /listclear/, 'no clear button while it is empty');

  // Typing in the field: letters, Space, slash and chords all belong to the field.
  const input = {tagName: 'INPUT', isContentEditable: false, closest: () => null};
  const ctx = shortcutContext(input);
  assert.equal(ctx.editing, true);
  for (const e of [{key: 'm'}, {key: 'l'}, {key: 'f'}, {key: ' '}, {key: '/'}, {key: 's', ctrlKey: true}, {key: 'k', ctrlKey: true}]) assert.equal(resolveShortcut(e, ctx), null, 'typing ' + JSON.stringify(e.key));

  setListQuery(key, 'track 105');
  html = songsOf(draw());
  assert.equal(songRows(html), 1);
  assert.match(html, /<button class="listclear" data-act="listClearFilter"[^>]*aria-label="Clear filter for songs by Uploader"/);
  // Esc in the field empties it and lists every song again.
  let prevented = false;
  assert.equal(listFilterKey({key: 'Escape', preventDefault() { prevented = true; }}, {dataset: {listFilter: key}}), true);
  assert.equal(prevented, true);
  assert.equal(songRows(songsOf(draw())), 10);
  // The clear button does the same.
  setListQuery(key, 'nothing like it');
  assert.match(songsOf(draw()), /No songs match "nothing like it"[\s\S]*data-act="listClearFilter"/);
  clearListFilter(key);
  assert.equal(songRows(songsOf(draw())), 10);
 }, {feed: true});
});

test('a release page has the same filter box and Play and Shuffle for its songs', async () => {
 resetAddons();
 try {
  await withBridge({providerCollection: () => 700, addSoundCloudLink: () => 1}, () => {
   onAddons({addons: [{id: 'soundcloud-web', name: 'SoundCloud (unofficial)', source: 'soundcloud', capabilities: ['search', 'resolve', 'browse'], state: 'on'}]});
   const set = 'https://soundcloud.com/uploader/sets/night-ep';
   setRoute({name: 'scCollection', id: set});
   viewScCollection(set);
   onBridge({op: 'providerCollection', payload: {source: 'soundcloud', query_id: 700, failed: false, collection: {id: 'soundcloud:playlists:7', title: 'Night EP', kind: 'ep', artist: 'Uploader', permalink: set, trackCount: 4}, tracks: numbered(1, 4)}});
   let html = viewScCollection(set);
   assert.match(html, /data-list-filter="scCollection:/);
   assert.equal(songRows(html), 4);
   assert.match(html, /data-shuffle="1"/);
   setListQuery('scCollection:' + set, 'track 3');
   html = viewScCollection(set);
   assert.equal(songRows(html), 1);
   clearListQuery('scCollection:' + set);
  });
 } finally {
  setRoute({name: 'home'});
  resetAddons();
 }
});

test('pictures of an artist page land on the avatar, the rows and the releases they are numbered for', async () => {
 await withArtist({tracks: [scTrack(1), scTrack(2)], collections: [scSet(1, 'album', '2024')]}, ({query, draw}) => {
  assert.doesNotMatch(draw(), /\/art\//);
  onBridge({op: 'providerBrowseArt', payload: {source: 'soundcloud', query_id: query, covers: [
   {index: 0, art_url: art(1)}, {index: 2, art_url: art(2)}, {index: 3, art_url: art(3)}, {index: 4, art_url: 'https://i1.sndcdn.com/x.jpg'}
  ]}});
  const html = draw();
  assert.match(html, new RegExp('data-scart="0"><span class="art avatar"><img alt="" src="' + art(1)));
  assert.match(html, new RegExp('data-scart="2"><span class="art "><img alt="" src="' + art(2)));
  assert.match(latestOf(html), new RegExp(art(3)));
  assert.doesNotMatch(html, /sndcdn/);
  assert.equal(Lib.songs.get('sc.browse.https://soundcloud.com/uploader/track-2').art, art(2));
  // An answer to another request changes nothing.
  onBridge({op: 'providerBrowseArt', payload: {source: 'soundcloud', query_id: query + 1, covers: [{index: 0, art_url: art(9)}]}});
  assert.doesNotMatch(draw(), new RegExp(art(9)));
 });
});

const dayCells = html => [...html.matchAll(/<span class="findAlbum ellipsis">([^<]*)<\/span>/g)].map(m => m[1]);
const heading = html => /<div class="findRow findHead"><span>#<\/span><span>Title<\/span>(?:<span class="findAlbum">([^<]*)<\/span>)?/.exec(html)?.[1];

test('a song list without albums shows the day of each song, and its heading says what kind of day that is', async () => {
 await withArtist({tracks: numbered(1, 2)}, ({asked, draw}) => {
  draw();
  const page = (first, dates, next) => {
   onBridge({op: 'providerArtistTracks', payload: {source: 'soundcloud', query_id: asked.at(-1).query, failed: false, tracks: numbered(first, 3), dates, next}});
   return songsOf(draw());
  };
  const more = () => requestProviderArtistTracks('soundcloud', 'https://soundcloud.com/uploader');
  let html = page(100, [{day: '2024-05-01', uploaded: true}, null, {day: '2023-12-31', uploaded: true}], 'p2');
  assert.equal(heading(html), 'Uploaded');
  assert.deepEqual(dayCells(html), ['1 May 2024', '', '31 Dec 2023'], 'a song without a day has an empty cell, so the columns line up');
  more();
  // A release date on a later page: the column holds both kinds now, and no longer calls them all uploads.
  html = page(200, [{day: '2003'}, {day: '2016-01'}, {day: '2024-13-99x'}]);
  assert.equal(heading(html), 'Date');
  assert.deepEqual(dayCells(html).slice(3), ['2003', 'Jan 2016', '']);
 }, {feed: true});
 await withArtist({tracks: numbered(1, 2)}, ({asked, draw}) => {
  draw();
  onBridge({op: 'providerArtistTracks', payload: {source: 'soundcloud', query_id: asked[0].query, failed: false, tracks: numbered(300, 2), dates: [{day: '2003-06-02'}, null]}});
  assert.equal(heading(songsOf(draw())), 'Released');
 }, {feed: true});
});

test('songs of an add-on that sends no days are listed as before', async () => {
 await withArtist({tracks: numbered(1, 2)}, ({draw, answer}) => {
  draw();
  answer({tracks: numbered(400, 3)});
  const html = songsOf(draw());
  assert.equal(heading(html), undefined);
  assert.deepEqual(dayCells(html), []);
  assert.match(html, /findRows full noalbum/);
 }, {feed: true});
});

/* Opens a release page whose answer holds `held` songs of `total`. `feed` is an add-on that lists a release a page at a time
   (`browseTracks`): `asked` holds each page request the page sent, and `answer` replies to the newest. */
const RELEASE = 'https://soundcloud.com/uploader/sets/long-mix';
async function withRelease({total = 74, held = 50, feed = true}, fn) {
 resetAddons();
 let request = 700;
 const asked = [];
 try {
  await withBridge({providerCollection: () => ++request, providerArtistTracks: payload => { asked.push({...payload, query: request + 1}); return ++request; }, addSoundCloudLink: () => 1}, () => {
   onAddons({addons: [{id: 'soundcloud-web', name: 'SoundCloud (unofficial)', source: 'soundcloud', capabilities: ['search', 'resolve', 'browse', ...(feed ? ['browseTracks'] : [])], state: 'on'}]});
   setRoute({name: 'scCollection', id: RELEASE});
   viewScCollection(RELEASE);
   onBridge({op: 'providerCollection', payload: {source: 'soundcloud', query_id: request, failed: false, collection: {id: 'soundcloud:playlists:7', title: 'Long Mix', kind: 'playlist', artist: 'Uploader', permalink: RELEASE, trackCount: total}, tracks: numbered(1, held)}});
   fn({asked, draw: () => viewScCollection(RELEASE),
    answer: payload => onBridge({op: 'providerArtistTracks', payload: {source: 'soundcloud', query_id: asked[asked.length - 1].query, failed: false, ...payload}})});
  });
 } finally {
  clearListQuery('scCollection:' + RELEASE);
  setRoute({name: 'home'});
  resetAddons();
 }
}
const askedWith = asked => asked.map(({query, ...ask}) => ask);

test('a release of more songs than its answer held is listed a page at a time, from the pages once the first has come', async () => {
 await withRelease({}, ({asked, draw, answer}) => {
  // The 50 songs of the answer show at once; the first page of the full list is asked for as the page opens.
  let html = draw();
  draw();
  assert.equal(songRows(html), 50);
  assert.deepEqual(askedWith(asked), [{source: 'soundcloud', ref: RELEASE}], 'once, however often it is drawn');
  assert.match(html, /Loading more songs\.\.\./);

  answer({tracks: numbered(1, 50), next: 'set~50'});
  html = draw();
  assert.equal(songRows(html), 50, 'the first page holds the songs of the answer again: they are not listed twice');
  assert.match(html, /Showing 50 of 74 songs\./);
  assert.match(html, /data-act="scArtistSongs" data-id="https:\/\/soundcloud\.com\/uploader\/sets\/long-mix"[^>]*>Show more songs</);
  assert.equal(asked.length, 1, 'the next page waits for the click');
  assert.doesNotMatch(html, /class="albfoot">\d/, 'no length is claimed for a list that is not all here');

  // The click asks with the cursor the page named, and the next page is added after the first.
  requestProviderArtistTracks('soundcloud', RELEASE);
  assert.deepEqual(askedWith(asked)[1], {source: 'soundcloud', ref: RELEASE, cursor: 'set~50'});
  assert.match(draw(), /Loading more songs\.\.\./);
  answer({tracks: numbered(51, 24)});
  html = draw();
  assert.equal(songRows(html), 74);
  assert.doesNotMatch(html, /Show more songs|Showing 50 of|Loading/);
  assert.match(html, /class="chip">74 songs</);
  assert.match(html, /class="albfoot">3 hr 42 min</, 'every song is here, so the length is told');
  assert.equal(asked.length, 2, 'nothing more is asked for after the last page');
 });
});

test('a release of an add-on that cannot page it, or of no more songs than the answer held, asks for no pages and says what it shows', async () => {
 await withRelease({feed: false}, ({asked, draw}) => {
  const html = draw();
  assert.equal(songRows(html), 50);
  assert.match(html, /Showing 50 of 74 songs\./);
  assert.doesNotMatch(html, /Show more songs|scArtistSongs/);
  assert.deepEqual(asked, []);
 });
 await withRelease({total: 4, held: 4}, ({asked, draw}) => {
  const html = draw();
  assert.equal(songRows(html), 4);
  assert.doesNotMatch(html, /Showing|Show more songs|Loading/);
  assert.deepEqual(asked, [], 'a release the answer held whole needs no pages');
 });
});

test('a first page that fails keeps the songs of the answer and can be tried again, and a later page that fails keeps the earlier ones', async () => {
 await withRelease({}, ({asked, draw, answer}) => {
  draw();
  answer({tracks: [], failed: true});
  let html = draw();
  assert.equal(songRows(html), 50, 'the songs of the answer stay');
  assert.match(html, /Could not load all songs\. <button class="linkbtn" data-act="scArtistSongs"[^>]*>Try again</);
  requestProviderArtistTracks('soundcloud', RELEASE);
  assert.deepEqual(askedWith(asked)[1], {source: 'soundcloud', ref: RELEASE}, 'the retry asks for the first page again');
  answer({tracks: numbered(1, 50), next: 'set~50'});
  requestProviderArtistTracks('soundcloud', RELEASE);
  answer({tracks: [], failed: true});
  html = draw();
  assert.equal(songRows(html), 50);
  assert.match(html, /Could not load more songs\./);
  requestProviderArtistTracks('soundcloud', RELEASE);
  assert.deepEqual(askedWith(asked)[3], {source: 'soundcloud', ref: RELEASE, cursor: 'set~50'}, 'and asks again for the page that failed');
 });
});

test('the filter of a release asks for the rest of the pages while words are typed, and finds a song that was on a later page', async () => {
 await withRelease({}, ({asked, draw, answer}) => {
  draw();
  answer({tracks: numbered(1, 50), next: 'set~50'});
  setListQuery('scCollection:' + RELEASE, 'track 70');
  let html = draw();
  assert.equal(asked.length, 2, 'a word typed asks for the next page');
  assert.deepEqual(askedWith(asked)[1], {source: 'soundcloud', ref: RELEASE, cursor: 'set~50'});
  assert.equal(songRows(html), 0);
  assert.match(html, /No songs match "track 70"/);
  answer({tracks: numbered(51, 24)});
  html = draw();
  assert.equal(songRows(html), 1, 'Track 70 was on the second page');
  assert.equal(asked.length, 2);
 });
});

test('pictures of a page of a release land on its rows', async () => {
 await withRelease({}, ({asked, draw, answer}) => {
  draw();
  answer({tracks: numbered(1, 50), next: 'set~50'});
  const html = draw();
  assert.match(html, new RegExp('data-scart="p' + asked[0].query + '\\.1"'));
  onBridge({op: 'providerBrowseArt', payload: {source: 'soundcloud', query_id: asked[0].query, covers: [{index: 1, art_url: art(31)}]}});
  assert.equal(Lib.songs.get('sc.browse.https://soundcloud.com/uploader/track-1').art, art(31));
  assert.match(draw(), new RegExp(art(31)));
 });
});

test('a release listed a page at a time keeps the day of each song', async () => {
 await withRelease({}, ({draw, answer}) => {
  draw();
  answer({tracks: numbered(501, 2), dates: [{day: '2003-06-02'}, null], next: 'set~50'});
  const html = draw();
  assert.equal(heading(html), 'Released');
  assert.deepEqual(dayCells(html), ['2 Jun 2003', '']);
 });
});
