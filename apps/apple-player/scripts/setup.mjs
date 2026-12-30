// One-time setup for the helper: install the locked dependencies, fetch the pinned castLabs ECS build, verify every pin.
//   node scripts/setup.mjs
//   node scripts/setup.mjs --accept-new-manifest    (maintainers, after bumping the ECS tag: pins the new dist manifest)
//
// The castLabs git dependency has no postinstall hook, so install.js is run explicitly. Electron's install.js can be
// steered by the environment (mirror, remote checksums, cache, a pre-installed dist), so this script:
//   - removes every ELECTRON_* and electron_* variable from the environment it passes on, and forces a fresh download,
//   - deletes any existing dist/ and path.txt first, because install.js skips the download when they look valid,
//   - then checks the zip hash in castLabs' checksums.json against the pin and the whole unpacked dist/ against the
//     pinned manifest, which catches anything the download or an earlier install left behind.
import { spawnSync } from 'node:child_process';
import { createRequire } from 'node:module';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const require = createRequire(import.meta.url);
const pins = require('../lib/pins.js');
const { verifyDist, pinnedBuild } = require('../lib/dist-manifest.js');
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const build = pinnedBuild();
const acceptNew = process.argv.includes('--accept-new-manifest');

/** Environment for install.js: no ELECTRON_* or electron_* steering variables, no npm_config_electron*, and no cache. */
export function cleanInstallEnv(env) {
  const out = {};
  for (const [name, value] of Object.entries(env)) {
    const lower = name.toLowerCase();
    if (lower.startsWith('electron_') || lower.startsWith('npm_config_electron') || lower === 'npm_config_platform' || lower === 'npm_config_arch') continue;
    out[name] = value;
  }
  out.force_no_cache = 'true';
  return out;
}

function run(cmd, args, env = process.env) {
  // npm is a .cmd file on Windows and needs a shell; node itself must not go through one (spaces in its path).
  const needsShell = cmd === 'npm' && process.platform === 'win32';
  const r = spawnSync(cmd, args, { cwd: root, stdio: 'inherit', shell: needsShell, env });
  if (r.status !== 0) throw new Error(`${cmd} ${args.join(' ')} failed (${r.status})`);
}
const fail = (msg) => {
  console.error(`setup: ${msg}`);
  process.exit(1);
};

async function main() {
  const pkg = JSON.parse(fs.readFileSync(path.join(root, 'package.json'), 'utf8'));
  if (!String(pkg.devDependencies.electron).endsWith('#' + pins.ecsTag)) fail(`package.json does not pin ${pins.ecsTag}`);

  // Before the download, which would only be thrown away.
  if (acceptNew) (await import('./make-manifest.mjs')).refuseOtherMachines();
  run('npm', fs.existsSync(path.join(root, 'package-lock.json')) ? ['ci'] : ['install']);

  const lock = JSON.parse(fs.readFileSync(path.join(root, 'package-lock.json'), 'utf8'));
  const locked = JSON.stringify(lock.packages && lock.packages['node_modules/electron']);
  if (!locked || !locked.includes(pins.ecsCommit)) fail(`package-lock.json does not resolve to commit ${pins.ecsCommit}`);

  const electronDir = path.join(root, 'node_modules', 'electron');
  fs.rmSync(path.join(electronDir, 'dist'), { recursive: true, force: true });
  fs.rmSync(path.join(electronDir, 'path.txt'), { force: true });
  run(process.execPath, [path.join('node_modules', 'electron', 'install.js')], cleanInstallEnv(process.env));

  const version = JSON.parse(fs.readFileSync(path.join(electronDir, 'package.json'), 'utf8')).version;
  if (!version.startsWith(pins.electronVersion)) fail(`electron ${version}, expected ${pins.electronVersion}`);

  // install.js verifies the zip against checksums.json. Check that the file says what we pinned.
  const sums = JSON.parse(fs.readFileSync(path.join(electronDir, 'checksums.json'), 'utf8'));
  if (sums[build.zipName] !== build.zipSha256) fail(`checksums.json for ${build.zipName} differs from the pinned SHA-256`);

  if (acceptNew) {
    const { writeManifest } = await import('./make-manifest.mjs');
    const m = writeManifest();
    console.log(`setup: new dist manifest pinned: ${Object.keys(m.files).length} files, tree ${m.treeSha256}`);
    if (m.treeSha256 !== build.distTreeSha256) console.log(`setup: now set distTreeSha256 in lib/pins.js to ${m.treeSha256}`);
    return;
  }
  const manifest = JSON.parse(fs.readFileSync(path.join(root, 'lib', build.manifest), 'utf8'));
  if (manifest.platform !== `${process.platform}-${process.arch}`) fail(`the pinned manifest is for ${manifest.platform}, this machine is ${process.platform}-${process.arch}`);
  if (manifest.ecsTag !== pins.ecsTag || manifest.zipSha256 !== build.zipSha256 || manifest.treeSha256 !== build.distTreeSha256) {
    fail(`lib/${build.manifest} does not match the pins in lib/pins.js`);
  }
  const r = verifyDist(path.join(electronDir, 'dist'), manifest);
  if (!r.ok) {
    fail(`dist/ does not match the pinned manifest (missing ${r.missing.length}, extra ${r.extra.length}, changed ${r.mismatched.length}${r.error ? `, ${r.error}` : ''})`);
  }
  console.log(`setup: ECS ${pins.ecsTag} (Electron ${version}) ready. Zip pin and all ${r.checked} dist files verified (tree ${manifest.treeSha256}).`);
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().catch((e) => fail(e && e.message ? e.message : String(e)));
}
