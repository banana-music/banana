// Maintainers only: pin the manifest of the unpacked dist/ after bumping the ECS tag.
//   1. update lib/pins.js (tag, version, commit, zip name and SHA-256) and package.json
//   2. node scripts/setup.mjs --accept-new-manifest   (downloads fresh, checks the zip against checksums.json, writes the manifest)
// Each run writes the manifest of the machine it runs on, so a new tag needs one on Windows and one on a Mac with Apple silicon.
// The manifest is only written when the zip hash in castLabs' own checksums.json equals the pinned zip hash.
import { createRequire } from 'node:module';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const require = createRequire(import.meta.url);
const pins = require('../lib/pins.js');
const { buildManifest, pinnedBuild } = require('../lib/dist-manifest.js');
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

/** Only supported builds may write a manifest, so the Mac list can't overwrite the Windows list. */
export function refuseOtherMachines(machine = `${process.platform}-${process.arch}`) {
  if (!['win32-x64', 'darwin-arm64'].includes(machine)) throw new Error(`${machine} has no manifest: run this on win32-x64 or darwin-arm64`);
}

export function writeManifest() {
  refuseOtherMachines();
  const build = pinnedBuild();
  const electronDir = path.join(root, 'node_modules', 'electron');
  const sums = JSON.parse(fs.readFileSync(path.join(electronDir, 'checksums.json'), 'utf8'));
  if (sums[build.zipName] !== build.zipSha256) throw new Error('checksums.json does not match the pinned zip SHA-256: refusing to pin');
  const built = buildManifest(path.join(electronDir, 'dist'), { withLinks: process.platform === 'darwin' });
  if (process.platform === 'win32' && process.arch === 'x64' && built.files['electron.exe'] !== pins.electronExeSha256) {
    throw new Error('electron.exe differs from the pinned SHA-256: refusing to pin');
  }
  const manifest = {
    platform: `${process.platform}-${process.arch}`,
    ecsTag: pins.ecsTag,
    zipSha256: build.zipSha256,
    ...built,
  };
  fs.writeFileSync(path.join(root, 'lib', build.manifest), JSON.stringify(manifest, null, 1) + '\n');
  return manifest;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const m = writeManifest();
  console.log(`manifest written: ${Object.keys(m.files).length} files, tree ${m.treeSha256}`);
}
