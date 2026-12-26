// The Windows installer's parts that need no build: tools/windows.
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { collect, linkedCrates, render } from '../../tools/windows/licenses.mjs';

const read = (file) => fs.readFileSync(new URL(`../../${file}`, import.meta.url), 'utf8');

/** `cargo metadata` for an app that links `a`, which links `b`, and only builds with `tool`. */
function metadata(t, licences) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'banana-licences-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const crate = (name) => {
    const { license, files = {} } = licences[name];
    fs.mkdirSync(path.join(dir, name));
    for (const [file, text] of Object.entries(files)) fs.writeFileSync(path.join(dir, name, file), text);
    return { id: name, name, version: '1.0.0', license, source: 'registry', manifest_path: path.join(dir, name, 'Cargo.toml') };
  };
  const dep = (pkg, kind = null) => ({ pkg, dep_kinds: [{ kind }] });
  return {
    packages: [{ id: 'app', name: 'app', source: null, manifest_path: path.join(dir, 'crates', 'app', 'Cargo.toml') }, crate('a'), crate('b'), crate('tool')],
    resolve: { nodes: [{ id: 'app', deps: [dep('a'), dep('tool', 'build')] }, { id: 'a', deps: [dep('b')] }, { id: 'b', deps: [] }, { id: 'tool', deps: [] }] },
  };
}

test('the licence file covers every linked crate, and a build tool is not one', (t) => {
  const data = metadata(t, {
    a: { license: 'MIT', files: { 'LICENSE-MIT': 'Text of a\r\n', 'lib.rs': 'not a licence text' } },
    b: { license: 'MIT OR Apache-2.0' },
    tool: { license: 'GPL-3.0' },
  });
  assert.deepEqual(linkedCrates(data, 'app').map((c) => c.name), ['a', 'b']);
  const parts = collect(data, 'app');
  assert.deepEqual(parts.find((p) => p.name === 'b 1.0.0').files.map((f) => path.basename(f)), ['LICENSE'], 'Apache-2.0 is Banana\'s own licence text');
  const text = render(parts);
  for (const expected of ['a 1.0.0', 'https://crates.io/crates/a/1.0.0', 'Text of a', 'Apache License', 'SIL OPEN FONT LICENSE', 'Microsoft Corporation']) assert.ok(text.includes(expected), expected);
  assert.ok(!text.includes('tool 1.0.0') && !text.includes('not a licence text'));
});

test('a changed copy under vendor/ keeps its licence in the file, with where its source is', (t) => {
  const data = metadata(t, { a: { license: 'MIT OR Apache-2.0' }, b: { license: 'MIT OR Apache-2.0' }, tool: { license: 'MIT' } });
  const dir = path.join(path.dirname(path.dirname(data.packages[1].manifest_path)), 'vendor', 'b');
  fs.mkdirSync(dir, { recursive: true });
  fs.writeFileSync(path.join(dir, 'LICENSE'), 'Mozilla text');
  Object.assign(data.packages[2], { license: 'MPL-2.0', source: null, manifest_path: path.join(dir, 'Cargo.toml') });
  const text = render(collect(data, 'app'));
  for (const expected of ['b 1.0.0 (changed)', 'https://github.com/banana-music/banana/tree/main/vendor/b', 'Mozilla text']) assert.ok(text.includes(expected), expected);
  assert.ok(!text.includes('app 1.0.0'), 'Banana itself is not a third party');
});

test('a crate whose licence needs its text, and has none, stops the build', (t) => {
  for (const license of ['MIT', 'Apache-2.0 AND MIT', null]) {
    assert.throws(() => collect(metadata(t, { a: { license }, b: { license: 'MIT OR Apache-2.0' }, tool: { license: 'MIT' } }), 'app'), /a 1\.0\.0 .* ships no licence text/);
  }
});

test('the licence texts are collected with the features the program is built with', () => {
  const script = read('tools/windows/package.ps1');
  const features = (command) => new RegExp(`cargo ${command} .*--features (\\S+)`).exec(script)?.[1];
  assert.ok(features('build'), 'the build names its features');
  assert.equal(features('metadata'), features('build'));
});

