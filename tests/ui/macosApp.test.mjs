// Banana.app for macOS: tools/macos/package.sh. Running the script needs a Mac, and CI checks the rest on Windows.
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../../', import.meta.url));
const read = (file) => fs.readFileSync(path.join(root, file), 'utf8').replaceAll('\r\n', '\n');

test('the Mac app carries the same legal files as the Windows installer', () => {
  const windows = /Copy-Item (LICENSE, .*) \$stage/.exec(read('tools/windows/package.ps1'))[1].split(', ');
  const mac = /cp -X (LICENSE .*) "\$contents\/Resources\/"/.exec(read('tools/macos/package.sh'))[1].split(' ');
  assert.deepEqual(mac, windows);
});

test('the Mac app asks only for places that hold music, and macOS does not end it without a word', () => {
  const keys = [...read('tools/macos/package.sh').matchAll(/<key>(NS\w+)<\/key>\n\t<(?:true\/|string>Banana finds and plays the music you keep .+\.<\/string)>/g)];
  // With NSSupportsSuddenTermination, macOS could end Banana before its last save.
  assert.deepEqual(keys.map((m) => m[1]), [
    'NSHighResolutionCapable',
    'NSDesktopFolderUsageDescription',
    'NSDocumentsFolderUsageDescription',
    'NSDownloadsFolderUsageDescription',
    'NSRemovableVolumesUsageDescription',
    'NSNetworkVolumesUsageDescription',
    'NSFileProviderDomainUsageDescription',
  ]);
  assert.equal(read('tools/macos/package.sh').match(/<key>NS/g).length, keys.length);
});

