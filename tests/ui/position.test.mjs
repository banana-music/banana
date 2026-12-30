// The host's small `position` message moves the clock without the queue, and Up next tells how many songs it does not hold.
// All data here is synthetic.
import test from 'node:test';
import assert from 'node:assert/strict';
import {installEnv} from './env.mjs';

const env = installEnv();
globalThis.innerWidth = 1366; globalThis.innerHeight = 900;
const {onBridge} = await import('../../ui/js/host.js');
const {barCache, nowHtml} = await import('../../ui/js/player/bar.js');
const {S, curSong, position, setSeekDrag, upTotal} = await import('../../ui/js/state.js');
const {UP_NEXT_CAP, upMoreHtml} = await import('../../ui/js/player/nowplaying.js');

let now = 1000;
const realNow = performance.now;
performance.now = () => now;
test.after(() => { performance.now = realNow; });

const entry = (id, identity = {local: 'l.' + String(id).padStart(32, '0')}) => ({entry: {id, track: {identity, title: 'Song ' + id, artist: 'Band', album: null, durationMs: 200000}, origin: 'pick'}, availability: {state: 'confirmed'}});
const snapshot = extra => onBridge({op: 'snapshot', payload: {state: 'open', rev: 1, current: entry(1), picks: [], lane: [], tail: [], playing: true, playPending: false, positionMs: 0, upcomingCount: 0, shuffle: false, repeat: 'off', canNext: false, hasHistory: false, ...extra}});
const at = (id, ms) => onBridge({op: 'position', payload: {entry: id, position_ms: ms}});

test('a position moves the clock of the current song and leaves the queue alone', () => {
 snapshot({lane: [entry(2), entry(3)], upcomingCount: 2});
 const {cur, up} = S;
 now += 250;
 at(1, 400);
 assert.equal(position(), 400);
 now += 100;
 assert.equal(position(), 500, 'it runs on from there');
 assert.equal(S.cur, cur); assert.equal(S.up, up);
 at(1, 90000);
 assert.equal(position(), 90000);
});

test('a position that says how old it is counts from when the sound was there', () => {
 snapshot({positionMs: 0});
 now += 250;
 onBridge({op: 'position', payload: {entry: 1, position_ms: 400, age_ms: 150}});
 assert.equal(position(), 550, 'the sound went on while the report waited');
 now += 100;
 assert.equal(position(), 650);
 for (const age of [-40, 'x', null]) {
  onBridge({op: 'position', payload: {entry: 1, position_ms: 1000, age_ms: age}});
  assert.equal(position(), 1000, 'a bad age counts as none: ' + age);
 }
 onBridge({op: 'position', payload: {entry: 1, position_ms: 1000, age_ms: 60000}});
 assert.equal(position(), 3000, 'never more than two seconds');
});

test('a position of another song, of nothing or during a drag is ignored', () => {
 snapshot({positionMs: 5000});
 for (const bad of [() => at(2, 70), () => at(1, 'x'), () => at(1, -5), () => onBridge({op: 'position'}), () => onBridge({op: 'position', payload: {entry: 1}})]) {
  bad();
  assert.equal(position(), 5000);
 }
 setSeekDrag(true);
 at(1, 60000);
 setSeekDrag(false);
 assert.equal(position(), 5000);
 at(1, 5100);
 assert.equal(position(), 5100, 'after the drag it counts again');
 onBridge({op: 'snapshot', payload: {state: 'locked', rev: 2}});
 at(1, 7000);
 assert.equal(position(), 0);
});

test('an Apple song keeps its rules: a repeated place never rewinds the clock, a new one moves it either way', () => {
 onBridge({op: 'settings', payload: {mode: 'local', keepInTray: true, mediaKeys: true, volume: 55, muted: false}});
 onBridge({op: 'appleStatus', payload: {state: 'connected'}});
 const apple = entry(4, {catalog: '101'});
 snapshot({current: apple, playing: false, playPending: true, positionMs: 3000});
 now += 500;
 assert.equal(curSong().apple, true);
 assert.equal(position(), 3000, 'the clock waits for the start');
 snapshot({current: apple, positionMs: 3000});
 now += 1000;
 at(4, 3000);
 assert.equal(position(), 4000, 'the same place again is no news');
 at(4, 3700);
 assert.equal(position(), 3700, 'a correction goes back');
 now += 200;
 at(4, 4200);
 assert.equal(position(), 4200);
});

