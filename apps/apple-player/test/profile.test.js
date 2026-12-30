'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const { spawnSync } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { openProfile } = require('../lib/profile');

const MAC = { platform: 'darwin' };
// Windows has no such modes, and a link needs a special right there.
const skip = process.platform === 'win32' && 'needs the file modes of a Mac';
const mode = (dir) => fs.statSync(dir).mode & 0o777;

function scratch(t) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'apple-profile-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  return dir;
}
function folder(dir) {
  fs.mkdirSync(dir);
  fs.chmodSync(dir, 0o755);
  return dir;
}

test('on a Mac a new profile folder is closed to other users', { skip }, (t) => {
  const dir = path.join(scratch(t), 'Banana', 'apple-player');
  assert.equal(openProfile(dir, MAC), true);
  assert.equal(mode(dir), 0o700);
});

test('on a Mac a profile folder from before is closed too and keeps its files', { skip }, (t) => {
  const dir = folder(path.join(scratch(t), 'apple-player'));
  fs.writeFileSync(path.join(dir, 'Cookies'), 'kept');
  assert.equal(openProfile(dir, MAC), true);
  assert.equal(mode(dir), 0o700);
  assert.equal(fs.readFileSync(path.join(dir, 'Cookies'), 'utf8'), 'kept');
});

test('on a Mac a link or a file in place of the profile folder is refused, and what a link leads to stays as it is', { skip }, (t) => {
  const root = scratch(t);
  const other = folder(path.join(root, 'other'));
  const link = path.join(root, 'link');
  fs.symlinkSync(other, link);
  assert.equal(openProfile(link, MAC), false);
  assert.equal(openProfile(`${link}/`, MAC), false);
  assert.equal(mode(other), 0o755);
  const file = path.join(root, 'file');
  fs.writeFileSync(file, '');
  assert.equal(openProfile(file, MAC), false);
});

/** Notes the calls. `chmodSync` fails as on a disk that has no such modes. */
function fakeFs() {
  const calls = [];
  return {
    calls,
    mkdirSync: (dir, options) => { calls.push(['mkdir', dir, options]); },
    lstatSync: () => { calls.push(['lstat']); return { isDirectory: () => true }; },
    chmodSync: () => { calls.push(['chmod']); throw Object.assign(new Error('not permitted'), { code: 'EPERM' }); },
  };
}

test('on a Mac a folder that cannot be closed is refused', () => {
  const files = fakeFs();
  assert.equal(openProfile('/data/apple-player', { ...MAC, fs: files }), false);
  assert.deepEqual(files.calls.map(([name]) => name), ['mkdir', 'lstat', 'chmod']);
});

test('on Windows the folder is only made, and an error stays an error', () => {
  const files = fakeFs();
  assert.equal(openProfile('C:\\data\\apple-player', { platform: 'win32', fs: files }), true);
  assert.deepEqual(files.calls, [['mkdir', 'C:\\data\\apple-player', { recursive: true }]]);
  files.mkdirSync = () => { throw Object.assign(new Error('no'), { code: 'EACCES' }); };
  assert.throws(() => openProfile('C:\\data\\apple-player', { platform: 'win32', fs: files }), { code: 'EACCES' });
});

/** Runs main.js with a stand-in for Electron that ends with code 42 once it is told of the profile folder. */
function startHelper(root, dir) {
  const standIn = path.join(root, 'electron.js');
  fs.writeFileSync(standIn, `
    const Module = require('node:module');
    const load = Module._load;
    const app = { setPath: (name, dir) => process.exit(name === 'userData' && dir === ${JSON.stringify(dir)} ? 42 : 43) };
    Module._load = (name, ...rest) => (name === 'electron' ? { app } : load(name, ...rest));
  `);
  const { status, stderr } = spawnSync(process.execPath, ['--require', standIn, path.join(__dirname, '..', 'main.js'), `--data-dir=${dir}`], { encoding: 'utf8' });
  return { status, stderr };
}

test('the helper gives Electron the folder only after it is closed, and ends with code 4 when it cannot close it', { skip: process.platform !== 'darwin' && 'only on a Mac' }, (t) => {
  const root = scratch(t);
  const old = folder(path.join(root, 'apple-player'));
  assert.deepEqual(startHelper(root, old), { status: 42, stderr: '' });
  assert.equal(mode(old), 0o700);

  const other = folder(path.join(root, 'other'));
  const link = path.join(root, 'link');
  fs.symlinkSync(other, link);
  const refused = startHelper(root, link);
  assert.equal(refused.status, 4);
  assert.equal(refused.stderr, 'apple-player: the data dir cannot be closed to other users\n', 'no path in it');
  assert.equal(mode(other), 0o755);
});
