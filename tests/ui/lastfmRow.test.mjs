// Last.fm's row on Settings > Integrations: the Discord row's shape, run by its add-on. All data here is made up.
import test from 'node:test';
import assert from 'node:assert/strict';
import {installEnv} from './env.mjs';

const env = installEnv({retried: true});
globalThis.innerWidth = 1000;
globalThis.innerHeight = 800;
const {lastfmSwitch, lastfmView, openAddonMore, pickAddonMore, resetAddons} = await import('../../ui/js/addons.js');
const {onBridge} = await import('../../ui/js/host.js');
const {sectionHtml} = await import('../../ui/js/views/settings.js');
const {closeMenu} = await import('../../ui/js/ui/menu.js');

const ID = 'lastfm';
const lastfm = (extra = {}) => ({
 id: ID, name: 'Last.fm', version: '0.1.0', kind: 'provider', source: 'lastfm', official: true,
 capabilities: ['account', 'listen'], description: 'Scrobbles.', disclaimer: 'Sends songs.', homepage: 'https://example.com/lastfm',
 state: 'on', ...extra
});
const signedOut = (extra = {}) => lastfm({account: {state: 'signedOut', ...extra}});
const show = (addon, flags = {}) => {
 onBridge({op: 'addons', payload: {addons: addon ? [addon] : [], can_check_updates: true, ...flags}});
 return page();
};
const page = () => sectionHtml('integrations');
// What the page sent, without the Spotify add-on's own question that every add-ons message brings.
const sent = () => env.take().filter(([op]) => op !== 'soloistState');
const row = () => (/<div class="igservice" data-addon-row="lastfm"[\s\S]*?<\/button><\/div>/.exec(page()) || [''])[0];
const line = () => (/<span class="igsub" role="status">([\s\S]*?)<\/span><\/span>/.exec(row()) || ['', ''])[1];
const sw = () => (/<button class="switch" role="switch" data-act="lastfmSwitch"[^>]*>/.exec(row()) || [''])[0];
const URL = 'https://www.last.fm/api/auth?api_key=testkey&token=Ab3-dE6_gH9-jK2_mN5-pQ8_sT1-vW4_';

test('the row is a tile, the name, one line and a switch, like Discord\'s, with the credit under it', () => {
 resetAddons();
 show(lastfm({state: 'available'}));
 assert.match(row(), /^<div class="igservice" data-addon-row="lastfm" tabindex="-1"><span class="igtile lastfm"><svg[^>]*>.*fm<\/text><\/svg><\/span><span class="igname"><span class="igtitle">Last\.fm<\/span><span class="igsub" role="status">/);
 assert.match(line(), /^Sends the (Apple Music and )?Spotify songs you play\.$/);
 assert.match(sw(), /aria-checked="false" aria-label="Send what I play to Last\.fm">$/);
 assert.doesNotMatch(page(), /acctrow|Not installed|>Install</, 'no add-on row of its own');
 assert.match(page(), /<p class="ighelp igcredit"><a href="https:\/\/www\.last\.fm\/" target="_blank" rel="noopener noreferrer">Powered by AudioScrobbler and Last\.fm<\/a><\/p>/);
 assert.doesNotMatch(page(), /data-set="lastfmNowPlaying"/);
});