test('a snapshot that only repeats the last place leaves the clock alone, and one with a new place moves it at once', () => {
 const songs = {'a song from the PC': [20, {local: 'l.' + '7'.padStart(32, '0')}], 'a SoundCloud song': [30, {soundCloud: 'https://soundcloud.com/artist/other'}], 'an Apple song': [40, {catalog: '103'}]};
 for (const [what, [id, identity]] of Object.entries(songs)) {
  const current = entry(id, identity);
  snapshot({current, playing: false});
  snapshot({current, positionMs: 0});
  now += 250;
  onBridge({op: 'position', payload: {entry: id, position_ms: 30000, age_ms: 40}});
  // A like, a song added to Up next, Shuffle, or the window that comes back from the tray.
  for (const other of [{}, {lane: [entry(id + 1)], upcomingCount: 1}, {shuffle: true}]) {
   now += 70;
   const before = position();
   snapshot({current, positionMs: 30000, ...other});
   assert.equal(position(), before, what);
  }
  assert.equal(position(), 30250, what + ' ran on');
  // A Mash that corrects by a little, a seek back, and a second message for the same seek.
  snapshot({current, positionMs: 29900});
  assert.equal(position(), 29900, what + ', a small step back');
  now += 300;
  snapshot({current, positionMs: 12000});
  assert.equal(position(), 12000, what + ', a seek');
  now += 100;
  snapshot({current, positionMs: 12000});
  assert.equal(position(), 12100, what);
  // Repeat one keeps the entry, the same song once more has an entry of its own.
  at(id, 199800);
  snapshot({current, positionMs: 0});
  assert.equal(position(), 0, what + ', Repeat one');
  now += 400;
  snapshot({current: entry(id + 2, identity), positionMs: 0});
  assert.equal(position(), 0, what + ', twice in a row');
  now += 400;
  // Paused, the place is exact, and Play goes on from it.
  snapshot({current: entry(id + 2, identity), playing: false, positionMs: 380});
  now += 5000;
  snapshot({current: entry(id + 2, identity), playing: false, positionMs: 380, shuffle: true});
  assert.equal(position(), 380, what + ', paused');
  snapshot({current: entry(id + 2, identity), positionMs: 380});
  assert.equal(position(), 380, what + ', Play');
  now += 200;
  snapshot({current: entry(id + 2, identity), positionMs: 380, shuffle: true});
  assert.equal(position(), 580, what + ', a queue message right after Play');
 }
});

test('a repeated place counts when it is old: the song began anew while the page was minimized, or its sound stalled', () => {
 for (const identity of [{local: 'l.' + '9'.padStart(32, '0')}, {soundCloud: 'https://soundcloud.com/artist/fourth'}]) {
  const current = entry(60, identity);
  // Minimized, the page hears no places: the start of the song is the last one it knows.
  snapshot({current: null, playing: false});
  snapshot({current, positionMs: 0});
  now += 199800;
  snapshot({current, positionMs: 0});
  assert.equal(position(), 0, 'Repeat one');
  at(60, 30000);
  now += 1900;
  snapshot({current, positionMs: 30000});
  assert.equal(position(), 31900, 'heard lately');
  now += 200;
  snapshot({current, positionMs: 30000});
  assert.equal(position(), 30000, 'the queue message before did not make the place newer');
  // The sound waits as long as it likes: its clock stands where it stood.
  now += 200;
  snapshot({current, positionMs: 30150, held: true});
  now += 5000;
  snapshot({current, positionMs: 30150, held: true, shuffle: true});
  assert.equal(position(), 30150);
 }
});

test('the same place again in a position puts the clock back: the sound stands still', () => {
 for (const identity of [{local: 'l.' + '8'.padStart(32, '0')}, {soundCloud: 'https://soundcloud.com/artist/third'}]) {
  const current = entry(50, identity);
  snapshot({current: null, playing: false});
  snapshot({current, positionMs: 0});
  at(50, 7000);
  now += 600;
  at(50, 7000);
  assert.equal(position(), 7000);
 }
});

