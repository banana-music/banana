// Verify an unpacked Electron dist/ against the pinned manifest. Use it at setup and again at packaging.
//   node scripts/verify-dist.mjs [--dist <folder>] [--ignore <relative path>]...
// Exit code 0: every file present and byte-identical, nothing extra. 1: any difference. 2: bad arguments or no manifest.
import { createRequire } from 'node:module';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const require = createRequire(import.meta.url);
const pins = require('../lib/pins.js');
const { verifyDist, pinnedBuild } = require('../lib/dist-manifest.js');
const build = pinnedBuild();
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

export function loadManifest() {
  return JSON.parse(fs.readFileSync(path.join(root, 'lib', build.manifest), 'utf8'));
}

function main(argv) {
  let dist = path.join(root, 'node_modules', 'electron', 'dist');
  const ignore = [];
  for (let i = 0; i < argv.length; i++) {
    if (argv[i] === '--dist') dist = path.resolve(argv[++i] || '');
    else if (argv[i] === '--ignore') ignore.push(argv[++i] || '');
    else {
      console.error(`unknown argument ${argv[i]}`);
      return 2;
    }
  }
  let manifest;
  try {
    manifest = loadManifest();
  } catch (_) {
    console.error(`lib/${build.manifest} is missing or unreadable`);
    return 2;
  }
  if (manifest.platform !== `${process.platform}-${process.arch}`) {
    console.error(`manifest is for ${manifest.platform}, this machine is ${process.platform}-${process.arch}`);
    return 2;
  }
  if (manifest.ecsTag !== pins.ecsTag || manifest.zipSha256 !== build.zipSha256 || manifest.treeSha256 !== build.distTreeSha256) {
    console.error('manifest does not match the pins in lib/pins.js');
    return 1;
  }
  const r = verifyDist(dist, manifest, { ignore });
  if (r.ok) {
    console.log(`dist verified: ${r.checked} files, tree ${manifest.treeSha256}`);
    return 0;
  }
  console.error(`dist does not match the pinned manifest${r.error ? `: ${r.error}` : ''}`);
  for (const [label, list] of [['missing', r.missing], ['extra', r.extra], ['changed', r.mismatched], ['symlinks', r.symlinks]]) {
    if (list.length) console.error(`  ${label}: ${list.slice(0, 20).join(', ')}${list.length > 20 ? ` (+${list.length - 20} more)` : ''}`);
  }
  return 1;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) process.exit(main(process.argv.slice(2)));
