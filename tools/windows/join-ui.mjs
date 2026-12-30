// Joins the page's code files into one for the installer and the Mac app. The web view keeps memory for every file it loads: with
// about 180 of them Home takes about 10 MB more on Windows. Only package.ps1 and tools/macos/package.sh run this. The files in ui/
// stay as they are, and development builds and tests read those. See docs/windows-installer.md.
//   node tools/windows/join-ui.mjs <esbuild> <folder for the joined page> [js/router.js ...]
// Page files named at the end keep an address too. Only a test copy needs that, for a check that asks the page about itself.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

export const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
/** The scripts that Banana adds to its page. They load some of the page's files by address, once the page is there. */
const ADDED = ['crates/banana-desktop/assets/account/account.js', 'crates/banana-desktop/assets/listen/panel.js'];
/** Banana writes these at every start (listener.rs, themes.rs), so they stay files of their own. */
export const WRITTEN = ['js/saved.js', 'js/installedThemes.js'];
export const START = 'js/main.js';

/** How a script asks for a file by its whole address, which a Mac needs. Each file is then named in `page("/js/state.js")`. */
const WHOLE = 'const page = (path) => import(origin + path);';

/** The page's files that `scripts` load by address: `import("/js/state.js")`, or `page("/js/state.js")` in a script with `WHOLE`. */
export function namedFiles(scripts) {
  const calls = scripts.flatMap((text) => text.replace(WHOLE, '').match(text.includes(WHOLE) ? /\b(?:import|page)\s*\([^)]*\)/g : /\bimport\s*\([^)]*\)/g) ?? []);
  const named = calls.map((call) => /^(?:import|page)\s*\("\/(js\/[\w./-]+\.js)"\)$/.exec(call)?.[1]);
  if (named.includes(undefined)) throw new Error(`Not the address of a page file: ${calls[named.indexOf(undefined)]}`);
  return [...new Set(named)].sort();
}

/** A name of its own in the joined file for each name a page file exports. */
const joinedName = (file, name) => `${file.slice(3, -3).replace(/\W/g, '_')}$${name}`;
const from = (file, to) => {
  const way = path.posix.relative(path.posix.dirname(file), to);
  return way.startsWith('.') ? way : `./${way}`;
};

/** Every name that others may ask for, under its joined name. `names` is file -> exported names. */
export const allNames = (names, address = (file) => from(START, file)) => Object.entries(names).map(([file, exported]) => `export { ${exported.map((name) => `${name} as ${joinedName(file, name)}`).join(', ')} } from ${JSON.stringify(address(file))};\n`).join('');

/** What stays at the address of a page file: only its names, each from the `joined` file. */
export function shortFile(file, exported, joined = START) {
  return `export { ${exported.map((name) => `${joinedName(file, name)} as ${name}`).join(', ')} } from '${from(file, joined)}';\n`;
}

/** One letter beyond Latin-1 makes the web view keep the whole file with two bytes a letter. esbuild writes such letters as
    escapes, except in regular expressions, where the escape means the same. */
export function plainLetters(code) {
  if (/\\[^\x00-\x7f]/.test(code)) throw new Error('A backslash before a letter beyond ASCII would change its meaning.');
  return code.replace(/[^\x00-\x7f]/g, (letter) => `\\u${letter.charCodeAt(0).toString(16).padStart(4, '0')}`);
}

/** The page without the lines that load its code files ahead: there is one left, and its script tag loads it. */
export function pageFor(html) {
  const page = html.replace(/<link rel="modulepreload"[^>]*>\n?/g, '');
  if (page.toLowerCase().split('<script').length !== 2 || !page.includes(`<script type="module" src="/${START}"></script>`)) throw new Error('index.html must have one script, the page\'s start.');
  return page;
}

/** The files a joined file still loads. */
export const loads = (code) => [...code.matchAll(/^(?:import|export)\b[^;'"]*?\bfrom ["']([^"']+)["'];$|^import ["']([^"']+)["'];$/gm)].map((m) => m[1] ?? m[2]);

/** Runs `esbuild` on the page files in `ui`. A warning is about code that may not do what it says, so it stops the build too. */
export const joiner = (esbuild, ui) => (args, input) => {
  // Without these two settings, a tsconfig.json or a "browser" list in a package.json of any folder above would count.
  const done = spawnSync(esbuild, ['--bundle', '--format=esm', '--log-level=warning', '--tsconfig-raw={}', '--platform=neutral', ...WRITTEN.map((file) => `--external:*/${path.posix.basename(file)}`), ...args], { cwd: path.join(ui, 'js'), input, encoding: 'utf8', maxBuffer: 1 << 28 });
  if (done.error) throw done.error;
  if (done.status !== 0 || done.stderr.trim()) throw new Error(`esbuild: ${done.stderr.trim() || done.status}`);
  return done.stdout;
};

/** The names each of `files` exports. */
export function namesOf(files, run) {
  const work = fs.mkdtempSync(path.join(os.tmpdir(), 'banana-join-'));
  try {
    run([...files.map((file) => file.slice(3)), '--splitting', `--outdir=${work}`, `--metafile=${path.join(work, 'names.json')}`]);
    const outputs = Object.values(JSON.parse(fs.readFileSync(path.join(work, 'names.json'), 'utf8')).outputs);
    return Object.fromEntries(files.map((file) => [file, outputs.find((o) => o.entryPoint === file.slice(3)).exports]));
  } finally {
    fs.rmSync(work, { recursive: true, force: true });
  }
}

function join(esbuild, ui, out, also) {
  const run = joiner(esbuild, ui);
  const named = [...new Set([...namedFiles(ADDED.map((file) => fs.readFileSync(path.join(root, file), 'utf8'))), ...also])].sort();
  const names = namesOf(named, run);
  const code = plainLetters(run(['--sourcefile=joined.js'], `import '${from(START, START)}';\n${allNames(names)}`));
  const left = [...new Set(loads(code))].sort();
  if (left.join() !== WRITTEN.map((file) => from(START, file)).sort().join()) throw new Error(`The joined file loads ${left.join(', ')}.`);

  if (fs.existsSync(out)) throw new Error(`${out} exists already.`);
  fs.cpSync(ui, out, { recursive: true, filter: (file) => path.relative(ui, file) !== 'js' });
  const write = (file, text) => {
    fs.mkdirSync(path.dirname(path.join(out, file)), { recursive: true });
    fs.writeFileSync(path.join(out, file), text);
  };
  write(START, code);
  write('index.html', pageFor(fs.readFileSync(path.join(ui, 'index.html'), 'utf8')));
  for (const file of WRITTEN) write(file, fs.readFileSync(path.join(ui, file)));
  for (const file of named) write(file, shortFile(file, names[file]));
  return { letters: code.length, short: named.length };
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const [esbuild, out, ...also] = process.argv.slice(2);
  const { letters, short } = join(path.resolve(esbuild), path.join(root, 'ui'), path.resolve(out), also);
  console.log(`The page's code is one file of ${letters} letters, and ${short} short ones point into it.`);
}
