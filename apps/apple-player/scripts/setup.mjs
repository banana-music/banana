// One-time setup for the helper: install the locked dependencies, fetch the pinned castLabs ECS build, verify the pins.
//   node scripts/setup.mjs
// The castLabs git dependency has no postinstall hook, so install.js is run explicitly.
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { createRequire } from 'node:module';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const require = createRequire(import.meta.url);
const pins = require('../lib/pins.js');
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

function run(cmd, args) {
  // npm is a .cmd file on Windows and needs a shell; node itself must not go through one (spaces in its path).
  const needsShell = cmd === 'npm' && process.platform === 'win32';
  const r = spawnSync(cmd, args, { cwd: root, stdio: 'inherit', shell: needsShell });
  if (r.status !== 0) throw new Error(`${cmd} ${args.join(' ')} failed (${r.status})`);
}
const fail = (msg) => {
  console.error(`setup: ${msg}`);
  process.exit(1);
};

const pkg = JSON.parse(fs.readFileSync(path.join(root, 'package.json'), 'utf8'));
if (!String(pkg.devDependencies.electron).endsWith('#' + pins.ecsTag)) fail(`package.json does not pin ${pins.ecsTag}`);

run('npm', fs.existsSync(path.join(root, 'package-lock.json')) ? ['ci'] : ['install']);

const lock = JSON.parse(fs.readFileSync(path.join(root, 'package-lock.json'), 'utf8'));
const locked = JSON.stringify(lock.packages && lock.packages['node_modules/electron']);
if (!locked || !locked.includes(pins.ecsCommit)) fail(`package-lock.json does not resolve to commit ${pins.ecsCommit}`);

run(process.execPath, [path.join('node_modules', 'electron', 'install.js')]);

const electronDir = path.join(root, 'node_modules', 'electron');
const version = JSON.parse(fs.readFileSync(path.join(electronDir, 'package.json'), 'utf8')).version;
if (!version.startsWith(pins.electronVersion)) fail(`electron ${version}, expected ${pins.electronVersion}`);

// install.js already verifies the zip against castLabs' checksums.json. Check that the file says what we pinned.
const sums = JSON.parse(fs.readFileSync(path.join(electronDir, 'checksums.json'), 'utf8'));
if (sums[pins.zipName] !== pins.zipSha256) fail(`checksums.json for ${pins.zipName} differs from the pinned SHA-256`);

if (process.platform === 'win32' && process.arch === 'x64') {
  const exe = path.join(electronDir, 'dist', 'electron.exe');
  const digest = createHash('sha256').update(fs.readFileSync(exe)).digest('hex');
  if (digest !== pins.electronExeSha256) fail(`electron.exe SHA-256 ${digest} differs from the pin`);
}
console.log(`setup: ECS ${pins.ecsTag} (Electron ${version}) ready, pins verified.`);
