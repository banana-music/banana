// The shared service section on Home: one logo heading per service, shelves under it, ordered by "Play songs from".
import test from 'node:test';
import assert from 'node:assert/strict';
import {installEnv} from './env.mjs';

const env = installEnv();
const {onBridge, played} = await import('../../ui/js/host.js');
const {resetAddons} = await import('../../ui/js/addons.js');
const {songFromMeta, store} = await import('../../ui/js/state.js');
const {SERVICE_PATHS} = await import('../../ui/js/ui/icons.js');
const {addHomeService, homeServiceOrder, serviceLineHtml, serviceLockupHtml} = await import('../../ui/js/views/homeServices.js');
const {viewHome} = await import('../../ui/js/views/home.js');
const {setRoute} = await import('../../ui/js/router.js');
const {measureCols} = await import('../../ui/js/views/shared.js');
env.el('#view').clientWidth = 1340;
measureCols();

const shelf = name => '<section class="sec"><div class="sechead"><h3>' + name + '</h3></div></section>';
const emptyLibrary = () => onBridge({op: 'library', payload: {local: true, artists: [], albums: [], songs: [], playlists: []}});
const order = html => [...html.matchAll(/aria-labelledby="src-(\w+)"/g)].map(m => m[1]);
function start(playFrom = 'apple') {
 setRoute({name: 'home'});
 store.recent = [];
 store.settings.playFrom = playFrom;
 emptyLibrary();
}
function done() {
 addHomeService('spotify', null);
 addHomeService('soundcloud', null);
 store.settings.playFrom = 'apple';
 store.recent = [];
 resetAddons();
}

test('Spotify and SoundCloud headings are the unaltered mark and the name, made like the Apple Music one', () => {
 const sp = serviceLockupHtml('spotify');
 assert.match(sp, /^<h2 id="src-spotify" class="svclock" aria-label="Spotify"><svg class="svcmark" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">/);
 assert.ok(sp.includes(SERVICE_PATHS.spotify), 'the mark already in the app, as it is');
 assert.match(sp, /<span class="svcword" aria-hidden="true">Spotify<\/span><\/h2>$/);
 assert.match(serviceLockupHtml('soundcloud'), /aria-label="SoundCloud"[^]*<span class="svcword" aria-hidden="true">SoundCloud<\/span>/);
 assert.match(serviceLockupHtml('apple'), /class="svclock applelock" aria-label="Apple Music"><svg class="svcmark applemark"/);
 assert.equal(serviceLockupHtml('local'), '', 'this PC is not a service');
});

test('the service chosen under Play songs from comes first, then the menu order', () => {
 store.settings.playFrom = 'apple';
 assert.deepEqual(homeServiceOrder(), ['apple', 'spotify', 'soundcloud']);
 store.settings.playFrom = 'soundcloud';
 assert.deepEqual(homeServiceOrder(), ['soundcloud', 'apple', 'spotify']);
 store.settings.playFrom = 'spotify';
 assert.deepEqual(homeServiceOrder(), ['spotify', 'apple', 'soundcloud']);
 store.settings.playFrom = 'local';
 assert.deepEqual(homeServiceOrder(), ['apple', 'spotify', 'soundcloud'], 'this PC chosen: the services in menu order');
 done();
});

test('Spotify alone gets its section with the logo, above On this PC', () => {
 start();
 addHomeService('spotify', () => ({body: shelf('More from Someone')}));
 const home = viewHome();
 assert.deepEqual(order(home), ['spotify', 'local']);
 assert.match(home, /<section class="src svcsrc spotifysrc" aria-labelledby="src-spotify"><div class="srchead"><h2 id="src-spotify" class="svclock" aria-label="Spotify">/);
 assert.ok(home.indexOf('More from Someone') > home.indexOf('src-spotify'));
 done();
});

test('a service with nothing for Home shows no section, and one that fails never hides or moves the others', () => {
 start('soundcloud');
 addHomeService('spotify', () => null);
 addHomeService('soundcloud', () => ({body: shelf('SC shelf')}));
 assert.deepEqual(order(viewHome()), ['soundcloud', 'local'], 'Spotify with nothing is left out');
 addHomeService('spotify', () => { throw new Error('broken'); });
 assert.deepEqual(order(viewHome()), ['soundcloud', 'local']);
 addHomeService('spotify', () => ({body: serviceLineHtml('Spotify signed out.', 'spotifyReconnect', 'Connect again')}));
 const home = viewHome();
 assert.deepEqual(order(home), ['soundcloud', 'spotify', 'local'], 'the failing one keeps its own place');
 assert.match(home, /<div class="amsg"><p>Spotify signed out.<\/p><button class="btn ghost" data-act="spotifyReconnect" data-fk="spotifyReconnect">Connect again<\/button><\/div>/);
 addHomeService('spotify', () => ({body: shelf('loading'), busy: true}));
 assert.match(viewHome(), /aria-labelledby="src-spotify" aria-busy="true"/, 'loading is said on that section only');
 assert.doesNotMatch(viewHome(), /aria-labelledby="src-soundcloud" aria-busy/);
 done();
});

test('with no service section Home is the local page it was', () => {
 start();
 addHomeService('spotify', () => null);
 const home = viewHome();
 assert.doesNotMatch(home, /svcsrc|src-local/);
 done();
});

test('Jump back in with songs a service played sits above every service section and belongs to none', () => {
 start();
 addHomeService('spotify', () => ({body: shelf('More from Someone')}));
 const id = songFromMeta({identity: {addon: {source: 'spotify', id: 'spotify:track:' + 'B'.repeat(22)}}, title: 'Played here', artist: 'Someone', durationMs: 200000});
 played(id);
 const home = viewHome();
 const jump = home.indexOf('Jump back in');
 assert.ok(jump > 0 && jump < home.indexOf('src-spotify'), 'above the sections');
 assert.equal(home.split('Jump back in').length, 2, 'once, not again under On this PC');
 assert.match(home, /<div class="sechead"><h2>Jump back in<\/h2>/);
 assert.ok(home.includes('data-song="' + id + '"'));
 done();
});
