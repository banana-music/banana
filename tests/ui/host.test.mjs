// What the page sends to the desktop host: host.js against a recording window.banana.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { installEnv, localLibrary, localId, eachSong, earlierSongs } from './env.mjs';

const env = installEnv({retried: true});
const host = await import('../../ui/js/host.js');
const { A, entryOf, onBridge, live } = host;
const { resetKeptLookups } = await import('../../ui/js/keptSongs.js');
const { ADDONS } = await import('../../ui/js/addons.js');
const { onLinkError, resetLink } = await import('../../ui/js/soundcloud.js');
const { appleOn } = await import('../../ui/js/apple.js');
const { Lib, S, H, loadLibrary } = await import('../../ui/js/state.js');
const { cleanLibrary } = await import('../../ui/js/logic/clean.js');
const { localLibraryIds } = await import('../../ui/js/logic/libraryOrder.js');

const LIBRARY = {kind: 'library', id: 'library', title: 'Library'};
const settingsMsg = (extra = {}) => ({ op: 'settings', payload: { mode: 'local', keepInTray: true, mediaKeys: true, volume: 55, muted: false, ...extra } });
const useLibrary = albums => { loadLibrary(cleanLibrary(localLibrary(albums))); env.take(); return localLibraryIds(Lib); };
const withRandom = (value, fn) => { const r = Math.random; Math.random = () => value; try { return fn(); } finally { Math.random = r; } };

test('the page sees the recording bridge as a live host', () => {
  assert.equal(live, true);
  onBridge(settingsMsg());
  assert.equal(H.settings.mode, 'local');
  assert.equal(S.volume, 55, 'the first settings reply sets the volume');
  env.take();
});

test('Library Play all starts the host library collection at the top', () => {
  const ids = useLibrary([{ id: 'al.a', size: 3 }, { id: 'al.b', size: 2 }]);
  A.playList(ids, 0, LIBRARY);
  assert.deepEqual(env.take(), [['startCollection', { source: LIBRARY, startAt: 0 }]]);
});

test('a picked library song after a trimmed album sends its visible position', () => {
  const ids = useLibrary([{ id: 'al.long', size: 6, visible: 4 }, { id: 'al.next', size: 2 }]);
  const pick = ids.indexOf(localId(7));
  A.playList(ids, pick, LIBRARY, false, true);
  assert.deepEqual(env.take(), [['startCollection', { source: LIBRARY, startAt: 4, picked: true }]], 'the host maps visible 4 to full 6');
});

test('a picked song past the 5,000-song cap starts a list of its own with what follows', () => {
  const ids = useLibrary([{ id: 'al.huge', size: 5001, visible: 3 }, { id: 'al.after', size: 2 }]);
  const pick = ids.indexOf(localId(5002));
  A.playList(ids, pick, LIBRARY, false, true);
  const sent = env.take();
  assert.equal(sent[0][0], 'startList');
  assert.deepEqual(sent[0][1].source, LIBRARY);
  assert.deepEqual(eachSong(sent).map(([, p]) => p.track.identity.local), ids.slice(pick));
  assert.ok(!sent.some(([op]) => op === 'startCollection'));
  assert.deepEqual(earlierSongs(sent).map(t => t.identity.local), ids.slice(0, pick));
});

test('a long list goes in numbered messages that fit a frame, and a new start gets a new number', () => {
  const ids = useLibrary([{ id: 'al.huge', size: 700 }]);
  const mine = { kind: 'playlist', id: 'p 1', title: 'Mine' };
  S.shuffle = false;
  A.playList(ids, 10, mine, false, true);
  const sent = env.take();
  assert.deepEqual(sent.map(([op]) => op), ['startList', 'extendList', 'extendList', 'extendList', 'extendList']);
  assert.deepEqual(sent.map(([, p]) => p.earlier), [undefined, undefined, undefined, undefined, true], 'the songs before the clicked one go last');
  assert.deepEqual(earlierSongs(sent).map(t => t.identity.local), ids.slice(0, 10), 'in order, for the next rounds of Repeat all');
  assert.ok(sent.every(([, p]) => p.tracks.length <= 200 && Buffer.byteLength(JSON.stringify(p)) < 65000));
  assert.deepEqual(eachSong(sent).map(([, p]) => p.track.identity.local), ids.slice(10));
  assert.equal(new Set(sent.map(([, p]) => p.list)).size, 1);
  assert.deepEqual(sent[0][1].source, { kind: 'playlist', id: 'list', title: 'Mine' }, 'an id the host would refuse is not sent');
  // Long names fill a message before 200 songs do.
  for (const id of ids) Lib.songs.get(id).title = 'é'.repeat(500);
  A.playList(ids, 0, mine);
  const wide = env.take();
  assert.ok(wide.every(([, p]) => Buffer.byteLength(JSON.stringify(p)) < 65000));
  assert.equal(eachSong(wide).length, ids.length);
  assert.notEqual(wide[0][1].list, sent[0][1].list);
});

