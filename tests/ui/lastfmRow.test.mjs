// Last.fm's row on Settings > Integrations: the Discord row's shape, run by its add-on. All data here is made up.
import test from 'node:test';
import assert from 'node:assert/strict';
import {installEnv, onMac} from './env.mjs';

const env = installEnv({retried: true});
// The row redraws itself once a sign-in it asked for has waited long enough; that timer must not keep the test run alive.
const realSetTimeout = globalThis.setTimeout;
globalThis.setTimeout = (f, ms, ...rest) => { const timer = realSetTimeout(f, ms, ...rest); timer.unref?.(); return timer; };
globalThis.innerWidth = 1000;
globalThis.innerHeight = 800;
const {lastfmSwitch, lastfmView, openAddonMore, pickAddonMore, resetAddons} = await import('../../ui/js/addons.js');
const {onBridge} = await import('../../ui/js/host.js');
const {viewHome} = await import('../../ui/js/views/home.js');
const {noServiceSearchHtml} = await import('../../ui/js/views/connectMusic.js');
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
const row = () => (/<div class="krow tall tiled" data-addon-row="lastfm"[\s\S]*?<\/button><\/div><\/div>/.exec(page()) || [''])[0];
// What the row says: a state on the second line, else who is connected after the name, else what the mark says it sends.
const line = () => {
 const html = row(), state = /<span class="igstatus" role="status">([\s\S]*?)<\/span><a /.exec(html);
 if (state) return state[1];
 const account = /<span class="kacct"><span class="sr">(Connected[^<]*)<\/span>([^]*?)<\/span>/.exec(html);
 return account ? account[1] + account[2] : (/class="kmark" aria-label="([^"]*)"/.exec(html) || ['', ''])[1];
};
const sw = () => (/<button type="button" class="ksw" role="switch" data-act="lastfmSwitch"[^>]*>/.exec(row()) || [''])[0];
const URL = 'https://www.last.fm/api/auth?api_key=testkey&token=Ab3-dE6_gH9-jK2_mN5-pQ8_sT1-vW4_';