test('an EVS signature goes in before the hash list, and never next to a code signature', () => {
  const script = read('tools/windows/package.ps1');
  const order = ['stage.mjs brand $helper', "{ Set-Signature $_.FullName }", 'sign-pkg $helper', "'BananaMusicPlayer.exe.sig'", 'stage.mjs list', 'cargo build --release'].map((step) => script.indexOf(step));
  assert.ok(order.every((at, i) => at > 0 && (i === 0 || at > order[i - 1])), order.join(' '));
  assert.match(script, /if \(\$VmpSignature\) \{[^}]*if \(\$SignCommand -or \$EvsSign\) \{ throw/);
});

test('packaging, the file check, the signature and the mixer agree on the name of the Apple helper', () => {
  assert.match(read('apps/apple-player/scripts/stage.mjs'), /PROGRAM = 'BananaMusicPlayer\.exe'/);
  assert.match(read('crates/banana-apple/src/integrity.rs'), /PROGRAM: &str = "BananaMusicPlayer\.exe"/);
  assert.match(read('crates/banana-desktop/src/config.rs'), /program: "BananaMusicPlayer\.exe"/);
  assert.match(read('tools/windows/package.ps1'), /Join-Path \$helper 'BananaMusicPlayer\.exe\.sig'/);
});

test('the installer build uses a private Cargo folder, a known commit and only its own banana.exe', () => {
  const script = read('tools/windows/package.ps1').replaceAll('\r\n', '\n').replace(/^ *#.*\n/gm, '');
  assert.match(script, /SetAccessRuleProtection\(\$true, \$false\)[\s\S]*CreateDirectory\(\$path, \$acl\)/);
  assert.ok(!/New-Item[^\n]*CargoHome/.test(script), 'New-Item would take over the rights of the drive');
  for (const call of ['git status --porcelain', 'git rev-parse HEAD']) assert.match(script, new RegExp(`= ${call}\\n\\s*if \\(\\$LASTEXITCODE\\) \\{ throw`));
  // The folders above are checked right before each tool that would use them: at most a few quick lines may come between.
  for (const step of ['node scripts/setup.mjs', 'cargo build --release', 'cargo metadata']) {
    const lines = script.slice(0, script.indexOf(step)).split('\n');
    assert.ok(lines.slice(-7).includes('    Assert-CleanParents'), step);
  }
  assert.ok(!/npm(\.cmd)? run/.test(script), 'npm run looks for programs in the folders above');
  assert.match(script, /Remove-Item -Force target\\release\\banana\.exe \}\n[^\n]*cargo build --release --locked --target-dir target /);
});

test('the installer stays out of the data folder and knows the names Banana uses', () => {
  const script = read('tools/windows/banana.iss');
  assert.match(script, /^DefaultDirName=\{localappdata\}\\Programs\\\{#AppName\}$/m);
  assert.match(script, /^PrivilegesRequired=lowest$/m);
  const code = script.replace(/^\s*(;|\/\/).*$/gm, '');
  assert.ok(!/\[UninstallDelete\]|DelTree|\{localappdata\}\\\{#AppName\}|\{localappdata\}\\Banana/.test(code), 'nothing touches the listener\'s data');
  assert.match(read('crates/banana-desktop/src/startup.rs'), /pub const VALUE_NAME: &str = "Banana";/);
  assert.match(script, /#define AppName "Banana"/);
  assert.match(code, /RegDeleteValue\(HKCU, RunKey, '\{#AppName\}'\)/);
});

test('the uninstaller removes the banana-music link entry only while it opens this Banana', () => {
  const code = read('tools/windows/banana.iss').replace(/^\s*(;|\/\/).*$/gm, '');
  assert.match(code, /LinkKey = 'Software\\Classes\\banana-music';/);
  // The same command Banana writes: "<exe>" "%1".
  assert.match(code, /RegQueryStringValue\(HKCU, LinkKey \+ '\\shell\\open\\command', '', Command\)\s+and \(CompareText\(Trim\(Command\), '"' \+ ExpandConstant\('\{app\}\\\{#Program\}'\) \+ '" "%1"'\) = 0\) then/);
  assert.match(code, /RegDeleteKeyIncludingSubkeys\(HKCU, LinkKey\)/);
  assert.match(code, /RemoveStartupEntry;\s+RemoveLinkScheme;\s+end;/);
});

test('the installer build has Banana accounts and Listen together with Apple Music, and refuses a program without accounts or Listen together', () => {
  const script = read('tools/windows/package.ps1');
  assert.match(script, /^\$features = 'accounts,listen-together,listen-apple'$/m);
  assert.match(script, /cargo build --release --locked --target-dir target -p banana-desktop --bin banana --features \$features \}/);
  assert.equal((script.match(/cargo build /g) || []).length, 1, 'one build, with those features');
  assert.ok(!/cdp-test|apple-dev/.test(script.replace(/^\s*#.*$/gm, '')), 'no test feature in the public build');
  assert.match(script, /foreach \(\$marker in 'Banana\.Account\.v1', 'listenTogether'\) \{\s+if \(!\$plain\.Contains\(\$marker\) -and !\$plain\.Replace\("`0", ''\)\.Contains\(\$marker\)\) \{ throw/);
  assert.match(read('crates/banana-desktop/src/account.rs'), /"Banana\.Account\.v1"/, 'the accounts marker still exists');
  assert.match(read('crates/banana-desktop/src/listen.rs'), /listenTogether/, 'the Listen together marker still exists');
});