test('with Shuffle on, a picked song brings the songs before it too', () => {
  const ids = useLibrary([{ id: 'al.a', size: 4 }]);
  const mine = { kind: 'liked', id: 'liked', title: 'Liked songs' };
  S.shuffle = true;
  try { A.playList(ids, 2, mine, false, true); } finally { S.shuffle = false; }
  assert.deepEqual(eachSong(env.take()).map(([, p]) => p.track.identity.local), [ids[2], ids[3], ids[0], ids[1]], 'the host mixes what follows the first song');
});

test('Library Shuffle only starts inside the cap', () => {
  const ids = useLibrary([{ id: 'al.huge', size: 5001, visible: 3 }, { id: 'al.after', size: 2 }]);
  S.shuffle = false;
  withRandom(0.9999, () => A.playList(ids, 0, LIBRARY, true));
  assert.deepEqual(env.take(), [['setShuffle', { on: true }], ['startCollection', { source: LIBRARY, startAt: 2 }]]);
});

test('an artist pick starts the artist collection at its place in host order', () => {
  const ids = useLibrary([{ id: 'al.a', size: 3 }, { id: 'al.b', size: 2 }]);
  A.playList(ids, 3, { kind: 'artist', id: 'ar.one', title: 'Artist One' }, false, true);
  assert.deepEqual(env.take(), [['startCollection', { source: { kind: 'artist', id: 'ar.one', title: 'Artist One' }, startAt: 3, picked: true }]]);
});

test('skip, retry and volume send the host operations', () => {
  A.skipUnavailable(12); A.retry(13);
  A.volume(140.6, false);
  assert.deepEqual(env.take(), [['skipUnavailable', { entry: 12 }], ['retryEntry', { entry: 13 }], ['setVolume', { percent: 100, muted: false }]]);
  A.volume(0, false);
  assert.deepEqual(env.take(), [['setVolume', { percent: 0, muted: true }]], 'zero is muted');
});

test('a settings reply after a local volume change does not move the slider back', () => {
  A.volume(30, false); env.take();
  onBridge(settingsMsg({ volume: 80, muted: true }));
  assert.equal(S.volume, 30);
  assert.equal(S.muted, false);
  assert.equal(H.settings.volume, 80, 'the host value is still recorded');
});

test('queue availability reads the wire shapes and treats anything else as available', () => {
  const track = { identity: { local: localId(1) }, title: 'Song 1', durationMs: 1000 };
  const e = av => entryOf({ entry: { id: 5, track }, availability: av });
  assert.equal(e({ state: 'unavailable', reason: 'fileMissing' }).unavailable, 'fileMissing');
  assert.equal(e({ state: 'unavailable' }).unavailable, 'unavailable');
  assert.equal(e({ state: 'checking' }).checking, true);
  assert.equal(e({ state: 'confirmed' }).unavailable, null);
  assert.equal(e('confirmed').unavailable, null);
  assert.equal(e({ reason: 'fileMissing' }).unavailable, null);
  assert.equal(entryOf({ availability: 'confirmed' }), null, 'no entry, no row');
});

