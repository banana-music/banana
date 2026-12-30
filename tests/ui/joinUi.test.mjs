// tools/windows/join-ui.mjs: the page's code as one file, for the installer. The joining itself is esbuild's part and runs in
// package.ps1. Here is what the script adds to it, and that the page keeps to what can be joined.
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { allNames, loads, namedFiles, pageFor, plainLetters, shortFile, WRITTEN } from '../../tools/windows/join-ui.mjs';

const root = new URL('../../', import.meta.url);
const read = (file) => fs.readFileSync(new URL(file, root), 'utf8');
const added = ['crates/banana-desktop/assets/account/account.js', 'crates/banana-desktop/assets/listen/panel.js'].map(read);

test('the scripts Banana adds load page files that exist, by their plain address', () => {
  const named = namedFiles(added);
  assert.ok(named.includes('js/state.js') && named.length > 10);
  for (const file of named) assert.ok(fs.existsSync(new URL(`ui/${file}`, root)), file);
  for (const text of ['import(path)', 'import("/styles/x.js")', 'import("https://example.com/js/x.js")', 'import(`/js/x.js`)']) assert.throws(() => namedFiles([text]), /Not the address of a page file/);
  // By the whole address, as a Mac needs it: every file is still named, and nothing else gets through.
  const whole = 'const page = (path) => import(origin + path);\n';
  assert.deepEqual(namedFiles([`${whole}page("/js/state.js"); page("/js/ui/art.js");`]), ['js/state.js', 'js/ui/art.js']);
  // A space or a new line before the parenthesis changes nothing.
  assert.deepEqual(namedFiles(['import ("/js/state.js")', `${whole}page ("/js/ui/art.js"); page\n("/js/ui/bar.js");`]), ['js/state.js', 'js/ui/art.js', 'js/ui/bar.js']);
  assert.throws(() => namedFiles(['import (path)']), /Not the address of a page file/);
  for (const text of ['page(path)', 'page (path)', 'page("/styles/x.js")', 'import(origin + path)', 'import (origin + path)']) assert.throws(() => namedFiles([whole + text]), /Not the address of a page file/);
});

test('each name an added script asks for leads to the joined file', () => {
  const names = { 'js/state.js': ['S', 'save'], 'js/ui/art.js': ['save'] };
  assert.equal(allNames(names), 'export { S as state$S, save as state$save } from "./state.js";\nexport { save as ui_art$save } from "./ui/art.js";\n');
  assert.equal(shortFile('js/state.js', names['js/state.js']), "export { state$S as S, state$save as save } from './main.js';\n");
  assert.equal(shortFile('js/ui/art.js', names['js/ui/art.js']), "export { ui_art$save as save } from '../main.js';\n");
});

test('no letter in the joined file takes two bytes, and every text stays the same', () => {
  const code = "/^[\\s\u266a\u2026\u00d7]*$/u";
  assert.equal(plainLetters(code), '/^[\\s\\u266a\\u2026\\u00d7]*$/u');
  assert.equal(new Function(`return ${plainLetters(code)}`)().test('\u266a \u2026'), true);
  assert.throws(() => plainLetters('/\\\u2026/'), /backslash/);
});

test('the joined page asks for one code file, and for everything else as before', () => {
  const html = read('ui/index.html').replaceAll('\r\n', '\n'), page = pageFor(html);
  assert.ok(!page.includes('modulepreload'));
  assert.equal(page.replaceAll('\n', ''), html.replace(/<link rel="modulepreload"[^>]*>/g, '').replaceAll('\n', ''), 'nothing else changes');
  assert.equal(page.match(/rel="stylesheet"/g).length, html.match(/rel="stylesheet"/g).length);
  for (const more of ['<script src="/js/x.js"></script>', '<SCRIPT>x()</SCRIPT>']) assert.throws(() => pageFor(html.replace('</body>', `${more}</body>`)), /one script/);
  assert.throws(() => pageFor(html.replace('/js/main.js"></script>', '/js/x.js"></script>')), /one script/);
});

test('what a joined file still loads is found in every form', () => {
  assert.deepEqual(loads('import { S } from "./saved.js";\nimport "./start.js";\nexport { a } from \'./b.js\';\nconst text = "import x from \'./no.js\'";\n'), ['./saved.js', './start.js', './b.js']);
});

test('the page keeps to what can be joined', () => {
  const files = fs.readdirSync(new URL('ui/js/', root), { recursive: true }).map((f) => f.replaceAll('\\', '/')).filter((f) => f.endsWith('.js'));
  for (const file of files) {
    const text = read(`ui/js/${file}`);
    assert.ok(!/\bimport\s*\(|\bimport\.meta\b/.test(text), `${file}: a file loaded later, or by its own address, is not there once the page is joined`);
  }
  for (const file of WRITTEN) assert.ok(files.includes(file.slice(3)), file);
  // Banana answers these two addresses itself.
  assert.match(read('crates/banana-desktop/src/listener.rs'), /SAVED_URL: &str = "banana:\/\/localhost\/js\/saved\.js"/);
  assert.match(read('crates/banana-desktop/src/themes.rs'), /INSTALLED_URL: &str = "banana:\/\/localhost\/js\/installedThemes\.js"/);
});

test('packaging joins the page with the pinned esbuild before it builds, and refuses a program without the joined page', () => {
  const script = read('tools/windows/package.ps1').replaceAll('\r\n', '\n');
  assert.match(script, /^\$esbuildUrl = 'https:\/\/registry\.npmjs\.org\/@esbuild\/win32-x64\/-\/win32-x64-\d+\.\d+\.\d+\.tgz'$/m);
  assert.match(script, /^\$esbuildSha256 = '[0-9A-F]{64}'$/m);
  const order = ["(Get-FileHash $esbuildPackage).Hash -ne $esbuildSha256) { throw", 'tar.exe" -xf $esbuildPackage', 'node tools/windows/join-ui.mjs', '$env:BANANA_JOINED_UI = $joinedUi', 'cargo build --release', "$plain.Contains('rel=\"modulepreload\"')) { throw"].map((step) => script.indexOf(step));
  assert.ok(order.every((at, i) => at > 0 && (i === 0 || at > order[i - 1])), order.join(' '));
  assert.match(script, /foreach \(\$name in [^)]*'BANANA_JOINED_UI'/, 'the setting is gone afterwards');
  assert.match(read('crates/banana-desktop/build.rs'), /const JOINED_UI_ENV: &str = "BANANA_JOINED_UI";/);
});
