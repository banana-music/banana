// Packaging: lay out the helper the way an installed Banana expects it, and list its files for the check at startup.
//   node scripts/stage.mjs copy <folder>         the verified Electron build in <folder>, this app in <folder>/app
//   node scripts/stage.mjs brand <folder> <rcedit>  electron.exe in <folder> becomes BananaMusicPlayer.exe, with that name and icon
//   node scripts/stage.mjs list <folder> <file>  one "<sha256> <path>" line per file, which Banana is then built with
// On a Mac the app goes inside Electron.app, and `brand` takes Banana's icon instead of rcedit and makes it BananaMusicPlayer.app.
// castLabs' signature (EVS) is a file in that app, so there it comes before the code signature. On Windows it comes after.
// Sign between the last two steps: signing changes files, and the list must describe what ships. See docs/windows-installer.md.
import { spawnSync } from 'node:child_process';
import { createRequire } from 'node:module';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const require = createRequire(import.meta.url);
const { sha256File, listFiles, compareLinks, verifyDist, pinnedBuild } = require('../lib/dist-manifest.js');
const pins = require('../lib/pins.js');
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

/** What the helper needs to run, and nothing else: no tests, scripts, node_modules or developer notes. */
export const APP_FILES = [
  'main.js', 'preload.js', 'popup-preload.js', 'package.json',
  'lib/allowlist.js', 'lib/cdm.js', 'lib/guard.js', 'lib/ndjson.js', 'lib/profile.js', 'lib/protocol.js', 'lib/ratelimit.js', 'lib/switches.js', 'lib/webtoken.js',
  'web/controller.js', 'web/equalizer.js', 'web/index.html', 'web/output.js', 'web/player.js',
];
/** The packaged program. `PROGRAM` in crates/banana-apple/src/integrity.rs is the same name. */
export const PROGRAM = 'BananaMusicPlayer.exe';
const PROGRAM_NAME = 'Banana Music Player';
const MAC_APP = 'BananaMusicPlayer.app';
/** The same on a Mac, and where this app is in there. crates/banana-desktop/src/apple/locate.rs looks for both. */
export const MAC_PROGRAM = `${MAC_APP}/Contents/MacOS/BananaMusicPlayer`;
export const MAC_CODE = `${MAC_APP}/Contents/Resources/app`;
const MAC_IDENTIFIER = 'io.github.banana-music.banana.player';
const ICON = path.join(root, '..', '..', 'assets', 'brand', 'app-icons', 'windows', 'icon-yellow.ico');
/** Apple's script and Google's Widevine component load at runtime from their owners. Neither may be shipped. */
const NOT_OURS = /musickit|widevine/i;

function refuseForeign(folder, links) {
  const { files, symlinks } = listFiles(folder);
  const { wrong, missing } = compareLinks(folder, symlinks, links);
  if (wrong.length) throw new Error(`the helper folder contains links: ${wrong.join(', ')}`);
  if (missing.length) throw new Error(`the helper folder lacks links: ${missing.join(', ')}`);
  const foreign = files.filter((file) => NOT_OURS.test(file));
  if (foreign.length) throw new Error(`these files must not be shipped: ${foreign.join(', ')}`);
  return files;
}

export function copyHelper(target, dist, manifest) {
  if (fs.existsSync(target)) throw new Error(`${target} already exists`);
  const mac = manifest.platform === 'darwin-arm64';
  // Without verbatimSymlinks, Node makes every link point into `dist`.
  fs.cpSync(dist, target, { recursive: true, verbatimSymlinks: true });
  // Checked after the copy, so what was verified is what gets packaged.
  const result = verifyDist(target, manifest);
  if (!result.ok) throw new Error(`the Electron build does not match the pinned manifest${result.error ? `: ${result.error}` : ''}`);
  const resources = path.join(target, 'Electron.app', 'Contents', 'Resources');
  if (mac) {
    // codesign takes only signed programs in the folder of Banana.app that this one goes in, so Electron's notices move inside.
    for (const entry of fs.readdirSync(target)) if (entry !== 'Electron.app') fs.renameSync(path.join(target, entry), path.join(resources, entry));
  }
  for (const file of APP_FILES) {
    const to = path.join(mac ? resources : target, 'app', ...file.split('/'));
    fs.mkdirSync(path.dirname(to), { recursive: true });
    fs.copyFileSync(path.join(root, ...file.split('/')), to);
  }
  refuseForeign(target, manifest.links);
}