// The silent demo engine (no desktop host) shuffles the way the core does: the start plays first and
// every other song follows, so a shuffle that lands on the last song still has a queue.
test('demo Shuffle queues every other song, even when it starts on the last one', () => {
  const { Sim } = host;
  const ids = useLibrary([{ id: 'al.a', size: 3 }, { id: 'al.b', size: 2 }]);
  for (const at of [ids.length - 1, 0, 2]) {
    S.shuffle = true; S.cur = null; S.up = [];
    Sim.start(ids, at, LIBRARY);
    assert.equal(S.cur.song, ids[at]);
    assert.deepEqual(S.up.map(e => e.song).sort(), ids.filter((_, i) => i !== at).sort(), 'start ' + at);
  }
  S.shuffle = false; S.cur = null;
  Sim.start(ids, 2, LIBRARY);
  assert.deepEqual(S.up.map(e => e.song), ids.slice(3), 'unshuffled still runs forward from the start');
  S.cur = null; S.up = []; S.playing = false; env.take();
});

test('queue actions and bridge notices share the current batch until its final reply', () => {
  const ids = useLibrary([{ id: 'al.batch', size: 2 }]);
  host.quiet(0);
  A.queueNext(ids);
  const batch = host.Q;
  assert.equal(batch.left, 2);
  const reply = { op: 'notice', payload: { kind: { kind: 'added' } } };
  onBridge(reply);
  assert.equal(host.Q, batch);
  assert.equal(batch.left, 1);
  onBridge(reply);
  assert.equal(host.Q, null);
  env.take();
});

test('a paged library replaces the current library only after its last page', t => {
  t.after(host.dropStaging);
  useLibrary([{ id: 'al.old', size: 1 }]);
  const next = localLibrary([{ id: 'al.new', size: 2 }]);
  Object.assign(host.LIB, host.pullState('requestLibrary'));
  onBridge({ op: 'libraryBegin', payload: { gen: 7 } });
  onBridge({ op: 'libraryPage', payload: { gen: 7, seq: 0, artists: next.artists, albums: next.albums } });
  assert.equal(host.PG.next, 1);
  assert.equal(host.libraryPending(), true);
  assert.equal(host.requestLibrary(), false);
  assert.deepEqual([...Lib.albums.keys()], ['al.old']);
  onBridge({ op: 'libraryPage', payload: { gen: 7, seq: 1, songs: next.songs, last: true } });
  assert.equal(host.PG.gen, null);
  assert.equal(host.PG.applied, 7);
  assert.equal(host.LIB.got, true);
  assert.equal(host.libraryPending(), false);
  assert.deepEqual([...Lib.albums.keys()], ['al.new']);
  assert.deepEqual(localLibraryIds(Lib), [localId(1), localId(2)]);
});

test('a finished scan asks for the library again only when the library changed', () => {
  const scan = state => state === 'idle' ? { state, songs: 2 } : { state, found: 2 };
  const asks = (before, after) => {
    onBridge(settingsMsg({ scan: scan('scanning'), ...before }));
    Object.assign(host.LIB, host.pullState('requestLibrary'), { got: true });
    env.take();
    assert.equal(host.libraryPending(), true, 'the current scan has yet to finish');
    onBridge(settingsMsg({ scan: scan('idle'), ...after }));
    const requests = env.take().filter(([op]) => op === 'requestLibrary').length;
    assert.equal(host.libraryPending(), requests > 0, 'a changed library has yet to arrive');
    return requests;
  };
  assert.equal(asks({ libraryRev: 3 }, { libraryRev: 3 }), 0);
  assert.equal(asks({ libraryRev: 3 }, { libraryRev: 4 }), 1);
  assert.equal(asks({}, {}), 1, 'a host without a library number is asked after every scan');
});

