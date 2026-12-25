// Banana.app for macOS: tools/macos/package.sh. Running the script needs a Mac, and CI checks the rest on Windows.
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { inflateSync } from 'node:zlib';

const root = fileURLToPath(new URL('../../', import.meta.url));
const read = (file) => fs.readFileSync(path.join(root, file), 'utf8').replaceAll('\r\n', '\n');
const identifier = 'io.github.banana-music.banana';
const legal = ['LICENSE', 'THIRD-PARTY-NOTICES.md', 'PRIVACY.md', 'TERMS.md', 'THIRD-PARTY-LICENSES.txt'];

/** What `cargo metadata` says about a Banana that links the crate `a`, which comes with its own licence text. */
function metadata(dir) {
  fs.mkdirSync(path.join(dir, 'a'));
  fs.writeFileSync(path.join(dir, 'a/LICENSE'), 'Text of a');
  const app = { id: 'app', name: 'banana-desktop', source: null, manifest_path: path.join(dir, 'Cargo.toml') };
  const a = { id: 'a', name: 'a', version: '1.0.0', license: 'MIT', source: 'registry', manifest_path: path.join(dir, 'a/Cargo.toml') };
  return JSON.stringify({ packages: [app, a], resolve: { nodes: [{ id: 'app', deps: [{ pkg: 'a', dep_kinds: [{ kind: null }] }] }, { id: 'a', deps: [] }] } });
}

test('the Mac app carries the same legal files as the Windows installer', () => {
  const [windows, mac] = [read('tools/windows/package.ps1'), read('tools/macos/package.sh')];
  const collected = (script) => /node tools\/\w+\/licenses\.mjs .*?([A-Z-]+\.txt)/.exec(script)[1];
  const expected = [.../Copy-Item (LICENSE, .*) \$stage/.exec(windows)[1].split(', '), collected(windows)];
  assert.deepEqual([.../cp -X (LICENSE .*) "\$contents\/Resources\/"/.exec(mac)[1].split(' '), collected(mac)], expected);
  assert.deepEqual(expected, legal);
});

