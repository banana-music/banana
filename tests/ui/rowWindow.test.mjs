import {test} from 'node:test';
import assert from 'node:assert/strict';
import {installEnv, localId, localLibrary} from './env.mjs';

installEnv();
const {ROW_STEP, forgetRows, rowDepths, takeRows, useRowDepths} = await import('../../ui/js/logic/rowWindow.js');
const {loadLibrary} = await import('../../ui/js/state.js');
const {ctxs, trackTable} = await import('../../ui/js/views/shared.js');

const TOTAL = ROW_STEP * 2 + 50;
loadLibrary(localLibrary([{id: 'al.long', size: TOTAL}]));
const ids = Array.from({length: TOTAL}, (_, i) => localId(i + 1));
const rowsIn = html => [...html.matchAll(/<tr tabindex="0" data-song="[^"]+" data-i="(\d+)"/g)].map(m => +m[1]);
const table = () => trackTable(ids, {key: 'library', ids, src: null}, {label: 'Library'});

test('a long list draws its first rows, then the rest in order, while Play still covers every song', () => {
 const html = table();
 assert.equal(rowsIn(html).length, ROW_STEP);
 assert.match(html, / data-more /);
 assert.equal(ctxs.get('library').ids.length, TOTAL);
 const next = takeRows('library');
 assert.deepEqual([rowsIn(next.html)[0], rowsIn(next.html).at(-1), next.done], [ROW_STEP, ROW_STEP * 2 - 1, false]);
 const last = takeRows('library', true);
 assert.deepEqual([rowsIn(last.html)[0], rowsIn(last.html).at(-1), last.done], [ROW_STEP * 2, TOTAL - 1, true]);
 assert.equal(takeRows('library'), null);
});

test('a redraw keeps the depth reached, Back restores it and a forgotten list starts over', () => {
 assert.equal(rowsIn(table()).length, TOTAL);
 const saved = rowDepths();
 forgetRows('library');
 assert.equal(rowsIn(table()).length, ROW_STEP);
 useRowDepths(saved);
 assert.equal(rowsIn(table()).length, TOTAL);
});
