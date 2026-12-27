// Edit mode on Home (ui/js/homeEdit.js): the listener's order of the places and of the rows in each, and how it is kept.
import test from 'node:test';
import assert from 'node:assert/strict';
import {installEnv, localLibrary, onMac} from './env.mjs';

const env = installEnv();
const {onBridge} = await import('../../ui/js/host.js');
const {store, listenerDocument} = await import('../../ui/js/state.js');
const {arrangeNames, cleanHomeOrder, rememberNames, HOME_ROWS_MAX} = await import('../../ui/js/logic/homeOrder.js');
const {addHomeService, serviceRows} = await import('../../ui/js/views/homeServices.js');
const {HE, homeEditAction, homeEditKeys, leaveHomeEdit, setHomeOrder} = await import('../../ui/js/homeEdit.js');
const {viewHome} = await import('../../ui/js/views/home.js');
const {renderView} = await import('../../ui/js/views/index.js');
const {setRoute} = await import('../../ui/js/router.js');
const {measureCols} = await import('../../ui/js/views/shared.js');
env.el('#view').clientWidth = 1340;
env.classes.add('reduce-motion'); // Edit mode comes and goes at once
measureCols();

const row = (key, title) => ({key, title, html: '<section class="sec"><div class="sechead"><h3>' + title + '</h3></div></section>'});
let sp, sc;
function start() {
 leaveHomeEdit();
 delete store.settings.homeOrder;
 store.settings.playFrom = 'apple';
 store.recent = [];
 setRoute({name: 'home'});
 onBridge({op: 'library', payload: localLibrary([{id: 'al.one', size: 2}])});
 sp = [row('likes', 'Liked songs'), row('playlists', 'Your playlists'), row('more0', 'More from Someone')];
 sc = [row('trending', 'Trending'), row('picks0', 'Picks')];
 addHomeService('spotify', () => sp && serviceRows('spotify', sp));
 addHomeService('soundcloud', () => sc && serviceRows('soundcloud', sc));
}
const places = html => [...html.matchAll(/aria-labelledby="src-(\w+)"/g)].map(m => m[1]);
const titles = html => [...html.matchAll(/<h3>([^<]*)<\/h3>/g)].map(m => m[1]);
const edit = () => { homeEditAction('homeEdit'); return env.el('#view').innerHTML; };

test('names keep the usual order until one is moved, and a new one goes to its usual place', () => {
 const usual = ['a', 'b', 'c'];
 assert.deepEqual(arrangeNames(usual, undefined), usual);
 assert.equal(rememberNames(usual, undefined, ['a', 'b', 'c']), null, 'nothing to keep');
 const saved = rememberNames(usual, undefined, ['c', 'a', 'b']);
 assert.deepEqual(saved, ['c', 'a', 'b']);
 assert.deepEqual(arrangeNames(['a', 'b', 'new', 'c'], saved), ['c', 'a', 'b', 'new'], 'behind the one it usually follows');
 assert.deepEqual(arrangeNames(['new', 'a', 'b', 'c'], saved), ['new', 'c', 'a', 'b'], 'first, when nothing comes before it');
 assert.equal(rememberNames(usual, saved, ['a', 'b', 'c']), null, 'back in the usual order');
});

test('a name that is not there today keeps its place while others move', () => {
 const saved = ['c', 'a', 'b'];
 assert.deepEqual(arrangeNames(['b', 'c'], saved), ['c', 'b']);
 const next = rememberNames(['b', 'c'], saved, ['b', 'c']);
 assert.deepEqual(next, ['b', 'a', 'c']);
 assert.deepEqual(arrangeNames(['a', 'b', 'c'], next), ['b', 'a', 'c']);
});

test('what was saved is checked, and a list that grew too long loses names that are not on Home', () => {
 assert.equal(cleanHomeOrder(undefined), null);
 assert.equal(cleanHomeOrder({places: 'x', rows: [1]}), null);
 assert.deepEqual(cleanHomeOrder({places: ['local', 'local', 'nope', 3], rows: {apple: ['tp', null, 'rp'], other: ['x']}}), {places: ['local'], rows: {apple: ['tp', 'rp']}});
 const old = Array.from({length: HOME_ROWS_MAX}, (_, i) => 'old' + i), out = rememberNames(['a', 'b'], old, ['b', 'a']);
 assert.equal(out.length, HOME_ROWS_MAX);
 assert.ok(out.includes('a') && out.includes('b'));
});

