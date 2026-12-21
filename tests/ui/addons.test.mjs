import test from 'node:test';
import assert from 'node:assert/strict';
import {installEnv} from './env.mjs';

installEnv();
const {
 ADDONS,
 addonNoticeText,
 addonSignIn,
 addonSignOut,
 addonStateText,
 addonsGroupHtml,
 canProviderBrowse,
 canProviderSearch,
 cancelUninstallAddon,
 confirmUninstallAddon,
 installAddon,
 onAddons,
 onProviderSearchResults,
 openAddonSignIn,
 pendingUninstallId,
 providerArtistState,
 providerCollectionState,
 requestProviderArtist,
 requestProviderCollection,
 requestUninstallAddon,
 resetAddons,
 resetProviderSearch,
 toggleAddon
} = await import('../../ui/js/addons.js');
const {onBridge} = await import('../../ui/js/host.js');
const {likeableSong, playlistableSong, songMenuItems, toggleLike} = await import('../../ui/js/actions.js');
const {curSong, metaOf} = await import('../../ui/js/state.js');
const {setRoute} = await import('../../ui/js/router.js');
const {H, Lib, S, isLikedSong, loadLibrary, song, store} = await import('../../ui/js/state.js');
const {markPlaying} = await import('../../ui/js/player/nowplaying.js');
const {A} = await import('../../ui/js/host.js');
const {viewLiked} = await import('../../ui/js/views/library.js');
const {bandEnd, bandInput, closeSettings, eqDragging, openSettingsAt, sectionHtml, setSettingsTab} = await import('../../ui/js/views/settings.js');
const {SC, onLinkQueued} = await import('../../ui/js/soundcloud.js');
const {selectSource, viewSearch} = await import('../../ui/js/views/search.js');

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
 assert.equal(addonsGroupHtml(), '');
 const accountsHtml = sectionHtml('accounts');
 assert.doesNotMatch(accountsHtml, /aria-label="Add-ons"/);
 assert.doesNotMatch(accountsHtml, /<h3>Add-ons<\/h3>/);

 selectSource('soundcloud');
 const searchHtml = viewSearch('night drive');
 assert.match(searchHtml, /Banana can't search SoundCloud yet\./);
 selectSource('all');
});