test('turned on, it installs, turns on, asks for a sign-in and opens Last.fm\'s page once, only for a real click', () => {
 resetAddons();
 show(lastfm({state: 'available'}));
 env.take();
 assert.equal(lastfmSwitch(false), false, 'a made-up click does nothing');
 assert.deepEqual(sent(), []);
 assert.equal(lastfmSwitch(true), true);
 assert.deepEqual(sent(), [['installAddon', {id: ID}]]);
 show(lastfm({state: 'installing'}));
 assert.match(sw(), /aria-checked="true"[^>]* disabled aria-busy="true"/);
 show(lastfm({state: 'starting'}));
 assert.equal(line(), 'Starting...');
 show(signedOut());
 assert.deepEqual(sent(), [['addonAccount', {id: ID, action: 'signIn'}]]);
 assert.equal(line(), 'Opening Last.fm...');
 assert.match(sw(), /aria-checked="true"/);
 show(lastfm({account: {state: 'signingIn', url: URL}}));
 assert.deepEqual(sent(), [['openAddonSignIn', {id: ID}]]);
 // While it waits it says so and offers the page again; nothing more opens by itself.
 assert.equal(line(), 'Waiting for you on Last.fm. <button type="button" class="iglink" data-act="addonOpenSignIn" data-addon="lastfm">Open it again</button>');
 show(lastfm({account: {state: 'signingIn', url: URL}}));
 assert.deepEqual(sent(), []);
 show(lastfm({account: {state: 'signedIn', display: 'made-up-listener'}}));
 assert.equal(line(), 'Connected as made-up-listener');
 assert.match(sw(), /aria-checked="true"/);
 assert.match(page(), /<section class="iggroup" aria-label="Last\.fm"><div class="igrow"><span class="iglabel" aria-hidden="true">Show what's playing now<\/span><button class="switch" role="switch" data-set="lastfmNowPlaying"/);
});

test('an add-on that is off turns on and signs in; one that is on and signed out signs in at once', () => {
 resetAddons();
 show(lastfm({state: 'off'}));
 env.take();
 assert.match(sw(), /aria-checked="false"/);
 lastfmSwitch(true);
 assert.deepEqual(sent(), [['setAddonEnabled', {id: ID, enabled: true}]]);
 // Its kept sign-in comes back: nothing is asked.
 show(lastfm({account: {state: 'signedIn', display: 'made-up-listener'}}));
 assert.deepEqual(sent(), []);
 resetAddons();
 show(signedOut());
 env.take();
 lastfmSwitch(true);
 assert.deepEqual(sent(), [['addonAccount', {id: ID, action: 'signIn'}]]);
});

test('off stops sending and keeps the sign-in; Disconnect is in the small menu; off while waiting cancels', () => {
 resetAddons();
 show(lastfm({account: {state: 'signedIn', display: 'made-up-listener'}}));
 env.take();
 lastfmSwitch(true);
 assert.deepEqual(sent(), [['setAddonEnabled', {id: ID, enabled: false}]]);
 const more = {getAttribute: () => 'false', setAttribute() {}, getBoundingClientRect: () => ({left: 0, right: 30, top: 0, bottom: 30, width: 30, height: 30}), focus() {}, isConnected: true};
 assert.match(row(), /data-act="addonMore" data-addon="lastfm"[^>]*aria-label="More for Last\.fm"/);
 assert.equal(openAddonMore(more, ID), true);
 closeMenu();
 assert.equal(pickAddonMore(ID, 'disconnect'), true);
 assert.deepEqual(sent(), [['addonAccount', {id: ID, action: 'signOut'}]]);
 show(lastfm({account: {state: 'signingIn', url: URL}}));
 env.take();
 lastfmSwitch(true);
 assert.deepEqual(sent(), [['addonAccount', {id: ID, action: 'signOut'}]]);
});

test('a sign-in that did not work says only that, never the update check\'s answer beside it', () => {
 resetAddons();
 show(signedOut({problem: 'signInFailed'}), {});
 assert.equal(line(), 'Sign-in did not work. Try again.');
 assert.match(sw(), /aria-checked="false"/);
 show(lastfm({problem: 'notPublished', account: {state: 'signedOut', problem: 'signInFailed'}}));
 assert.equal(line(), 'Sign-in did not work. Try again.');
 assert.doesNotMatch(page(), /Not available yet/);
 show(lastfm({problem: 'notPublished', account: {state: 'signedIn', display: 'made-up-listener'}}));
 assert.doesNotMatch(page(), /Not available yet/);
 // Host text is escaped.
 show(lastfm({account: {state: 'signedIn', display: '<b>x</b>'}}));
 assert.equal(line(), 'Connected as &lt;b&gt;x&lt;/b&gt;');
});