test('Home follows the order of the places and of the rows in each', () => {
 start();
 assert.deepEqual(places(viewHome()), ['spotify', 'soundcloud', 'local']);
 edit();
 setHomeOrder(null, ['local', 'soundcloud', 'spotify']);
 setHomeOrder('spotify', ['more0', 'likes', 'playlists']);
 homeEditAction('homeEditDone');
 const home = viewHome();
 assert.deepEqual(places(home), ['local', 'soundcloud', 'spotify']);
 assert.deepEqual(titles(home).slice(-3), ['More from Someone', 'Liked songs', 'Your playlists']);
 assert.deepEqual(JSON.parse(JSON.stringify(listenerDocument(() => true).settings.homeOrder)), {places: ['local', 'soundcloud', 'spotify'], rows: {spotify: ['more0', 'likes', 'playlists']}}, 'saved with the settings');
});

test('a service that is gone, and a row that is missing, are back in their places later', () => {
 start(); edit();
 setHomeOrder(null, ['local', 'soundcloud', 'spotify']);
 setHomeOrder('spotify', ['playlists', 'more0', 'likes']);
 homeEditAction('homeEditDone');
 const all = sc; sc = null; sp = sp.filter(r => r.key !== 'more0');
 assert.deepEqual(places(viewHome()), ['local', 'spotify']);
 edit(); setHomeOrder(null, ['spotify', 'local']); homeEditAction('homeEditDone');
 sc = all; sp.push(row('more0', 'More from Someone'));
 const home = viewHome();
 assert.deepEqual(places(home), ['spotify', 'soundcloud', 'local']);
 assert.deepEqual(titles(home).slice(0, 3), ['Your playlists', 'More from Someone', 'Liked songs']);
});

test('Edit mode shows only the places, with the rows of each in a closed list', () => {
 start();
 assert.match(viewHome(), /data-act="homeEdit"/);
 const html = edit();
 assert.ok(HE.on);
 assert.doesNotMatch(html, /class="(sec|src|card|shelf)/, 'nothing else of Home');
 assert.deepEqual([...html.matchAll(/<li class="heplace" data-id="(\w+)">/g)].map(m => m[1]), ['spotify', 'soundcloud', 'local']);
 assert.equal(html.split('aria-expanded="false"').length, 4);
 assert.match(html, /<ul class="herows" data-place="spotify"[^>]*><li class="herow" tabindex="0" data-id="likes"/);
 assert.match(html, /svcword" aria-hidden="true">Spotify<\/span>/);
 assert.doesNotMatch(html, /homeEditReset/, 'nothing was changed yet');
 homeEditAction('homeEditDone');
 assert.ok(!HE.on);
 assert.deepEqual(places(env.el('#view').innerHTML), ['spotify', 'soundcloud', 'local']);
});

test('Reset order is there after a change and takes it back', () => {
 start(); edit();
 setHomeOrder('soundcloud', ['picks0', 'trending']);
 renderView({keepFocus: true});
 assert.match(env.el('#view').innerHTML, /homeEditReset/);
 homeEditAction('homeEditReset');
 assert.equal(store.settings.homeOrder, undefined);
 assert.doesNotMatch(env.el('#view').innerHTML, /homeEditReset/);
 homeEditAction('homeEditDone');
 assert.deepEqual(titles(viewHome()).slice(3, 5), ['Trending', 'Picks']);
});

test('Escape and going to another page end Edit mode', () => {
 start();
 const key = {key: 'Escape', preventDefault() {}};
 assert.equal(homeEditKeys(key), false, 'not while Home is shown');
 edit();
 assert.equal(homeEditKeys(key), true);
 assert.ok(!HE.on);
 edit();
 setRoute({name: 'library'}); renderView();
 assert.ok(!HE.on);
 setRoute({name: 'home'}); renderView();
 assert.deepEqual(places(env.el('#view').innerHTML), ['spotify', 'soundcloud', 'local']);
});

test('a Home with one row has no Edit', () => {
 start(); sp = null; sc = null;
 onBridge({op: 'library', payload: {local: true, artists: [], albums: [], songs: [], playlists: []}});
 assert.doesNotMatch(viewHome(), /homeEdit/);
});

test('Edit mode draws the services as often as Home does and asks for nothing more', () => {
 start();
 let draws = 0;
 addHomeService('spotify', () => { draws++; return serviceRows('spotify', sp); });
 renderView(); const home = draws; env.take();
 edit(); assert.equal(draws, home * 2);
 homeEditAction('homeEditOpen', {dataset: {id: 'spotify'}, setAttribute() {}, closest: () => ({classList: {toggle() {}}})});
 assert.equal(draws, home * 2, 'opening a list draws nothing');
 assert.deepEqual(env.calls.filter(([op]) => /provider|appleBrowse/i.test(op)), []);
 homeEditAction('homeEditDone');
});

test('on a Mac the music on it is called by that, in Edit mode as on Home', () => {
 start();
 onMac(() => {
  const html = edit();
  assert.match(html, /aria-label="On this Mac"[^]*<span class="svcword">On this Mac<\/span>/);
  assert.doesNotMatch(html, /this PC/);
 });
 homeEditAction('homeEditDone');
});
