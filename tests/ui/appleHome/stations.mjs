import { test, mock } from 'node:test';
import assert from 'node:assert/strict';
import {
  env, onBridge, A, S, browse, browseAct, homeShelves, page, connect, view, act, card, ref, track, shelf, status, BAD, ESCAPED
} from './fixture.mjs';

const { PLAY, songStarts, send } = await import('../../../ui/js/host.js');
const { dropBlockedPicks, resetRadioState } = await import('../../../ui/js/radio.js');
const { store } = await import('../../../ui/js/state.js');
const { STATION, STATION_TIMEOUT_MS, TOP_UP, cancelStation } = await import('../../../ui/js/appleStation.js');

const station = (id, title = 'Station ' + id) => ({ kind: 'card', reference: ref('station', id), title });
const songs = (from, to) => Array.from({ length: to - from + 1 }, (_, n) => track(from + n));
const catalog = list => list.map(t => t.identity.catalog);

// ---------- a stand-in for the host: the questions to stations, and the queue ----------
let asked = 8000, questions, current, lane, list, source, nextEntry = 0, repeat;
window.banana.appleStation = payload => { env.calls.push(['appleStation', payload]); questions.push([++asked, payload.station.id]); return asked; };
const entry = t => ({ entry: { id: ++nextEntry, track: t, origin: { source: { source, position: 0, laneSeq: nextEntry } } }, availability: { state: 'confirmed' } });
const publish = (extra = {}) => onBridge({ op: 'snapshot', payload: { state: 'open', rev: 1, current, picks: [], lane, tail: [], laneSource: source, playing: true, positionMs: 0, shuffle: false, repeat, canNext: lane.length > 0, hasHistory: false, ...extra } });
/* The host takes what the page sent, then shows its queue. */
function settle() {
  for (const [op, p] of env.take()) {
    if (op === 'startList') { list = p.list; source = p.source; [current, ...lane] = p.tracks.map(entry); publish(); }
    if (op === 'extendList' && p.list === list) { lane = lane.concat(p.tracks.map(entry)); publish(); }
    if (op === 'clearQueue') { lane = []; publish(); }
  }
}
const answer = (tracks, id = asked) => { onBridge({ op: 'appleStation', payload: { request: id, tracks } }); settle(); };
const fail = (code = 'appleBusy', id = asked) => { onBridge({ op: 'appleStationFailed', payload: { request: id, code } }); settle(); };
const next = () => { current = lane.shift() || null; if (!current) source = null; publish(); settle(); };
const laneIds = () => catalog(lane.map(e => e.entry.track));

function home(...cards) {
  cancelStation();
  if (STATION.asked) { clearTimeout(STATION.asked.timer); STATION.asked = null; }
  const { rec } = connect();
  questions = []; current = null; lane = []; list = null; source = null; repeat = 'off';
  page(rec, 'recommendations', [shelf('g1', 'Mix', [card('a1')]), shelf('s1', 'Stations for you', cards.length ? cards : [station('d1')])]);
  env.take();
}
const play = (title = 'Station d1') => { act('applePlay', 'Play ' + title); settle(); };

