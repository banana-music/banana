// The day of an add-on's songs in search. In a file of its own: a mocked timer that an earlier test left behind takes another
// one with it when it is cleared, and this test needs every timer of the paced search.
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {installEnv} from './env.mjs';

installEnv();
const {onSearchInput, searchAction} = await import('../../ui/js/views/search.js');
const router = await import('../../ui/js/router.js');
const pillBtn = (html, field) => new RegExp('data-act="findPill" data-id="' + field + '"').test(html);

test('SoundCloud songs with a day are in the Year menu, its count, the pill and a typed year', async t => {
 t.mock.timers.enable({apis: ['setTimeout', 'Date']});
 const {onAddons, resetAddons} = await import('../../ui/js/addons.js');
 const {onBridge} = await import('../../ui/js/host.js');
 const {viewSearch} = await import('../../ui/js/views/search.js');
 const bridge = globalThis.window.banana, had = bridge.providerSearch;
 let query = 900;
 bridge.providerSearch = () => ++query;
 t.after(() => { bridge.providerSearch = had; resetAddons(); router.setRoute({name: 'home'}); });
 onAddons({addons: [{id: 'soundcloud-web', name: 'SoundCloud (unofficial)', source: 'soundcloud', capabilities: ['search'], state: 'on'}]});
 const songs = html => [...html.matchAll(/class="findRow[^"]*" data-song="([^"]*)"/g)].map(m => m[1].split('/').at(-1)).sort();
 const track = n => ({title: 'Stress Relief ' + n, artist: 'Uploader ' + n, duration_ms: 1000 * n, identity: {soundCloud: 'https://soundcloud.com/uploader/song-' + n}});
 // Runs a query to its answer. The songs: released 2003, uploaded 2012, uploaded 2012, a broken day, and no day at all.
 const answered = (q, dates = [{day: '2003-06-02'}, {day: '2012-05-23', uploaded: true}, {day: '2012', uploaded: true}, {day: 'soon'}, null]) => {
  router.setRoute({name: 'search', q});
  onSearchInput(q);
  viewSearch(q);
  t.mock.timers.tick(300);
  onBridge({op: 'providerSearchResults', payload: {source: 'soundcloud', query_id: query, failed: false, tracks: [1, 2, 3, 4, 5].map(track), ...(dates ? {dates} : {})}});
  return viewSearch(q);
 };
 const tab = () => searchAction('findTab', {dataset: {tab: 'songs'}});
 assert.ok(pillBtn(answered('stress relief'), 'year'));
 searchAction('findPill', {dataset: {id: 'year'}});
 let html = viewSearch('stress relief');
 assert.deepEqual([...html.matchAll(/data-v="(\d+)"[^]*?<span class="fc">(\d+)<\/span>/g)].map(m => m[1] + ':' + m[2]), ['2012:2', '2003:1'], 'no year is made up for the other two');
 searchAction('findPillPick', {dataset: {id: 'year', v: '2012'}});
 tab();
 assert.deepEqual(songs(viewSearch('stress relief')), ['song-2', 'song-3']);
 // The top card shows a year only when it is the one the song came out.
 assert.doesNotMatch(viewSearch('stress relief'), / · 2012/);

 html = answered('stress relief year:2003');
 tab();
 assert.deepEqual(songs(viewSearch('stress relief year:2003')), ['song-1']);
 assert.match(html, / · 2003/);

 // An add-on that sends no days (0.2.0): the songs are found as before, and there is no Year pill to offer.
 html = answered('stress', null);
 assert.ok(!pillBtn(html, 'year'));
 tab();
 assert.equal(songs(viewSearch('stress')).length, 5);
});
