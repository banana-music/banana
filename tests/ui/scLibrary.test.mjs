// The signed-in SoundCloud account's library: liked songs, playlists and followed artists, read a page at a time and kept in
// memory only. The host here records what the page asks for; the tests answer. All data is synthetic.
import test from 'node:test';
import assert from 'node:assert/strict';
import {installEnv} from './env.mjs';

const env = installEnv();
globalThis.innerWidth = 1366; globalThis.innerHeight = 900;
const {addonSignOut, onAddons, requestProviderCollection, providerCollectionState, resetAddons} = await import('../../ui/js/addons.js');
const {PLAY, onBridge} = await import('../../ui/js/host.js');
const {setRoute} = await import('../../ui/js/router.js');
const {clearListQuery, setListQuery} = await import('../../ui/js/logic/listTools.js');
const {SCL, moreOf, scItems, scLibraryStatus} = await import('../../ui/js/scLibrary.js');
const {playPage} = await import('../../ui/js/scPlay.js');
const {SC, cancelRun, resetLink} = await import('../../ui/js/soundcloud.js');
const {Lib, flushSave, save, store} = await import('../../ui/js/state.js');
const {viewScCollection} = await import('../../ui/js/views/scCollection.js');
const {viewLibrary, viewLiked} = await import('../../ui/js/views/library.js');
const {renderPlaylists, reorderShown} = await import('../../ui/js/views/sidebar.js');

const ID = 'soundcloud-web';
const addon = (account, capabilities = ['search', 'browse', 'account', 'library']) => ({
 id: ID, name: 'SoundCloud (unofficial)', version: '0.3.0', kind: 'provider', source: 'soundcloud', official: true,
 capabilities, disclaimer: 'Unofficial.', state: 'on', account
});
const NATE = {state: 'signedIn', display: 'Nate'};
const OUT = {state: 'signedOut'};
const show = (account, capabilities) => onBridge({op: 'addons', payload: {addons: [addon(account, capabilities)]}});

const track = n => ({identity: {soundCloud: 'https://soundcloud.com/uploader/song-' + n}, title: 'Song ' + n, artist: 'Uploader', durationMs: 180000});
const set = (n, extra = {}) => ({id: 'soundcloud:playlists:' + n, title: 'Mix ' + n, kind: 'playlist', artist: 'Nate', permalink: 'https://soundcloud.com/nate/sets/mix-' + n, trackCount: n, ...extra});
const person = n => ({id: 'soundcloud:users:' + n, name: 'Artist ' + n, permalink: 'https://soundcloud.com/artist-' + n});

// Leave no request timer behind for the test process to wait on.
test.after(() => { resetAddons(); clearTimeout(SC.timer); });

let asked, nextId;
/* A new page with the account as given. */
function setup(account = NATE, capabilities) {
 resetAddons(); resetLink(); cancelRun();
 store.likes.clear(); store.scLikes = {}; store.plOrder = []; store.plSort = 'custom'; store.plService = 'all'; store.plGroup = false;
 localStorage.setItem('banana.ui.v1', '');
 asked = []; nextId = 700;
 globalThis.window.banana.providerLibrary = payload => { asked.push(payload); return ++nextId; };
 globalThis.window.banana.providerCollection = () => ++nextId;
 setRoute({name: 'home'});
 show(account, capabilities);
 env.take();
}
/* The answer to the last request. */
function answer(body, extra = {}) {
 onBridge({op: 'providerLibrary', payload: {source: 'soundcloud', query_id: nextId, list: asked.at(-1).list, failed: false, ...body, ...extra}});
}
const fail = problem => answer({failed: true, problem});
const playlistsArrive = () => { answer({collections: [set(1), set(2)]}); answer({collections: [set(2), set(3, {artist: 'Forss', permalink: 'https://soundcloud.com/forss/sets/mix-3'})]}); };
const sidebar = () => { renderPlaylists(); return env.el('#pllist').innerHTML; };
const liked = (filter = 'soundcloud') => { setRoute({name: 'liked', filter}); return viewLiked({name: 'liked', filter}); };
const library = section => { const r = {name: 'library', source: 'soundcloud', section}; setRoute(r); return viewLibrary(r); };

