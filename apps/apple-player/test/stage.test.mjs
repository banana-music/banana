// The packaged layout of the helper: scripts/stage.mjs.
import test from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { createRequire } from 'node:module';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { APP_FILES, copyHelper, listHelper } from '../scripts/stage.mjs';

const require = createRequire(import.meta.url);
const { buildManifest } = require('../lib/dist-manifest.js');
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

function scratch(t, files) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'apple-stage-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  for (const [rel, text] of Object.entries(files)) {
    fs.mkdirSync(path.dirname(path.join(dir, rel)), { recursive: true });
    fs.writeFileSync(path.join(dir, rel), text);
  }
  return dir;
}

test('every file the helper loads is packaged, and no other', () => {
  const wanted = new Set(['package.json', 'preload.js', 'popup-preload.js']);
  const follow = (file) => {
    if (wanted.has(file)) return;
    wanted.add(file);
    const source = fs.readFileSync(path.join(root, file), 'utf8');
    for (const [, target] of source.matchAll(/require\('(\.[^']+)'\)/g)) {
      const next = path.posix.join(path.posix.dirname(file), target);
      follow(path.posix.extname(next) ? next : `${next}.js`);
    }
  };
  follow('main.js');
  for (const file of fs.readdirSync(path.join(root, 'web'))) wanted.add(`web/${file}`);
  assert.deepEqual([...APP_FILES].sort(), [...wanted].sort());
});

test('copy lays out the Electron build with the app beside it, and list names every file with its hash', (t) => {
  const dist = scratch(t, { 'electron.exe': 'exe', 'resources/default_app.asar': 'asar' });
  const target = path.join(scratch(t, {}), 'apple-player');
  copyHelper(target, dist, buildManifest(dist));
  const lines = listHelper(target).trimEnd().split('\n').map((line) => line.split(' '));
  assert.deepEqual(lines.map(([, file]) => file).sort(), ['electron.exe', 'resources/default_app.asar', ...APP_FILES.map((f) => `app/${f}`)].sort());
  assert.equal(lines.find(([, file]) => file === 'electron.exe')[0], createHash('sha256').update('exe').digest('hex'));
  assert.throws(() => copyHelper(target, dist, buildManifest(dist)), /already exists/);
});

test('a build that is not the pinned one, or that carries Apple or Widevine files, is not packaged', (t) => {
  const dist = scratch(t, { 'electron.exe': 'exe' });
  const manifest = buildManifest(dist);
  fs.writeFileSync(path.join(dist, 'electron.exe'), 'other');
  assert.throws(() => copyHelper(path.join(scratch(t, {}), 'out'), dist, manifest), /pinned manifest/);
  for (const foreign of ['app/web/musickit.js', 'WidevineCdm/manifest.json', 'widevinecdm.dll']) {
    const folder = scratch(t, { 'electron.exe': 'exe', 'app/main.js': 'x', [foreign]: 'x' });
    assert.throws(() => listHelper(folder), /must not be shipped/, foreign);
  }
  assert.throws(() => listHelper(scratch(t, { 'electron.exe': 'exe' })), /app\/main\.js is missing/);
});
