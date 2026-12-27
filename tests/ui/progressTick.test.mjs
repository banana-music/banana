// The seek bar and the elapsed time while a song plays: several ticks a second, and each writes only what changed.
import test from 'node:test';
import assert from 'node:assert/strict';
import {installEnv} from './env.mjs';

const env = installEnv();
globalThis.innerWidth = 1366; globalThis.innerHeight = 900;
const {Sim} = await import('../../ui/js/host.js');
const {DEMO} = await import('../../ui/js/demo.js');
const {S, curSong, loadLibrary} = await import('../../ui/js/state.js');
const bar = await import('../../ui/js/player/bar.js');

/* A slider and a time that write down everything the page does to them. */
function watched() {
 const writes = [];
 const seek = {style: {setProperty: (name, value) => writes.push(name + ' ' + value)}, setAttribute: (name, value) => writes.push(name + ' ' + value)};
 const text = {get data() { return this.value; }, set data(value) { this.value = value; writes.push('text ' + value); }, value: '0:00'};
 const time = {firstChild: text, set textContent(value) { writes.push('new text ' + value); }};
 return {seek, time, text, take: () => writes.splice(0)};
}
const page = watched(), other = watched();
const find = document.querySelector, findAll = document.querySelectorAll;
document.querySelector = s => s === '#seek' ? page.seek : s === '#tPos' ? page.time : find(s);
let copies = [];
document.querySelectorAll = s => s === '[data-slider="seek"]' ? copies.map(c => c.seek) : s === '[data-tpos]' ? copies.map(c => c.time) : findAll(s);
test.after(() => { document.querySelector = find; document.querySelectorAll = findAll; });

const at = ms => { S.playing = false; S.posMs = ms; bar.tickProgress(); };

test('a tick writes the place, the seconds and the time, and the next one only what is new', () => {
 loadLibrary(DEMO);
 Sim.start(DEMO.songs.map(s => s.id), 0, null);
 const dur = curSong().durationMs;
 page.take();
 at(dur / 2);
 const first = page.take();
 assert.deepEqual(first.map(w => w.split(' ')[0]), ['--p', 'aria-valuenow', 'aria-valuetext', 'text']);
 assert.equal(first[0], '--p 50%');
 at(dur / 2);
 assert.deepEqual(page.take(), [], 'the same place again writes nothing');
 // A few hundredths of a percent on, in the same second: nobody could see it.
 const second = Math.floor(dur / 2000) * 1000;
 at(second + 100); page.take();
 at(second + 100 + dur / 5000);
 assert.deepEqual(page.take(), []);
});

test('the time goes into the text that is there, never as a new piece of text', () => {
 at(61000); page.take();
 at(62000);
 const writes = page.take();
 assert.ok(writes.includes('text 1:02'));
 assert.ok(!writes.some(w => w.startsWith('new text')));
});

test('a view opened later gets everything on its first tick, and the bar is not written again', () => {
 at(62000); page.take();
 copies = [other];
 bar.tickProgress();
 assert.deepEqual(other.take().map(w => w.split(' ')[0]), ['--p', 'aria-valuenow', 'aria-valuetext', 'text']);
 assert.deepEqual(page.take(), []);
 copies = [];
});

test('while the bar is dragged it follows the pointer exactly', () => {
 const dur = curSong().durationMs;
 bar.setSeekPreview(dur * 0.12345);
 bar.tickProgress();
 assert.equal(page.take()[0], '--p ' + (dur * 0.12345) / dur * 100 + '%');
 bar.setSeekPreview(null);
});