test('an add-on without the library capability is never asked and changes nothing on any page', () => {
 setup(NATE, ['search', 'browse', 'account']);
 assert.equal(scLibraryStatus(), 'off');
 assert.equal(moreOf('likes'), false);
 assert.deepEqual(asked, []);
 for (const html of [sidebar(), liked(), viewLiked({name: 'liked'}), library('playlists'), viewLibrary({name: 'library'})]) assert.doesNotMatch(html, /SoundCloud|scLib/);
 assert.deepEqual(asked, []);
});

test('signing in reads both playlist lists, one request at a time, and shows each playlist once in the sidebar', () => {
 setup(OUT);
 assert.deepEqual(asked, []);
 assert.doesNotMatch(sidebar(), /plskelrow|SoundCloud/);
 show(NATE);
 assert.deepEqual(asked, [{source: 'soundcloud', list: 'playlists'}]);
 assert.match(sidebar(), /plskelrow/);
 answer({collections: [set(1)], next: 'playlists~7~offset=30'});
 // The sidebar needs them all, so the next page is asked for at once; the other list waits its turn.
 assert.deepEqual(asked[1], {source: 'soundcloud', list: 'likedPlaylists'});
 answer({collections: [set(1), set(3)]});
 assert.deepEqual(asked[2], {source: 'soundcloud', list: 'playlists', cursor: 'playlists~7~offset=30'});
 answer({collections: [set(2)]});
 assert.equal(asked.length, 3);
 const html = sidebar();
 assert.deepEqual([...html.matchAll(/data-act="go" data-route="scCollection" data-id="([^"]+)"/g)].map(m => m[1].split('-').pop()).sort(), ['1', '2', '3']);
 assert.match(html, /SoundCloud, 2 songs/);
 assert.doesNotMatch(html, /plskelrow|plsync/);
 // They are never library playlists of Banana's own.
 assert.equal([...Lib.playlists.keys()].some(id => id.startsWith('scl:')), false);
});

test('liked songs load as the page opens, go on with Show more, and are apart from the likes made in Banana', () => {
 setup();
 playlistsArrive();
 store.scLikes = {'https://soundcloud.com/other/mine': {title: 'Mine', artist: 'Other', ms: 1000, at: 1}};
 assert.match(liked(), /askrow/);
 assert.deepEqual(asked.at(-1), {source: 'soundcloud', list: 'likes'});
 answer({tracks: [track(1), track(2)], next: 'likes~7~offset=1'});
 let html = liked();
 assert.match(html, /data-filter="soundcloud"[^>]*aria-pressed="true">SoundCloud/);
 assert.match(html, /Song 1[\s\S]*Song 2/);
 assert.match(html, /2\+ songs/);
 // A heart is Banana's own like, which this list is not.
 assert.doesNotMatch(html, /class="heart|data-act="like"|>Mine</);
 assert.match(html, /data-act="scLibMore" data-list="likes"[^>]*>Show more songs/);
 const before = asked.length;
 liked();
 assert.equal(asked.length, before, 'a redraw asks for nothing');
 moreOf('likes');
 assert.deepEqual(asked.at(-1), {source: 'soundcloud', list: 'likes', cursor: 'likes~7~offset=1'});
 answer({tracks: [track(2), track(3)]});
 html = liked();
 assert.equal([...html.matchAll(/data-song="/g)].length, 3, 'a song both pages hold is listed once');
 assert.match(html, />3 songs</);
 assert.doesNotMatch(html, /scLibMore/);
 // All sources: Banana's own likes under this PC, SoundCloud's under its own heading.
 const all = liked('all');
 assert.ok(all.indexOf('>Mine<') < all.indexOf('Your likes on SoundCloud'));
 assert.ok(all.indexOf('Your likes on SoundCloud') < all.indexOf('Song 1'));
 assert.doesNotMatch(all, /like-apple/);
});

test('words in the filter box read the rest of the likes', () => {
 setup();
 playlistsArrive();
 liked();
 answer({tracks: [track(1)], next: 'n1'});
 setListQuery('scLiked', 'song 9');
 try {
  liked();
  assert.equal(asked.at(-1).cursor, 'n1');
  answer({tracks: [track(9)]});
  assert.match(liked(), /Song 9/);
  assert.doesNotMatch(liked(), /Song 1</);
 } finally { clearListQuery('scLiked'); }
});

test('Library shows own and liked playlists and followed artists, each opening its SoundCloud page', () => {
 setup();
 playlistsArrive();
 const playlists = library('playlists');
 assert.match(playlists, /data-source="soundcloud"[^>]*aria-pressed="true">SoundCloud/);
 assert.ok(playlists.indexOf('Your playlists') < playlists.indexOf('Mix 1') && playlists.indexOf('Mix 1') < playlists.indexOf('Liked playlists'));
 assert.match(playlists, /Playlist · 1 song</);
 assert.match(playlists, />Forss<\/button> · 3 songs/);
 assert.equal(asked.some(a => a.list === 'following'), false, 'artists wait until they are looked at');
 library('artists');
 assert.deepEqual(asked.at(-1), {source: 'soundcloud', list: 'following'});
 answer({artists: [person(1), {id: 'x', name: 'Elsewhere', permalink: 'https://evil.test/x'}, person(2)]});
 const artists = library('artists');
 assert.match(artists, /data-act="go" data-route="scArtist" data-id="https:\/\/soundcloud.com\/artist-1"/);
 assert.doesNotMatch(artists, /Elsewhere|evil/);
 assert.match(artists, />2 artists</);
 // Nothing here can follow or like on SoundCloud.
 assert.doesNotMatch(playlists + artists, /data-act="(follow|like)"/);
});

test('an empty library says so', () => {
 setup();
 answer({}); answer({});
 assert.match(library('playlists'), /You have no playlists on SoundCloud yet\.[\s\S]*haven&#39;t liked a playlist|haven't liked a playlist/);
 liked(); answer({});
 assert.match(liked(), /No liked songs on SoundCloud yet/);
 library('artists'); answer({});
 assert.match(library('artists'), /follow anyone on SoundCloud yet/);
 assert.doesNotMatch(sidebar(), /plsync|plskelrow/);
});

test('a page that fails says why, keeps what loaded and tries again only when asked', () => {
 setup();
 answer({collections: [set(1)]});
 fail('rateLimited');
 let html = sidebar();
 assert.match(html, /SoundCloud didn&#39;t sync|SoundCloud didn't sync/);
 assert.match(html, /slow down/);
 assert.match(html, /data-act="scSidebarRetry"/);
 assert.match(html, /Mix 1/);
 const before = asked.length;
 liked();
 answer({tracks: [track(1)], next: 'n1'});
 moreOf('likes'); fail('offline');
 html = liked();
 assert.match(html, /Song 1/);
 assert.match(html, /reach SoundCloud[\s\S]*data-act="scLibMore" data-list="likes"[^>]*>Try again/);
 assert.equal(asked.length, before + 2, 'a redraw does not try again');
 moreOf('likes');
 assert.equal(asked.at(-1).cursor, 'n1', 'it goes on where it failed');
 // A sign-in SoundCloud ended needs Settings, not another try.
 fail('signedOut');
 html = liked();
 assert.match(html, /no longer accepts this sign-in[\s\S]*data-act="appleSettings"/);
 assert.doesNotMatch(html, /Try again</);
});

test('Disconnect clears every row at the click, and an answer still on its way is ignored', () => {
 setup();
 playlistsArrive();
 liked();
 answer({tracks: [track(1)], next: 'n1'});
 liked();
 assert.ok(Lib.songs.has('sc.browse.https://soundcloud.com/uploader/song-1'));
 requestProviderCollection('soundcloud', set(1).permalink);
 onBridge({op: 'providerCollection', payload: {source: 'soundcloud', query_id: nextId, collection: set(1), tracks: [track(9)], failed: false}});
 setRoute({name: 'scCollection', id: set(1).permalink});
 viewScCollection(set(1).permalink);
 assert.ok(Lib.songs.has('sc.browse.https://soundcloud.com/uploader/song-9'));
 assert.equal(providerCollectionState('soundcloud', set(1).permalink).state, 'done');
 setRoute({name: 'home'});
 moreOf('likes');
 const late = nextId;
 assert.equal(addonSignOut(ID), true);
 const gone = () => {
  assert.deepEqual([SCL.lists.size, SCL.queue.length, SCL.busy, scItems('likes').length], [0, 0, null, 0]);
  assert.doesNotMatch(sidebar(), /Mix|SoundCloud/);
  assert.deepEqual([...Lib.songs.keys()].filter(id => id.startsWith('sc.browse.')), [], 'nor do songs of a private playlist stay');
  assert.equal(providerCollectionState('soundcloud', set(1).permalink), null, 'a private playlist page goes too');
 };
 gone();
 // The host still says signed in until the add-on answers: nothing is read again.
 const count = asked.length;
 show(NATE);
 onBridge({op: 'providerLibrary', payload: {source: 'soundcloud', query_id: late, list: 'likes', tracks: [track(2)], failed: false}});
 gone();
 show(OUT);
 gone();
 assert.equal(asked.length, count);
 // A page that was open on SoundCloud says what happened; the others go back to how they were.
 assert.match(liked(), /SoundCloud isn&#39;t connected|SoundCloud isn't connected/);
 assert.doesNotMatch(viewLibrary({name: 'library'}), /SoundCloud/);
});

test('a sign-out that failed brings the library back, and another account starts from nothing', () => {
 setup();
 playlistsArrive();
 addonSignOut(ID);
 show({...NATE, problem: 'signOutFailed'});
 assert.equal(scLibraryStatus(), 'ready');
 assert.deepEqual(asked.at(-1), {source: 'soundcloud', list: 'playlists'});
 playlistsArrive();
 assert.match(sidebar(), /Mix 1/);
 // Trying again hides it at the click too, though the account still carries the first try's problem.
 addonSignOut(ID);
 assert.equal(SCL.key, null);
 assert.doesNotMatch(sidebar(), /Mix/);
 show({...NATE, problem: 'signOutFailed'});
 playlistsArrive();
 assert.match(sidebar(), /Mix 1/);
 show({state: 'signedIn', display: 'Someone else'});
 assert.doesNotMatch(sidebar(), /Mix/);
 assert.deepEqual(asked.at(-1), {source: 'soundcloud', list: 'playlists'});
 // The add-on stopping does the same.
 playlistsArrive();
 onBridge({op: 'addons', payload: {addons: [{...addon(null), state: 'failed', problem: 'stopped'}]}});
 assert.doesNotMatch(sidebar(), /Mix/);
 assert.equal(scLibraryStatus(), 'off');
});

test('nothing of the account is saved, also after its playlists were put in another order', () => {
 setup();
 playlistsArrive();
 liked(); answer({tracks: [track(1)]}); liked();
 library('artists'); answer({artists: [person(1)]});
 reorderShown(['scl:' + set(2).permalink, 'scl:' + set(1).permalink]);
 assert.ok(store.plOrder.some(id => id.startsWith('scl:')), 'the order holds while the app runs');
 save(); flushSave();
 const saved = localStorage.getItem('banana.ui.v1');
 assert.ok(saved.includes('plOrder'));
 assert.doesNotMatch(saved, /scl:|soundcloud\.com|Mix|Song 1|Artist 1|Nate/);
 assert.doesNotMatch(JSON.stringify(sessionStorage.getItem('banana.appleSaved.v1') || ''), /scl:|Mix/);
});

test('covers fill in the rows they belong to', () => {
 setup();
 playlistsArrive();
 const path = '/art/0123456789abcdef0123456789abcdef.jpg';
 liked(); answer({tracks: [track(1), track(2)]}); liked();
 onBridge({op: 'providerBrowseArt', payload: {source: 'soundcloud', query_id: nextId, covers: [{index: 2, art_url: path}, {index: 1, art_url: 'https://evil.test/x.jpg'}]}});
 assert.deepEqual(scItems('likes').map(i => i.art), [null, path]);
 assert.ok(liked().includes(path));
 assert.equal(Lib.songs.get('sc.browse.https://soundcloud.com/uploader/song-2').art, path);
});

test('Play puts the liked songs in Up next in one step, and Disconnect stops the pages still coming', () => {
 setup();
 playlistsArrive();
 liked(); answer({tracks: [track(1), track(2)], next: 'n1'});
 assert.match(liked(), /data-act="scRun" data-kind="liked" data-id="likes"/);
 env.take();
 assert.equal(playPage('liked', 'likes', false), true);
 const sent = env.take(), start = sent.find(([op]) => op === 'startList')[1];
 assert.deepEqual(sent.filter(([op]) => op === 'addSoundCloudLink'), [], 'no link is looked up');
 assert.deepEqual(start.source, {kind: 'liked', id: 'soundcloud-likes', title: 'Liked songs'});
 assert.deepEqual(start.tracks.map(t => t.identity.soundCloud), [1, 2].map(n => track(n).identity.soundCloud));
 assert.equal(PLAY.bounded, true, 'nothing unrelated follows the likes');
 assert.ok(SC.run, 'the next page belongs to it too');
 addonSignOut(ID);
 assert.equal(SC.run, null);
 cancelRun(); resetLink();
});