test('Songs that cannot play never start or join the queue, and a library or artist with one still skips it in host collections', () => {
 const raw = localLibrary([{ id: 'al.a', size: 3 }]);
 raw.songs[0].unplayable = 'opusSurround';
 loadLibrary(cleanLibrary(raw)); env.take();
 const ids = localLibraryIds(Lib), opus = raw.songs[0].id;
 assert.equal(Lib.songs.get(opus).unplayable, 'opusSurround');
 const plays = calls => calls.filter(([op]) => ['playNow', 'playNext', 'addToEnd'].includes(op)).map(([op, p]) => [op, p.track.identity.local]);
 // The whole library still starts on the host, at the first playable song; the host leaves out its surround Opus song.
 A.playList(ids, 0, LIBRARY);
 const sent = env.take();
 assert.deepEqual(sent, [['startCollection', {source: {kind: 'library', id: 'library', title: 'Library'}, startAt: 1}]], 'Play all uses the host library collection');
 assert.deepEqual(plays(sent), []);
 // Shuffle also picks a playable start inside the host collection, not the surround one.
 S.shuffle = false;
 const shuffled = withRandom(0.5, () => { A.playList(ids, 0, LIBRARY, true); return env.take(); });
 assert.deepEqual(shuffled.filter(([op]) => op === 'startCollection'), [['startCollection', {source: {kind: 'library', id: 'library', title: 'Library'}, startAt: 2}]], 'Shuffle starts at the picked playable song');
 assert.deepEqual(plays(shuffled), []);
 A.queueNext([opus, localId(2)]);
 assert.deepEqual(plays(env.take()), [['playNext', localId(2)]]);
 A.addToQueue([opus]);
 assert.deepEqual(env.take(), []);
 A.playSong(opus);
 assert.deepEqual(env.take(), []);
 // An artist with a surround Opus song plays its other songs explicitly instead of starting the host collection.
 const raw2 = localLibrary([{ id: 'al.a', size: 2 }, { id: 'al.b', size: 2 }]);
 raw2.songs[0].unplayable = 'opusSurround';
 loadLibrary(cleanLibrary(raw2)); env.take();
 A.playList(localLibraryIds(Lib), 0, { kind: 'artist', id: 'ar.one', title: 'Artist One' });
 const artistSent = env.take();
 assert.ok(!artistSent.some(([op]) => op === 'startCollection'));
 assert.deepEqual(eachSong(artistSent).map(([, p]) => p.track.identity.local).sort(), [localId(2), localId(3), localId(4)].sort());
});

test('a folder that was not added says why', () => {
 const shown = () => env.el('#toast').innerHTML;
 for (const [reason, words] of [['alreadyListed', 'already in your library'], ['containsListed', 'Remove that one first'], ['notAFolder', 'shortcut'], ['listFull', 'list is full'], ['somethingNew', 'add that folder']]) {
  onBridge({ op: 'folderRefused', payload: { reason } });
  assert.match(shown(), new RegExp(words));
 }
});

test('an answer about a newer Banana that was lost while the page loaded is asked for once more', t => {
 t.mock.timers.enable({apis: ['setTimeout']});
 const asked = () => env.take().filter(([op]) => op === 'requestSettings').length;
 const start = () => { host.SET.checked = false; env.take(); onBridge(settingsMsg({autoUpdate: true})); t.mock.timers.tick(host.PULL_GAP_MS); return asked(); };
 onBridge({op: 'appleStatus', payload: {state: 'notInstalled'}});
 assert.equal(appleOn(), true, 'the Apple status alone is not enough');
 assert.equal(start(), 1);
 onBridge({op: 'updateStatus', payload: {state: 'available', version: '9.0.0', dismissed: false}});
 assert.equal(env.el('#updateNotice').hidden, false);
 onBridge(settingsMsg({autoUpdate: true}));
 t.mock.timers.tick(host.PULL_GAP_MS);
 assert.equal(asked(), 0, 'only once');
 assert.equal(start(), 0, 'not when the answer came');
});