test('while the sound waits the clock stands where it was and goes on from there, with the Play button left alone', () => {
 const apple = entry(5, {catalog: '102'});
 snapshot({current: apple, positionMs: 10000});
 now += 200;
 assert.equal(position(), 10200);
 snapshot({current: apple, positionMs: 10000, held: true});
 assert.equal(position(), 10200, 'no jump back to the last sample');
 assert.equal(S.playing, true);
 now += 3000;
 assert.equal(position(), 10200, 'it waits as long as the sound');
 snapshot({current: apple, positionMs: 10000});
 assert.equal(position(), 10200);
 now += 300;
 assert.equal(position(), 10500, 'it goes on without the wait');
 at(5, 10600);
 assert.equal(position(), 10600);
 // A SoundCloud song: the widget said play before its sound moved.
 const sc = entry(6, {soundCloud: 'https://soundcloud.com/artist/song'});
 snapshot({current: sc, playing: false, playPending: true, positionMs: 0});
 snapshot({current: sc, positionMs: 0, held: true});
 now += 1400;
 assert.equal(position(), 0, 'the lyrics do not run ahead of the sound');
 snapshot({current: sc, positionMs: 20});
 now += 100;
 assert.equal(position(), 120);
});

test('a SoundCloud song says Starting... until its sound moves, and an Apple song that waits does not', () => {
 const sc = entry(8, {soundCloud: 'https://soundcloud.com/artist/song'});
 const shows = (starting, extra) => {
  const drawn = barCache.now;
  snapshot({current: sc, ...extra});
  assert.equal(/Starting\.\.\./.test(nowHtml(curSong())), starting);
  return barCache.now !== drawn;
 };
 shows(true, {playing: false, playPending: true});
 // The widget said play. Nothing is heard yet, and Pause still works.
 shows(true, {held: true});
 assert.equal(barCache.playing, true);
 assert.ok(shows(false, {positionMs: 250}), 'it moves, and the bar is drawn again');
 // A pause while it starts, which is also what a song that may not start gets.
 assert.ok(shows(true, {held: true}));
 assert.ok(shows(false, {playing: false}));
 // Apple's player waits in the middle of a song, which is no start.
 shows(false, {current: entry(9, {catalog: '9'}), held: true, positionMs: 10000});
});

test('while the player of a song starts again its time stands still, and goes on from there', () => {
 const current = entry(7, {addon: {source: 'spotify', id: 'made-up'}});
 snapshot({current, positionMs: 0});
 at(7, 42000);
 now += 700;
 assert.equal(position(), 42700);
 at(7, 42710);
 snapshot({current, playing: false, playPending: true, positionMs: 42710});
 for (const wait of [1000, 9000]) { now += wait; assert.equal(position(), 42710); }
 assert.match(nowHtml(curSong()), /Starting\.\.\./);
 // A seek while it starts.
 snapshot({current, playing: false, playPending: true, positionMs: 90000});
 now += 3000;
 assert.equal(position(), 90000);
 snapshot({current, positionMs: 90000});
 at(7, 90000);
 now += 200;
 assert.equal(position(), 90200);
});

test('Up next says how many songs it does not hold, after the last row it draws', () => {
 snapshot({lane: [entry(2)], upcomingCount: 4999});
 assert.equal(S.upMore, 4998);
 assert.equal(upTotal(), 4999);
 assert.match(env.el('#np').innerHTML, /<div class="upmore" role="listitem">and 4998 more songs<\/div><\/div>$/);
 const lane = Array.from({length: UP_NEXT_CAP + 5}, (_, i) => entry(10 + i));
 snapshot({lane, upcomingCount: lane.length + 1});
 assert.ok(!env.el('#np').innerHTML.includes('upmore'), 'not while known songs are still to be drawn');
 assert.equal(upMoreHtml(UP_NEXT_CAP), '');
 assert.match(upMoreHtml(lane.length), /and 1 more song</);
 snapshot({lane, upcomingCount: lane.length});
 assert.equal(upMoreHtml(lane.length), '');
 snapshot({lane: [entry(2)]});
 assert.equal(S.upMore, 0, 'an older host without the count');
});
