// The packaged layout of the helper: scripts/stage.mjs.
import test from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { createRequire } from 'node:module';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { refuseOtherMachines } from '../scripts/make-manifest.mjs';
import { APP_FILES, MAC_CODE, MAC_PROGRAM, PROGRAM, brandHelper, brandMacHelper, copyHelper, listHelper, listMacHelper } from '../scripts/stage.mjs';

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

test('Banana looks for the helper where the packaging puts it', () => {
  const rust = (file) => fs.readFileSync(path.join(root, '..', '..', 'crates', file), 'utf8');
  const integrity = rust('banana-apple/src/integrity.rs');
  assert.deepEqual([...integrity.matchAll(/pub const PROGRAM: &str = "([^"]+)";/g)].map((m) => m[1]), [PROGRAM, MAC_PROGRAM]);
  assert.deepEqual([...rust('banana-desktop/src/apple/locate.rs').matchAll(/^        app: "([^"]+)",/gm)].map((m) => m[1]), [MAC_CODE, 'app']);
  // The file it reads on a thread of its own is a pinned one.
  const [, largest] = /const LARGEST: &str = "BananaMusicPlayer\.app\/([^"]+)";/.exec(integrity);
  assert.ok(require('../lib/dist-manifest-darwin-arm64.json').files[`Electron.app/${largest}`]);
});

const sha256 = (text) => createHash('sha256').update(text).digest('hex');
const pinned = { rceditSha256: sha256('tool'), electronExeSha256: sha256('exe') };

test('copy, brand and list lay out the renamed Electron build with the app beside it and name every file with its hash', (t) => {
  const dist = scratch(t, { 'electron.exe': 'exe', 'resources/default_app.asar': 'asar' });
  const target = path.join(scratch(t, {}), 'apple-player');
  copyHelper(target, dist, buildManifest(dist));
  assert.throws(() => listHelper(target), /BananaMusicPlayer\.exe is missing/, 'an unbranded folder is not packaged');
  const rcedit = path.join(scratch(t, { 'rcedit.exe': 'tool' }), 'rcedit.exe');
  brandHelper(target, rcedit, { pinned, run: (_, [exe]) => (fs.writeFileSync(exe, 'branded'), { status: 0 }) });
  const lines = listHelper(target).trimEnd().split('\n').map((line) => line.split(' '));
  assert.deepEqual(lines.map(([, file]) => file).sort(), [PROGRAM, 'resources/default_app.asar', ...APP_FILES.map((f) => `app/${f}`)].sort());
  assert.equal(lines.find(([, file]) => file === PROGRAM)[0], sha256('branded'));
  assert.throws(() => copyHelper(target, dist, buildManifest(dist)), /already exists/);
});

test('only the pinned program is branded, only by the pinned rcedit, and a failure leaves no renamed program', (t) => {
  const rcedit = path.join(scratch(t, { 'rcedit.exe': 'tool' }), 'rcedit.exe');
  const folder = scratch(t, { 'electron.exe': 'exe' });
  let runs = 0;
  const run = () => (runs++, { status: 1 });
  assert.throws(() => brandHelper(folder, rcedit, { run, pinned: { ...pinned, rceditSha256: sha256('x') } }), /rcedit is not the pinned one/);
  assert.throws(() => brandHelper(folder, rcedit, { run, pinned: { ...pinned, electronExeSha256: sha256('x') } }), /electron\.exe is not the pinned one/);
  assert.equal(runs, 0, 'nothing runs before both files are checked');
  assert.throws(() => brandHelper(folder, rcedit, { run, pinned }), /rcedit failed \(1\)/);
  assert.deepEqual(fs.readdirSync(folder), ['electron.exe']);
});

test('a build that is not the pinned one, or that carries Apple or Widevine files, is not packaged', (t) => {
  const dist = scratch(t, { 'electron.exe': 'exe' });
  const manifest = buildManifest(dist);
  fs.writeFileSync(path.join(dist, 'electron.exe'), 'other');
  assert.throws(() => copyHelper(path.join(scratch(t, {}), 'out'), dist, manifest), /pinned manifest/);
  for (const foreign of ['app/web/musickit.js', 'WidevineCdm/manifest.json', 'widevinecdm.dll']) {
    const folder = scratch(t, { [PROGRAM]: 'exe', 'app/main.js': 'x', [foreign]: 'x' });
    assert.throws(() => listHelper(folder), /must not be shipped/, foreign);
  }
  assert.throws(() => listHelper(scratch(t, { [PROGRAM]: 'exe' })), /app\/main\.js is missing/);
});