test('a station card has one action, Play, and stations never become the tall cards at the top', () => {
  home(station('d1', BAD));
  const html = view();
  assert.match(html, /<div class="card acard"><button class="open" data-act="applePlay"[^>]*aria-label="Play &quot;/);
  assert.ok(html.includes(ESCAPED));
  const shelfHtml = html.slice(html.indexOf('Stations for you'));
  assert.doesNotMatch(shelfHtml.slice(0, shelfHtml.indexOf('</section>')), /appleOpen|appleMore|class="s"/);
  const { rec } = connect();
  page(rec, 'recommendations', [shelf('s1', 'Stations for you', [station('d1')]), shelf('g1', 'Mix', [card('a1')])]);
  assert.deepEqual(homeShelves().map(s => [s.key === 'tp', s.items[0].title]), [[true, 'Album a1'], [false, 'Station d1']]);
});

test('Play asks the station once and its songs start as one list that Autoplay leaves alone', () => {
  home();
  play(); play();
  assert.deepEqual(questions.map(q => q[1]), ['d1'], 'a second click while it waits asks nothing');
  answer(songs(1, 10));
  assert.equal(source.id, 'station:d1');
  assert.equal(source.title, 'Station d1');
  assert.equal(current.entry.track.identity.catalog, 'c1');
  assert.deepEqual(laneIds(), catalog(songs(2, 10)));
  assert.equal(PLAY.bounded, true);
  assert.equal(questions.length, 1, 'nine songs wait: enough');
});

test('more songs are asked for while three wait, join the same list, and one already waiting is not added twice', () => {
  home();
  play(); answer(songs(1, 10));
  for (let left = 9; left > TOP_UP + 1; left--) next();
  assert.equal(questions.length, 1);
  next();
  assert.equal(lane.length, TOP_UP);
  assert.equal(questions.length, 2);
  next(); publish();
  assert.equal(questions.length, 2, 'one question at a time');
  answer([track(10), ...songs(11, 19)]);
  assert.deepEqual(laneIds(), catalog(songs(9, 19)));
  assert.equal(questions.length, 2);
  // And so on, for as long as it plays.
  for (let i = 0; i < 9; i++) next();
  assert.equal(questions.length, 3);
});

test('a question that brings nothing is asked again only with the next song, and the listener hears about it once at the end', () => {
  home();
  play(); answer(songs(1, 4));
  assert.equal(questions.length, 2, 'only three wait after a short first answer');
  fail(); publish(); publish();
  assert.equal(questions.length, 2);
  next(); fail('empty');
  assert.equal(questions.length, 3);
  next(); answer([track(4)]);
  assert.equal(questions.length, 4, 'an answer of songs that wait already brings nothing either');
  assert.equal(env.el('#toast').innerHTML.includes('more songs from this station'), false);
  next();
  assert.equal(questions.length, 5);
  assert.equal(lane.length, 0);
  fail();
  assert.match(env.el('#toast').innerHTML, /Couldn(?:'|&#39;)t get more songs from this station\./);
  assert.equal(STATION.run, null);
  assert.equal(PLAY.bounded, false, 'Autoplay may follow the last song');
});

test('Autoplay follows the last song of a station that gives no more, but not while that song is paused', () => {
  const mixes = [];
  window.banana.appleMix = payload => { mixes.push(payload); return 4242; };
  store.settings.autoplay = true;
  try {
    const last = () => { home(); play(); answer(songs(1, 2)); onBridge({ op: 'appleTrackArtists', payload: { tracks: [{ id: 'c2', artist: '5001' }] } }); fail(); next(); };
    last();
    assert.deepEqual(mixes, [], 'the station is asked first');
    fail();
    assert.deepEqual(mixes, [{ seed: 'c2', artist: '5001' }], 'at once: no new queue comes before the song is over');
    publish(); publish();
    assert.equal(mixes.length, 1);
    mixes.length = 0; resetRadioState();
    last();
    publish({ playing: false }); fail(); publish({ playing: false });
    assert.deepEqual(mixes, []);
    publish();
    assert.equal(mixes.length, 1, 'it plays again');
  } finally { store.settings.autoplay = false; delete window.banana.appleMix; resetRadioState(); }
});

test('nothing is asked for with Repeat on, after Clear, after another start or after the account ended', () => {
  const nearEnd = () => { home(); play(); answer(songs(1, 5)); assert.equal(questions.length, 1); };
  nearEnd(); repeat = 'all'; next();
  assert.equal(questions.length, 1, 'the list plays round');
  repeat = 'off'; publish();
  assert.equal(questions.length, 2, 'and goes on when Repeat is off again');
  nearEnd(); A.clear(); settle(); publish();
  assert.equal(questions.length, 1);
  nearEnd(); send('playNow', { track: track(99), origin: 'pick' }); next();
  assert.equal(questions.length, 1);
  assert.equal(STATION.run, null);
  nearEnd(); status('unavailable'); next();
  assert.equal(questions.length, 1);
  assert.equal(STATION.run, null);
});

test('Next while a station loads does not lose the station', () => {
  home(station('d1'));
  play();
  send('next', {}); env.take();
  answer(songs(1, 10));
  assert.equal(source.id, 'station:d1');
});

test('late songs never take over: another start wins, and of two stations the last click does', () => {
  home(station('d1'), station('d2'));
  play();
  send('playNow', { track: track(99), origin: 'pick' }); env.take();
  answer(songs(1, 10));
  assert.equal(list, null, 'the songs of the station are dropped');
  play('Station d1'); play('Station d2');
  assert.deepEqual(questions.map(q => q[1]), ['d1', 'd1'], 'the second station waits for the answer of the first');
  answer(songs(1, 10));
  assert.equal(list, null);
  assert.deepEqual(questions.map(q => q[1]), ['d1', 'd1', 'd2']);
  answer(songs(20, 29));
  assert.equal(source.id, 'station:d2');
  // An answer to an old question, or to none, changes nothing.
  answer(songs(40, 49), asked - 1); answer(songs(40, 49));
  assert.equal(current.entry.track.identity.catalog, 'c20');
});

test('a station that cannot start says why, also when no answer comes', () => {
  mock.timers.enable({ apis: ['setTimeout'] });
  try {
    for (const [end, line] of [
      [() => fail('notFound'), /Couldn(?:'|&#39;)t start this station\. Try again in a moment\./],
      [() => fail('empty'), /This station has no songs right now\./],
      [() => mock.timers.tick(STATION_TIMEOUT_MS), /Couldn(?:'|&#39;)t start this station\. Try again in a moment\./]
    ]) {
      home(); env.el('#toast').innerHTML = '';
      play(); end();
      assert.match(env.el('#toast').innerHTML, line);
      assert.equal(STATION.asked, null);
      assert.equal(list, null);
    }
  } finally { mock.timers.reset(); }
});

test('blocked songs and artists are left out of a station, and an answer of only blocked songs is asked again once', () => {
  const block = (name, keys) => ({ id: 'artist:' + name, kind: 'artist', keys, title: '', artist: name, genre: '', until: 0 });
  const by = (n, artist) => ({ ...track(n), artist });
  const nope = (from, to) => songs(from, to).map(t => ({ ...t, artist: 'Nope' }));
  try {
    store.blocked = [block('Nope', ['n:nope'])];
    home(); play();
    answer([by(501, 'Nope'), ...songs(502, 506), by(507, 'Nope')]);
    assert.deepEqual([catalog([current.entry.track]), laneIds()], [['c502'], catalog(songs(503, 506))]);

    home(); play();
    answer(nope(511, 515));
    assert.equal(questions.length, 2);
    answer(nope(516, 519));
    assert.equal(questions.length, 2, 'no third question');
    assert.equal(list, null);
    assert.match(env.el('#toast').innerHTML, /This station has no songs right now\./);

    home(); play(); answer(songs(521, 525));
    next();
    assert.equal(questions.length, 2);
    answer(nope(526, 529)); answer(nope(530, 532));
    assert.equal(questions.length, 3);
    next(); next(); next(); publish();
    assert.equal(questions.length, 3, 'the station is not asked any more');
    assert.equal(STATION.run, null);

    store.blocked = [];
    home(); play(); answer([by(541, 'Ana'), by(542, 'Nope'), by(543, 'Ana'), by(544, 'Nope'), by(545, 'Ana')]);
    A.addTracks([by(542, 'Nope')]); env.take();
    store.blocked = [block('Nope', ['n:nope'])];
    env.take();
    dropBlockedPicks();
    const removed = env.take().filter(([op]) => op.startsWith('remove'));
    assert.equal(removed.length, 1);
    assert.deepEqual(removed[0][1].entries, lane.filter(e => e.entry.track.artist === 'Nope').map(e => e.entry.id));
  } finally { store.blocked = []; }
});

test('a title that names an artist carries the picture and opens the artist; any other title stays plain', () => {
  const { rec } = connect();
  const artist = (title, extra = {}) => ({ kind: 'card', reference: ref('artist', 'd9'), title, catalogId: '9001', artKey: 'b9-1', ...extra });
  page(rec, 'recommendations', [
    shelf('g0', 'Mix', [card('a0')]),
    { ...shelf('g1', 'More from Made & Up', [card('a1')]), artist: artist('Made & Up') },
    { ...shelf('g2', 'Because you listened', [card('a2')]), artist: artist('Someone') },
    { ...shelf('g3', 'More from Library', [card('a3')]), artist: artist('Library', { reference: ref('artist', 'd8', 'library') }) },
    { ...shelf('g4', 'More from No id', [card('a4')]), artist: artist('No id', { catalogId: '../x' }) }
  ]);
  const html = view();
  assert.match(html, /<h3 id="ash1"><button class="artisthead" data-act="go" data-route="appleArtist" data-id="9001"[^>]*><span class="face"><span class="art[^]*?<\/span><\/span><span class="words"><span class="by">More from<\/span> <span class="who"><span class="ellipsis">Made &amp; Up<\/span>/);
  assert.equal((html.match(/class="artisthead"/g) || []).length, 1);
  assert.match(html, /<h3 id="ash2">Because you listened<\/h3>/);
  assert.match(html, /<h3 id="ash3">More from Library<\/h3>/);
  assert.match(html, /<h3 id="ash4">More from No id<\/h3>/);
  // The host names the picture by the key of the heading, like the picture of a card.
  const recs = browse.colOf('recommendations');
  assert.equal(browse.artItem(recs, { artKey: 'b9-1', resourceId: 'd9' }), recs.items[1].artist);
});
