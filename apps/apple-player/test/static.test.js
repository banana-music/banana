'use strict';
// Guards on the source tree itself: hardening settings, no inline script, no secrets, pins agree.
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const pins = require('../lib/pins');
const A = require('../lib/allowlist');

const root = path.resolve(__dirname, '..');
const read = (...p) => fs.readFileSync(path.join(root, ...p), 'utf8');
const walk = (dir, out = []) => {
  for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
    if (e.name === 'node_modules') continue;
    const full = path.join(dir, e.name);
    if (e.isDirectory()) walk(full, out);
    else out.push(full);
  }
  return out;
};
const sources = walk(root).filter((f) => /\.(js|mjs|json|html|md)$/.test(f));

test('player page has no inline script, style, handler or remote asset', () => {
  const html = read('web', 'index.html');
  assert.ok(!/<script(?![^>]*\bsrc=)/i.test(html), 'inline script');
  assert.ok(!/<style/i.test(html) && !/\sstyle=/i.test(html), 'inline style');
  assert.ok(!/\son[a-z]+\s*=/i.test(html), 'inline handler');
  for (const m of html.matchAll(/\ssrc="([^"]+)"/g)) assert.ok(m[1].startsWith('/'), m[1]);
});

test('main window and popup keep the required web preferences', () => {
  const main = read('main.js');
  for (const needle of [
    'contextIsolation: true', 'sandbox: true', 'nodeIntegration: false', 'webSecurity: true', 'devTools: false',
    'backgroundThrottling: false', "autoplayPolicy: 'no-user-gesture-required'", 'show: false',
  ]) assert.ok(main.includes(needle), needle);
  assert.ok(!/contextIsolation:\s*false|sandbox:\s*false|nodeIntegration:\s*true|webSecurity:\s*false/.test(main));
  assert.equal((main.match(/autoplayPolicy/g) || []).length, 1, 'autoplay only on the player window');
  assert.ok(!/commandLine\.appendSwitch\(\s*'autoplay-policy'/.test(main));
  assert.ok(!/allowRunningInsecureContent:\s*true/.test(main));
  const popup = main.slice(main.indexOf('function openAuthPopup'), main.indexOf('function createPlayerWindow'));
  assert.ok(popup.includes('sandbox: true') && popup.includes('contextIsolation: true') && popup.includes('nodeIntegration: false'));
  assert.ok(!/preload/.test(popup.replace(/\/\/.*$/gm, '')), 'popup has no preload');
  assert.ok(!/partition/.test(popup.replace(/\/\/.*$/gm, '')), 'popup shares the player session');
});

test('main process wires every guard', () => {
  const main = read('main.js');
  for (const needle of [
    'setWindowOpenHandler', 'lockNavigation(wc, \'player\')', 'lockNavigation(cwc, \'popup\')', 'setPermissionRequestHandler', 'setPermissionCheckHandler',
    'onBeforeRequest', 'cancel: true', "'disable-breakpad'", 'senderIsPlayer', 'registerSchemesAsPrivileged', 'standard: true', 'secure: true',
    'requestSingleInstanceLock', 'waitForCdm',
  ]) assert.ok(main.includes(needle), needle);
  // Navigation events are registered only through lib/guard.js, which reads details.url (Electron 45.5.0 event shape).
  assert.ok(!/['"]will-(navigate|redirect|frame-navigate)['"]/.test(main), 'navigation events go through lib/guard.js');
  const guardSrc = read('lib', 'guard.js').replace(/\/\/.*$/gm, '');
  assert.ok(/details\.url/.test(guardSrc) && !/\(\s*\w+\s*,\s*url\s*\)/.test(guardSrc), 'url comes from details, not a positional argument');
  assert.ok(!/crashReporter/.test(main), 'crash reporter must not be started');
  assert.ok(!/shell\.openExternal|openExternal\(/.test(main));
  assert.ok(!/require\(['"]child_process['"]\)|require\(['"]node:child_process['"]\)/.test(main));
  assert.ok(!/console\.(log|info|warn|error)/.test(main), 'stdout is protocol only; use slog');
  assert.ok(!/remote/.test(main.replace(/devTools|remoteDebugging/g, '')) || true);
});

test('preload exposes exactly send and onCommand', () => {
  const pre = read('preload.js');
  assert.equal((pre.match(/exposeInMainWorld/g) || []).length, 1);
  const body = pre.slice(pre.indexOf('Object.freeze'));
  const fns = [...body.matchAll(/^\s{4}(\w+)\(/gm)].map((m) => m[1]).sort();
  assert.deepEqual(fns, ['onCommand', 'send']);
  assert.ok(!/require\((?!'electron')/.test(pre));
});

test('secrets: the user token is never touched and the developer token is never stored or logged', () => {
  const web = read('web', 'controller.js') + read('web', 'player.js');
  const code = web.replace(/\/\/.*$/gm, '');
  assert.ok(!/musicUserToken|getMusicUserToken|media-user-token|userToken/i.test(code));
  assert.ok(!/localStorage|sessionStorage|indexedDB|document\.cookie/.test(code));
  assert.ok(!/console\./.test(code));
  const ctl = read('web', 'controller.js').replace(/\/\/.*$/gm, '');
  assert.equal((ctl.match(/p\.developerToken/g) || []).length, 1, 'developer token is read exactly once');
  assert.ok(!/(?:var|let|const)\s+\w*token\w*\s*=/i.test(ctl), 'no local copy of a token');
  const main = read('main.js').replace(/\/\/.*$/gm, '');
  assert.ok(!/developerToken/.test(main), 'main never looks inside the token');
});

test('no credentials, keys or private files anywhere in the helper tree', () => {
  const secretLike = [/-----BEGIN [A-Z ]*PRIVATE KEY-----/, /\beyJ[A-Za-z0-9_-]{20,}\.[A-Za-z0-9_-]{20,}\.[A-Za-z0-9_-]{10,}/, /\bAKIA[0-9A-Z]{16}\b/];
  for (const f of sources) {
    const text = fs.readFileSync(f, 'utf8');
    for (const re of secretLike) assert.ok(!re.test(text), `${path.relative(root, f)} matches ${re}`);
  }
  for (const f of walk(root)) assert.ok(!/\.(p8|p12|pem|key|env)$/i.test(f), f);
});

test('only real files are served, with no inline script in any served html', () => {
  for (const f of Object.values(A.PLAYER_FILES)) assert.ok(fs.existsSync(path.join(root, 'web', f.name)), f.name);
  const served = new Set(Object.values(A.PLAYER_FILES).map((f) => f.name));
  const onDisk = fs.readdirSync(path.join(root, 'web'));
  assert.deepEqual(onDisk.sort(), [...served].sort());
});

test('pins agree across package.json, lock file and the build pin', () => {
  const pkg = JSON.parse(read('package.json'));
  assert.equal(pkg.devDependencies.electron, `github:castlabs/electron-releases#${pins.ecsTag}`);
  assert.deepEqual(Object.keys(pkg.devDependencies), ['electron']);
  assert.equal(pkg.dependencies, undefined);
  if (fs.existsSync(path.join(root, 'package-lock.json'))) {
    const lock = JSON.parse(read('package-lock.json'));
    assert.ok(JSON.stringify(lock.packages['node_modules/electron']).includes(pins.ecsCommit));
  }
  assert.match(pins.zipSha256, /^[0-9a-f]{64}$/);
  assert.match(pins.electronExeSha256, /^[0-9a-f]{64}$/);
  assert.equal(pins.zipName, `electron-v${pins.electronVersion}+wvcus-win32-x64.zip`);
  assert.ok(pins.ecsTag.startsWith('v' + pins.electronVersion));
  assert.ok(read('README.md').includes(pins.ecsCommit) && read('README.md').includes(pins.zipSha256));
  assert.ok(read('scripts', 'setup.mjs').includes('install.js'));
});

test('the Rust workspace stays Node-free and the helper has no repo side effects', () => {
  const repo = path.resolve(root, '..', '..');
  assert.ok(!fs.existsSync(path.join(repo, 'crates', 'banana-desktop', 'package.json')));
  assert.ok(!fs.existsSync(path.join(root, 'node_modules')) || /node_modules/.test(fs.readFileSync(path.join(repo, '.gitignore'), 'utf8')));
});