test('the update notice is written once while downloading, and goes away after a failed update', () => {
 onBridge(settingsMsg({autoUpdate: true}));
 const box = env.el('#updateNotice');
 onBridge({op: 'updateStatus', payload: {state: 'downloading', version: '9.0.0', dismissed: false, percent: 10}});
 const first = box.innerHTML;
 assert.match(first, /Downloading 10%/);
 assert.match(first, /aria-live="off"/);
 onBridge({op: 'updateStatus', payload: {state: 'downloading', version: '9.0.0', dismissed: false, percent: 40}});
 assert.equal(box.innerHTML, first, 'only the button text changes, not the whole notice');
 onBridge({op: 'updateStatus', payload: {state: 'updateFailed', version: '9.0.0', dismissed: false, reason: 'download'}});
 assert.match(box.innerHTML, /Couldn't update/);
 onBridge({op: 'updateStatus', payload: {state: 'available', version: '9.0.0', dismissed: true}});
 assert.equal(box.hidden, true);
});

test('SoundCloud lists keep every track in order and support picking and shuffling', () => {
  const [local] = useLibrary([{ id: 'al.a', size: 1 }]);
  const cloud = ['one', 'two', 'three'].map(slug => {
    const link = 'https://soundcloud.com/uploader/' + slug;
    const id = 'sc.browse.' + link;
    Lib.songs.set(id, {id, title: slug, artistName: 'Uploader', providerSource: 'soundcloud',
      identity: {soundCloud: link}, sc: {link}});
    return id;
  });
  const [one, two, three] = cloud;
  const src = {kind: 'liked', id: 'liked', title: 'Liked songs'};
  const identity = track => track.identity.soundCloud || track.identity.local;
  const key = id => identity(Lib.songs.get(id));
  const read = () => {
    const sent = env.take();
    const list = sent.filter(([op]) => op === 'startList' || op === 'extendList');
    assert.equal(list[0]?.[0], 'startList', 'the tracks start one list');
    return {sent, next: eachSong(list).map(([, p]) => identity(p.track)), earlier: earlierSongs(list).map(identity)};
  };
  try {
    S.shuffle = false;
    A.playList(cloud, 0, src);
    assert.deepEqual(read().next, cloud.map(key));

    A.playList([one, local, two, three], 2, src, false, true);
    const picked = read();
    assert.deepEqual(picked.next, [two, three].map(key));
    assert.deepEqual(picked.earlier, [one, local].map(key));
    assert.equal(picked.sent[0][1].picked, true);

    withRandom(0.55, () => A.playList([one, local, two, three], 0, src, true));
    const shuffled = read();
    assert.deepEqual(shuffled.sent[0], ['setShuffle', {on: true}]);
    assert.deepEqual(shuffled.next, [two, three, one, local].map(key));
    assert.deepEqual(shuffled.earlier, []);
  } finally {
    cloud.forEach(id => Lib.songs.delete(id));
    resetLink();
  }
});

function savedSoundCloudFixture(slugs) {
  const [local] = useLibrary([{id: 'al.a', size: 1}]);
  const links = slugs.map(slug => 'https://soundcloud.com/uploader/' + slug);
  const ids = links.map(link => 'scLike:' + link);
  ids.forEach((id, i) => Lib.songs.set(id, {id, title: slugs[i], artistName: 'Uploader',
    identity: {soundCloud: links[i]}, sc: {link: links[i]}}));
  const src = {kind: 'liked', id: 'liked', title: 'Liked songs'};
  const oldAddons = ADDONS.list;
  ADDONS.list = [{source: 'soundcloud', state: 'on', capabilities: ['resolve']}];
  let queryId = 0;
  window.banana.providerLookup = payload => { env.calls.push(['providerLookup', payload]); return ++queryId; };
  const take = () => env.take().filter(([op]) => op !== 'requestLibrary' && op !== 'requestSettings');
  const lookup = i => ['providerLookup', {source: 'soundcloud', ref: links[i]}];
  const answer = (id, i, problem) => {
    const track = i == null ? null : {identity: {soundCloud: links[i]}, title: slugs[i], artist: 'Uploader', album: null, durationMs: null};
    onBridge({op: 'providerLookup', payload: {source: 'soundcloud', query_id: id, track, problem}});
  };
  const toast = () => env.el('#toast');
  const clean = () => {
    resetKeptLookups();
    host.quiet(0);
    delete window.banana.providerLookup;
    ADDONS.list = oldAddons;
    ids.forEach(id => Lib.songs.delete(id));
  };
  return {local, links, ids, src, take, lookup, answer, toast, clean};
}

test('a long saved list starts at the picked song and streams later parts in order', t => {
  t.mock.timers.enable({apis: ['setTimeout', 'Date']});
  const f = savedSoundCloudFixture(Array.from({length: 80}, (_, i) => 'Song-' + i));
  t.after(f.clean);
  const pick = 2;
  A.playList(f.ids, pick, f.src, false, true);
  assert.deepEqual(f.take(), [f.lookup(pick)]);
  assert.match(f.toast().innerHTML, /Looking up Song-2 on SoundCloud/);
  assert.equal(f.toast().hidden, false);

  f.answer(1, pick);
  const [start, next] = f.take();
  assert.equal(start[0], 'startList');
  assert.equal(start[1].picked, true);
  assert.deepEqual(start[1].tracks.map(track => track.identity.soundCloud), [f.links[pick]]);
  assert.deepEqual(next, f.lookup(pick + 1));
  assert.equal(f.toast().hidden, true, 'loading ends as soon as the picked song is sent to play');

  const order = [...f.links.keys()].slice(pick + 1).concat([0, 1]);
  for (const [index, i] of order.entries()) {
    f.answer(index + 2, i);
    const [part, ...rest] = f.take();
    assert.equal(part[0], 'extendList');
    assert.equal(part[1].list, start[1].list);
    assert.deepEqual(part[1].tracks.map(track => track.identity.soundCloud), [f.links[i]]);
    assert.equal(!!part[1].earlier, i < pick);
    assert.deepEqual(rest, index + 1 === order.length ? [] : [f.lookup(order[index + 1])]);
  }
});

test('a missing lookup times out, the next ready song starts, and skips are counted once at the end', t => {
  t.mock.timers.enable({apis: ['setTimeout', 'Date']});
  const f = savedSoundCloudFixture(['Missing', 'Later', 'Unavailable', 'Last']);
  t.after(f.clean);
  A.playList([f.ids[0], f.local, ...f.ids.slice(1)], 0, f.src);
  assert.deepEqual(f.take(), [f.lookup(0)]);
  t.mock.timers.tick(3999);
  assert.deepEqual(f.take(), []);
  t.mock.timers.tick(1);
  const [start, next] = f.take();
  assert.equal(start[0], 'startList');
  assert.deepEqual(start[1].tracks.map(track => track.identity), [{local: f.local}]);
  assert.deepEqual(next, f.lookup(1));
  assert.equal(f.toast().hidden, true);
  onBridge({op: 'notice', payload: {kind: {kind: 'started', sourceTitle: 'Liked songs'}, undo: 10}});
  f.take();
  assert.match(f.toast().innerHTML, /Started Liked songs/);
  assert.match(f.toast().innerHTML, /Undo/);

  f.answer(2, null, 'timedOut');
  assert.deepEqual(f.take(), [], 'the host can still be busy with the missing lookup');
  f.answer(1, 0);
  assert.deepEqual(f.take(), [], 'a late result for the skipped row cannot enter the list');
  t.mock.timers.tick(500);
  assert.deepEqual(f.take(), [f.lookup(1)]);
  f.answer(3, 1);
  const [later, afterLater] = f.take();
  assert.equal(later[0], 'extendList');
  assert.deepEqual(later[1].tracks.map(track => track.identity.soundCloud), [f.links[1]]);
  assert.deepEqual(afterLater, f.lookup(2));
  f.answer(4, null, 'notFound');
  assert.deepEqual(f.take(), [f.lookup(3)]);
  assert.doesNotMatch(f.toast().innerHTML, /Could not play/, 'skips are grouped until the list finishes');
  f.answer(5, 3);
  const [last] = f.take();
  assert.equal(last[0], 'extendList');
  assert.equal(last[1].list, start[1].list);
  assert.match(f.toast().innerHTML, /Could not play 2 songs on SoundCloud/);
  assert.match(f.toast().innerHTML, /Undo/);
});

test('a missing song above the start is named only when Repeat all would have played it', t => {
  t.mock.timers.enable({apis: ['setTimeout', 'Date']});
  const f = savedSoundCloudFixture(['Gone', 'Picked', 'Later']);
  t.after(f.clean);
  const repeat = S.repeat;
  t.after(() => { S.repeat = repeat; });
  let answers = 0;
  for (const [mode, said] of [['off', false], ['one', false], ['all', true]]) {
    S.repeat = mode;
    f.toast().innerHTML = '';
    A.playList(f.ids, 1, f.src, false, true);
    f.take();
    f.answer(++answers, 1);
    f.take();
    f.answer(++answers, 2);
    f.take();
    f.answer(++answers, null, 'notFound');
    f.take();
    assert.equal(/Could not play Gone on SoundCloud/.test(f.toast().innerHTML), said, 'Repeat ' + mode);
  }
});

test('with the add-on off, many skipped songs fit in one short message', t => {
  t.mock.timers.enable({apis: ['setTimeout', 'Date']});
  const f = savedSoundCloudFixture(Array.from({length: 80}, (_, i) => 'Song-' + i));
  t.after(f.clean);
  ADDONS.list = [];
  A.playList(f.ids, 0, f.src);
  assert.deepEqual(f.take(), []);
  assert.equal(f.toast().innerHTML, '<span>Could not play 80 songs on SoundCloud.</span>');
});

test('replacing, clearing, or undoing a list drops results still on the way', t => {
  t.mock.timers.enable({apis: ['setTimeout', 'Date']});
  const f = savedSoundCloudFixture(['First', 'Second', 'Third']);
  t.after(f.clean);
  const oldUp = S.up;
  t.after(() => { S.up = oldUp; });
  const stop = [
    [() => A.playSong(f.local), 'playNow'],
    [() => { S.up = [{key: 10}]; A.clear(); }, 'clearQueue'],
    [() => {
      onBridge({op: 'notice', payload: {kind: {kind: 'started', sourceTitle: 'Liked songs'}, undo: 11}});
      f.toast()._undo();
    }, 'undo'],
  ];
  let id = 0;
  for (const [act, op] of stop) {
    host.quiet(0);
    A.playList(f.ids, 0, f.src);
    assert.deepEqual(f.take(), [f.lookup(0)]);
    f.answer(++id, 0);
    const [start, next] = f.take();
    assert.equal(start[0], 'startList');
    assert.deepEqual(next, f.lookup(1));
    act();
    assert.deepEqual(f.take().map(([sent]) => sent), [op]);
    f.answer(++id, 1);
    assert.deepEqual(f.take(), [], 'no part or further lookup follows cancellation');
  }
});

test('a refused or unanswered pick plays only the picked SoundCloud link', t => {
  t.mock.timers.enable({apis: ['setTimeout', 'Date']});
  const f = savedSoundCloudFixture(['Picked']);
  t.after(f.clean);
  const play = () => A.playList([f.local, f.ids[0], f.local], 1, f.src, false, true);
  const publicLink = [['addSoundCloudLink', {permalink: f.links[0], placement: 'now'}]];
  play();
  assert.deepEqual(f.take(), [f.lookup(0)]);
  f.answer(1, null, 'rateLimited');
  assert.deepEqual(f.take(), publicLink);
  onLinkError('soundCloudLookupFailed');
  resetLink();

  play();
  assert.deepEqual(f.take(), [f.lookup(0)]);
  t.mock.timers.tick(4000);
  assert.deepEqual(f.take(), publicLink);
  f.answer(2, 0);
  assert.deepEqual(f.take(), [], 'the late result cannot start another list');
  onLinkError('soundCloudLookupFailed');
  resetLink();
});

test('pausing and resuming leaves the rest of the list loading', t => {
  t.mock.timers.enable({apis: ['setTimeout', 'Date']});
  const f = savedSoundCloudFixture(['Middle']);
  t.after(f.clean);
  A.playList([f.local, f.ids[0], f.local], 0, f.src);
  const [start, lookup] = f.take();
  assert.equal(start[0], 'startList');
  assert.deepEqual(lookup, f.lookup(0));

  A.toggle();
  A.toggle();
  assert.deepEqual(f.take().map(([op]) => op), ['togglePlay', 'togglePlay']);
  f.answer(1, 0);
  const parts = f.take();
  assert.ok(parts.every(([op, payload]) => op === 'extendList' && payload.list === start[1].list));
  assert.deepEqual(eachSong(parts).map(([, p]) => p.track.identity), [{soundCloud: f.links[0]}, {local: f.local}]);
});

test('clearing before the first lookup finishes hides the loading message', t => {
  t.mock.timers.enable({apis: ['setTimeout', 'Date']});
  const f = savedSoundCloudFixture(['First', 'Second']);
  t.after(f.clean);
  A.playList(f.ids, 0, f.src);
  assert.deepEqual(f.take(), [f.lookup(0)]);
  assert.equal(f.toast().hidden, false);
  A.clear();
  f.take();
  assert.equal(f.toast().hidden, true);
  f.answer(1, 0);
  assert.deepEqual(f.take(), []);
});
