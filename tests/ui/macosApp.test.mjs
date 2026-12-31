// Banana.app for macOS: tools/macos/package.sh. Running the script needs a Mac with Apple silicon, and CI checks the rest on Windows.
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
/** The Cargo features of a public build, as the Windows installer names them. */
const features = /^\$features = '(.+)'$/m.exec(read('tools/windows/package.ps1'))[1];
/** The names that only the code of Banana accounts and of Listen together holds. Every public build has both. */
const markers = ['Banana.Account.v1', 'listenTogether'];
const without = (marker) => markers.filter((name) => name !== marker);
const refused = (marker) => new RegExp(`^package\\.sh: .* was built without a feature every public build has \\(${marker.replaceAll('.', '\\.')}\\)\\. Build it with --features ${features}\\.$`, 'm');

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

test('the Mac app has the same features as the Windows installer, and a program without them is refused', () => {
  const [windows, mac] = [read('tools/windows/package.ps1'), read('tools/macos/package.sh')];
  assert.equal(/^features=(.+)$/m.exec(mac)[1], features);
  // The licence texts are those of the crates that cargo metadata names, so it needs the features of the build.
  for (const command of ['build', 'metadata']) assert.match(mac, new RegExp(`^ *cargo ${command} .*--features "\\$features"`, 'm'));
  assert.deepEqual(/foreach \(\$marker in (.+)\) \{/.exec(windows)[1].split(', '), markers.map((marker) => `'${marker}'`));
  assert.deepEqual(/for marker in (.+); do/.exec(mac)[1].split(' '), markers);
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
  assert.ok(text.includes('The Apple Music helper has its own notices in Contents/Helpers/apple-player/BananaMusicPlayer.app/Contents/Resources.\n'));
  assert.doesNotMatch(text, /BananaMusic\.exe|WebView2/);
});

test('the Mac and Windows scripts refuse the same addresses of a backup token server and uncommitted changes, with the same words', () => {
  const [windows, mac] = [read('tools/windows/package.ps1'), read('tools/macos/package.sh')];
  for (const same of [
    '^https://[a-z0-9-]+(\\.[a-z0-9-]+)*\\.[a-z]{2,}$',
    'BANANA_APPLE_TOKEN_SERVER must look like https://tokens.example.com, with nothing after the name, at most 200 characters and not a name of Apple.',
    'The checkout has uncommitted changes. An installer must match a commit.',
    'BANANA_APPLE_TOKEN_SERVER is not set. An installed Banana keeps the address it was built with, so set it, or pass ',
  ]) for (const script of [windows, mac]) assert.ok(script.includes(same), same);
});

test('the Mac app asks only for places that hold music and for the local network, and macOS does not end it without a word', () => {
  const script = read('tools/macos/package.sh');
  const keys = [...script.matchAll(/<key>(NS\w+)<\/key>\n\t<(?:true\/|string>Banana finds and plays the music you keep .+\.<\/string)>/g)];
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
  // Only the local network has another reason: a Mash, and the pairing of Soloist.
  const network = '\t<key>NSLocalNetworkUsageDescription</key>\n\t<string>Banana finds a Mash on your network. The Spotify app finds Banana there, so that you can pair it with Soloist.</string>\n';
  assert.equal(script.split(network).length, 2);
  assert.equal(script.match(/<key>NS/g).length, keys.length + 1);
});

test('macOS opens the links to a Mash with the Mac app, and links of no other kind', () => {
  const scheme = /^pub const LINK_SCHEME: &str = "(.+)";$/m.exec(read('crates/banana-listen/src/relay.rs'))[1];
  const lists = read('tools/macos/package.sh').matchAll(/<key>CFBundleURLSchemes<\/key>\s*<array>\s*(.*?)\s*<\/array>/gs);
  assert.deepEqual([...lists].map((m) => m[1]), [`<string>${scheme}</string>`]);
});

if (process.platform === 'darwin' && process.arch === 'arm64') {
  const run = (command, args, env = {}, cwd = root) => spawnSync(command, args, { encoding: 'utf8', cwd, env: { ...process.env, BANANA_SIGN_IDENTITY: '', BANANA_APPLE_TOKEN_SERVER: '', ...env } });
  const pack = (args, env, cwd) => run('/bin/sh', [path.join(root, 'tools/macos/package.sh'), ...args], env, cwd);
  /** Banana.app is not for Macs with this processor. A program for it is refused, alone or next to one for Apple silicon. */
  const otherArch = 'x86_64';
  const refusedArch = (file, archs) => new RegExp(`^package\\.sh: Banana\\.app is only for Macs with Apple silicon, .*/${file} is ${archs}\\.$`, 'm');
  const version = /^\[workspace\.package\]\nversion = "(.+)"$/m.exec(read('Cargo.toml'))[1];
  const diskImage = `Banana-${version}-arm64.dmg`;

  /** C for a small program with a text and these names in it, a name that only strip takes out and one name from macOS. */
  const source = (text, names = markers) => `extern int optind;\nconst char text[] = ${text};\nconst char names[] = "${names}";\n__attribute__((used)) static int local_name;\nint main(void) { return !optind; }\n`;

  /** Compiles a small C file that has the name of a `folder` in it. */
  function compile(file, { arch = 'arm64', folder = '/Users/Shared/', options = [], names } = {}) {
    fs.writeFileSync(`${file}.c`, source(`"${folder}main.rs"`, names));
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
    // macOS checks every new program before it runs, and that takes a while. So the stand-ins of a test are links to one program.
    const one = path.join(dir, 'stand-in');
    if (!fs.existsSync(one)) fs.writeFileSync(one, '#!/bin/sh\n. "$0.sh"\n', { mode: 0o755 });
    fs.symlinkSync(one, path.join(bin, command));
    fs.writeFileSync(path.join(bin, `${command}.sh`), script);
    return { PATH: `${bin}:${rest}` };
  }

  /**
   * A PATH with stand-ins for the download of esbuild and for what it does. The "package" is a text, and `shasum` knows only that one.
   * They write down their steps in `asked-join`.
   */
  function standInJoiner(dir, prior) {
    const asked = path.join(dir, 'asked-join');
    const [pinned] = /(?<=^esbuild_sha256=).+$/m.exec(read('tools/macos/package.sh'));
    const step = (words) => `echo ${words} >>'${asked}'`;
    const curl = fake(dir, 'curl', `${step('download')}\nfor last; do [ "$before" != -o ] || file=$last; before=$last; done\necho "\${PACKAGE-package}" >"$file"`, prior);
    const shasum = fake(dir, 'shasum', `[ $# = 2 ] || exec /usr/bin/shasum "$@"\n[ "$(cat)" = package ] && echo '${pinned}  -' || echo '0  -'`, curl.PATH);
    return fake(dir, 'tar', `${step('unpack')}\nmkdir -p "$4/package/bin" && ln -s /usr/bin/true "$4/package/bin/esbuild"`, shasum.PATH);
  }


  /**
   * A PATH with stand-ins for the steps that need the real Electron, a download of over 100 MB, and for castLabs' tool. The helper
   * is a small one with the same shape: an app with a framework and other apps inside.
   */
  function standInHelper(dir) {
    const [ready, asked] = ['helper', 'asked-node'].map((name) => path.join(dir, name));
    const player = path.join(ready, 'BananaMusicPlayer.app');
    const bundle = (folder, name, program, info) => {
      fs.mkdirSync(path.dirname(path.join(folder, program)), { recursive: true });
      fs.mkdirSync(path.dirname(path.join(folder, info)), { recursive: true });
      fs.copyFileSync(path.join(dir, 'program'), path.join(folder, program));
      fs.writeFileSync(path.join(folder, info), `<plist version="1.0"><dict><key>CFBundleExecutable</key><string>${name}</string><key>CFBundleIdentifier</key><string>test.${name.replaceAll(/[ ()]+/g, '-')}</string></dict></plist>`);
    };
    const inApp = (name) => [name, `Contents/MacOS/${name}`, 'Contents/Info.plist'];
    bundle(player, ...inApp('BananaMusicPlayer'));
    for (const kind of ['', ' (GPU)', ' (Plugin)', ' (Renderer)']) {
      const name = `Banana Music Player Helper${kind}`;
      bundle(path.join(player, `Contents/Frameworks/${name}.app`), ...inApp(name));
    }
    const framework = path.join(player, 'Contents/Frameworks/Electron Framework.framework');
    bundle(framework, 'Electron Framework', 'Versions/A/Electron Framework', 'Versions/A/Resources/Info.plist');
    fs.symlinkSync('A', path.join(framework, 'Versions/Current'));
    for (const name of ['Electron Framework', 'Resources']) fs.symlinkSync(`Versions/Current/${name}`, path.join(framework, name));
    const node = `case $1 in
  */join-ui.mjs)
    echo join >>'${dir}/asked-join'
    [ -x "$2" ] && [ ! -e "$3" ] && mkdir "$3" && echo joined >"$3/index.html"
    exit $? ;;
  apps/apple-player/scripts/*) ;; *) exec '${process.execPath}' "$@" ;; esac
set -e
step=\${1##*/}\${2:+ $2}
[ "$step" != setup.mjs ] || [ "$npm_config_ignore_scripts" != true ] || step="$step ignoring scripts"
echo "$step" >>'${asked}'
case $step in
  *copy) cp -R '${ready}' "$3" ;;
  *brand) mkdir "$3/BananaMusicPlayer.app/Contents/Resources"; cp "$4" "$3/BananaMusicPlayer.app/Contents/Resources" ;;
  *list) codesign --verify --deep --strict "$3/BananaMusicPlayer.app"; cd "$3"; find . -type f -exec shasum -a 256 {} + | sort >"$4" ;;
esac`;
    const git = 'case $1 in status) [ -z "$CHANGED" ] || echo " M Cargo.toml" ;; rev-parse) echo 0123abc ;; esac';
    return fake(dir, 'node', node, fake(dir, 'python3', '', fake(dir, 'git', git).PATH).PATH);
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

  /**
   * Everything in a folder: the permissions, the name and, for a file, the hash of its bytes. It doesn't follow links, as Node's
   * `recursive` does: the one in a disk image goes to every app on this Mac.
   */
  const contents = (folder, inside = '') => fs.readdirSync(path.join(folder, inside)).sort().flatMap((entry) => {
    const name = path.join(inside, entry);
    const file = path.join(folder, name);
    const stat = fs.lstatSync(file);
    const hash = stat.isFile() && createHash('sha256').update(fs.readFileSync(file)).digest('hex');
    return [[(stat.mode & 0o777).toString(8), name, hash], ...(stat.isDirectory() ? contents(folder, name) : [])];
  });

  /** Checks that the signature of an app is valid and asks macOS for no special right. */
  function checkSignature(app) {
    const signature = run('codesign', ['--verify', '--strict', '--verbose=2', app]);
    assert.equal(signature.status, 0, signature.stderr);
    assert.equal(run('codesign', ['--display', '--entitlements', '-', '--xml', app]).stdout, '');
  }

  /** What a stand-in for hdiutil does to open and close a disk image: it copies the folder that the image was made from. */
  const disk = `case $1 in
  attach) while [ "$1" != -mountpoint ]; do shift; done; cp -R "$2/../disk/." "$2" ;;
  detach) for place; do :; done; rm -rf "$place"/* ;;
esac`;

  test('package.sh makes a signed app with every icon size, and the same bytes the second time', (t) => {
    const { dir, program, out } = standIn(t);
    const app = path.join(out, 'Banana.app');
    fs.chmodSync(program, 0o644); // A download can lose the permission to run.
    const first = pack(['--binary', program, '--out', out]);
    assert.equal(first.status, 0, first.stderr);
    assert.match(first.stdout, /^The signature is temporary/m);
    assert.match(first.stderr, /^Warning: the app has no THIRD-PARTY-LICENSES\.txt/m);
    assert.match(first.stderr, /^Warning: the app has no Apple Music helper/m);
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
    const strict = fake(dir, 'cp', 'umask 077; exec /bin/cp "$@"');
    const spacing = fake(dir, 'lipo', 'names=$(/usr/bin/lipo "$@") && printf "%s \\n" "$names"', strict.PATH);
    const second = pack(['--binary', 'program', '--out', path.basename(out)], spacing, dir);
    assert.equal(second.status, 0, second.stderr);
    assert.deepEqual(contents(out), files);

    const info = JSON.parse(run('plutil', ['-convert', 'json', '-o', '-', path.join(app, 'Contents/Info.plist')]).stdout);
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
      CFBundleURLTypes: [{ CFBundleTypeRole: 'Viewer', CFBundleURLName: identifier, CFBundleURLSchemes: ['banana-music'] }],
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
      NSLocalNetworkUsageDescription: 'Banana finds a Mash on your network. The Spotify app finds Banana there, so that you can pair it with Soloist.',
    });
    // macOS starts the app by running this file. The test doesn't, because macOS would list this app as installed.
    const packed = path.join(app, 'Contents/MacOS', info.CFBundleExecutable);
    assert.ok(fs.readFileSync(packed).includes('local_name')); // Someone else's program goes in as it is.
    checkSignature(app);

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
    fs.writeFileSync(path.join(out, diskImage), 'old image');
    const files = contents(out);
    const fail = (binary, command, script, { args = [], ...env } = {}) => {
      const result = pack(['--binary', binary, '--out', out, ...args], { ...env, ...fake(dir, command, script, env.PATH) });
      assert.equal(result.status, 1, command);
      assert.deepEqual(contents(out), files, command);
      return result.stderr;
    };

    // The real sips skips a picture it can't use and still ends well. This one makes only the smallest.
    assert.match(fail(program, 'sips', 'case $* in *icon_16x16.png*) exec /usr/bin/sips "$@" ;; esac'), /The icon does not have all 10 sizes/);

    for (const marker of markers) {
      // The linker writes the name of the file into the program, so that must not be the marker.
      const lacking = compile(path.join(dir, 'lacking'), { names: without(marker) });
      for (const args of [[], ['--dmg']]) assert.match(fail(lacking, 'codesign', '', { args }), refused(marker));
    }
    // A search that fails says nothing about the program.
    assert.match(fail(program, 'grep', 'case $* in *listenTogether*) exit 2 ;; esac; exec /usr/bin/grep "$@"'), /^package\.sh: Can't look for listenTogether in /m);

    // The check of the processors must not pass because nobody looked.
    assert.match(fail(program, 'file', 'exit 1'), /Can't look for the programs in the app/);
    assert.match(fail(program, 'find', 'exit 1'), /Can't look for the programs in the app/);
    for (const answer of ['', 'echo "x: data"', `echo "x: Mach-O 64-bit executable ${otherArch}"`]) {
      assert.match(fail(program, 'file', answer), /not for Apple silicon alone, or no program was found/, answer);
    }

    // This codesign writes down what it is asked, and then finds the signature not valid.
    const [asked, certificate] = [path.join(dir, 'asked'), 'Developer ID Application: Nobody (TEAM)'];
    fail(program, 'codesign', `printf '%s\\n' "$@" >>'${asked}'; [ "$1" != --verify ]`, { BANANA_SIGN_IDENTITY: certificate });
    assert.deepEqual(fs.readFileSync(asked, 'utf8').trim().split('\n').map((line) => path.basename(line)),
      ['--force', '--sign', certificate, '--options', 'runtime', '--timestamp', 'Banana.app', '--verify', '--deep', '--strict', 'Banana.app']);

    // By the time this mv fails, the script has moved the old app away and has a new disk image.
    // It packs a program that names someone's folder and has misaligned names. Both only bring a warning.
    const foreign = misalign(compile(path.join(dir, 'foreign'), { folder: '/Users/someone/' }));
    const imaging = fake(dir, 'hdiutil', disk, fake(dir, 'diskutil', 'for file; do :; done; echo image >"$file"').PATH);
    const warnings = fail(foreign, 'mv', 'case $1 in */.banana.*/Banana.app) exit 1 ;; esac; exec /bin/mv "$@"', { args: ['--dmg'], ...imaging });
    // The new app is in and its disk image is not when someone stops the script, and then stops it again at each step of the way back.
    fail(program, 'mv', '/bin/mv "$@"; case $2 in */old.app) ;; *) kill "$PPID" ;; esac', { args: ['--dmg'], ...imaging });
    // Ctrl+C also reaches the command that runs. On the way back, no mv may stop before it has moved the app.
    const pressed = 'case $1 in */disk/Banana.app) /bin/mv "$@"; kill -INT "$PPID"; exit ;; esac; case $2 in */old.app) ;; *) kill -INT $$ ;; esac; exec /bin/mv "$@"';
    fail(program, 'mv', pressed, { args: ['--dmg'], ...imaging });
    assert.match(warnings, /^Warning: .*foreign contains folder names of the Mac that built it/m);
    assert.match(warnings, /^Warning: the symbol names in .*foreign are misaligned/m);
  });

  test('package.sh --dmg puts the app and a link to Applications in a compressed disk image', (t) => {
    const { dir, program, out } = standIn(t);
    oldApp(out, identifier);
    fs.writeFileSync(path.join(out, diskImage), 'old image');
    const made = pack(['--dmg', '--binary', program, '--out', out]);
    assert.equal(made.status, 0, made.stderr);
    const [app, image] = ['Banana.app', diskImage].map((name) => path.join(out, name));
    const sum = createHash('sha256').update(fs.readFileSync(image)).digest('hex');
    assert.ok(made.stdout.startsWith(`Banana ${version} (arm64): ${app}\nDisk image: ${image}\nSHA-256: ${sum}\nThe signature is temporary`), made.stdout);
    assert.match(made.stderr, /Don't share this app\.$/m);
    assert.deepEqual(fs.readdirSync(out).sort(), [diskImage, 'Banana.app']);
    assert.equal(fs.statSync(image).mode & 0o777, 0o644);
    assert.equal(run('hdiutil', ['imageinfo', '-format', image]).stdout.trim(), 'ULMO');
    assert.match(run('codesign', ['--verify', image]).stderr, /not signed at all/);

    const disk = path.join(dir, 'disk');
    fs.mkdirSync(disk);
    // With -nobrowse, neither the Finder nor the person at this Mac sees the disk.
    const attached = run('hdiutil', ['attach', '-nobrowse', '-readonly', '-mountpoint', disk, image]);
    assert.equal(attached.status, 0, attached.stderr);
    try {
      assert.match(run('diskutil', ['info', '-plist', disk]).stdout, /<key>VolumeName<\/key>\s*<string>Banana<\/string>/);
      // Nothing else is on the disk, not even hidden. Only macOS itself may keep a list of changes there.
      assert.deepEqual(fs.readdirSync(disk).filter((name) => name !== '.fseventsd').sort(), ['Applications', 'Banana.app']);
      assert.equal(fs.readlinkSync(path.join(disk, 'Applications')), '/Applications');
      assert.deepEqual(contents(path.join(disk, 'Banana.app')), contents(app));
      assert.ok(contents(app).every(([mode]) => mode === '755' || mode === '644'));
      checkSignature(path.join(disk, 'Banana.app'));
    } finally {
      run('hdiutil', ['detach', '-force', disk]);
    }

    const before = fs.readFileSync(image);
    assert.equal(pack(['--binary', program, '--out', out]).status, 0);
    assert.deepEqual(fs.readFileSync(image), before, 'without --dmg the image from an earlier run stays');
  });

  test('package.sh says so when macOS does not close the disk image, and names the place', (t) => {
    const { dir, program, out } = standIn(t);
    const { PATH } = fake(dir, 'hdiutil', `[ "$1" != detach ] || exit 1\n${disk}`, fake(dir, 'diskutil', 'for file; do :; done; echo image >"$file"').PATH);
    const made = pack(['--binary', program, '--out', out, '--dmg'], { PATH });
    assert.equal(made.status, 0, made.stderr);
    const [left] = fs.readdirSync(out).filter((name) => name.startsWith('.banana.'));
    assert.deepEqual(fs.readdirSync(path.join(out, left)), ['image'], 'the rest is gone');
    assert.ok(made.stderr.includes(`Warning: macOS keeps the disk image open at ${path.join(out, left, 'image')}. Close it with: `), made.stderr);
  });

  test('package.sh --help names every option', () => {
    const help = pack(['--help']).stdout;
    for (const [, option] of read('tools/macos/package.sh').matchAll(/^    (--[a-z-]+)\)/gm)) assert.match(help, new RegExp(`^ {2}${option} `, 'm'));
  });

  test('package.sh --dmg tries again when macOS is busy, and keeps the old app and disk image when it cannot finish', (t) => {
    const { dir, program, out } = standIn(t);
    const asked = path.join(dir, 'asked');
    oldApp(out, identifier);
    fs.writeFileSync(path.join(out, diskImage), 'old image');
    let files = contents(out);
    const write = 'for file; do :; done; echo image >"$file"';
    /** Runs package.sh with these commands instead of the real ones. Gives what it asked of them, and its messages. */
    const fail = (commands, env) => {
      fs.writeFileSync(asked, '');
      const standIns = (rest, [command, script]) => fake(dir, command, `printf '%s\\n' ${command} "$@" >>'${asked}'\n${script}`, rest.PATH);
      const { PATH } = Object.entries(commands).reduce(standIns, process.env);
      const result = pack(['--binary', program, '--out', out, '--dmg'], { PATH, ...env });
      assert.equal(result.status, 1);
      assert.deepEqual(contents(out), files);
      return [fs.readFileSync(asked, 'utf8').trim().split('\n').map((line) => path.basename(line)).join(' '), result.stderr];
    };
    const diskutil = 'diskutil image create from --format ULMO --volumeName Banana disk Banana.dmg';
    const hdiutil = 'hdiutil create -srcfolder disk -volname Banana -format ULMO -ov Banana.dmg';
    const busy = 'echo "create failed - Resource busy" >&2; exit 1';

    const [gaveUp, reason] = fail({ diskutil: busy, hdiutil: busy, sleep: '' });
    assert.equal(gaveUp, [diskutil, hdiutil, 'sleep 5', diskutil, hdiutil, 'sleep 5', diskutil, hdiutil].join(' '));
    assert.match(reason, /Resource busy\npackage\.sh: macOS can't make the disk image/);

    // The second try works. Then the new app goes in, and the last step fails.
    const second = `[ "$1" != create ] || { [ "$(grep -c '^create$' '${asked}')" -gt 3 ] || exit 1; ${write}; }\n${disk}`;
    const lastStep = `case $* in *${diskImage}) exit 1 ;; esac; exec /bin/mv "$@"`;
    const [retried] = fail({ diskutil: 'exit 1', hdiutil: second, sleep: '', mv: lastStep });
    assert.match(retried, new RegExp(`^${[diskutil, hdiutil, 'sleep 5', diskutil, hdiutil, 'hdiutil verify -quiet Banana.dmg',
      'hdiutil attach -quiet -nobrowse -noautoopen -readonly -mountpoint image Banana.dmg', 'hdiutil detach -quiet image', 'mv '].join(' ')}`));

    // This image is signed and no disk image at all. Only the real hdiutil notices.
    const certificate = 'Developer ID Application: Nobody (TEAM)';
    const [signed, damaged] = fail({ diskutil: write, codesign: '' }, { BANANA_SIGN_IDENTITY: certificate });
    assert.ok(signed.endsWith(`${diskutil} codesign --sign ${certificate} --timestamp --identifier ${identifier}.dmg Banana.dmg codesign --verify --strict Banana.dmg`), signed);
    assert.match(damaged, /The disk image is damaged/);

    // With no old app in the folder, the new one doesn't stay behind either.
    fs.rmSync(path.join(out, 'Banana.app'), { recursive: true });
    files = contents(out);
    fail({ diskutil: write, hdiutil: disk, mv: lastStep });
  });

  test('package.sh says what is wrong and leaves nothing behind', (t) => {
    const { dir, program, out } = standIn(t);
    const [other, both, object, library, archive] = ['other', 'both', 'part.o', 'library.dylib', 'library.a'].map((name) => path.join(dir, name));
    compile(other, { arch: otherArch });
    assert.equal(run('lipo', ['-create', '-output', both, program, other]).status, 0);
    compile(object, { options: ['-c'] });
    compile(library, { options: ['-dynamiclib'] });
    assert.equal(run('ar', ['rcs', archive, object]).status, 0);
    const locked = path.join(dir, 'locked');
    fs.mkdirSync(locked, { mode: 0o555 });
    const [taken, bare, folder] = ['taken', 'bare', 'folder'].map((name) => path.join(dir, name));
    oldApp(taken, `${identifier}.other`);
    fs.mkdirSync(path.join(bare, 'Banana.app'), { recursive: true });
    fs.mkdirSync(path.join(folder, diskImage), { recursive: true });
    const theirs = contents(taken);
    const committed = fake(dir, 'git', '', '/usr/bin:/bin:/usr/sbin:/sbin');
    for (const [args, message, env] of [
      [['--binary', path.join(dir, 'missing'), '--out', out], /There is no program at .*missing/],
      [['--binary', path.join(dir, 'program.c'), '--out', out], /program\.c is not a macOS program/],
      [['--binary', other, '--out', out], refusedArch('other', otherArch)],
      [['--binary', both, '--out', out], refusedArch('both', `.*${otherArch}.*`)],
      [['--binary', program, '--out', out], /^package\.sh: Banana\.app can only be built on a Mac with Apple silicon\. .* put "arch -arm64" in front of the command\.$/m, fake(dir, 'uname', '[ "$1" = -s ] && echo Darwin || echo another')],
      [['--binary', object, '--out', out], /part\.o is not a finished program/],
      [['--binary', library, '--out', out], /library\.dylib is not a finished program/],
      [['--binary', archive, '--out', out], /library\.a is not a finished program/],
      [['--binary', program, '--out', out], /Can't tell which macOS .*program needs/, fake(dir, 'vtool', 'exit 1')],
      [['--binary', program, '--out', out], /program needs macOS 15\.1, but Banana\.app has to open on macOS 15\.0/, fake(dir, 'vtool', 'echo "  version 15.1"')],
      [['--binary', program, '--out', locked], /Can't write to the folder .*locked/],
      [['--binary', program, '--out', taken], /Banana\.app is a different app/],
      [['--binary', program, '--out', bare], /Banana\.app is a different app/],
      [['--binary', program, '--out', folder, '--dmg'], /-arm64\.dmg is a folder/],
      [['--out', out, '--no-vmp-signature', '--no-token-server'], /cargo is not on the PATH/, committed],
      [['--out', out, '--no-vmp-signature', '--no-token-server'], /node is not on the PATH/, fake(dir, 'cargo', 'exit 1', committed.PATH)],
      [['--binary'], /--binary needs a file/],
      [['--bin', program], /Unknown option: --bin/],
    ]) {
      const result = pack(args, env);
      assert.equal(result.status, 1, args.join(' '));
      assert.match(result.stderr, message);
    }
    assert.deepEqual(contents(taken), theirs);
    assert.deepEqual([out, locked, bare, folder, path.join(folder, diskImage)].map((place) => fs.readdirSync(place)), [[], [], ['Banana.app'], [diskImage], []]);
  });

  test("package.sh leaves out castLabs' signature or the backup token server only when it is told to", (t) => {
    const { dir, program, out } = standIn(t);
    const [seal, tool] = [path.join(dir, 'Electron Framework.sig'), fake(dir, 'python3', '')];
    fs.writeFileSync(seal, 'signature');
    const server = (address) => ({ ...tool, BANANA_APPLE_TOKEN_SERVER: address });
    const bad = ['http://tokens.example.com', 'https://tokens', 'https://tokens.example.com/', 'https://Tokens.example.com', 'https://tokens.example.com:8443', 'https://tokens.example.com\nhttps://a.example.com', 'https://api.apple.com', 'https://apple.com', `https://${'a'.repeat(200)}.example.com`];
    for (const [args, message, env] of [
      [['--no-token-server'], /castLabs' signature is missing\. .* Apple refuses to play full songs/],
      [['--vmp-signature', seal, '--no-vmp-signature', '--no-token-server'], /not both/],
      [['--vmp-signature', path.join(dir, 'missing'), '--no-token-server'], /There is no castLabs signature at .*missing/],
      [['--vmp-signature'], /--vmp-signature needs a file/],
      [['--vmp-signature', seal, '--no-token-server'], /needs castlabs-evs for the python3 on the PATH/, fake(dir, 'python3', 'exit 1')],
      [['--vmp-signature', seal], /BANANA_APPLE_TOKEN_SERVER is not set/, tool],
      [['--vmp-signature', seal], /BANANA_APPLE_TOKEN_SERVER is not set/, server(' ')],
      [['--vmp-signature', seal, '--no-token-server'], /BANANA_APPLE_TOKEN_SERVER is set\. Clear it/, server('https://tokens.example.com')],
      ...bad.map((address) => [['--vmp-signature', seal], /BANANA_APPLE_TOKEN_SERVER must look like/, server(address)]),
      ...[['--vmp-signature', seal], ['--no-vmp-signature'], ['--no-token-server']].map((extra) => [['--binary', program, ...extra], /are for the Apple Music helper/]),
    ]) {
      const result = pack(['--out', out, ...args], env);
      assert.equal(result.status, 1, args.join(' '));
      assert.match(result.stderr, message);
    }
    assert.ok(!fs.existsSync(out));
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
# Without the joined page, the real one builds in the page as it is in the checkout.
[ -n "$BANANA_JOINED_UI" ] || PAGE='<link rel=\\"modulepreload\\">'
cat >'${dir}/helper.c' <<EOF
const char page[] = "\${PAGE-$(cat "$BANANA_JOINED_UI/index.html")}";
const char server[] = "\${OTHER_SERVER-$BANANA_APPLE_TOKEN_SERVER}";
__asm__(".const\\n.incbin \\"\${OTHER_LIST-$BANANA_APPLE_HELPER_FILES}\\"\\n.text");
EOF
cc -c -o '${dir}/helper.o' '${dir}/helper.c'
cc -o '${target}/release/banana' '${dir}/library.o' '${dir}/helper.o'`, standInJoiner(dir, standInHelper(dir).PATH).PATH);
    const [seal, tokens] = [path.join(dir, 'Electron Framework.sig'), 'https://tokens.example.com'];
    fs.writeFileSync(seal, 'signature');
    const build = (text, env, held, args = ['--vmp-signature', seal]) => {
      fs.writeFileSync(library, source(text, held));
      for (const asked of ['asked-build', 'asked-node']) fs.rmSync(path.join(dir, asked), { force: true });
      return pack(['--out', out, ...args], { HOME: dir, CARGO_HOME: '', CARGO_TARGET_DIR: target, BANANA_APPLE_TOKEN_SERVER: tokens, BANANA_DISCORD_CLIENT_ID: '24681357', ...cargo, ...env });
    };

    const built = build('__FILE__');
    assert.equal(fs.readFileSync(path.join(dir, 'asked-join'), 'utf8'), 'download\nunpack\njoin\n');
    assert.equal(built.status, 0, built.stderr);
    checkSignature(path.join(out, 'Banana.app'));
    assert.match(built.stdout, /^Commit: 0123abc\nBackup token server: https:\/\/tokens\.example\.com$/m);
    // The helper comes from the pinned Electron, with the icon and castLabs' signature, and is signed when its files are listed.
    const packed = path.join(out, 'Banana.app/Contents/Helpers/apple-player');
    const framework = 'BananaMusicPlayer.app/Contents/Frameworks/Electron Framework.framework/Versions/A/Resources';
    assert.equal(fs.readFileSync(path.join(packed, framework, 'Electron Framework.sig'), 'utf8'), 'signature');
    assert.equal(run('codesign', ['--verify', '--deep', '--strict', path.join(packed, 'BananaMusicPlayer.app')]).status, 0);
    assert.deepEqual(fs.readFileSync(path.join(dir, 'asked-node'), 'utf8').trim().split('\n'), ['setup.mjs ignoring scripts', 'verify-dist.mjs', 'stage.mjs copy', 'stage.mjs brand', 'stage.mjs list', 'stage.mjs list', 'stage.mjs list']);
    const names = (program) => ['/cargo/library.c', '_main', 'local_name', dir].filter((name) => fs.readFileSync(program).includes(name));
    assert.deepEqual(names(path.join(target, 'release/banana')), ['/cargo/library.c', '_main', 'local_name', dir]);
    assert.deepEqual(names(path.join(out, 'Banana.app/Contents/MacOS/Banana')), ['/cargo/library.c', '_main']);
    const [command, flags, strip] = fs.readFileSync(path.join(dir, 'asked-build'), 'utf8').split('\n');
    assert.equal(command, `build -p banana-desktop --release --locked --features ${features} --bin banana --target-dir ${target}`);
    assert.deepEqual(flags.split('\x1f'), [[path.dirname(library), '/cargo'], [fs.realpathSync(root), '/banana'], [target, '/banana/target']]
      .map(([from, to]) => `--remap-path-prefix=${from}=${to}`));
    // Without this, macOS 27 refuses to load parts of the compiler and the real build stops. Banana's own symbol names would be misaligned too.
    assert.equal(strip, 'none');
    const [listed] = fs.readFileSync(path.join(dir, 'asked-metadata'), 'utf8').split('\n');
    assert.equal(listed, `metadata --format-version 1 --locked --filter-platform host-tuple --features ${features}`);
    const resources = path.join(out, 'Banana.app/Contents/Resources');
    assert.deepEqual(fs.readdirSync(resources).sort(), ['Banana.icns', ...legal].sort());
    assert.match(fs.readFileSync(path.join(resources, 'THIRD-PARTY-LICENSES.txt'), 'utf8'), /^Third-party software in Banana\.app\n[^]*Text of a/);
    assert.doesNotMatch(built.stderr, /Warning/);
    assert.doesNotMatch(built.stdout + built.stderr, /24681357/);

    // Without Discord's number the app is made all the same, and the script says what it lacks, as the one for the Windows installer does.
    for (const missing of [undefined, '']) {
      const quiet = build('__FILE__', { BANANA_DISCORD_CLIENT_ID: missing });
      assert.equal(quiet.status, 0, quiet.stderr);
      assert.deepEqual(quiet.stderr.match(/^Warning: .*/gm), ['Warning: BANANA_DISCORD_CLIENT_ID is not set. Discord status will show as unavailable in this build.']);
    }

    // The disk image is checked with the app on it.
    const imaged = build('__FILE__', {}, undefined, ['--vmp-signature', seal, '--dmg']);
    assert.equal(imaged.status, 0, imaged.stderr);
    const plain = build('__FILE__', { BANANA_APPLE_TOKEN_SERVER: '' }, undefined, ['--no-vmp-signature', '--no-token-server']);
    assert.equal(plain.status, 0, plain.stderr);
    assert.match(plain.stdout, /^Backup token server: none$/m);
    assert.match(plain.stderr, /^Warning: the Apple Music helper has no castLabs signature: .* Apple refuses to play full songs\.$/m);
    assert.ok(!fs.existsSync(path.join(packed, framework, 'Electron Framework.sig')));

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

    // An installer must match a commit, so nothing starts and nothing is left behind.
    const changed = build('__FILE__', { CHANGED: 'yes' });
    assert.equal(changed.status, 1);
    assert.match(changed.stderr, /^package\.sh: The checkout has uncommitted changes\. An installer must match a commit\.$/m);
    assert.ok(!fs.existsSync(path.join(dir, 'asked-node')));

    // With a certificate, every program of the helper may make code while it runs, and only two may load what Google signed.
    fs.writeFileSync(path.join(dir, 'a/LICENSE'), 'Text of a');
    const certificate = 'Developer ID Application: Nobody (TEAM)';
    const certified = build('__FILE__', { BANANA_SIGN_IDENTITY: certificate, ...fake(dir, 'codesign', `[ "$1" = --force ] || exec /usr/bin/codesign "$@"
case $* in *"--sign ${certificate} --options runtime --timestamp"*) ;; *) exit 1 ;; esac
rights=
while [ $# -gt 1 ]; do [ "$1" != --entitlements ] || rights=$2; shift; done
exec /usr/bin/codesign --force --sign - \${rights:+--entitlements "$rights"} "$1"`, cargo.PATH) });
    assert.equal(certified.status, 0, certified.stderr);
    const rights = (app) => [...run('codesign', ['--display', '--entitlements', '-', '--xml', path.join(packed, app)]).stdout.matchAll(/<key>com\.apple\.security\.cs\.([a-z-]+)<\/key><true\/>/g)].map((m) => m[1]).sort();
    const inside = (name) => `BananaMusicPlayer.app/Contents/Frameworks/Banana Music Player Helper${name}.app`;
    for (const app of ['BananaMusicPlayer.app', inside(' (GPU)'), inside(' (Renderer)')]) assert.deepEqual(rights(app), ['allow-jit'], app);
    for (const app of [inside(''), inside(' (Plugin)')]) assert.deepEqual(rights(app), ['allow-jit', 'disable-library-validation'], app);
    checkSignature(path.join(out, 'Banana.app'));

    // A signature for another Electron stops the script before the long build.
    const wrong = build('__FILE__', { ...fake(dir, 'python3', '[ "$1" != -m ] || { echo "Failed to verify signature"; exit 1; }', cargo.PATH) });
    assert.equal(wrong.status, 1);
    assert.match(wrong.stderr, /Failed to verify signature\npackage\.sh: castLabs' signature doesn't fit the Apple Music helper/);
    assert.ok(!fs.existsSync(path.join(dir, 'asked-build')));
    fs.writeFileSync(path.join(dir, 'other-list'), 'another list\n');

    fs.rmSync(out, { recursive: true });
    // Stands in for strip: it does its work, and then leaves the names of that same program misaligned.
    const strips = path.join(dir, 'strip.mjs');
    fs.writeFileSync(strips, `import fs from 'node:fs';\n${misalign}\nmisalign(process.argv[2]);\n`);
    for (const [text, message, env, held] of [
      [`"${dir}/main.rs"`, /^package\.sh: The program contains folder names of the Mac that built it/m],
      ['"/Users/someone/main.rs"', /^package\.sh: The program contains folder names of the Mac that built it/m],
      ...markers.map((marker) => ['__FILE__', refused(marker), {}, without(marker)]),
      ['__FILE__', /^package\.sh: The program was built without the joined page\.$/m, { PAGE: '<link rel=\\"modulepreload\\">' }],
      ['__FILE__', /^package\.sh: The program does not contain the address of the backup token server\.$/m, { OTHER_SERVER: '' }],
      ['__FILE__', /^package\.sh: The program does not contain the list of the files of the Apple Music helper\.$/m, { OTHER_LIST: path.join(dir, 'other-list') }],
      ['__FILE__', refusedArch('release/banana', otherArch), fake(dir, 'lipo', `echo ${otherArch}`, cargo.PATH)],
      ['__FILE__', /^package\.sh: The symbol names in the program are misaligned/m, fake(dir, 'xcrun', `/usr/bin/xcrun "$@" && exec '${process.execPath}' '${strips}' "$3"`, cargo.PATH)],
      ['__FILE__', /^package\.sh: The symbol names in the program are misaligned/m, fake(dir, 'otool', '[ "$1" = -hv ] && exec /usr/bin/otool "$@"', cargo.PATH)],
    ]) {
      const result = build(text, env, held);
      assert.equal(result.status, 1);
      assert.match(result.stderr, message);
      assert.deepEqual(fs.readdirSync(out), []);
    }
  });
}