test('the licence texts of the Mac app cover its crates and fonts, and nothing that only Windows has', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'banana-licences-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const [json, output] = ['metadata.json', 'licences.txt'].map((name) => path.join(dir, name));
  fs.writeFileSync(json, metadata(dir));
  const made = spawnSync(process.execPath, [path.join(root, 'tools/macos/licenses.mjs'), json, output], { encoding: 'utf8' });
  assert.equal(made.status, 0, made.stderr);
  const text = fs.readFileSync(output, 'utf8');
  for (const expected of ['Third-party software in Banana.app\n', '\na 1.0.0\n', 'Text of a', 'Mads Marquart', 'Steven Sheldon', 'SIL OPEN FONT LICENSE']) assert.ok(text.includes(expected), expected);
  assert.doesNotMatch(text, /BananaMusic|WebView2|apple-player/);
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
  const run = (command, args, env = {}, cwd = root) => spawnSync(command, args, { encoding: 'utf8', cwd, env: { ...process.env, BANANA_SIGN_IDENTITY: '', ...env } });
  const pack = (args, env, cwd) => run('/bin/sh', [path.join(root, 'tools/macos/package.sh'), ...args], env, cwd);
  const native = run('uname', ['-m']).stdout.trim();
  const otherKind = native === 'arm64' ? 'x86_64' : 'arm64';

  /** C for a small program with a text in it, a name that only strip takes out and one name from macOS. */
  const source = (text) => `extern int optind;\nconst char text[] = ${text};\n__attribute__((used)) static int local_name;\nint main(void) { return !optind; }\n`;

  /** Compiles a small C file that has the name of a `folder` in it. */
  function compile(file, { arch = native, folder = '/Users/Shared/', options = [] } = {}) {
    fs.writeFileSync(`${file}.c`, source(`"${folder}main.rs"`));
    const cc = run('cc', ['-arch', arch, '-mmacosx-version-min=15.0', ...options, '-o', file, `${file}.c`]);
    assert.equal(cc.status, 0, cc.stderr);
    return file;
  }

  /** Moves the symbol names of a program from `compile` 4 bytes back, to where the tool that Rust strips with puts them. */
  function misalign(file) {
    const bytes = fs.readFileSync(file);
    // The load commands follow a header of 32 bytes. LC_SYMTAB, number 2, has the place of the names at 16 and their size at 20.
    let at = 32;
    while (bytes.readUInt32LE(at) !== 2) at += bytes.readUInt32LE(at + 4);
    const [start, size] = [bytes.readUInt32LE(at + 16), bytes.readUInt32LE(at + 20)];
    bytes.copyWithin(start - 4, start, start + size);
    bytes.writeUInt32LE(start - 4, at + 16);
    bytes.writeUInt32LE(size + 4, at + 20);
    fs.writeFileSync(file, bytes);
    return file;
  }

  /** A new folder with a small program that stands in for Banana. */
  function standIn(t) {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'banana-app-'));
    t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
    return { dir, program: compile(path.join(dir, 'program')), out: path.join(dir, 'new apps') };
  }

  /** Puts a Banana.app with this identifier in a new folder. */
  function oldApp(folder, id) {
    fs.mkdirSync(path.join(folder, 'Banana.app/Contents'), { recursive: true });
    fs.writeFileSync(path.join(folder, 'Banana.app/Contents/Info.plist'), `<plist><dict><key>CFBundleIdentifier</key><string>${id}</string></dict></plist>`);
  }

  /** A PATH where a shell script stands in for `command`. */
  function fake(dir, command, script, rest = process.env.PATH) {
    const bin = fs.mkdtempSync(path.join(dir, 'bin-'));
    fs.writeFileSync(path.join(bin, command), `#!/bin/sh\n${script}\n`, { mode: 0o755 });
    return { PATH: `${bin}:${rest}` };
  }

  /** How many rows of a PNG are empty, counted from the top, and the color in the middle of the next one. */
  function topEdge(png) {
    const data = [];
    for (let at = 8; at < png.length; at += 12 + png.readUInt32BE(at)) {
      if (png.toString('latin1', at + 4, at + 8) === 'IDAT') data.push(png.subarray(at + 8, at + 8 + png.readUInt32BE(at)));
    }
    // A row starts with the number of its filter and has four bytes for each pixel.
    const row = 1 + 4 * png.readUInt32BE(16);
    const pixels = inflateSync(Buffer.concat(data));
    const empty = Math.floor(pixels.findIndex((byte, i) => byte && i % row) / row);
    const [filter, ...line] = pixels.subarray(empty * row, (empty + 1) * row);
    // The filters build on the pixels to the left and above. Above this row everything is 0.
    const left = [0, 1, 0, 0.5, 1][filter];
    for (let i = 4; i < line.length; i++) line[i] = (line[i] + Math.floor(left * line[i - 4])) % 256;
    const middle = 4 * Math.floor(line.length / 8);
    return `margin ${empty}, color ${line.slice(middle, middle + 3)}`;
  }

  /** Everything in a folder: the permissions, the name and, for a file, the hash of its bytes. */
  const contents = (folder) => fs.readdirSync(folder, { recursive: true }).sort().map((name) => {
    const file = path.join(folder, name);
    const stat = fs.statSync(file);
    return [(stat.mode & 0o777).toString(8), name, stat.isFile() && createHash('sha256').update(fs.readFileSync(file)).digest('hex')];
  });

  test('package.sh makes a signed app with every icon size, and the same bytes the second time', (t) => {
    const { dir, program, out } = standIn(t);
    const app = path.join(out, 'Banana.app');
    fs.chmodSync(program, 0o644); // A download can lose the permission to run.
    const first = pack(['--binary', program, '--out', out]);
    assert.equal(first.status, 0, first.stderr);
    assert.match(first.stdout, /^The signature is temporary/m);
    assert.match(first.stderr, /^Warning: the app has no THIRD-PARTY-LICENSES\.txt/m);
    assert.doesNotMatch(first.stderr, /folder names|misaligned/); // /Users/Shared belongs to everyone.
    const files = contents(out);
    // Every account on the Mac can open the app, and only one can change it.
    assert.deepEqual(files.map(([mode, name]) => `${mode} ${name}`), [
      '755 Banana.app',
      '755 Banana.app/Contents',
      '644 Banana.app/Contents/Info.plist',
      '755 Banana.app/Contents/MacOS',
      '755 Banana.app/Contents/MacOS/Banana',
      '755 Banana.app/Contents/Resources',
      '644 Banana.app/Contents/Resources/Banana.icns',
      '644 Banana.app/Contents/Resources/LICENSE',
      '644 Banana.app/Contents/Resources/PRIVACY.md',
      '644 Banana.app/Contents/Resources/TERMS.md',
      '644 Banana.app/Contents/Resources/THIRD-PARTY-NOTICES.md',
      '755 Banana.app/Contents/_CodeSignature',
      '644 Banana.app/Contents/_CodeSignature/CodeResources',
    ]);

    // Now over an old app, with relative paths, and with legal files that only their owner can read.
    fs.writeFileSync(path.join(app, 'Contents/Resources/old.txt'), '');
    const second = pack(['--binary', 'program', '--out', path.basename(out)], fake(dir, 'cp', 'umask 077; exec /bin/cp "$@"'), dir);
    assert.equal(second.status, 0, second.stderr);
    assert.deepEqual(contents(out), files);

    const info = JSON.parse(run('plutil', ['-convert', 'json', '-o', '-', path.join(app, 'Contents/Info.plist')]).stdout);
    const version = /^\[workspace\.package\]\nversion = "(.+)"$/m.exec(read('Cargo.toml'))[1];
    const music = (place) => `Banana finds and plays the music you keep ${place}.`;
    assert.deepEqual(info, {
      CFBundleDevelopmentRegion: 'en',
      CFBundleExecutable: 'Banana',
      CFBundleIconFile: 'Banana',
      CFBundleIdentifier: identifier,
      CFBundleInfoDictionaryVersion: '6.0',
      CFBundleName: 'Banana',
      CFBundlePackageType: 'APPL',
      CFBundleShortVersionString: version,
      CFBundleVersion: version,
      LSApplicationCategoryType: 'public.app-category.music',
      LSMinimumSystemVersion: '15.0',
      NSHighResolutionCapable: true,
      NSDesktopFolderUsageDescription: music('on your Desktop'),
      NSDocumentsFolderUsageDescription: music('in your Documents folder'),
      NSDownloadsFolderUsageDescription: music('in your Downloads folder'),
      NSRemovableVolumesUsageDescription: music('on external drives'),
      NSNetworkVolumesUsageDescription: music('on network drives'),
      NSFileProviderDomainUsageDescription: music('in iCloud Drive or another cloud folder'),
    });
    // macOS starts the app by running this file. The test doesn't, because macOS would list this app as installed.
    const packed = path.join(app, 'Contents/MacOS', info.CFBundleExecutable);
    assert.ok(fs.readFileSync(packed).includes('local_name')); // Someone else's program goes in as it is.
    const signature = run('codesign', ['--verify', '--strict', '--verbose=2', app]);
    assert.equal(signature.status, 0, signature.stderr);

    const icons = path.join(dir, 'check.iconset');
    run('iconutil', ['-c', 'iconset', '-o', icons, path.join(app, 'Contents/Resources', `${info.CFBundleIconFile}.icns`)]);
    // Bytes 16 to 23 of a PNG are its width and height.
    const sizes = Object.fromEntries(fs.readdirSync(icons).map((name) => {
      const png = fs.readFileSync(path.join(icons, name));
      return [name, `${png.readUInt32BE(16)}x${png.readUInt32BE(20)}, ${topEdge(png)}`];
    }));
    const picture = (size) => `${size}x${size}, margin ${Math.floor(size * 100 / 1024)}, color 255,210,63`;
    assert.deepEqual(sizes, Object.fromEntries([16, 32, 128, 256, 512].flatMap((size) => [
      [`icon_${size}x${size}.png`, picture(size)],
      [`icon_${size}x${size}@2x.png`, picture(size * 2)],
    ])));
  });

  test('package.sh keeps the old app when it cannot finish the new one', (t) => {
    const { dir, program, out } = standIn(t);
    oldApp(out, identifier);
    const files = contents(out);
    const fail = (binary, command, script, env) => {
      const result = pack(['--binary', binary, '--out', out], { ...fake(dir, command, script), ...env });
      assert.equal(result.status, 1, command);
      assert.deepEqual(contents(out), files, command);
      return result.stderr;
    };

    // The real sips skips a picture it can't use and still ends well. This one makes only the smallest.
    assert.match(fail(program, 'sips', 'case $* in *icon_16x16.png*) exec /usr/bin/sips "$@" ;; esac'), /The icon does not have all 10 sizes/);

    // This codesign writes down what it is asked, and then finds the signature not valid.
    const [asked, certificate] = [path.join(dir, 'asked'), 'Developer ID Application: Nobody (TEAM)'];
    fail(program, 'codesign', `printf '%s\\n' "$@" >>'${asked}'; [ "$1" != --verify ]`, { BANANA_SIGN_IDENTITY: certificate });
    assert.deepEqual(fs.readFileSync(asked, 'utf8').trim().split('\n').map((line) => path.basename(line)),
      ['--force', '--sign', certificate, '--options', 'runtime', '--timestamp', 'Banana.app', '--verify', '--strict', 'Banana.app']);

    // By the time this mv fails, the script has moved the old app away.
    // It packs a program for both kinds of Mac. Only the part for the other kind has misaligned names.
    const foreign = path.join(dir, 'foreign');
    const parts = [compile(`${foreign}-1`, { folder: '/Users/someone/' }), misalign(compile(`${foreign}-2`, { arch: otherKind }))];
    assert.equal(run('lipo', ['-create', '-output', foreign, ...parts]).status, 0);
    const warnings = fail(foreign, 'mv', 'case $1 in */.banana.*/Banana.app) exit 1 ;; esac; exec /bin/mv "$@"');
    assert.match(warnings, /^Warning: .*foreign contains folder names of the Mac that built it/m);
    assert.match(warnings, /^Warning: the symbol names in .*foreign are misaligned/m);
  });

  test('package.sh says what is wrong and leaves nothing behind', (t) => {
    const { dir, program, out } = standIn(t);
    const [other, object, library, archive] = ['other', 'part.o', 'library.dylib', 'library.a'].map((name) => path.join(dir, name));
    compile(other, { arch: otherKind });
    compile(object, { options: ['-c'] });
    compile(library, { options: ['-dynamiclib'] });
    assert.equal(run('ar', ['rcs', archive, object]).status, 0);
    const locked = path.join(dir, 'locked');
    fs.mkdirSync(locked, { mode: 0o555 });
    const [taken, bare] = ['taken', 'bare'].map((name) => path.join(dir, name));
    oldApp(taken, `${identifier}.other`);
    fs.mkdirSync(path.join(bare, 'Banana.app'), { recursive: true });
    const theirs = contents(taken);
    const system = '/usr/bin:/bin:/usr/sbin:/sbin';
    for (const [args, message, env] of [
      [['--binary', path.join(dir, 'missing'), '--out', out], /There is no program at .*missing/],
      [['--binary', path.join(dir, 'program.c'), '--out', out], /program\.c is not a macOS program/],
      [['--binary', other, '--out', out], new RegExp(`Wrong architecture: this Mac needs ${native}`)],
      [['--binary', object, '--out', out], /part\.o is not a finished program/],
      [['--binary', library, '--out', out], /library\.dylib is not a finished program/],
      [['--binary', archive, '--out', out], /library\.a is not a finished program/],
      [['--binary', program, '--out', out], /Can't tell which macOS .*program needs/, fake(dir, 'vtool', 'exit 1')],
      [['--binary', program, '--out', out], /program needs macOS 15\.1, but Banana\.app has to open on macOS 15\.0/, fake(dir, 'vtool', 'echo "  version 15.1"')],
      [['--binary', program, '--out', locked], /Can't write to the folder .*locked/],
      [['--binary', program, '--out', taken], /Banana\.app is a different app/],
      [['--binary', program, '--out', bare], /Banana\.app is a different app/],
      [['--out', out], /cargo is not on the PATH/, { PATH: system }],
      [['--out', out], /node is not on the PATH/, fake(dir, 'cargo', 'exit 1', system)],
      [['--binary'], /--binary needs a file/],
      [['--bin', program], /Unknown option: --bin/],
    ]) {
      const result = pack(args, env);
      assert.equal(result.status, 1, args.join(' '));
      assert.match(result.stderr, message);
    }
    assert.deepEqual(contents(taken), theirs);
    assert.deepEqual([out, locked, bare].map((folder) => fs.readdirSync(folder)), [[], [], ['Banana.app']]);
  });

  test('package.sh builds for the oldest macOS in Info.plist and keeps the folders of this Mac out of the program', (t) => {
    const { dir, out } = standIn(t);
    const [target, library] = ['target', '.cargo/library.c'].map((name) => path.join(dir, name));
    fs.mkdirSync(path.dirname(library));
    fs.writeFileSync(path.join(dir, 'metadata.json'), metadata(dir));
    // Stands in for cargo: writes down what it was asked and compiles C from Cargo's folder, as the real one does for Opus. With -g, the
    // linker puts the folder of library.o among the symbol names, as it does with the folder of Rust's standard library.
    const cargo = fake(dir, 'cargo', `printf '%s\\n' "$*" "$CARGO_ENCODED_RUSTFLAGS" "$CARGO_PROFILE_RELEASE_STRIP" >"${dir}/asked-$1"
[ "$1" != metadata ] || exec cat '${dir}/metadata.json'
[ -z "$ELSEWHERE" ] || exit 0
mkdir -p '${target}/release'
cc -g $CPPFLAGS -c -o '${dir}/library.o' '${library}'
cc -o '${target}/release/banana' '${dir}/library.o'`);
    const build = (text, env) => {
      fs.writeFileSync(library, source(text));
      return pack(['--out', out], { HOME: dir, CARGO_HOME: '', CARGO_TARGET_DIR: target, ...cargo, ...env });
    };

    const built = build('__FILE__');
    assert.equal(built.status, 0, built.stderr);
    const names = (program) => ['/cargo/library.c', '_main', 'local_name', dir].filter((name) => fs.readFileSync(program).includes(name));
    assert.deepEqual(names(path.join(target, 'release/banana')), ['/cargo/library.c', '_main', 'local_name', dir]);
    assert.deepEqual(names(path.join(out, 'Banana.app/Contents/MacOS/Banana')), ['/cargo/library.c', '_main']);
    const [command, flags, strip] = fs.readFileSync(path.join(dir, 'asked-build'), 'utf8').split('\n');
    assert.equal(command, `build -p banana-desktop --release --locked --bin banana --target-dir ${target}`);
    assert.deepEqual(flags.split('\x1f'), [[path.dirname(library), '/cargo'], [fs.realpathSync(root), '/banana'], [target, '/banana/target']]
      .map(([from, to]) => `--remap-path-prefix=${from}=${to}`));
    // Without this, macOS 27 refuses to load parts of the compiler and the real build stops. Banana's own symbol names would be misaligned too.
    assert.equal(strip, 'none');
    assert.match(fs.readFileSync(path.join(dir, 'asked-metadata'), 'utf8'), /^metadata --format-version 1 --locked --filter-platform host-tuple\n/);
    const resources = path.join(out, 'Banana.app/Contents/Resources');
    assert.deepEqual(fs.readdirSync(resources).sort(), ['Banana.icns', ...legal].sort());
    assert.match(fs.readFileSync(path.join(resources, 'THIRD-PARTY-LICENSES.txt'), 'utf8'), /^Third-party software in Banana\.app\n[^]*Text of a/);
    assert.doesNotMatch(built.stderr, /Warning/);

    fs.rmSync(path.join(dir, 'a/LICENSE'));
    const files = contents(path.join(out, 'Banana.app'));
    const unlicensed = build('__FILE__');
    assert.equal(unlicensed.status, 1);
    assert.match(unlicensed.stderr, /a 1\.0\.0 \(MIT\) ships no licence text/);
    assert.deepEqual(contents(path.join(out, 'Banana.app')), files);

    // Cargo settings can put the program in another folder. The one from an earlier build must not pass for it.
    const elsewhere = build('__FILE__', { ELSEWHERE: 'yes' });
    assert.equal(elsewhere.status, 1);
    assert.match(elsewhere.stderr, /There is no program at .*release\/banana/);

    fs.rmSync(out, { recursive: true });
    const misaligned = misalign(compile(path.join(dir, 'misaligned')));
    for (const [text, message, env] of [
      [`"${dir}/main.rs"`, /^package\.sh: The program contains folder names of the Mac that built it/m],
      ['"/Users/someone/main.rs"', /^package\.sh: The program contains folder names of the Mac that built it/m],
      ['__FILE__', /^package\.sh: The symbol names in the program are misaligned/m, fake(dir, 'xcrun', `cp '${misaligned}' "$3"`, cargo.PATH)],
      ['__FILE__', /^package\.sh: The symbol names in the program are misaligned/m, fake(dir, 'otool', '[ "$1" = -hv ] && exec /usr/bin/otool "$@"', cargo.PATH)],
    ]) {
      const refused = build(text, env);
      assert.equal(refused.status, 1);
      assert.match(refused.stderr, message);
      assert.deepEqual(fs.readdirSync(out), []);
    }
  });
}