test('Settings Add-ons group renders escaped metadata, always-visible disclaimers, problem lines, and switch rules', async () => {
 resetAddons();
 const calls = [];
 await withBridge({
  setAddonEnabled: payload => { calls.push(payload); return 1; }
 }, () => {
  onBridge({
   op: 'addons',
   payload: {
    addons: [
     {
      id: 'soundcloud-web',
      name: 'SoundCloud <unofficial>',
      version: '0.1.0',
      kind: 'provider',
      source: 'soundcloud',
      capabilities: ['search'],
      description: 'Searches SoundCloud <script>alert(1)</script>.',
      disclaimer: 'Unofficial API use <b>at your own risk</b>.',
      homepage: 'https://github.com/example/banana-soundcloud-addon',
      state: 'off'
     },
     {
      id: 'changed-one',
      name: 'Changed Addon',
      version: '0.2.0',
      kind: 'provider',
      source: 'spotify',
      capabilities: ['search'],
      disclaimer: 'Changed disclaimer.',
      homepage: 'javascript:alert(1)',
      state: 'changed'
     },
     {
      id: 'broken-folder',
      name: 'broken-folder',
      version: '',
      kind: 'provider',
      source: '',
      capabilities: [],
      disclaimer: null,
      homepage: null,
      state: 'invalid',
      problem: 'newerSchema'
     },
     {
      id: 'second-sc',
      name: 'Backup SoundCloud',
      version: '0.1.0',
      kind: 'provider',
      source: 'soundcloud',
      capabilities: ['search'],
      disclaimer: 'Backup disclaimer.',
      state: 'failed',
      problem: 'sourceTaken'
     },
     {
      id: 'crashed-sc',
      name: '   ',
      version: '0.1.0',
      kind: 'provider',
      source: 'soundcloud',
      capabilities: ['search'],
      disclaimer: 'Crashed disclaimer.',
      state: 'failed',
      problem: 'stopped'
     }
    ]
   }
  });

  const html = sectionHtml('accounts');
  assert.match(html, /aria-label="Add-ons"/);
  assert.match(html, /SoundCloud &lt;unofficial&gt;/);
  assert.doesNotMatch(html, /<script>/);
  assert.doesNotMatch(html, /<b>at your own risk<\/b>/);
  assert.match(html, /Unofficial API use &lt;b&gt;at your own risk&lt;\/b&gt;\./);
  assert.doesNotMatch(html, /<details/);
  assert.match(html, /addonhome">https:\/\/github\.com\/example\/banana-soundcloud-addon<\/div>/);
  assert.doesNotMatch(html, /href="https:\/\/github\.com\/example\/banana-soundcloud-addon"/);
  assert.doesNotMatch(html, /javascript:alert/);
  assert.match(html, /This add-on changed since you turned it on\. Turn it on again to use the new version\./);
  assert.match(html, /This add-on needs a newer version of Banana\./);
  assert.match(html, /Another add-on already serves this source\./);

  // Invalid row has disabled switch; toggling it does not send setAddonEnabled.
  assert.match(html, /data-act="toggleAddon" data-addon="broken-folder" aria-checked="false"[^>]*disabled/);
  assert.equal(toggleAddon('broken-folder', true), false);
  assert.equal(calls.length, 0);

  // Every failed row (sourceTaken, stopped, didNotStart) stays checked so the user can turn it off.
  // Empty name after cleaning falls back to id instead of dropping the row.
  assert.match(html, /<div class="lt">crashed-sc /);
  assert.match(html, /data-act="toggleAddon" data-addon="second-sc" aria-checked="true"/);
  assert.match(html, /data-act="toggleAddon" data-addon="crashed-sc" aria-checked="true"/);
  assert.equal(toggleAddon('crashed-sc', false), true);
  assert.equal(toggleAddon('soundcloud-web', true), true);
  assert.deepEqual(calls, [{id: 'crashed-sc', enabled: false}, {id: 'soundcloud-web', enabled: true}]);

  // An invalid add-on that is still enabled/pinned can be switched off, but never on.
  onBridge({
   op: 'addons',
   payload: {
    addons: [{
     id: 'pinned-invalid',
     name: 'Pinned Broken',
     state: 'invalid',
     problem: 'manifest',
     enabled: true,
     disclaimer: 'Broken.'
    }]
   }
  });
  const invalidHtml = sectionHtml('accounts');
  assert.match(invalidHtml, /data-act="toggleAddon" data-addon="pinned-invalid" aria-checked="true" aria-label="Enable Pinned Broken"><\/button>/);
  assert.equal(toggleAddon('pinned-invalid', true), false);
  assert.equal(toggleAddon('pinned-invalid', false), true);
  assert.deepEqual(calls.at(-1), {id: 'pinned-invalid', enabled: false});

  // Every problem code maps to a plain fixed sentence.
  for (const problem of ['manifest', 'executable', 'tooMany', 'newerSchema', 'didNotStart', 'stopped', 'sourceTaken']) {
   const text = addonStateText({state: 'failed', problem});
   assert.ok(text.length > 10 && !text.includes('\u2014') && !text.includes('\u2013'), problem);
  }
 });
 resetAddons();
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

  // Matching query_id renders the standard Top result card and numbered Songs rows, each with its uploader and logo.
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
  const link = 'https://soundcloud.com/uploader/night-drive', id = 'sc.search.' + link;
  assert.match(done, /class="findCard findTop song"/);
  assert.match(done, /class="art scArtFallback"/);
  assert.match(done, /Night &lt;Drive&gt;/);
  // The uploader once, after the same plain logo as the other sources: no link, no words and no pill the others do not have.
  const mark = size => '<span class="findLogos" role="img" aria-label="SoundCloud"><svg viewBox="0 0 24 24" width="' + size + '"';
  const card = done.slice(done.indexOf('class="findCard findTop'), done.indexOf('<h2>Songs</h2>'));
  assert.ok(card.includes('<span class="findMeta"><b>Song</b>' + mark(13)));
  assert.match(card, /<\/svg><\/span><span class="ellipsis" data-artist-name="DJ &amp; Co">DJ &amp; Co<\/span><\/span>/, 'the uploader is named once and carries the artist menu');
  assert.doesNotMatch(done, /Uploaded by|Open on SoundCloud|Add to queue|btn ghost|<a /);
  // The same controls as every other song: play, heart and More.
  assert.ok(card.includes('data-act="playTop" data-ctx="search" data-id="' + id + '"'));
  assert.ok(card.includes('class="heart findHeart" data-act="like" data-id="' + id + '"'));
  assert.match(card, /class="iconbtn cardmore" data-act="rowMore"/);
  // Second track appears in numbered Songs rows with duration.
  const row = done.slice(done.indexOf('<div class="findRow"'));
  assert.match(row, /Night Drive Part 2/);
  assert.ok(row.includes('<span class="findMeta">' + mark(12)));
  // The uploader is a button that searches for the name and carries the artist menu.
  assert.match(row, /<\/svg><\/span><span class="ellipsis"><button class="textlink" data-act="findArtist" data-id="Synth Rider" data-artist-name="Synth Rider" aria-label="Search for Synth Rider">Synth Rider<\/button><\/span><\/span>/);
  assert.match(row, /3:05/);
  assert.match(row, /class="heart " data-act="like"/);
  assert.match(row, /class="iconbtn" data-act="rowMore"/);

  // Play asks the host to read the link and play it now; the host starts it, so the page never jumps on its own.
  const jumped = [];
  globalThis.window.banana.jump = payload => { jumped.push(payload); return 1; };
  const before = S.up;
  S.up = [{key: 3, song: 'sc.3'}];
  A.playSong(id, {ids: [id], solo: true});
  assert.deepEqual(addedLinks, [{permalink: link, placement: 'now'}]);
  assert.match(viewSearch('night drive'), /class="findCard findTop song" aria-busy="true"/);
  const queued = entry => ({id: entry, track: {identity: {soundCloud: link}}});
  onLinkQueued([queued(9), queued(3)]);
  assert.equal(SC.state, 'playing');
  // Play next only puts it next.
  A.queueNext([id]);
  assert.deepEqual(addedLinks[1], {permalink: link});
  onLinkQueued([queued(12)]);
  assert.equal(SC.state, 'added');
  assert.equal(jumped.length, 0);
  assert.deepEqual(songMenuItems(id).filter(x => x !== '-').slice(0, 4).map(x => x.label), ['Play now', 'Play next', 'Add to queue', 'Like song']);
  S.up = before;
  delete globalThis.window.banana.jump;

  // Only the fields SoundCloud can be asked for are offered, and their values are part of what it is asked.
  const fields = [...done.matchAll(/data-act="findFieldTag" data-id="(\w+)"/g)].map(m => m[1]);
  assert.deepEqual(fields, ['artist', 'title']);
  sent.length = 0;
  setRoute({name: 'search', q: 'drive artist:"Synth Rider"'});
  resetProviderSearch();
  viewSearch('drive artist:"Synth Rider"');
  await new Promise(resolve => setTimeout(resolve, 300));
  assert.deepEqual(sent, [{source: 'soundcloud', query: 'drive Synth Rider'}]);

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

test('covers of SoundCloud results arrive after them and only from the host art route', async () => {
 resetAddons();
 const link = n => 'https://soundcloud.com/uploader/song-' + n, art = n => '/art/' + String(n).repeat(32) + '.jpg';
 let nextId = 400;
 await withBridge({providerSearch: () => ++nextId}, async () => {
  onAddons({addons: [{id: 'soundcloud-web', name: 'SoundCloud', version: '0.1.0', kind: 'provider', source: 'soundcloud', capabilities: ['search'], disclaimer: 'x', state: 'on'}]});
  setRoute({name: 'search', q: 'song'});
  selectSource('soundcloud');
  viewSearch('song');
  await new Promise(resolve => setTimeout(resolve, 300));
  const tracks = [1, 2, 3].map(n => ({identity: {soundCloud: link(n)}, title: 'Song ' + n, artist: 'U', durationMs: 1000 * n}));
  onBridge({op: 'providerSearchResults', payload: {source: 'soundcloud', query_id: nextId, tracks, failed: false}});
  assert.equal((viewSearch('song').match(/scArtFallback/g) || []).length, 3);
  const covers = (list, query_id = nextId) => onBridge({op: 'providerSearchArt', payload: {source: 'soundcloud', query_id, covers: list}});
  covers([{index: 0, art_url: art(1)}], nextId - 1);
  covers([{index: 1, art_url: 'https://i1.sndcdn.com/artworks-a-t300x300.jpg'}, {index: 7, art_url: art(1)}, null]);
  assert.equal((viewSearch('song').match(/scArtFallback/g) || []).length, 3, 'an older search, a remote address and a place outside the results change nothing');
  covers([{index: 0, art_url: art(1)}, {index: 2, art_url: art(3)}]);
  const html = viewSearch('song');
  assert.equal(song('sc.search.' + link(1)).art, art(1));
  assert.ok(html.includes('src="' + art(1) + '"') && html.includes('src="' + art(3) + '"'));
  assert.equal((html.match(/scArtFallback/g) || []).length, 1, 'only the song without a cover keeps the logo');
 });
 setRoute({name: 'home'});
 selectSource('all');
 resetAddons();
});

test('a SoundCloud song can be liked: the like is kept by its link and Liked songs credits and plays it', async () => {
 resetAddons();
 const link = 'https://soundcloud.com/uploader/kept', id = 'sc.search.' + link, likedId = 'scLike:' + link;
 const sent = [], prevLib = Lib.data;
 loadLibrary({artists: [], albums: [], songs: [1, 2].map(n => ({id: 's' + n, title: 'Local ' + n, artistName: 'L', durationMs: 1000, identity: {local: 'l.' + String(n).repeat(32)}})), playlists: []});
 Lib.songs.set(id, {id, transient: true, providerSearch: true, providerSource: 'soundcloud', title: 'Kept', artistName: 'Up & Co', albumName: '', durationMs: 90000, art: '/art/' + 'a'.repeat(32) + '.jpg', identity: {soundCloud: link}, sc: {link, sound: null}});
 try {
  await withBridge({addSoundCloudLink: p => { sent.push(['link', p.permalink]); return 1; }, playNow: p => { sent.push(['playNow', p.track.title]); return 1; }, playNext: p => { sent.push(['playNext', p.track.title]); return 1; }}, () => {
   toggleLike(id);
   assert.equal(isLikedSong(id), true);
   assert.deepEqual({...store.scLikes[link], likedAt: 0}, {title: 'Kept', artist: 'Up & Co', durationMs: 90000, likedAt: 0});
   // The search result goes with the search; the liked song stays, with the cover it had.
   Lib.songs.delete(id);
   const html = viewLiked({name: 'liked'});
   assert.ok(html.includes('data-song="' + likedId + '"'));
   assert.ok(html.includes('src="/art/' + 'a'.repeat(32) + '.jpg"'));
   assert.match(html, /<span class="tr-svc">.*?<span class="sr">SoundCloud<\/span><\/span><span data-artist-name="Up &amp; Co" data-artist-source="soundcloud">Up &amp; Co<\/span>/);
   // Picked, it plays by its link. In a list, the songs the host can queue by themselves play.
   const local = [...Lib.songs.values()].filter(s => !s.sc && !s.transient).slice(0, 2);
   A.playList([local[0].id, likedId, local[1].id], 1, null, false, true);
   A.playList([likedId, local[0].id, local[1].id], 0, null);
   assert.deepEqual(sent, [['link', link], ['playNow', local[0].title], ['playNext', local[1].title]]);
   onLinkQueued([{id: 77, track: {identity: {soundCloud: link}}}]);
   // The row shows as playing though the queue has its own id for the song.
   Lib.songs.set('sc.77', {id: 'sc.77', title: 'Kept', artistName: 'Up & Co', sc: {link, sound: null}});
   const marks = new Map(), row = song => ({dataset: {song}, classList: {toggle: (c, on) => marks.set(song, on)}});
   const list = [likedId, 'scLike:https://soundcloud.com/uploader/other'].map(row), all = document.querySelectorAll, cur = S.cur;
   document.querySelectorAll = sel => sel === '[data-song]' ? list : [];
   S.cur = {key: 77, song: 'sc.77'};
   try { markPlaying(); } finally { document.querySelectorAll = all; S.cur = cur; Lib.songs.delete('sc.77'); }
   assert.deepEqual([...marks.values()], [true, false]);
   toggleLike(likedId);
   assert.deepEqual(store.scLikes, {});
  });
 } finally { Lib.songs.delete(id); Lib.songs.delete(likedId); delete store.scLikes[link]; if (prevLib) loadLibrary(prevLib); }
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

test('Official add-on cards render Install, progress, Uninstall, install problem codes, and manual label', async () => {
 resetAddons();
 const installed = [], uninstalled = [];
 await withBridge({
  installAddon: payload => { installed.push(payload); return 1; },
  uninstallAddon: payload => { uninstalled.push(payload); return 2; },
  setAddonEnabled: () => 3
 }, () => {
  onBridge({
   op: 'addons',
   payload: {
    addons: [
     {
      id: 'soundcloud-web',
      name: 'SoundCloud (unofficial)',
      source: 'soundcloud',
      disclaimer: 'Unofficial SoundCloud disclaimer.',
      official: true,
      state: 'available'
     },
     {
      id: 'spotify-web',
      name: 'Spotify (unofficial)',
      source: 'spotify',
      disclaimer: 'Unofficial Spotify disclaimer.',
      official: true,
      state: 'installing'
     },
     {
      id: 'manual-drop',
      name: 'Manual Addon',
      version: '1.0.0',
      source: 'soundcloud',
      capabilities: ['search'],
      disclaimer: 'Manual disclaimer.',
      official: false,
      state: 'off'
     }
    ]
   }
  });

  const html = sectionHtml('accounts');
  assert.match(html, /data-act="installAddon" data-addon="soundcloud-web">Install<\/button>/);
  assert.match(html, /Unofficial SoundCloud disclaimer\./);
  assert.match(html, /data-act="installAddon" data-addon="spotify-web" disabled aria-busy="true">Installing\.\.\.<\/button>/);
  assert.match(html, /Not from Banana/);
  assert.match(html, /data-act="uninstallAddon" data-addon="manual-drop" title="Removes this add-on and its saved data">Uninstall<\/button>/);

  assert.equal(installAddon('soundcloud-web'), true);
  assert.equal(installAddon('spotify-web'), false);
  assert.equal(installAddon('manual-drop'), false);
  assert.deepEqual(installed, [{id: 'soundcloud-web'}]);

  // Uninstall requires explicit two-step confirmation; first click arms confirm without calling host.
  assert.equal(confirmUninstallAddon('manual-drop'), false);
  assert.equal(uninstalled.length, 0);

  assert.equal(requestUninstallAddon('manual-drop'), true);
  assert.equal(pendingUninstallId(), 'manual-drop');
  assert.equal(uninstalled.length, 0);
  const armedHtml = sectionHtml('accounts');
  assert.match(armedHtml, /data-act="cancelUninstallAddon" data-addon="manual-drop">Keep<\/button>/);
  assert.match(armedHtml, /data-act="confirmUninstallAddon" data-addon="manual-drop"[^>]*>Confirm uninstall<\/button>/);

  // Cancelling clears confirm state without calling host.
  assert.equal(cancelUninstallAddon(), true);
  assert.equal(pendingUninstallId(), null);
  assert.equal(uninstalled.length, 0);

  // Confirming after arming calls host uninstallAddon once and clears pending state.
  assert.equal(requestUninstallAddon('manual-drop'), true);
  assert.equal(confirmUninstallAddon('manual-drop'), true);
  assert.equal(pendingUninstallId(), null);
  assert.deepEqual(uninstalled, [{id: 'manual-drop'}]);
  assert.equal(requestUninstallAddon('soundcloud-web'), false);

  // A fresh addons update from the host clears any pending uninstall confirmation.
  assert.equal(requestUninstallAddon('manual-drop'), true);
  assert.equal(pendingUninstallId(), 'manual-drop');
  onAddons({addons: [{id: 'manual-drop', name: 'Manual Addon', state: 'off', disclaimer: 'Manual.'}]});
  assert.equal(pendingUninstallId(), null);

  for (const problem of ['notPublished', 'downloadFailed', 'badSignature', 'badPackage']) {
   const text = addonStateText({state: 'available', problem});
   assert.ok(text.length > 8 && !text.includes('\u2014') && !text.includes('\u2013'), problem);
  }
 });
 resetAddons();
});

test('Install and Uninstall buttons stay hidden when host lacks those ops, and onAddons holds refresh while eqDragging', async () => {
 resetAddons();
 await withBridge({
  installAddon: undefined,
  uninstallAddon: undefined,
  setAddonEnabled: () => 1
 }, () => {
  onAddons({
   addons: [
    {id: 'sc-avail', name: 'SoundCloud', source: 'soundcloud', disclaimer: 'Use at own risk.', official: true, state: 'available'},
    {id: 'sc-inst', name: 'Installed', source: 'soundcloud', disclaimer: 'Use at own risk.', official: false, state: 'off'}
   ]
  });
  const html = sectionHtml('accounts');
  assert.doesNotMatch(html, /data-act="installAddon"/);
  assert.doesNotMatch(html, /data-act="uninstallAddon"/);
  assert.match(html, /data-act="toggleAddon" data-addon="sc-inst"/);
 });

 // Simulate dragging an EQ band while Settings is open: onAddons must hold refresh instead of redrawing immediately.
 const savedSettings = H.settings;
 const dlg = globalThis.document.querySelector('#settings');
 const wasOpen = dlg.open;
 const prevHtml = dlg.innerHTML;
 const prevQs = dlg.querySelector;
 await withBridge({setSound: () => 1}, () => {
  H.settings = {
   mode: 'local',
   sound: {available: true, eqOn: true, preset: 'flat', steps: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0], normalization: 'off', crossfade: false, crossfadeSec: 4}
  };
  dlg.open = true;
  dlg.innerHTML = '<div class="sentinel">held</div>';
  dlg.querySelector = () => ({scrollTop: 0});
  bandInput({
   dataset: {band: '0'},
   disabled: false,
   value: '3',
   setAttribute() {}
  });
  assert.equal(eqDragging(), true);
  onAddons({addons: [{id: 'sc-inst', name: 'Updated', state: 'on', disclaimer: 'Test.'}]});
  assert.equal(dlg.innerHTML, '<div class="sentinel">held</div>');
  bandEnd();
  assert.equal(eqDragging(), false);
  assert.notEqual(dlg.innerHTML, '<div class="sentinel">held</div>');
 });
 dlg.querySelector = prevQs;
 dlg.open = wasOpen;
 dlg.innerHTML = prevHtml;
 H.settings = savedSettings;
 resetAddons();
});

test('Opening or switching to Accounts calls requestSettings even when H.settings is loaded, and uninstall confirm moves focus', async () => {
 resetAddons();
 const savedSettings = H.settings;
 const dlg = globalThis.document.querySelector('#settings');
 const wasOpen = dlg.open;
 const prevHtml = dlg.innerHTML;
 const prevDocQs = globalThis.document.querySelector;
 const requests = [];
 const focused = [];
 try {
  await withBridge({
   requestSettings: () => { requests.push('requestSettings'); return 1; },
   uninstallAddon: () => 2
  }, () => {
   H.settings = {mode: 'local', keepInTray: true, mediaKeys: true, folders: []};
   dlg.open = false;
   openSettingsAt('accounts');
   assert.equal(requests.length, 1);
   closeSettings();
   setSettingsTab('playback');
   assert.equal(requests.length, 1);
   setSettingsTab('accounts');
   assert.equal(requests.length, 2);

   // Focus moves to Keep when arming uninstall and back to Uninstall when cancelling.
   onAddons({addons: [{id: 'manual-drop', name: 'Manual', state: 'off', disclaimer: 'Test.'}]});
   globalThis.document.querySelector = sel => {
    if (sel.includes('cancelUninstallAddon')) return {disabled: false, focus: () => focused.push('keep')};
    if (sel.includes('data-act="uninstallAddon"')) return {disabled: false, focus: () => focused.push('uninstall')};
    return prevDocQs.call(globalThis.document, sel);
   };
   assert.equal(requestUninstallAddon('manual-drop'), true);
   assert.equal(cancelUninstallAddon(), true);
   assert.deepEqual(focused, ['keep', 'uninstall']);
  });
 } finally {
  globalThis.document.querySelector = prevDocQs;
  dlg.open = wasOpen;
  dlg.innerHTML = prevHtml;
  H.settings = savedSettings;
  resetAddons();
 }
});

test('Installed official add-ons show Check for update, render upToDate notice, clear it on actions/close, and stay unchanged when notice is absent', async () => {
 resetAddons();
 const installs = [];
 await withBridge({
  installAddon: payload => { installs.push(payload); return 1; },
  setAddonEnabled: () => 2,
  uninstallAddon: () => 3
 }, () => {
  // Absent notice field (older host): no notice element rendered.
  onBridge({
   op: 'addons',
   payload: {
    addons: [
     {id: 'soundcloud-web', name: 'SoundCloud (unofficial)', version: '0.1.0', source: 'soundcloud', disclaimer: 'Use at your own risk.', official: true, state: 'on'},
     {id: 'manual-drop', name: 'Manual Addon', version: '1.0.0', source: 'soundcloud', disclaimer: 'Manual.', official: false, state: 'off'}
    ]
   }
  });
  const baseHtml = sectionHtml('accounts');
  assert.doesNotMatch(baseHtml, /addonnotice/);
  assert.match(baseHtml, /data-act="installAddon" data-addon="soundcloud-web">Check for update<\/button>/);
  assert.doesNotMatch(baseHtml, /data-act="installAddon" data-addon="manual-drop"/);

  // Clicking Check for update sends the existing installAddon op.
  assert.equal(installAddon('soundcloud-web'), true);
  assert.deepEqual(installs, [{id: 'soundcloud-web'}]);

  // Host responds with notice: "upToDate": calm inline message shown.
  onBridge({
   op: 'addons',
   payload: {
    addons: [
     {id: 'soundcloud-web', name: 'SoundCloud (unofficial)', version: '0.1.0', source: 'soundcloud', disclaimer: 'Use at your own risk.', official: true, state: 'on', notice: 'upToDate'}
    ]
   }
  });
  assert.equal(addonNoticeText(ADDONS.list[0]), 'Already up to date.');
  const noticeHtml = sectionHtml('accounts');
  assert.match(noticeHtml, /<div class="ld addonnotice" role="status">Already up to date\.<\/div>/);

  // Next request clears the notice.
  assert.equal(installAddon('soundcloud-web'), true);
  assert.equal(addonNoticeText(ADDONS.list[0]), '');
  assert.doesNotMatch(sectionHtml('accounts'), /addonnotice/);

  // Switching Settings tabs clears the notice.
  onAddons({addons: [{id: 'soundcloud-web', name: 'SoundCloud', official: true, state: 'on', disclaimer: 'Risk.', notice: 'upToDate'}]});
  assert.equal(addonNoticeText(ADDONS.list[0]), 'Already up to date.');
  setSettingsTab('accounts');
  setSettingsTab('playback');
  assert.equal(addonNoticeText(ADDONS.list[0]), '');

  // Closing Settings clears the notice.
  onAddons({addons: [{id: 'soundcloud-web', name: 'SoundCloud', official: true, state: 'on', disclaimer: 'Risk.', notice: 'upToDate'}]});
  assert.equal(addonNoticeText(ADDONS.list[0]), 'Already up to date.');
  closeSettings();
  assert.equal(addonNoticeText(ADDONS.list[0]), '');

  // Switching add-ons (toggling another add-on) clears the notice.
  onAddons({
   addons: [
    {id: 'soundcloud-web', name: 'SoundCloud', official: true, state: 'on', disclaimer: 'Risk.', notice: 'upToDate'},
    {id: 'spotify-librespot', name: 'Spotify', official: true, state: 'off', disclaimer: 'Risk.'}
   ]
  });
  assert.equal(addonNoticeText(ADDONS.list[0]), 'Already up to date.');
  assert.equal(toggleAddon('spotify-librespot', true), true);
  assert.equal(addonNoticeText(ADDONS.list[0]), '');
 });

 // Check for update stays hidden when host lacks installAddon op.
 await withBridge({installAddon: undefined, setAddonEnabled: () => 1}, () => {
  onAddons({addons: [{id: 'soundcloud-web', name: 'SoundCloud', official: true, state: 'on', disclaimer: 'Risk.'}]});
  assert.doesNotMatch(sectionHtml('accounts'), /Check for update/);
 });
 resetAddons();
});

test('Keyboard focus moves to the add-on row while installing and returns to Check for update / Keep when idle', async () => {
 resetAddons();
 const prevDocQs = globalThis.document.querySelector;
 const focused = [];
 try {
  await withBridge({
   installAddon: () => 1,
   uninstallAddon: () => 2,
   setAddonEnabled: () => 3
  }, () => {
   onAddons({
    addons: [{id: 'soundcloud-web', name: 'SoundCloud', version: '0.1.0', official: true, state: 'on', disclaimer: 'Risk.'}]
   });
   assert.match(sectionHtml('accounts'), /data-addon-row="soundcloud-web" tabindex="-1"/);

   globalThis.document.querySelector = sel => {
    if (sel.includes('data-addon-row="soundcloud-web"')) return {focus: () => focused.push('row')};
    if (sel.includes('data-act="installAddon"') && sel.includes('soundcloud-web')) return {disabled: false, focus: () => focused.push('install')};
    if (sel.includes('data-act="cancelUninstallAddon"') && sel.includes('soundcloud-web')) return {disabled: false, focus: () => focused.push('keep')};
    return prevDocQs.call(globalThis.document, sel);
   };

   // Trigger Check for update -> host reports installing -> focus lands on row.
   assert.equal(installAddon('soundcloud-web'), true);
   onAddons({
    addons: [{id: 'soundcloud-web', name: 'SoundCloud', version: '0.1.0', official: true, state: 'installing', disclaimer: 'Risk.'}]
   });
   // Host returns to idle with upToDate -> focus returns to Check for update button.
   onAddons({
    addons: [{id: 'soundcloud-web', name: 'SoundCloud', version: '0.1.0', official: true, state: 'on', notice: 'upToDate', disclaimer: 'Risk.'}]
   });
   // Arming uninstall right after moves focus to Keep.
   assert.equal(requestUninstallAddon('soundcloud-web'), true);

   assert.deepEqual(focused, ['row', 'install', 'keep']);
  });
 } finally {
  globalThis.document.querySelector = prevDocQs;
  resetAddons();
 }
});

test('Add-on updates do not steal focus when the user moved elsewhere, and confirmed uninstall focuses Install or panel', async () => {
 resetAddons();
 const prevDocQs = globalThis.document.querySelector;
 const prevActive = Object.getOwnPropertyDescriptor(globalThis.document, 'activeElement');
 const setActive = el => Object.defineProperty(globalThis.document, 'activeElement', {value: el, configurable: true});
 const focused = [];
 try {
  await withBridge({
   installAddon: () => 1,
   uninstallAddon: () => 2,
   setAddonEnabled: () => 3
  }, () => {
   const otherControl = {dataset: {act: 'closeSettings'}, closest: () => null};
   const scRow = {dataset: {addonRow: 'soundcloud-web'}, closest: () => null};

   globalThis.document.querySelector = sel => {
    if (sel.includes('data-addon-row="soundcloud-web"')) return {focus: () => focused.push('row')};
    if (sel.includes('data-act="installAddon"') && sel.includes('soundcloud-web')) return {disabled: false, focus: () => focused.push('install')};
    if (sel.includes('data-act="uninstallAddon"') && sel.includes('soundcloud-web')) return {disabled: false, focus: () => focused.push('uninstall')};
    if (sel === '#setPanel') return {focus: () => focused.push('panel')};
    return prevDocQs.call(globalThis.document, sel);
   };

   // 1. User starts an update check, then moves focus to another control while installing: onAddons must NOT steal focus.
   onAddons({addons: [{id: 'soundcloud-web', name: 'SoundCloud', version: '0.1.0', official: true, state: 'on', disclaimer: 'Risk.'}]});
   setActive(scRow);
   assert.equal(installAddon('soundcloud-web'), true);
   onAddons({addons: [{id: 'soundcloud-web', name: 'SoundCloud', version: '0.1.0', official: true, state: 'installing', disclaimer: 'Risk.'}]});
   assert.deepEqual(focused, ['row']);

   focused.length = 0;
   setActive(otherControl);
   onAddons({addons: [{id: 'soundcloud-web', name: 'SoundCloud', version: '0.1.0', official: true, state: 'on', notice: 'upToDate', disclaimer: 'Risk.'}]});
   assert.deepEqual(focused, []);

   // 2. List refresh after arming uninstall must NOT pull focus back to Uninstall if user tabbed elsewhere.
   assert.equal(requestUninstallAddon('soundcloud-web'), true);
   focused.length = 0;
   setActive(otherControl);
   onAddons({addons: [{id: 'soundcloud-web', name: 'SoundCloud', version: '0.1.0', official: true, state: 'on', disclaimer: 'Risk.'}]});
   assert.deepEqual(focused, []);

   // 3. Confirming uninstall moves focus to the add-on row (never Check for update or Install) so a second Enter cannot reinstall.
   setActive(scRow);
   assert.equal(requestUninstallAddon('soundcloud-web'), true);
   focused.length = 0;
   assert.equal(confirmUninstallAddon('soundcloud-web'), true);
   assert.deepEqual(focused, ['row']);
   focused.length = 0;
   setActive(scRow);
   onAddons({addons: [{id: 'soundcloud-web', name: 'SoundCloud', official: true, state: 'available', disclaimer: 'Risk.'}]});
   assert.deepEqual(focused, ['row']);

   // 4. Confirming uninstall of a manual add-on that disappears moves focus to #setPanel instead of dropping to body.
   onAddons({addons: [{id: 'manual-drop', name: 'Manual', official: false, state: 'off', disclaimer: 'Risk.'}]});
   const manualRow = {dataset: {addonRow: 'manual-drop'}, closest: () => null};
   setActive(manualRow);
   assert.equal(requestUninstallAddon('manual-drop'), true);
   assert.equal(confirmUninstallAddon('manual-drop'), true);
   focused.length = 0;
   setActive(globalThis.document.body);
   onAddons({addons: []});
   assert.deepEqual(focused, ['panel']);
  });
 } finally {
  if (prevActive) Object.defineProperty(globalThis.document, 'activeElement', prevActive);
  else delete globalThis.document.activeElement;
  globalThis.document.querySelector = prevDocQs;
  resetAddons();
 }
});

const PAIR_URL = 'https://accounts.spotify.com/pair?code=ABCD&x=%20';
const spotify = account => ({addons: [{
 id: 'spotify-librespot', name: 'Spotify', version: '0.1.0', official: true, source: 'spotify',
 capabilities: ['search', 'account'], disclaimer: 'Risk.', state: 'on', account
}]});

test('Add-on sign-in shows the link and code, and signs in or opens only for a real click', async () => {
 resetAddons();
 const sent = [];
 try {
  await withBridge({
   addonAccount: payload => { sent.push(['account', payload]); return 1; },
   openAddonSignIn: payload => { sent.push(['open', payload]); return 2; }
  }, () => {
   onBridge({op: 'addons', payload: spotify({state: 'signedOut', needs: 'premium'})});
   let html = addonsGroupHtml();
   assert.match(html, /Not signed in\. A Premium account is needed\./);
   assert.match(html, /data-act="addonSignIn" data-addon="spotify-librespot">Sign in</);
   assert.equal(addonSignIn('spotify-librespot', false), false);
   assert.equal(addonSignOut('spotify-librespot'), false);
   assert.equal(openAddonSignIn('spotify-librespot', true), false);
   assert.equal(addonSignIn('spotify-librespot', true), true);
   assert.deepEqual(sent, [['account', {id: 'spotify-librespot', action: 'signIn'}]]);

   sent.length = 0;
   onBridge({op: 'addons', payload: spotify({state: 'signingIn', url: PAIR_URL, code: 'ABCD-1234'})});
   html = addonsGroupHtml();
   assert.match(html, /class="addonurl">https:\/\/accounts\.spotify\.com\/pair\?code=ABCD&amp;x=%20</);
   assert.match(html, /Your code: <strong class="addoncode">ABCD-1234</);
   assert.match(html, />Open link</);
   assert.match(html, />Cancel</);
   assert.doesNotMatch(html, /href=/);
   assert.equal(addonSignIn('spotify-librespot', true), false);
   assert.equal(openAddonSignIn('spotify-librespot', false), false);
   assert.equal(openAddonSignIn('spotify-librespot', true), true);
   assert.equal(addonSignOut('spotify-librespot'), true);
   assert.deepEqual(sent, [
    ['open', {id: 'spotify-librespot'}],
    ['account', {id: 'spotify-librespot', action: 'signOut'}]
   ]);

   onBridge({op: 'addons', payload: spotify({state: 'signedIn', display: 'Nate <b>'})});
   html = addonsGroupHtml();
   assert.match(html, /Signed in as Nate &lt;b&gt;/);
   assert.match(html, />Sign out</);

   onBridge({op: 'addons', payload: spotify({state: 'signedOut', problem: 'signInFailed'})});
   assert.match(addonsGroupHtml(), /Sign-in did not work\. Try again\./);
  });
 } finally {
  resetAddons();
 }
});

test('A sign-in address that is not plain HTTPS is never shown or opened', async () => {
 resetAddons();
 try {
  await withBridge({addonAccount: () => 1, openAddonSignIn: () => 2}, () => {
   for (const url of [
    'http://spotify.com/pair', 'javascript:alert(1)', 'file:///C:/x.exe', 'https://localhost/x',
    'https://spotify.com@evil.example/', 'https://spotify.com/a b', 'https://spotify.com/<x>',
    'https://spotify.com/' + 'a'.repeat(500)
   ]) {
    onBridge({op: 'addons', payload: spotify({state: 'signingIn', url, code: 'ABCD'})});
    const html = addonsGroupHtml();
    assert.doesNotMatch(html, /addonurl|addoncode|>Open link</, url);
    assert.match(html, />Cancel</);
    assert.equal(openAddonSignIn('spotify-librespot', true), false, url);
   }
  });
 } finally {
  resetAddons();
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
