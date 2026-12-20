// The search contract fixture (tests/fixtures/search-contract.json) is generated from the Rust wire types by banana-ipc's
// search_contract_fixture_matches_the_wire_types test. This feeds it through the page's cleaners, so a change on either
// side that breaks the other fails here.
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {browsePayload, cleanBrowseState, cleanBrowsePage, cleanBrowseFailed, cleanArtPage} from '../../ui/js/logic/appleWire.js';

const fixture = JSON.parse(readFileSync(new URL('../fixtures/search-contract.json', import.meta.url)));

test('the page sends only search requests the host accepts', () => {
 for (const p of fixture.requests.valid) {
  const sent = browsePayload(p.view, null, null, p.refresh, p.query);
  assert.deepEqual(sent, {view: 'search', query: p.query.trim(), refresh: p.refresh});
 }
 for (const {payload: p} of fixture.requests.invalid) {
  // Shapes the page cannot express (an extra field) are not built at all; the rest are refused before sending.
  if (Object.keys(p).some(k => !['view', 'query', 'refresh', 'detail', 'cursor'].includes(k))) continue;
  assert.equal(browsePayload(p.view, p.detail ?? null, p.cursor ?? null, p.refresh, p.query), null, JSON.stringify(p).slice(0, 80));
 }
});

test('enabled.search follows the account', () => {
 assert.equal(cleanBrowseState(fixture.state.connected.payload).enabled.search, true);
 assert.equal(cleanBrowseState(fixture.state.disconnected.payload).enabled.search, false);
});

test('a search page keeps four typed shelves with ids, years and cover keys', () => {
 const page = cleanBrowsePage(fixture.page.payload);
 assert.ok(page);
 assert.equal(page.view, 'search');
 assert.equal(page.cursor, null);
 assert.deepEqual(page.items.map(s => s.title), ['Songs', 'Artists', 'Albums', 'Playlists']);
 const [songs, artists, albums, playlists] = page.items.map(s => s.items);
 assert.deepEqual(songs.map(r => [r.kind, r.track.identity.catalog, r.availability, r.artKey]), [
  ['song', '1105573601', 'playable', 'b9-0'],
  ['song', '1105573602', 'playable', 'b9-1'],
 ]);
 assert.deepEqual(artists.map(c => [c.ref.kind, c.title, c.catalogId, c.artKey ?? null]), [
  ['artist', 'Crush 40', '4466387', 'b9-2'],
  ['artist', 'Crushed', '4466388', null],
 ]);
 assert.deepEqual(albums.map(c => [c.ref.kind, c.title, c.subtitle, c.trackCount, c.year ?? null, c.catalogId]), [
  ['album', 'Gotta Go Fast', 'NateWantsToBattle', 12, 2016, '1105573547'],
  ['album', 'Undated', 'Someone', null, null, '1105573548'],
 ]);
 assert.deepEqual(playlists.map(c => [c.ref.kind, c.title, c.subtitle, c.trackCount, c.catalogId]), [
  ['playlist', 'Sonic Essentials', 'Apple Music Gaming', null, 'pl.2b0e6e332fdf4b7a91164da3162127b5'],
 ]);
});

test('nothing found is an empty page, not a failure', () => {
 assert.deepEqual(cleanBrowsePage(fixture.empty.payload).items, []);
});

test('covers name a row or card of the page and a local path only', () => {
 const page = cleanBrowsePage(fixture.page.payload);
 const keys = new Set(page.items.flatMap(s => s.items).filter(x => x.artKey).map(x => x.artKey + ' ' + (x.kind === 'song' ? x.key : x.ref.id)));
 for (const {payload} of fixture.art) {
  const told = cleanArtPage(payload);
  assert.deepEqual(told.page, {kind: 'browse', generation: page.generation, collection: page.collection});
  const [{slot, art}] = told.items;
  assert.match(art.path, /^\/art\/[0-9a-f]{32}\.(jpg|png)$/);
  assert.ok(keys.has(slot.key + ' ' + slot.id), slot.key);
 }
 const remote = structuredClone(fixture.art[0].payload);
 remote.items[0].art.artUrl = 'https://is1-ssl.mzstatic.com/x.jpg';
 assert.deepEqual(cleanArtPage(remote).items, []);
});

test('every failure keeps its code, including a rate limit as busy', () => {
 for (const [name, {payload}] of Object.entries(fixture.failures)) {
  const failed = cleanBrowseFailed(payload);
  assert.equal(failed.view, 'search', name);
  assert.equal(failed.code, payload.code, name);
 }
 assert.equal(fixture.failures.rateLimited.payload.code, 'busy');
 assert.equal(fixture.failures.superseded.payload.code, 'stale');
});

test('only Apple is a live search source', () => {
 assert.match(fixture.sources.apple, /^live/);
 assert.match(fixture.sources.spotify, /^disconnected/);
 assert.match(fixture.sources.soundcloud, /^disconnected/);
});