/** Task Manager and Windows' own messages read the name and icon from the file. Its version and Electron's copyright stay. */
export function brandHelper(folder, rcedit, { pinned = pins, run = spawnSync } = {}) {
  const electron = path.join(folder, 'electron.exe');
  if (sha256File(rcedit) !== pinned.rceditSha256) throw new Error('rcedit is not the pinned one');
  if (sha256File(electron) !== pinned.electronExeSha256) throw new Error('electron.exe is not the pinned one');
  const text = { FileDescription: PROGRAM_NAME, ProductName: PROGRAM_NAME, InternalName: PROGRAM, OriginalFilename: PROGRAM };
  const strings = Object.entries(text).flatMap(([name, value]) => ['--set-version-string', name, value]);
  const { status, error } = run(rcedit, [electron, '--set-icon', ICON, ...strings], { stdio: 'inherit' });
  if (status !== 0) throw new Error(`rcedit failed (${error ? error.message : status})`);
  fs.renameSync(electron, path.join(folder, PROGRAM));
}

/**
 * The same for a Mac: Activity Monitor reads the names from the app and from the four small ones inside, which Electron looks for
 * under the app's own name. "Electron Framework" keeps its name, because castLabs signs that file and Electron finds it by it.
 */
export function brandMacHelper(folder, icon, manifest, { run = spawnSync } = {}) {
  const contents = path.join(folder, 'Electron.app', 'Contents');
  const electron = path.join(contents, 'MacOS', 'Electron');
  if (sha256File(electron) !== manifest.files['Electron.app/Contents/MacOS/Electron']) throw new Error('Electron is not the pinned one');
  const describe = (inside, values) => {
    for (const [key, value] of Object.entries(values)) {
      const { status, error } = run('/usr/bin/plutil', ['-replace', key, value === true ? '-bool' : '-string', String(value), path.join(inside, 'Info.plist')], { stdio: 'inherit' });
      if (status !== 0) throw new Error(`plutil failed (${error ? error.message : status})`);
    }
  };
  for (const kind of ['', ' (GPU)', ' (Plugin)', ' (Renderer)']) {
    const [from, to] = ['Electron', PROGRAM_NAME].map((name) => `${name} Helper${kind}`);
    const inside = path.join(contents, 'Frameworks', `${to}.app`, 'Contents');
    fs.renameSync(path.join(contents, 'Frameworks', `${from}.app`), path.dirname(inside));
    fs.renameSync(path.join(inside, 'MacOS', from), path.join(inside, 'MacOS', to));
    describe(inside, { CFBundleName: to, CFBundleIdentifier: `${MAC_IDENTIFIER}.helper` });
  }
  const program = path.basename(MAC_PROGRAM);
  fs.renameSync(electron, path.join(contents, 'MacOS', program));
  fs.rmSync(path.join(contents, 'Resources', 'electron.icns'));
  fs.copyFileSync(icon, path.join(contents, 'Resources', 'Banana.icns'));
  describe(contents, {
    CFBundleName: PROGRAM_NAME, CFBundleDisplayName: PROGRAM_NAME, CFBundleExecutable: program, CFBundleIdentifier: MAC_IDENTIFIER, CFBundleIconFile: 'Banana.icns',
    LSUIElement: true, // no icon in the Dock, not even while it starts
  });
  fs.renameSync(path.dirname(contents), path.join(folder, MAC_APP));
}

/** The list for a Mac: after the files, one "link <path><tab><target>" line per link. */
export function listMacHelper(folder, manifest) {
  const links = Object.fromEntries(Object.entries(manifest.links).map(([rel, to]) => [rel.replace(/^Electron\.app\//, `${MAC_APP}/`), to]));
  const needed = [MAC_PROGRAM, `${MAC_CODE}/main.js`];
  return listHelper(folder, { needed, links }) + Object.keys(links).sort().map((rel) => `link ${rel}\t${links[rel]}\n`).join('');
}

export function listHelper(folder, { needed = [PROGRAM, 'app/main.js'], links } = {}) {
  const files = refuseForeign(folder, links);
  for (const file of needed) if (!files.includes(file)) throw new Error(`${file} is missing`);
  return files.map((file) => `${sha256File(path.join(folder, ...file.split('/')))} ${file}\n`).join('');
}

function main([step, folder, out]) {
  const manifest = JSON.parse(fs.readFileSync(path.join(root, 'lib', pinnedBuild().manifest), 'utf8'));
  const mac = manifest.platform === 'darwin-arm64';
  if (step === 'copy' && folder && !out) {
    copyHelper(path.resolve(folder), path.join(root, 'node_modules', 'electron', 'dist'), manifest);
  } else if (mac && step === 'brand' && folder && out) brandMacHelper(path.resolve(folder), path.resolve(out), manifest);
  else if (mac && step === 'list' && folder && out) fs.writeFileSync(out, listMacHelper(path.resolve(folder), manifest));
  else if (step === 'brand' && folder && out) brandHelper(path.resolve(folder), path.resolve(out));
  else if (step === 'list' && folder && out) fs.writeFileSync(out, listHelper(path.resolve(folder)));
  else throw new Error('usage: stage.mjs copy <folder> | brand <folder> <rcedit, or the icon on a Mac> | list <folder> <file>');
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    main(process.argv.slice(2));
  } catch (e) {
    console.error(`stage: ${e.message}`);
    process.exit(1);
  }
}