if (process.platform === 'darwin') {
  const run = (command, args, env = {}) => spawnSync(command, args, { encoding: 'utf8', env: { ...process.env, BANANA_SIGN_IDENTITY: '', ...env } });
  const pack = (args, env) => run('/bin/sh', [path.join(root, 'tools/macos/package.sh'), ...args], env);
  const native = run('uname', ['-m']).stdout.trim();

  /** A new folder with a small program for `arch` that stands in for Banana. */
  function standIn(t, arch = native) {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'banana-app-'));
    t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
    const [source, program, out] = ['main.c', 'program', 'out'].map((name) => path.join(dir, name));
    fs.writeFileSync(source, 'int main(void) { return 0; }\n');
    const cc = run('cc', ['-arch', arch, '-mmacosx-version-min=15.0', '-o', program, source]);
    assert.equal(cc.status, 0, cc.stderr);
    return { dir, program, out };
  }

  /** Every file in the app with the hash of its bytes. */
  const contents = (app) => fs.readdirSync(app, { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile())
    .map((entry) => path.join(entry.parentPath, entry.name))
    .sort()
    .map((file) => `${path.relative(app, file)} ${createHash('sha256').update(fs.readFileSync(file)).digest('hex')}`);

  test('package.sh makes a signed app with every icon size, and the same bytes the second time', (t) => {
    const { dir, program, out } = standIn(t);
    const app = path.join(out, 'Banana.app');
    const first = pack(['--binary', program, '--out', out]);
    assert.equal(first.status, 0, first.stderr);
    const files = contents(app);
    assert.equal(pack(['--binary', program, '--out', out]).status, 0);
    assert.deepEqual(contents(app), files);
    assert.deepEqual(fs.readdirSync(out), ['Banana.app']);

    const info = JSON.parse(run('plutil', ['-convert', 'json', '-o', '-', path.join(app, 'Contents/Info.plist')]).stdout);
    const version = /^\[workspace\.package\]\nversion = "(.+)"$/m.exec(read('Cargo.toml'))[1];
    assert.deepEqual([info.CFBundleShortVersionString, info.CFBundleVersion, info.LSMinimumSystemVersion], [version, version, '15.0']);
    const signature = run('codesign', ['--verify', '--strict', '--verbose=2', app]);
    assert.equal(signature.status, 0, signature.stderr);

    const icons = path.join(dir, 'check.iconset');
    run('iconutil', ['-c', 'iconset', '-o', icons, path.join(app, 'Contents/Resources', `${info.CFBundleIconFile}.icns`)]);
    // Bytes 16 to 23 of a PNG are its width and height.
    const sizes = Object.fromEntries(fs.readdirSync(icons).map((name) => {
      const png = fs.readFileSync(path.join(icons, name));
      return [name, `${png.readUInt32BE(16)}x${png.readUInt32BE(20)}`];
    }));
    assert.deepEqual(sizes, Object.fromEntries([16, 32, 128, 256, 512].flatMap((size) => [
      [`icon_${size}x${size}.png`, `${size}x${size}`],
      [`icon_${size}x${size}@2x.png`, `${size * 2}x${size * 2}`],
    ])));
  });

  test('package.sh says what is wrong and leaves nothing behind', (t) => {
    const { dir, program, out } = standIn(t);
    const other = standIn(t, native === 'arm64' ? 'x86_64' : 'arm64').program;
    const locked = path.join(dir, 'locked');
    fs.mkdirSync(locked, { mode: 0o555 });
    const taken = path.join(dir, 'taken');
    fs.mkdirSync(path.join(taken, 'Banana.app'), { recursive: true });
    for (const [args, message] of [
      [['--binary', path.join(dir, 'missing'), '--out', out], /There is no program at .*missing/],
      [['--binary', path.join(dir, 'main.c'), '--out', out], /main\.c is not a macOS program/],
      [['--binary', other, '--out', out], new RegExp(`Wrong architecture: this Mac needs ${native}`)],
      [['--binary', program, '--out', locked], /Can't write to the folder .*locked/],
      [['--binary', program, '--out', taken], /Banana\.app is a different app/],
      [['--binary'], /--binary needs a file/],
      [['--bin', program], /Unknown option: --bin/],
    ]) {
      const result = pack(args);
      assert.equal(result.status, 1, args.join(' '));
      assert.match(result.stderr, message);
    }
    assert.deepEqual([out, locked, taken].map((folder) => fs.readdirSync(folder)), [[], [], ['Banana.app']]);
  });

  test('package.sh builds for the oldest macOS in Info.plist and keeps the folders of this Mac out of the program', (t) => {
    const { dir, out } = standIn(t);
    const [bin, target, library] = ['bin', 'target', '.cargo/library.c'].map((name) => path.join(dir, name));
    fs.mkdirSync(bin);
    fs.mkdirSync(path.dirname(library));
    // Stands in for cargo: writes down what it was asked and compiles C from Cargo's folder, as the real one does for Opus.
    fs.writeFileSync(path.join(bin, 'cargo'), `#!/bin/sh
printf '%s\\n' "$*" "$CARGO_ENCODED_RUSTFLAGS" "$CARGO_PROFILE_RELEASE_BUILD_OVERRIDE_STRIP" >'${dir}/asked'
mkdir -p '${target}/release'
cc $CPPFLAGS -o '${target}/release/banana' '${library}'
`, { mode: 0o755 });
    const build = (text) => {
      fs.writeFileSync(library, `const char text[] = ${text};\nint main(void) { return 0; }\n`);
      return pack(['--out', out], { HOME: dir, CARGO_HOME: '', CARGO_TARGET_DIR: target, PATH: `${bin}:${process.env.PATH}` });
    };

    const built = build('__FILE__');
    assert.equal(built.status, 0, built.stderr);
    assert.ok(fs.readFileSync(path.join(out, 'Banana.app/Contents/MacOS/Banana')).includes('/cargo/library.c'));
    const [command, flags, strip] = fs.readFileSync(path.join(dir, 'asked'), 'utf8').split('\n');
    assert.equal(command, `build -p banana-desktop --release --locked --bin banana --target-dir ${target}`);
    assert.deepEqual(flags.split('\x1f'), [[path.dirname(library), '/cargo'], [fs.realpathSync(root), '/banana'], [target, '/banana/target']]
      .map(([from, to]) => `--remap-path-prefix=${from}=${to}`));
    // Without this, macOS 27 refuses to load parts of the compiler, and the real build stops.
    assert.equal(strip, 'none');

    fs.rmSync(out, { recursive: true });
    const leaking = build(`"${dir}/main.rs"`);
    assert.equal(leaking.status, 1);
    assert.match(leaking.stderr, /^package\.sh: The program contains folder names of this Mac/m);
    assert.deepEqual(fs.readdirSync(out), []);
  });
}
