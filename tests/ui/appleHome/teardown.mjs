import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  S, song, AB, status
} from './fixture.mjs';

test('leaving Apple Music ends every waiting timer and request', () => {
  status('notInstalled');
  assert.equal(AB.pending.size, 0);
  assert.equal(AB.cols.size, 0);
  assert.equal(S.cur === null || song(S.cur.song) !== undefined, true);
});