test('the row is a tile, the name, what it sends behind a mark, the credit and a switch', () => {
 resetAddons();
 show(lastfm({state: 'available'}));
 assert.match(row(), /^<div class="krow tall tiled" data-addon-row="lastfm" tabindex="-1"><span class="ktile no lastfm" role="img" aria-label="Last\.fm, not connected" data-tip data-say="Not connected"><svg[^>]*>.*fm<\/text><\/svg><\/span><span class="ktx"><span class="klb"><span class="kname" id="lbl-lastfm">Last\.fm<\/span><button type="button" class="kmark"/);
 assert.match(line(), /^Sends your (Apple Music and )?Spotify songs, and the one playing now\.$/);
 assert.match(sw(), /aria-checked="false" aria-label="Send what I play to Last\.fm" aria-describedby="dsc-lastfm">$/);
 assert.doesNotMatch(page(), /acctrow|Not installed|>Install</, 'no add-on row of its own');
 assert.match(page(), /<span class="ksm"><a class="iglink" href="https:\/\/www\.last\.fm\/" target="_blank" rel="noopener noreferrer">Powered by AudioScrobbler and Last\.fm<\/a><\/span>/);
 assert.doesNotMatch(page(), /lastfmNowPlaying|Show what's playing now/, 'one row, one switch');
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
 assert.deepEqual(sent(), [['openAddonSignIn', {id: ID, auto: true}]]);
 // While it waits it says so and offers the page again; nothing more opens by itself.
 assert.equal(line(), 'Waiting for you on Last.fm.');
 assert.match(row(), /<button type="button" class="kib" data-act="addonOpenSignIn" data-addon="lastfm" aria-label="Open it again" data-tip><svg/);
 show(lastfm({account: {state: 'signingIn', url: URL}}));
 assert.deepEqual(sent(), []);
 show(lastfm({account: {state: 'signedIn', display: 'made-up-listener'}}));
 assert.equal(line(), 'Connected as made-up-listener');
 assert.match(row(), /<span class="ktile lastfm" role="img" aria-label="Last\.fm, connected"[^]*<span class="kbdg"/, 'the check on the tile, and its words');
 assert.match(sw(), /aria-checked="true"/);
 assert.doesNotMatch(page(), /lastfmNowPlaying|Show what's playing now/, 'nothing more to set once connected');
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

test('only Banana\'s own add-on opens a page by itself, and only Last.fm\'s sign-in page; else Open link waits for a click', () => {
 for (const [addon, url] of [
  // A folder copied in by hand ("Not from Banana") never opens a page by itself, Last.fm's own included.
  [{unverified: true}, URL],
  [{}, 'https://login.example.test/api/auth?token=x'],
  [{}, 'https://www.last.fm.example.test/api/auth?token=x'],
  [{}, 'https://www.last.fm/settings?token=x']
 ]) {
  resetAddons();
  show(lastfm({...addon, account: {state: 'signedOut'}}));
  env.take();
  assert.equal(lastfmSwitch(true), true, JSON.stringify(addon));
  assert.deepEqual(sent(), [['addonAccount', {id: ID, action: 'signIn'}]], JSON.stringify(addon));
  show(lastfm({...addon, account: {state: 'signingIn', url}}));
  assert.deepEqual(sent(), [], url);
  assert.equal(line(), 'Waiting for you on Last.fm.', url);
  assert.match(row(), /data-act="addonOpenSignIn" data-addon="lastfm" aria-label="Open link" data-tip>/, url);
 }
});

test('while the add-on installs, starts or checks the account, the switch can\'t be pressed and an arrow turns', () => {
 for (const addon of [lastfm({state: 'installing'}), lastfm({state: 'starting'}), lastfm({account: {state: 'checking'}}), lastfm()]) {
  resetAddons();
  show(addon);
  assert.match(sw(), / disabled aria-busy="true">$/, JSON.stringify(addon));
  assert.match(row(), /<button type="button" class="kib working"[^>]*disabled><svg class="spin"/, JSON.stringify(addon));
 }
});

test('a problem with the connected account keeps its name beside Last.fm', () => {
 resetAddons();
 show(lastfm({account: {state: 'signedIn', display: 'made-up-listener', problem: 'signOutFailed'}}));
 assert.match(row(), /Last\.fm<span class="kacct"><span class="sr">Connected as <\/span>made-up-listener<\/span>/);
 assert.match(row(), /<span class="igstatus" role="status">/);
});

test('off stops sending and keeps the sign-in; Disconnect is in the small menu; off while waiting cancels', async () => {
 resetAddons();
 show(lastfm({account: {state: 'signedIn', display: 'made-up-listener'}}));
 env.take();
 lastfmSwitch(true);
 assert.deepEqual(sent(), [['setAddonEnabled', {id: ID, enabled: false}]]);
 const more = {getAttribute: () => 'false', setAttribute() {}, getBoundingClientRect: () => ({left: 0, right: 30, top: 0, bottom: 30, width: 30, height: 30}), focus() {}, isConnected: true};
 assert.match(row(), /data-act="addonMore" data-addon="lastfm"[^>]*aria-label="More for Last\.fm"/);
 assert.equal(openAddonMore(more, ID), true);
 closeMenu();
 // Disconnect from the menu asks first: nothing is sent until the word is pressed.
 assert.equal(pickAddonMore(ID, 'disconnect'), true);
 assert.deepEqual(sent(), []);
 assert.match(row(), /<span class="kask" role="group" aria-label="Disconnect Last\.fm"><button type="button" class="go" data-act="addonSignOut" data-addon="lastfm" data-asked="1">Disconnect<\/button>/);
 const {setAsking} = await import('../../ui/js/views/settingsKit.js');
 setAsking(null);
 assert.doesNotMatch(row(), /class="kask"/, 'Keep it takes the question back');
 show(lastfm({account: {state: 'signingIn', url: URL}}));
 env.take();
 lastfmSwitch(true);
 assert.deepEqual(sent(), [['addonAccount', {id: ID, action: 'signOut'}]]);
});

test('after a failed download or a stop, the switch still connects: only a later message can say a step failed', () => {
 for (const [before, start, middle] of [
  [lastfm({state: 'available', problem: 'downloadFailed'}), ['installAddon', {id: ID}], lastfm({state: 'installing'})],
  [lastfm({state: 'failed', problem: 'stopped'}), ['setAddonEnabled', {id: ID, enabled: true}], lastfm({state: 'starting'})]
 ]) {
  resetAddons();
  show(before);
  sent();
  assert.equal(lastfmSwitch(true), true);
  assert.deepEqual(sent(), [start]);
  // The list as it was when the switch was pressed comes again: that is no answer.
  show(before);
  assert.match(sw(), /aria-checked="true"/, before.state);
  show(middle);
  show(signedOut());
  assert.deepEqual(sent(), [['addonAccount', {id: ID, action: 'signIn'}]], before.state);
  assert.equal(line(), 'Opening Last.fm...');
 }
 // A download that fails after the press does end it.
 resetAddons();
 show(lastfm({state: 'available'}));
 lastfmSwitch(true);
 show(lastfm({state: 'installing'}));
 show(lastfm({state: 'available', problem: 'downloadFailed'}));
 assert.match(sw(), /aria-checked="false"/);
 assert.equal(line(), 'Couldn&#39;t download. Check your connection and try again.');
 sent();
});

test('a slow Last.fm keeps the row opening until an answer, and the page still opens then', t => {
 t.mock.timers.enable({apis: ['Date', 'setTimeout'], now: 1000000});
 resetAddons();
 show(signedOut({problem: 'signInFailed'}));
 sent();
 lastfmSwitch(true);
 assert.deepEqual(sent(), [['addonAccount', {id: ID, action: 'signIn'}]]);
 // The app waits up to 15 s for the add-on, and the add-on up to 10 s for Last.fm.
 t.mock.timers.tick(20000);
 show(signedOut());
 assert.equal(line(), 'Opening Last.fm...');
 assert.match(sw(), /aria-checked="true"/);
 show(lastfm({account: {state: 'signingIn', url: URL}}));
 assert.deepEqual(sent(), [['openAddonSignIn', {id: ID, auto: true}]]);
 // A problem after the ask is its answer.
 resetAddons();
 show(signedOut());
 sent();
 lastfmSwitch(true);
 sent();
 show(signedOut({problem: 'signInFailed'}));
 assert.match(sw(), /aria-checked="false"/);
 assert.equal(line(), 'Sign-in did not work. Try again.');
 // No answer at all: after half a minute the row stops waiting.
 resetAddons();
 show(signedOut());
 sent();
 lastfmSwitch(true);
 sent();
 t.mock.timers.tick(31000);
 assert.match(sw(), /aria-checked="false"/);
 assert.match(line(), /^Sends your (Apple Music and )?Spotify songs, and the one playing now\.$/);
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

test('a sign-in that Last.fm did not answer, or asked to slow down, names Last.fm', () => {
 for (const [problem, words] of [
  ['signInOffline', 'Couldn&#39;t reach Last.fm. Check your connection, then try again.'],
  ['signInLimited', 'Last.fm asked Banana to slow down. Try again in a few minutes.']
 ]) {
  resetAddons();
  show(signedOut({problem}));
  assert.equal(line(), words);
  assert.match(sw(), /aria-checked="false"/);
  show(lastfm({account: {state: 'signedIn', display: 'made-up-listener', problem}}));
  assert.ok(row().includes(words), problem);
 }
});

test('on a Mac the switch installs, signs in and connects as on Windows', () => onMac(() => {
 resetAddons();
 show(lastfm({state: 'available'}));
 env.take();
 assert.doesNotMatch(row(), /on Mac yet|Windows|\bPC\b/);
 assert.match(sw(), /aria-checked="false"/);
 assert.doesNotMatch(sw(), / disabled/);
 assert.equal(lastfmSwitch(false), false, 'a made-up click does nothing');
 assert.equal(lastfmSwitch(true), true);
 assert.deepEqual(sent(), [['installAddon', {id: ID}]]);
 show(lastfm({state: 'installing'}));
 show(signedOut());
 assert.deepEqual(sent(), [['addonAccount', {id: ID, action: 'signIn'}]]);
 show(lastfm({account: {state: 'signingIn', url: URL}}));
 assert.deepEqual(sent(), [['openAddonSignIn', {id: ID, auto: true}]]);
 show(lastfm({account: {state: 'signedIn', display: 'made-up-listener'}}));
 assert.equal(line(), 'Connected as made-up-listener');
 lastfmSwitch(true);
 assert.deepEqual(sent(), [['setAddonEnabled', {id: ID, enabled: false}]]);
 resetAddons();
}));

test('a release with no files for a Mac says so, and the switch can be tried again', () => onMac(() => {
 resetAddons();
 show(lastfm({state: 'available'}));
 lastfmSwitch(true);
 show(lastfm({state: 'installing'}));
 show(lastfm({state: 'available', problem: 'notForMac'}));
 assert.equal(line(), 'Not available for Mac yet.');
 assert.match(sw(), /aria-checked="false"/);
 env.take();
 assert.equal(lastfmSwitch(true), true);
 assert.deepEqual(sent(), [['installAddon', {id: ID}]]);
 show(lastfm({state: 'installing'}));
 show(lastfm({state: 'available', problem: 'oldDataNotRemoved'}));
 assert.match(line(), /restart your Mac first\.$/);
 resetAddons();
}));

test('with only Last.fm there, Home and a search on a Mac offer to connect a service, as on Windows', () => {
 resetAddons();
 show(lastfm({account: {state: 'signedIn', display: 'made-up-listener'}}));
 const pages = () => viewHome() + noServiceSearchHtml();
 assert.match(onMac(pages), /connect a service[^]*data-act="appleSettings"/);
 assert.equal(onMac(pages).replaceAll('this Mac', 'this PC'), pages());
 env.take();
 resetAddons();
});
