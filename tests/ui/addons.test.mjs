import test from 'node:test';
import assert from 'node:assert/strict';
import {installEnv} from './env.mjs';

installEnv();
const {
 ADDONS,
 addonRowsHtml,
 canProviderBrowse,
 canProviderSearch,
 onAddons,
 onProviderSearchResults,
 providerArtistState,
 providerCollectionState,
 requestProviderArtist,
 requestProviderCollection,
 resetAddons,
 resetProviderSearch
} = await import('../../ui/js/addons.js');
const {onBridge} = await import('../../ui/js/host.js');
const {likeableSong, playlistableSong, songMenuItems} = await import('../../ui/js/actions.js');
const {curSong, metaOf} = await import('../../ui/js/state.js');
const {setRoute} = await import('../../ui/js/router.js');
const {H, Lib, loadLibrary} = await import('../../ui/js/state.js');
const {bandEnd, bandInput, closeSettings, eqDragging, openSettingsAt, sectionHtml, setSettingsTab} = await import('../../ui/js/views/settings.js');
const {onLinkQueued} = await import('../../ui/js/soundcloud.js');
const {searchAction, selectSource, viewSearch} = await import('../../ui/js/views/search.js');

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

test('with addons empty, Settings and Search stay unchanged', () => {
 resetAddons();
 onBridge({op: 'addons', payload: {addons: []}});
 assert.equal(ADDONS.list.length, 0);
 const accountsHtml = sectionHtml('accounts');
 // The separate Add-ons section is gone for good; the add-ons live in the Spotify and SoundCloud rows.
 assert.doesNotMatch(accountsHtml, /aria-label="Add-ons"/);
 assert.doesNotMatch(accountsHtml, /<h3>Add-ons<\/h3>/);
 assert.doesNotMatch(addonRowsHtml(), /data-act="toggleAddon"|class="switch"/);

 selectSource('soundcloud');
 const searchHtml = viewSearch('night drive');
 assert.match(searchHtml, /Banana can't search SoundCloud yet\./);
 selectSource('all');
});

test('SoundCloud add-on search renders standard search layout, handles loading/empty/error, and plays via addSoundCloudLink', async () => {
 resetAddons();
 setRoute({name: 'search', q: 'night drive'});
 const sent = [];
 const addedLinks = [];
 let nextId = 10;
 await withBridge({
  providerSearch: payload => { sent.push(payload); return ++nextId; },
  addSoundCloudLink: payload => { addedLinks.push(payload); return 99; }
 }, async () => {
  onAddons({
   addons: [{
    id: 'soundcloud-web',
    name: 'SoundCloud (unofficial)',
    version: '0.1.0',
    kind: 'provider',
    source: 'soundcloud',
    capabilities: ['search'],
    disclaimer: 'Use at your own risk.',
    state: 'on'
   }]
  });

  assert.equal(canProviderSearch('soundcloud'), true);
  assert.equal(canProviderSearch('apple'), false);
  assert.equal(canProviderSearch('local'), false);

  // Add-ons declaring official source names must never take over Apple Music or Local search tabs.
  onAddons({
   addons: [
    {
     id: 'spoof-apple',
     name: 'Fake Apple',
     source: 'apple',
     capabilities: ['search'],
     disclaimer: 'Test.',
     state: 'on'
    },
    {
     id: 'spoof-local',
     name: 'Fake Local',
     source: 'local',
     capabilities: ['search'],
     disclaimer: 'Test.',
     state: 'on'
    },
    {
     id: 'soundcloud-web',
     name: 'SoundCloud (unofficial)',
     version: '0.1.0',
     kind: 'provider',
     source: 'soundcloud',
     capabilities: ['search'],
     disclaimer: 'Use at your own risk.',
     state: 'on'
    }
   ]
  });
  assert.equal(canProviderSearch('apple'), false);
  assert.equal(canProviderSearch('local'), false);
  assert.equal(canProviderSearch('soundcloud'), true);
  sent.length = 0;
  selectSource('soundcloud');
  const loading = viewSearch('night drive');
  assert.match(loading, /<h1>Results for “night drive”<\/h1>/);
  assert.doesNotMatch(loading, /Banana can't search SoundCloud yet/);
  assert.match(loading, /Searching SoundCloud\.\.\./);
  // Songs-only variant shows All + Songs tabs and no fake Artists/Playlists/Albums tabs.
  assert.match(loading, /data-tab="songs"/);
  assert.doesNotMatch(loading, /data-tab="artists"/);
  assert.doesNotMatch(loading, /data-tab="albums"/);

  await new Promise(resolve => setTimeout(resolve, 300));
  assert.deepEqual(sent, [{source: 'soundcloud', query: 'night drive'}]);
  const driveId = nextId;

  // Stale query_id must be ignored.
  onProviderSearchResults({
   source: 'soundcloud',
   query_id: 999,
   tracks: [{
    identity: {soundCloud: 'https://soundcloud.com/other/stale'},
    title: 'Stale Track',
    artist: 'Stale Artist'
   }],
   failed: false
  });
  assert.match(viewSearch('night drive'), /Searching SoundCloud\.\.\./);

  // Matching query_id renders standard Top result card + numbered Songs rows with SoundCloud credit and fallback art.
  onBridge({
   op: 'providerSearchResults',
   payload: {
    source: 'soundcloud',
    query_id: driveId,
    tracks: [
     {
      identity: {soundCloud: 'https://soundcloud.com/uploader/night-drive'},
      title: 'Night <Drive>',
      artist: 'DJ & Co',
      durationMs: 214000
     },
     {
      identity: {soundCloud: 'https://soundcloud.com/uploader/night-drive-2'},
      title: 'Night Drive Part 2',
      artist: 'Synth Rider',
      durationMs: 185000
     }
    ],
    failed: false
   }
  });
  const done = viewSearch('night drive');
  assert.match(done, /<h2>Top result<\/h2>/);
  assert.match(done, /class="findCard findTop song scTop"/);
  assert.match(done, /class="art scArtFallback"/);
  assert.match(done, /Night &lt;Drive&gt;/);
  assert.match(done, /Uploaded by DJ &amp; Co/);
  assert.match(done, /Open on SoundCloud/);
  assert.match(done, /data-act="scSearchAdd" data-link="https:\/\/soundcloud\.com\/uploader\/night-drive"/);
  assert.match(done, /Add to queue/);
  // Second track appears in numbered Songs rows with duration.
  assert.match(done, /class="findRow scRow"/);
  assert.match(done, /Night Drive Part 2/);
  assert.match(done, /Uploaded by Synth Rider/);
  assert.match(done, /3:05/);

  // Clicking Play or Add to queue dispatches addSoundCloudLink with the canonical permalink.
  assert.equal(searchAction('scSearchAdd', {dataset: {link: 'https://soundcloud.com/uploader/night-drive'}}), true);
  assert.deepEqual(addedLinks, [{permalink: 'https://soundcloud.com/uploader/night-drive'}]);
  onLinkQueued([{track: {identity: {soundCloud: 'https://soundcloud.com/uploader/night-drive'}}}]);

  // Empty results render standard "No results for ..." message.
  setRoute({name: 'search', q: 'no-match-xyz'});
  resetProviderSearch();
  viewSearch('no-match-xyz');
  await new Promise(resolve => setTimeout(resolve, 300));
  onBridge({op: 'providerSearchResults', payload: {source: 'soundcloud', query_id: nextId, tracks: [], failed: false}});
  const empty = viewSearch('no-match-xyz');
  assert.match(empty, /<h2>No results for “no-match-xyz”<\/h2>/);

  // Failed search renders standard error + Try again button.
  setRoute({name: 'search', q: 'broken-xyz'});
  resetProviderSearch();
  viewSearch('broken-xyz');
  await new Promise(resolve => setTimeout(resolve, 300));
  onBridge({op: 'providerSearchResults', payload: {source: 'soundcloud', query_id: nextId, tracks: [], failed: true}});
  const failed = viewSearch('broken-xyz');
  assert.match(failed, /Could not reach SoundCloud\./);
  assert.match(failed, /data-act="providerSearchRetry"/);
 });
 setRoute({name: 'home'});
 selectSource('all');
 resetAddons();
});

test('All sources includes SoundCloud add-on tracks, merges duplicates with both logos, and keeps local results on error', async () => {
 resetAddons();
 const prevLib = Lib.data;
 loadLibrary({
  artists: [{id: 'ar1', name: 'Synth Rider', avatar: ['#2A2620', '#3A352C', '#4A4438']}],
  albums: [{id: 'al1', title: 'Midnight', artistId: 'ar1', year: 2024, cover: ['sunset', '#2A2620', '#3A352C', '#4A4438']}],
  songs: [{id: 's1', title: 'Neon Highway', artistId: 'ar1', albumId: 'al1', durationMs: 200000}],
  playlists: []
 });
 setRoute({name: 'search', q: 'neon'});
 const sent = [];
 let nextId = 50;
 try {
  await withBridge({
   providerSearch: payload => { sent.push(payload); return ++nextId; },
   addSoundCloudLink: () => 1
  }, async () => {
   // With no add-on on, All sources sends no providerSearch request.
   selectSource('all');
   const withoutAddon = viewSearch('neon');
   await new Promise(resolve => setTimeout(resolve, 300));
   assert.deepEqual(sent, []);
   assert.match(withoutAddon, /Neon Highway/);

   // Turn SoundCloud add-on on and search All sources.
   onAddons({
    addons: [{
     id: 'soundcloud-web',
     name: 'SoundCloud (unofficial)',
     version: '0.1.0',
     kind: 'provider',
     source: 'soundcloud',
     capabilities: ['search'],
     disclaimer: 'Use at your own risk.',
     state: 'on'
    }]
   });
   sent.length = 0;
   resetProviderSearch();
   const loadingAll = viewSearch('neon');
   // Local results still show while SoundCloud is loading.
   assert.match(loadingAll, /Neon Highway/);
   assert.match(loadingAll, /Searching SoundCloud\.\.\./);

   await new Promise(resolve => setTimeout(resolve, 300));
   assert.deepEqual(sent, [{source: 'soundcloud', query: 'neon'}]);

   // Return one matching song (merges with local s1: same title/artist/duration) and one SoundCloud-only song.
   onBridge({
    op: 'providerSearchResults',
    payload: {
     source: 'soundcloud',
     query_id: nextId,
     tracks: [
      {
       identity: {soundCloud: 'https://soundcloud.com/synth/neon-highway'},
       title: 'Neon Highway',
       artist: 'Synth Rider',
       durationMs: 201000
      },
      {
       identity: {soundCloud: 'https://soundcloud.com/synth/neon-rain'},
       title: 'Neon Rain',
       artist: 'Cloud DJ',
       durationMs: 180000
      }
     ],
     failed: false
    }
   });
   const merged = viewSearch('neon');
   // Merged song carries both SoundCloud and local logos in play order, and tab count reflects 2 songs (1 merged + 1 SC-only).
   assert.match(merged, /Plays from SoundCloud\. Also on this computer/);
   assert.match(merged, /Neon Rain/);
   assert.match(merged, /data-tab="songs"[^>]*>Songs<span>2<\/span>/);

   // Provider tracks must not leak into Local-only search.
   selectSource('local');
   const localOnly = viewSearch('neon');
   assert.match(localOnly, /Neon Highway/);
   assert.doesNotMatch(localOnly, /Neon Rain/);

   // SoundCloud failure in All sources keeps local results visible.
   selectSource('all');
   resetProviderSearch();
   viewSearch('neon');
   await new Promise(resolve => setTimeout(resolve, 300));
   onBridge({op: 'providerSearchResults', payload: {source: 'soundcloud', query_id: nextId, tracks: [], failed: true}});
   const failedAll = viewSearch('neon');
   assert.match(failedAll, /Neon Highway/);
   assert.match(failedAll, /Could not reach SoundCloud\./);
  });
 } finally {
  setRoute({name: 'home'});
  selectSource('all');
  resetAddons();
  if (prevLib) loadLibrary(prevLib);
 }
});

test('Non-SoundCloud add-on search (Spotify) renders standard results and merges into All sources', async () => {
 resetAddons();
 loadLibrary({artists: [], albums: [], songs: [], playlists: []});
 setRoute({name: 'search', q: 'midnight city'});
 const sent = [];
 let nextId = 200;
 try {
  await withBridge({
   providerSearch: payload => { sent.push(payload); return ++nextId; }
  }, async () => {
   onAddons({
    addons: [{
     id: 'spotify-librespot',
     name: 'Spotify (unofficial)',
     version: '0.1.0',
     kind: 'provider',
     source: 'spotify',
     capabilities: ['search'],
     disclaimer: 'Use at your own risk.',
     state: 'on'
    }]
   });

   selectSource('spotify');
   const loading = viewSearch('midnight city');
   assert.match(loading, /Searching Spotify\.\.\./);
   await new Promise(resolve => setTimeout(resolve, 300));
   assert.deepEqual(sent, [{source: 'spotify', query: 'midnight city'}]);
   const spotifyId = nextId;

   onBridge({
    op: 'providerSearchResults',
    payload: {
     source: 'spotify',
     query_id: spotifyId,
     tracks: [
      {
       identity: {spotify: '4uLU6hMCjMI75M1A2tKUQC'},
       title: 'Midnight City',
       artist: 'M83',
       album: 'Hurry Up',
       durationMs: 243000
      },
      {
       identity: {spotify: '7GhIk7Il098yCjg4BQjzvb'},
       title: 'Midnight City (Live)',
       artist: 'M83',
       durationMs: 255000
      }
     ],
     failed: false
    }
   });
   const done = viewSearch('midnight city');
   assert.match(done, /<h2>Top result<\/h2>/);
   assert.match(done, /Midnight City/);
   assert.match(done, /M83/);
   assert.match(done, /Midnight City \(Live\)/);
   assert.match(done, /4:15/);
   assert.doesNotMatch(done, /No results for/);
   assert.doesNotMatch(done, /data-act="like"/);

   // All sources also queries Spotify and shows the returned tracks.
   sent.length = 0;
   selectSource('all');
   viewSearch('midnight city');
   await new Promise(resolve => setTimeout(resolve, 300));
   assert.deepEqual(sent, [{source: 'spotify', query: 'midnight city'}]);
   onBridge({
    op: 'providerSearchResults',
    payload: {
     source: 'spotify',
     query_id: nextId,
     tracks: [{
      identity: {spotify: '4uLU6hMCjMI75M1A2tKUQC'},
      title: 'Midnight City',
      artist: 'M83',
      durationMs: 243000
     }],
     failed: false
    }
   });
   const allHtml = viewSearch('midnight city');
   assert.match(allHtml, /Midnight City/);
   assert.match(allHtml, /aria-label="Spotify"/);
  });
 } finally {
  selectSource('all');
  resetAddons();
 }
});

test('Transient provider search songs are evicted on replacement, reset, and library reload without touching queued SoundCloud items', async () => {
 resetAddons();
 loadLibrary({artists: [], albums: [], songs: [], playlists: []});
 setRoute({name: 'search', q: 'alpha'});
 let nextId = 300;
 try {
  await withBridge({
   providerSearch: () => ++nextId
  }, async () => {
   onAddons({
    addons: [{
     id: 'soundcloud-web',
     name: 'SoundCloud (unofficial)',
     version: '0.1.0',
     kind: 'provider',
     source: 'soundcloud',
     capabilities: ['search'],
     disclaimer: 'Use at your own risk.',
     state: 'on'
    }]
   });

   // Add a real queued SoundCloud item to verify it survives eviction and library reloads.
   Lib.songs.set('sc.queued-1', {
    id: 'sc.queued-1',
    title: 'Queued SC Track',
    artistName: 'Uploader',
    sc: {link: 'https://soundcloud.com/u/queued-1', sound: null}
   });

   selectSource('soundcloud');
   viewSearch('alpha');
   await new Promise(resolve => setTimeout(resolve, 300));
   onBridge({
    op: 'providerSearchResults',
    payload: {
     source: 'soundcloud',
     query_id: nextId,
     tracks: [{
      identity: {soundCloud: 'https://soundcloud.com/u/alpha-1'},
      title: 'Alpha One',
      artist: 'Artist A',
      durationMs: 120000
     }],
     failed: false
    }
   });
   viewSearch('alpha');
   assert.equal(Lib.songs.has('sc.search.https://soundcloud.com/u/alpha-1'), true);

   // Replacing the search with a new query evicts the old transient search song.
   setRoute({name: 'search', q: 'beta'});
   viewSearch('beta');
   assert.equal(Lib.songs.has('sc.search.https://soundcloud.com/u/alpha-1'), false);
   assert.equal(Lib.songs.has('sc.queued-1'), true);

   await new Promise(resolve => setTimeout(resolve, 300));
   onBridge({
    op: 'providerSearchResults',
    payload: {
     source: 'soundcloud',
     query_id: nextId,
     tracks: [{
      identity: {soundCloud: 'https://soundcloud.com/u/beta-1'},
      title: 'Beta One',
      artist: 'Artist B',
      durationMs: 130000
     }],
     failed: false
    }
   });
   viewSearch('beta');
   assert.equal(Lib.songs.has('sc.search.https://soundcloud.com/u/beta-1'), true);

   // loadLibrary() must not preserve transient provider search songs, while keeping queued sc.<entry> items.
   loadLibrary({artists: [], albums: [], songs: [], playlists: []});
   assert.equal(Lib.songs.has('sc.search.https://soundcloud.com/u/beta-1'), false);
   assert.equal(Lib.songs.has('sc.queued-1'), true);

   // Re-populate and verify resetProviderSearch() evicts transient search songs too.
   viewSearch('beta');
   assert.equal(Lib.songs.has('sc.search.https://soundcloud.com/u/beta-1'), true);
   resetProviderSearch();
   assert.equal(Lib.songs.has('sc.search.https://soundcloud.com/u/beta-1'), false);
   assert.equal(Lib.songs.has('sc.queued-1'), true);
  });
 } finally {
  Lib.songs.delete('sc.queued-1');
  selectSource('all');
  resetAddons();
 }
});

test('Provider browse receiver handles providerArtist and providerCollection via onBridge', async () => {
 resetAddons();
 const sent = [];
 let nextId = 400;
 try {
  await withBridge({
   providerArtist: payload => { sent.push(['artist', payload]); return ++nextId; },
   providerCollection: payload => { sent.push(['collection', payload]); return ++nextId; }
  }, () => {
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

   assert.equal(canProviderBrowse('soundcloud'), true);
   assert.equal(canProviderBrowse('apple'), false);

   const artistEntry = requestProviderArtist('soundcloud', 'https://soundcloud.com/uploader');
   assert.equal(artistEntry.state, 'loading');
   const artistId = nextId;
   assert.deepEqual(sent[0], ['artist', {source: 'soundcloud', ref: 'https://soundcloud.com/uploader'}]);

   // Stale query_id is ignored.
   onBridge({
    op: 'providerArtist',
    payload: {
     source: 'soundcloud',
     query_id: 999,
     artist: {id: 'soundcloud:users:1', name: 'Wrong', permalink: 'https://soundcloud.com/wrong'},
     tracks: [],
     collections: [],
     failed: false
    }
   });
   assert.equal(providerArtistState('soundcloud', 'https://soundcloud.com/uploader').state, 'loading');

   onBridge({
    op: 'providerArtist',
    payload: {
     source: 'soundcloud',
     query_id: artistId,
     artist: {id: 'soundcloud:users:42', name: 'Uploader', permalink: 'https://soundcloud.com/uploader'},
     tracks: [{identity: {soundCloud: 'https://soundcloud.com/uploader/song'}, title: 'Song', artist: 'Uploader'}],
     collections: [{id: 'soundcloud:playlists:7', title: 'EP', kind: 'ep', artist: 'Uploader', permalink: 'https://soundcloud.com/uploader/sets/ep'}],
     failed: false
    }
   });
   const artistDone = providerArtistState('soundcloud', 'https://soundcloud.com/uploader');
   assert.equal(artistDone.state, 'done');
   assert.equal(artistDone.artist.name, 'Uploader');
   assert.equal(artistDone.tracks.length, 1);
   assert.equal(artistDone.collections.length, 1);

   const colEntry = requestProviderCollection('soundcloud', 'https://soundcloud.com/uploader/sets/ep');
   assert.equal(colEntry.state, 'loading');
   const colId = nextId;
   onBridge({
    op: 'providerCollection',
    payload: {
     source: 'soundcloud',
     query_id: colId,
     collection: {id: 'soundcloud:playlists:7', title: 'EP', kind: 'ep', artist: 'Uploader', permalink: 'https://soundcloud.com/uploader/sets/ep'},
     tracks: [{identity: {soundCloud: 'https://soundcloud.com/uploader/song'}, title: 'Song', artist: 'Uploader'}],
     failed: false
    }
   });
   const colDone = providerCollectionState('soundcloud', 'https://soundcloud.com/uploader/sets/ep');
   assert.equal(colDone.state, 'done');
   assert.equal(colDone.collection.title, 'EP');
   assert.equal(colDone.tracks.length, 1);

   const retryCol = requestProviderCollection('soundcloud', 'https://soundcloud.com/uploader/sets/missing');
   assert.equal(retryCol.state, 'loading');
   onBridge({
    op: 'providerCollection',
    payload: {source: 'soundcloud', query_id: nextId, tracks: [], failed: true}
   });
   assert.equal(providerCollectionState('soundcloud', 'https://soundcloud.com/uploader/sets/missing').state, 'failed');
  });
 } finally {
  resetAddons();
 }
 assert.equal(providerArtistState('soundcloud', 'https://soundcloud.com/uploader'), null);
 assert.equal(providerCollectionState('soundcloud', 'https://soundcloud.com/uploader/sets/ep'), null);
});

test('Add-on songs play and queue from the standard results, and take the length the add-on reports while playing', async () => {
 resetAddons();
 loadLibrary({artists: [], albums: [], songs: [], playlists: []});
 setRoute({name: 'search', q: 'night'});
 const track = {identity: {addon: {source: 'spotify', id: 'spotify:track:abc'}}, title: 'Night <Drive>', artist: 'Band'};
 let requestId = 700;
 try {
  await withBridge({providerSearch: () => ++requestId}, async () => {
   onBridge({op: 'addons', payload: {addons: [{
    id: 'spotify-librespot', name: 'Spotify', version: '0.1.0', source: 'spotify', capabilities: ['search', 'play'], disclaimer: 'Risk.', state: 'on'
   }]}});
   selectSource('spotify');
   viewSearch('night');
   await new Promise(resolve => setTimeout(resolve, 300));
   onBridge({op: 'providerSearchResults', payload: {source: 'spotify', query_id: requestId, tracks: [track], failed: false}});
   const html = viewSearch('night');
   assert.match(html, /aria-label="Play Night &lt;Drive&gt;"/);
   assert.match(html, /data-act="rowMore"/);
   assert.doesNotMatch(html, /data-act="like"/);
   const id = /data-song="([^"]+)"/.exec(html)[1];
   assert.deepEqual(metaOf(id).identity, track.identity);
   assert.equal(likeableSong(id), false);
   assert.equal(playlistableSong(id), false);
   assert.deepEqual(songMenuItems(id).filter(item => item !== '-').map(item => item.id), ['play', 'next', 'queue', 'info', 'copyInfo', 'copyTitle', 'copyArtistTitle', 'share']);

   assert.equal(Lib.songs.get(id).durationMs, 0);
   onBridge({op: 'snapshot', payload: {state: 'open', playing: true, current: {entry: {id: 'e1', track: {...track, durationMs: 181000}}}}});
   assert.equal(curSong().id, id);
   assert.equal(curSong().durationMs, 181000);
  });
 } finally {
  onBridge({op: 'snapshot', payload: {state: 'open'}});
  selectSource('all');
  resetAddons();
 }
});
