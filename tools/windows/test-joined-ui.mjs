// Runs the page tests on the page's code joined the way join-ui.mjs joins it for the installer. Before a release, with the
// esbuild that package.ps1 has fetched and checked:
//   node tools/windows/test-joined-ui.mjs target\package\esbuild\package\esbuild.exe [test file ...]
// The tests ask for one page file at a time, so here every file but the page's start has a short file that points into the
// joined code. The start (main.js) is joined beside it: it runs only in the tests that load it.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import { registerHooks } from 'node:module';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { allNames, joiner, namesOf, plainLetters, root, shortFile, START, WRITTEN } from './join-ui.mjs';

const ui = path.join(root, 'ui');
const REST = 'js/everything-but-the-start.js';

function joinForTests(esbuild, out) {
  const run = joiner(esbuild, ui);
  const files = fs.readdirSync(path.join(ui, 'js'), { recursive: true }).map((file) => `js/${file.replaceAll('\\', '/')}`).filter((file) => file.endsWith('.js') && file !== START && !WRITTEN.includes(file));
  const names = namesOf(files, run);
  const rest = path.join(out, path.basename(REST));
  fs.writeFileSync(rest, allNames(names, (file) => path.join(ui, file)));
  run([path.basename(START), rest, '--splitting', `--outdir=${path.join(out, 'js')}`, '--entry-names=[name]']);
  for (const file of fs.readdirSync(path.join(out, 'js'))) fs.writeFileSync(path.join(out, 'js', file), plainLetters(fs.readFileSync(path.join(out, 'js', file), 'utf8')));
  for (const file of WRITTEN) fs.copyFileSync(path.join(ui, file), path.join(out, file));
  for (const file of files) {
    fs.mkdirSync(path.dirname(path.join(out, file)), { recursive: true });
    fs.writeFileSync(path.join(out, file), shortFile(file, names[file], REST));
  }
  fs.writeFileSync(path.join(out, 'package.json'), '{ "type": "module" }');
}

/** In a test's process: a page file is the joined one. */
async function useJoined(out) {
  const { installEnv } = await import('../../tests/ui/env.mjs');
  const page = pathToFileURL(path.join(ui, 'js') + path.sep).href;
  const joined = pathToFileURL(path.join(out, 'js') + path.sep).href;
  // The joined code runs as a whole, so it needs a page even where a test reads one file that needs none. What the test has set
  // itself stays.
  const givePage = () => {
    if (globalThis.document) return;
    const own = Object.getOwnPropertyNames(globalThis).map((name) => [name, Object.getOwnPropertyDescriptor(globalThis, name).value]);
    const { warn } = console;
    installEnv();
    console.warn = warn;
    for (const [name, value] of own) if (value !== undefined && !Object.is(globalThis[name], value)) globalThis[name] = value;
  };
  registerHooks({
    resolve(specifier, context, next) {
      const found = next(specifier, context);
      // `state.js?again` is the page after a restart: then the joined code starts afresh as well, with the same saved files.
      const again = context.parentURL?.startsWith(joined) ? new URL(context.parentURL).search : '';
      if (found.url.startsWith(joined) && !WRITTEN.some((file) => found.url.endsWith(file))) found.url += again;
      if (found.url.startsWith(page)) {
        givePage();
        found.url = joined + found.url.slice(page.length);
      }
      return found;
    },
  });
}

if (process.env.BANANA_JOINED_TESTS) await useJoined(process.env.BANANA_JOINED_TESTS);
else {
  const [esbuild, ...chosen] = process.argv.slice(2);
  // The real path: on a Mac the temporary folder is behind a link, and Node names a loaded file by its real path.
  const out = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'banana-joined-tests-')));
  try {
    joinForTests(path.resolve(esbuild), out);
    const tests = path.join(root, 'tests', 'ui');
    const files = (chosen.length ? chosen : fs.readdirSync(tests).filter((file) => file.endsWith('.test.mjs'))).map((file) => path.join(tests, file));
    // Forced to end: some timer of a file the test never asked for may still be waiting.
    const done = spawnSync(process.execPath, ['--import', import.meta.url, '--test', '--test-force-exit', '--test-reporter=dot', '--test-reporter-destination=stdout', '--test-reporter=tap', `--test-reporter-destination=${path.join(out, 'results.tap')}`, ...files], { cwd: root, env: { ...process.env, BANANA_JOINED_TESTS: out }, stdio: 'inherit' });
    const results = fs.readFileSync(path.join(out, 'results.tap'), 'utf8');
    console.log(`\n${results.match(/^not ok .*$/gm)?.join('\n') ?? 'No test failed.'}\n${results.match(/^# (tests|pass|fail|skipped) \d+$/gm).join('\n')}`);
    process.exitCode = done.status;
  } finally {
    fs.rmSync(out, { recursive: true, force: true });
  }
}