test('on a Mac the helper is one app with everything inside, and the list names its links', { skip: process.platform === 'win32' && 'Windows refuses links on an ordinary account' }, (t) => {
  const kinds = ['', ' (GPU)', ' (Plugin)', ' (Renderer)'];
  const frameworks = 'Electron.app/Contents/Frameworks';
  const dist = scratch(t, {
    LICENSE: 'licence', version: '45',
    'Electron.app/Contents/Info.plist': 'plist', 'Electron.app/Contents/MacOS/Electron': 'exe',
    'Electron.app/Contents/Resources/electron.icns': 'old', 'Electron.app/Contents/Resources/default_app.asar': 'asar',
    [`${frameworks}/Electron Framework.framework/Versions/A/Electron Framework`]: 'code',
    ...Object.fromEntries(kinds.flatMap((kind) => [[`${frameworks}/Electron Helper${kind}.app/Contents/Info.plist`, 'plist'], [`${frameworks}/Electron Helper${kind}.app/Contents/MacOS/Electron Helper${kind}`, 'small']])),
  });
  const framework = path.join(dist, frameworks, 'Electron Framework.framework');
  fs.symlinkSync('A', path.join(framework, 'Versions', 'Current'));
  fs.symlinkSync('Versions/Current/Electron Framework', path.join(framework, 'Electron Framework'));
  const manifest = { platform: 'darwin-arm64', ...buildManifest(dist, { withLinks: true }) };
  const target = path.join(scratch(t, {}), 'apple-player');
  copyHelper(target, dist, manifest);
  assert.deepEqual(fs.readdirSync(target), ['Electron.app'], 'codesign refuses a loose file here');
  assert.throws(() => listMacHelper(target, manifest), /contains links/, 'an unbranded app is not packaged');

  const icon = path.join(scratch(t, { 'Banana.icns': 'icon' }), 'Banana.icns');
  const program = path.join(target, 'Electron.app', 'Contents', 'MacOS', 'Electron');
  const run = () => assert.fail('nothing runs before the program is checked');
  assert.throws(() => brandMacHelper(target, icon, { files: { 'Electron.app/Contents/MacOS/Electron': sha256('x') } }, { run }), /not the pinned one/);
  assert.equal(fs.readFileSync(program, 'utf8'), 'exe');
  const told = {};
  brandMacHelper(target, icon, manifest, {
    run: (tool, [replace, key, type, value, file]) => {
      assert.deepEqual([tool, replace, type, fs.existsSync(file)], ['/usr/bin/plutil', '-replace', key === 'LSUIElement' ? '-bool' : '-string', true]);
      const bundle = path.basename(path.dirname(path.dirname(file)));
      told[bundle] = { ...told[bundle], [key]: value };
      return { status: 0 };
    },
  });
  const id = 'io.github.banana-music.banana.player';
  assert.deepEqual(told, {
    ...Object.fromEntries(kinds.map((kind) => [`Banana Music Player Helper${kind}.app`, { CFBundleName: `Banana Music Player Helper${kind}`, CFBundleIdentifier: `${id}.helper` }])),
    'Electron.app': { CFBundleName: 'Banana Music Player', CFBundleDisplayName: 'Banana Music Player', CFBundleExecutable: 'BananaMusicPlayer', CFBundleIdentifier: id, CFBundleIconFile: 'Banana.icns', LSUIElement: 'true' },
  });

  const contents = 'BananaMusicPlayer.app/Contents';
  const lines = listMacHelper(target, manifest).trimEnd().split('\n');
  const files = lines.filter((line) => !line.startsWith('link ')).map((line) => line.slice(65));
  assert.deepEqual(files.sort(), [
    `${contents}/Info.plist`, `${contents}/MacOS/BananaMusicPlayer`,
    ...['LICENSE', 'version', 'Banana.icns', 'default_app.asar', ...APP_FILES.map((file) => `app/${file}`)].map((file) => `${contents}/Resources/${file}`),
    `${contents}/Frameworks/Electron Framework.framework/Versions/A/Electron Framework`,
    ...kinds.flatMap((kind) => ['Info.plist', `MacOS/Banana Music Player Helper${kind}`].map((file) => `${contents}/Frameworks/Banana Music Player Helper${kind}.app/Contents/${file}`)),
  ].sort());
  assert.deepEqual(lines.slice(files.length), [
    `link ${contents}/Frameworks/Electron Framework.framework/Electron Framework\tVersions/Current/Electron Framework`,
    `link ${contents}/Frameworks/Electron Framework.framework/Versions/Current\tA`,
  ]);
  const link = path.join(target, contents, 'Frameworks', 'Electron Framework.framework', 'Electron Framework');
  fs.rmSync(link);
  assert.throws(() => listMacHelper(target, manifest), /lacks links/);
  fs.symlinkSync('/tmp', link);
  assert.throws(() => listMacHelper(target, manifest), /contains links/);
});

test('only the two machines with a manifest may write one', () => {
  for (const machine of ['win32-x64', 'darwin-arm64']) refuseOtherMachines(machine);
  for (const machine of ['darwin-x64', 'win32-arm64', 'linux-x64']) assert.throws(() => refuseOtherMachines(machine), /has no manifest/);
});
