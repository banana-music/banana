// What the page says when a file of Banana's could not be read at the start. Each page here is a fresh copy of the modules whose
// saved.js answers like the desktop app does. All data is synthetic.
import test, {mock} from 'node:test';
import assert from 'node:assert/strict';
import {registerHooks} from 'node:module';
import {readFileSync} from 'node:fs';
import {installEnv} from './env.mjs';

const env = installEnv();
// The messages stay for seconds, and the tests need not wait for that.
mock.timers.enable({apis: ['setTimeout']});
registerHooks({
 resolve(specifier, context, next) {
  const found = next(specifier, context), page = /[?]listener=\w+&page=\d+$/.exec(context.parentURL || '');
  return page && found.url.includes('/js/') && !found.url.endsWith(page[0]) ? {...found, url: found.url + page[0]} : found;
 },
 load(url, context, next) {
  const state = /saved\.js[?]listener=(\w+)/.exec(url);
  return state ? {format: 'module', shortCircuit: true, source: 'export const SAVED = {state: "' + state[1] + '", data: null, earlier: true};'} : next(url, context);
 }
});

let pages = 0;
/* The message on a page that starts with its likes and playlists in this state and hears these messages. */
async function said(listener, ...ops) {
 env.el('#toast').innerHTML = '';
 window.banana.onMessage = () => {}; window.banana.saveListenerData = () => {};
 const {connectHost, onBridge} = await import('../../ui/js/host.js?listener=' + listener + '&page=' + ++pages);
 connectHost();
 for (const op of ops) onBridge({op});
 return env.el('#toast').innerHTML.replaceAll('&#39;', "'");
}
const FOLDERS = "Banana couldn't read the list of your music folders, so your songs are missing. Add the folders again in Settings, under Library.";
const SETTINGS = "Your settings couldn't be read, so they were reset.";
const LIKES = 'The file with your likes and playlists was damaged. Banana put back the last good copy.';

test('a lost folder list says what happened and what to do', async () => {
 assert.equal(await said('loaded'), '');
 assert.equal(await said('loaded', 'foldersReset'), '<span>' + FOLDERS + '</span>');
});

test('several damaged files share one message', async () => {
 assert.equal(await said('loaded', 'foldersReset', 'settingsReset'), '<span>' + FOLDERS + ' ' + SETTINGS + '</span>');
 assert.equal(await said('recovered', 'foldersReset'), '<span>' + LIKES + ' ' + FOLDERS + '</span>');
 assert.equal(await said('loaded', 'settingsReset'), '<span>' + SETTINGS + '</span>');
});

test('the message about a damaged file stays for 12 seconds', async () => {
 await said('loaded', 'foldersReset');
 mock.timers.tick(11999);
 assert.equal(env.el('#toast').hidden, false);
 mock.timers.tick(1);
 assert.equal(env.el('#toast').hidden, true);
});

test('the desktop app sends these once the page has loaded and never before, when they would be lost', () => {
 const source = name => readFileSync(new URL('../../crates/banana-desktop/src/' + name, import.meta.url), 'utf8');
 const main = source('main.rs'), core = source('core_thread.rs');
 const loaded = /UserEvent::PageLoad \{\s*generation,\s*finished,\s*\}\) if [^{]*\{\s*ready = finished;\s*if ready \{([\s\S]*?)view\.core\.activate\(\)/.exec(main)?.[1];
 assert.ok(loaded, 'what the window does when the page has loaded');
 for (const [lost, message] of [['settings_reset', 'SettingsReset'], ['folders_reset', 'FoldersReset']]) {
  assert.match(loaded, new RegExp('if std::mem::take\\(&mut ' + lost + '\\) \\{\\s*let _ = view\\.core\\.send\\(CoreMsg::' + message + '\\);'));
  assert.equal(main.split(message).length, 2, message + ' is sent there and nowhere else');
  assert.match(core, new RegExp('Ok\\(CoreMsg::' + message + '\\) => \\{\\s*if !deliver\\(&mut sink, vec!\\[Outbound::' + message + '\\]\\)'));
  assert.equal(core.split('Outbound::' + message).length, 2, 'the core passes ' + message + ' on and does not send it by itself');
 }
});

test('the Mac window sends these once, when its page listens and before it asks for the song', () => {
 const source = name => readFileSync(new URL('../../crates/banana-desktop/src/' + name, import.meta.url), 'utf8');
 const mac = source('mac_window.rs');
 const listens = /fn page_listens\(&mut self\) \{([\s\S]*?)self\.core\.activate\(\)/.exec(mac)?.[1];
 assert.ok(listens, 'what the window does when the page listens');
 for (const [lost, message] of [['settings_reset', 'SettingsReset'], ['folders_reset', 'FoldersReset']]) {
  assert.match(listens, new RegExp('if std::mem::take\\(&mut self\\.' + lost + '\\) \\{\\s*let _ = self\\.core\\.send\\(CoreMsg::' + message + '\\);'));
  assert.equal(mac.split('CoreMsg::' + message).length, 2, message + ' is sent there and nowhere else');
 }
});
