// Maintainers only: pin the manifest of the unpacked dist/ after bumping the ECS tag.
//   1. update lib/pins.js (tag, version, commit, zip name and SHA-256) and package.json
//   2. node scripts/setup.mjs --accept-new-manifest   (downloads fresh, checks the zip against checksums.json, writes the manifest)
// The manifest is only written when the zip hash in castLabs' own checksums.json equals the pinned zip hash.
import { createRequire } from 'node:module';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const require = createRequire(import.meta.url);
const pins = require('../lib/pins.js');
const { buildManifest } = require('../lib/dist-manifest.js');
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

export function writeManifest() {
  const electronDir = path.join(root, 'node_modules', 'electron');
  const sums = JSON.parse(fs.readFileSync(path.join(electronDir, 'checksums.json'), 'utf8'));
  if (sums[pins.zipName] !== pins.zipSha256) throw new Error('checksums.json does not match the pinned zip SHA-256: refusing to pin');
  const built = buildManifest(path.join(electronDir, 'dist'));
  if (process.platform === 'win32' && process.arch === 'x64' && built.files['electron.exe'] !== pins.electronExeSha256) {
    throw new Error('electron.exe differs from the pinned SHA-256: refusing to pin');
  }
  const manifest = {
    platform: `${process.platform}-${process.arch}`,
    ecsTag: pins.ecsTag,
    zipSha256: pins.zipSha256,
    ...built,
  };
  fs.writeFileSync(path.join(root, 'lib', 'dist-manifest.json'), JSON.stringify(manifest, null, 1) + '\n');
  return manifest;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const m = writeManifest();
  console.log(`manifest written: ${Object.keys(m.files).length} files, tree ${m.treeSha256}`);
}
