import test from 'node:test';
import assert from 'node:assert/strict';
import {installEnv} from './env.mjs';

installEnv();
const {onAddons, resetAddons} = await import('../../ui/js/addons.js');
const {songMenuItems} = await import('../../ui/js/actions.js');
const {onBridge} = await import('../../ui/js/host.js');
const {routeValid, setRoute} = await import('../../ui/js/router.js');
const {artistMenuItems} = await import('../../ui/js/rowMenus.js');
const {MESSAGES, SC, onLinkError, onLinkQueued, playLink, queueLinks, resetLink, scArtistFromTrack, scSetLink, scUserLink} = await import('../../ui/js/soundcloud.js');
const {Lib} = await import('../../ui/js/state.js');
const {toastTimer} = await import('../../ui/js/ui/toast.js');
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
   assert.match(artistHtml, /Albums and EPs/);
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

test('Queueing a second large collection while the batch cap would overflow refuses cleanly with feedback', async () => {
 resetAddons();
 resetLink();
 const queued = [];
 const toastEl = globalThis.document.querySelector('#toast');
 toastEl.innerHTML = '';
 toastEl.hidden = true;
 try {
  await withBridge({
   addSoundCloudLink: payload => { queued.push(payload); return queued.length; }
  }, () => {
   const first = Array.from({length: 50}, (_, i) => `https://soundcloud.com/uploader/first-${i + 1}`);
   const second = Array.from({length: 50}, (_, i) => `https://soundcloud.com/uploader/second-${i + 1}`);

   assert.equal(queueLinks(first), true);
   assert.equal(queued.length, 1);
   assert.equal(SC.batch.length, 49);

   // Second 50-track collection does not fit in the remaining 1 slot: refuse cleanly instead of dropping 49 tracks.
   assert.equal(queueLinks(second), false);
   assert.equal(SC.batch.length, 49);
   assert.equal(SC.batch[48], first[49]);
   assert.equal(toastEl.hidden, false);
   assert.match(toastEl.innerHTML, new RegExp(MESSAGES.busy.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')));

   // A single-track collection still fits in the remaining 1 slot without error.
   assert.equal(queueLinks(['https://soundcloud.com/uploader/one-more']), true);
   assert.equal(SC.batch.length, 50);
   assert.equal(SC.batch[49], 'https://soundcloud.com/uploader/one-more');
  });
 } finally {
  clearTimeout(toastTimer);
  clearTimeout(SC.timer);
  SC.state = 'idle';
  resetLink();
  resetAddons();
 }
});
