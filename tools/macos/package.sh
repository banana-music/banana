#!/bin/sh
# Builds Banana.app for macOS and, with --dmg, the disk image to install it from. It publishes nothing. See docs/macos-app.md.
#   sh tools/macos/package.sh --vmp-signature <file> [--no-token-server] [--out <folder>] [--dmg]
#   sh tools/macos/package.sh --binary <file> [--out <folder>] [--dmg]
# Needs Apple's Command Line Tools and, without --binary, Rust, CMake, Node.js 22 and internet access.
set -eu
umask 022

# Don't change it after a release: macOS would see another app and ask for every permission again.
identifier=io.github.banana-music.banana
# The oldest macOS that opens the app. The build gets the same number.
minimum=15.0
# esbuild for Macs with Apple silicon, its official package, in the version of the Windows installer. It joins the page's code files
# (tools/windows/join-ui.mjs); nothing of it goes into Banana. The first build downloads it.
esbuild_url=https://registry.npmjs.org/@esbuild/darwin-arm64/-/darwin-arm64-0.28.2.tgz
esbuild_sha256=1980cde09749094452b20d36ff267585ccb3f72749c7bc97291cd9996ccf5a2a
# The Cargo features of banana-desktop that a public build has, the same as on Windows (tools/windows/package.ps1).
features=accounts,listen-together,listen-apple

fail() {
  printf 'package.sh: %s\n' "$*" >&2
  exit 1
}

usage() {
  cat <<'EOF'
Usage: sh tools/macos/package.sh [options]

  --vmp-signature <file>  castLabs' signature for the Apple Music helper, the
                          "Electron Framework.sig" for this Electron. Checking
                          it needs castlabs-evs for python3.
  --no-vmp-signature      Build without it. Apple then refuses full songs.
  --no-token-server       Build without a backup token server.
  --binary <file>         Pack this program instead of building Banana. The
                          app then has no Apple Music.
  --out <folder>          Put Banana.app here instead of in target/macos.
  --dmg                   Also make a disk image with the app, next to it.

BANANA_APPLE_TOKEN_SERVER has the address of the backup token server.
BANANA_SIGN_IDENTITY names the certificate to sign with. Without it, the app
gets a temporary (ad hoc) signature.
EOF
}

absolute() {
  case $1 in
    /*) printf '%s\n' "$1" ;;
    *) printf '%s\n' "$PWD/$1" ;;
  esac
}

binary=
out=
dmg=
seal=
no_seal=
no_server=
while [ $# -gt 0 ]; do
  case $1 in
    --binary) [ -n "${2:-}" ] || fail '--binary needs a file.'; binary=$(absolute "$2"); shift 2 ;;
    --out) [ -n "${2:-}" ] || fail '--out needs a folder.'; out=$(absolute "$2"); shift 2 ;;
    --dmg) dmg=yes; shift ;;
    --vmp-signature) [ -n "${2:-}" ] || fail '--vmp-signature needs a file.'; seal=$(absolute "$2"); shift 2 ;;
    --no-vmp-signature) no_seal=yes; shift ;;
    --no-token-server) no_server=yes; shift ;;
    -h | --help) usage; exit ;;
    *) fail "Unknown option: $1. --help lists the options." ;;
  esac
done

[ "$(uname -s)" = Darwin ] || fail 'Banana.app can only be built on macOS.'
# In compatibility mode, uname names another processor also on a Mac with Apple silicon, and Apple's newer tools don't start.
[ "$(uname -m)" = arm64 ] ||
  fail 'Banana.app can only be built on a Mac with Apple silicon. If this is one, the Terminal runs in compatibility mode: put "arch -arm64" in front of the command.'
xcode-select -p >/dev/null 2>&1 || fail "Apple's Command Line Tools are missing. Install them with: xcode-select --install"

CDPATH='' cd -P -- "$(dirname -- "$0")/../.."
version=$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\([0-9][0-9]*\.[0-9][0-9]*\.[0-9][0-9]*\)".*/\1/p' Cargo.toml)
[ -n "$version" ] || fail 'No version like 1.2.3 under [workspace.package] in Cargo.toml.'

server=$(printf '%s' "${BANANA_APPLE_TOKEN_SERVER:-}" | sed 's/^[[:space:]]*//; s/[[:space:]]*$//')
if [ -n "$binary" ]; then
  [ -z "$seal$no_seal$no_server" ] ||
    fail '--vmp-signature, --no-vmp-signature and --no-token-server are for the Apple Music helper, and an app from --binary has none.'
else
  [ -z "$seal" ] || [ -z "$no_seal" ] || fail 'Use --vmp-signature or --no-vmp-signature, not both.'
  # Without castLabs' signature everything seems to work, so nobody may leave it out by accident.
  [ -n "$seal$no_seal" ] ||
    fail "castLabs' signature is missing. Without it, Apple Music opens and lists everything, but Apple refuses to play full songs, also with a subscription. Pass --vmp-signature <file>, or --no-vmp-signature for a build like that."
  if [ -n "$seal" ]; then
    [ -f "$seal" ] || fail "There is no castLabs signature at $seal."
    python3 -c 'import castlabs_evs.vmp' 2>/dev/null ||
      fail "Checking castLabs' signature needs castlabs-evs for the python3 on the PATH. Install it with: python3 -m pip install castlabs-evs"
  fi
  # The helper ignores an address it doesn't like and says so only in its log, so a wrong one must stop the build here.
  [ -n "$server$no_server" ] ||
    fail 'BANANA_APPLE_TOKEN_SERVER is not set. An installed Banana keeps the address it was built with, so set it, or pass --no-token-server for a build without the backup.'
  [ -z "$server" ] || [ -z "$no_server" ] || fail 'BANANA_APPLE_TOKEN_SERVER is set. Clear it for a build with --no-token-server.'
  if [ -n "$server" ]; then
    good=yes
    # grep looks at one line at a time, so the first check also refuses a second line.
    case $server in *[!a-z0-9:/.-]* | *[/.]apple.com) good= ;; esac
    [ ${#server} -le 200 ] || good=
    printf '%s\n' "$server" | LC_ALL=C grep -qE '^https://[a-z0-9-]+(\.[a-z0-9-]+)*\.[a-z]{2,}$' || good=
    [ -n "$good" ] ||
      fail 'BANANA_APPLE_TOKEN_SERVER must look like https://tokens.example.com, with nothing after the name, at most 200 characters and not a name of Apple.'
  fi
  export BANANA_APPLE_TOKEN_SERVER="$server"
  # Before this script makes a folder of its own, which could be in the checkout.
  changes=$(git status --porcelain) || fail 'git status failed.'
  [ -z "$changes" ] || fail 'The checkout has uncommitted changes. An installer must match a commit.'
  commit=$(git rev-parse HEAD) || fail 'git rev-parse failed.'
fi

# The app is put together in a folder of its own and moved into place at the end, so a failed run leaves the old one alone.
out=${out:-$PWD/target/macos}
app=$out/Banana.app
{ mkdir -p "$out" && work=$(mktemp -d "$out/.banana.XXXXXX"); } 2>/dev/null || fail "Can't write to the folder $out. Choose another one with --out."
# A run that stops halfway through the swap puts the old app back. The disk image goes in last, so if it is still here, the new app comes out first.
finish() {
  # Without this, a second Ctrl+C would stop it halfway, and the old app could be gone.
  trap '' HUP INT TERM
  # Only the check of the disk image makes this folder.
  [ ! -d "$work/image" ] || close_image
  [ ! -e "$work/Banana.dmg" ] || [ -e "$work/disk/Banana.app" ] || mv "$app" "$work/disk"
  [ -e "$app" ] || [ ! -e "$work/old.app" ] || mv "$work/old.app" "$app"
  if [ -d "$work/image" ]; then
    # The disk is in there, so only the rest can go.
    find "$work" -mindepth 1 -maxdepth 1 ! -name image -exec rm -rf {} +
    echo "Warning: macOS keeps the disk image open at $work/image. Close it with: hdiutil detach -force '$work/image'. Then delete $work." >&2
  else
    rm -rf "$work"
  fi
}
# Right after a check, macOS may still be reading the disk. The folder stays when it doesn't close, and then finish() says so.
close_image() {
  hdiutil detach -quiet "$work/image" 2>/dev/null || hdiutil detach -quiet -force "$work/image" 2>/dev/null || :
  rmdir "$work/image" 2>/dev/null || :
}
trap finish EXIT
trap 'exit 1' HUP INT TERM
if [ -e "$app" ] && [ "$(plutil -extract CFBundleIdentifier raw "$app/Contents/Info.plist" 2>/dev/null)" != "$identifier" ]; then
  fail "$app is a different app. Move it, or choose another folder with --out."
fi

# With --dmg, everything in this folder goes into the disk image.
contents=$work/disk/Banana.app/Contents
helper=$contents/Helpers/apple-player
player=BananaMusicPlayer.app
# Where Electron looks for castLabs' signature, inside the helper's app.
seal_place="Contents/Frameworks/Electron Framework.framework/Versions/A/Resources/Electron Framework.sig"
identity=${BANANA_SIGN_IDENTITY:--}

# Each size has its own drawing. macOS wants a margin of 100 in 1024 around the tile, and puts a grey frame behind an icon without it.
icon() {
  tile=$(($1 - 2 * ($1 * 100 / 1024)))
  sips -s format png -z "$tile" "$tile" -p "$1" "$1" "assets/brand/app-icons/png/yellow/icon-yellow-$1.png" --out "$work/Banana.iconset/$2.png" >/dev/null
}
make_icon() {
  mkdir -p "$contents/Resources" "$work/Banana.iconset"
  for size in 16 32 128 256 512; do
    icon "$size" "icon_${size}x$size"
    icon $((size * 2)) "icon_${size}x$size@2x"
  done
  iconutil -c icns -o "$contents/Resources/Banana.icns" "$work/Banana.iconset"
  # sips and iconutil skip a picture they can't use and still end well, so count the sizes in the finished icon.
  iconutil -c iconset -o "$work/check.iconset" "$contents/Resources/Banana.icns"
  [ "$(ls "$work/check.iconset" | wc -l)" -eq 10 ] || fail 'The icon does not have all 10 sizes.'
}

# Apple only checks (notarizes) an app with the hardened runtime and a secure timestamp.
sign() {
  if [ "$identity" = - ]; then
    codesign --force --sign - "$1"
  else
    codesign --force --sign "$identity" --options runtime --timestamp ${2:+--entitlements "$2"} "$1"
  fi
}

# The helper of an app: castLabs' signature is there and fits, and the files are those that Banana was built with.
check_helper() {
  inside=$1/Contents/Helpers/apple-player
  if [ -n "$seal" ]; then
    cmp -s "$seal" "$inside/$player/$seal_place" || fail "castLabs' signature isn't in the Apple Music helper."
    # Without --no-ask it could ask for an account. This only compares, on this Mac.
    python3 -m castlabs_evs.vmp --no-ask verify-pkg "$inside" >"$work/seal.log" 2>&1 ||
      { cat "$work/seal.log" >&2; fail "castLabs' signature doesn't fit the Apple Music helper. It has to be made for this version of Electron. The reason is above."; }
  fi
  node apps/apple-player/scripts/stage.mjs list "$inside" "$work/check.txt"
  cmp -s "$work/helper-files.txt" "$work/check.txt" || fail 'The Apple Music helper is no longer the one that Banana was built with.'
}

# A finished app, in the folder or on the disk image.
check_app() {
  codesign --verify --deep --strict "$1"
  find "$1" -type f -exec file -E {} + >"$work/kinds.txt" || fail "Can't look for the programs in the app."
  # A program for more processors has a line for each of them, and none of those ends like this. Finding no program at all means
  # that nobody looked.
  LC_ALL=C awk '/Mach-O/ { found = 1; if (!/ arm64$/) other = 1 } END { exit !found || other }' "$work/kinds.txt" ||
    fail 'The app has a program or library that is not for Apple silicon alone, or no program was found in it.'
  [ -z "$built" ] || check_helper "$1"
}

built=
if [ -z "$binary" ]; then
  command -v cargo >/dev/null || fail 'cargo is not on the PATH. Install Rust, or pass a finished program with --binary.'
  command -v node >/dev/null || fail 'node is not on the PATH. Install Node.js 22, or pass a finished program with --binary.'

  make_icon
  # Not through `npm run`, which searches the folders above for programs. No dependency of the helper needs an install script.
  export npm_config_ignore_scripts=true
  mkdir -p "${helper%/*}"
  node apps/apple-player/scripts/setup.mjs
  node apps/apple-player/scripts/verify-dist.mjs
  node apps/apple-player/scripts/stage.mjs copy "$helper"
  node apps/apple-player/scripts/stage.mjs brand "$helper" "$contents/Resources/Banana.icns"
  # On a Mac this signature is a file in the app, so Apple's signature comes after it and covers it. On Windows it's the other way round.
  [ -z "$seal" ] || cp -X "$seal" "$helper/$player/$seal_place"
  # Only the hardened runtime asks for these, so only a build with a certificate gets them, and nobody has tried that yet. Every
  # program of Chromium makes code while it runs. The second is for Google's Widevine component, which Google signed: Electron
  # gives it to the Plugin helper, and Chromium seems to load Widevine in the plain one.
  allow() { /usr/libexec/PlistBuddy -c "Add :com.apple.security.cs.$2 bool true" "$1" >/dev/null; }
  allow "$work/code.plist" allow-jit
  allow "$work/widevine.plist" allow-jit
  allow "$work/widevine.plist" disable-library-validation
  # From the inside out, because each signature covers the ones inside it.
  parts=$helper/$player/Contents/Frameworks
  for part in "$parts"/*.framework/Versions/A/Libraries/*.dylib "$parts"/*.framework/Versions/A/Helpers/* "$parts"/*.framework/Versions/A/Resources/ShipIt "$parts"/*.framework; do
    [ ! -e "$part" ] || sign "$part"
  done
  for part in "$parts"/*.app "$helper/$player"; do
    case $part in
      *' Helper.app' | *' Helper (Plugin).app') sign "$part" "$work/widevine.plist" ;;
      *) sign "$part" "$work/code.plist" ;;
    esac
  done
  # From here on the helper must not change: Banana is built with the hash of each of its files.
  node apps/apple-player/scripts/stage.mjs list "$helper" "$work/helper-files.txt"
  # A signature that doesn't fit should stop the script here, before Cargo's long build.
  check_helper "$work/disk/Banana.app"
  export BANANA_APPLE_HELPER_FILES="$work/helper-files.txt"

  target=$(absolute "${CARGO_TARGET_DIR:-target}")
  binary=$target/release/banana
  rm -f "$binary"
  unset CARGO_BUILD_TARGET
  export MACOSX_DEPLOYMENT_TARGET="$minimum"
  # For a recent macOS, the tool Rust 1.97.1 strips with writes the symbol names misaligned (llvm/llvm-project#203680). macOS 27 then
  # refuses to load the parts that run inside the compiler. So Rust strips nothing here. Apple's tool strips Banana below: it keeps
  # the names aligned, but doesn't repair misaligned ones.
  export CARGO_PROFILE_RELEASE_STRIP=none
  # Error messages in the program name its source files. These flags keep this Mac's folders out of them. CPPFLAGS is for the
  # C libraries, which all come from Cargo's folder.
  crates=${CARGO_HOME:-$HOME/.cargo}
  CARGO_ENCODED_RUSTFLAGS=$(printf -- '--remap-path-prefix=%s\037--remap-path-prefix=%s\037--remap-path-prefix=%s' \
    "$crates=/cargo" "$PWD=/banana" "$target=/banana/target")
  export CARGO_ENCODED_RUSTFLAGS CPPFLAGS="-ffile-prefix-map=$crates=/cargo"
  # The page's code goes in as one file, as in the Windows installer: docs/windows-installer.md, "The page in one file".
  package=$target/package
  mkdir -p "$package"
  is_pinned() { [ "$(shasum -a 256 <"$1")" = "$esbuild_sha256  -" ]; }
  if [ ! -f "$package/esbuild.tgz" ] || ! is_pinned "$package/esbuild.tgz"; then
    curl -fsSL -o "$package/esbuild.tgz" "$esbuild_url" || fail "Can't download esbuild, which joins the page's code files. The reason is above."
    is_pinned "$package/esbuild.tgz" || fail 'The esbuild package is not the pinned one.'
  fi
  # Unpacked again each time, so the program that runs is the one in the checked package.
  mkdir "$work/esbuild"
  tar -xzf "$package/esbuild.tgz" -C "$work/esbuild"
  # Always in the same place, or Cargo would build Banana anew each time.
  rm -rf "$package/ui"
  node tools/windows/join-ui.mjs "$work/esbuild/package/bin/esbuild" "$package/ui"
  export BANANA_JOINED_UI="$package/ui"
  cargo build -p banana-desktop --release --locked --features "$features" --bin banana --target-dir "$target"
  built=yes
fi

[ -f "$binary" ] || fail "There is no program at $binary."
archs=$(lipo -archs "$binary" 2>/dev/null) || fail "$binary is not a macOS program, or this account can't read it."
# LLVM's lipo puts a space after the last name.
archs=${archs% }
[ "$archs" = arm64 ] || fail "Banana.app is only for Macs with Apple silicon, so its program has to be arm64 and nothing else. $binary is $archs."
otool -hv "$binary" | grep -q ' EXECUTE ' || fail "$binary is not a finished program. It looks like a library or an object file."
# For a program made for macOS 10.13 or older, vtool writes "version" instead of "minos".
needs=$(vtool -show-build "$binary" | awk '$1 == "minos" || $1 == "version" { print $2; exit }')
[ -n "$needs" ] || fail "Can't tell which macOS $binary needs."
[ "$(printf '%s\n' "$minimum" "$needs" | sort -V | tail -n 1)" = "$minimum" ] ||
  fail "$binary needs macOS $needs, but Banana.app has to open on macOS $minimum. Build it with MACOSX_DEPLOYMENT_TARGET=$minimum."

program=$contents/MacOS/Banana
mkdir -p "$contents/MacOS"
[ -n "$built" ] || make_icon
cp -X "$binary" "$program"
# This takes out the names of Banana's inner functions, and with them this Mac's folder of Rust's standard library. xcrun finds
# Apple's strip even when the PATH has another one.
[ -z "$built" ] || xcrun strip -x "$program"
if [ -n "$built" ] && LC_ALL=C grep -qaF 'rel="modulepreload"' "$program"; then
  fail 'The program was built without the joined page.'
fi
# Banana accounts and Listen together are in every public build, and PRIVACY.md describes them. Each leaves a name that only its
# own code holds, so a program built without one of them is refused here.
for marker in Banana.Account.v1 listenTogether; do
  code=0
  LC_ALL=C grep -qaF -e "$marker" "$program" || code=$?
  # 1 means that the name is not in there. Anything higher means that nobody looked.
  case $code in
    0) ;;
    1) fail "$binary was built without a feature every public build has ($marker). Build it with --features $features." ;;
    *) fail "Can't look for $marker in $binary." ;;
  esac
done
if [ -n "$built" ]; then
  [ -z "$server" ] || LC_ALL=C grep -qaF -e "$server" "$program" || fail 'The program does not contain the address of the backup token server.'
  node -e 'const { readFileSync: read } = require("node:fs"); process.exit(read(process.argv[1]).includes(read(process.argv[2])) ? 0 : 1)' \
    "$program" "$work/helper-files.txt" || fail 'The program does not contain the list of the files of the Apple Music helper.'
else
  echo 'Warning: the app has no Apple Music helper, because Banana only starts one that it was built with.' >&2
fi
# Nobody can tell what a program from --binary was built with, so this is only about one that was built here.
[ -z "$built" ] || [ -n "${BANANA_DISCORD_CLIENT_ID:-}" ] ||
  echo 'Warning: BANANA_DISCORD_CLIENT_ID is not set. Discord status will show as unavailable in this build.' >&2
# The name of any home folder gives away an account. /Users/Shared belongs to everyone.
if LC_ALL=C grep -qaF -e "$HOME/" -e "$PWD/" "$program" ||
  LC_ALL=C grep -aoE '/Users/[^/[:cntrl:]]+/' "$program" | LC_ALL=C grep -qvxF /Users/Shared/; then
  [ -z "$built" ] || fail 'The program contains folder names of the Mac that built it. Look for the crate that puts them there.'
  echo "Warning: $binary contains folder names of the Mac that built it. Don't share this app." >&2
fi
# The symbol names have to start at a multiple of 8. macOS 27 refuses a library where they don't, and still opens a program.
if [ "$(otool -l "$program" | awk '$1 == "stroff" { print $2 % 8 }')" != 0 ]; then
  [ -z "$built" ] || fail 'The symbol names in the program are misaligned, and a later macOS may refuse to open it. Look for the tool that writes them.'
  echo "Warning: the symbol names in $binary are misaligned, and a later macOS may refuse to open it. If Cargo built it, use CARGO_PROFILE_RELEASE_STRIP=none." >&2
fi

cp -X LICENSE THIRD-PARTY-NOTICES.md PRIVACY.md TERMS.md "$contents/Resources/"
if [ -n "$built" ]; then
  # Without the features, the crates that only they need would be missing from the list.
  cargo metadata --format-version 1 --locked --filter-platform host-tuple --features "$features" >"$work/metadata.json"
  node tools/macos/licenses.mjs "$work/metadata.json" "$contents/Resources/THIRD-PARTY-LICENSES.txt"
else
  echo "Warning: the app has no THIRD-PARTY-LICENSES.txt, because package.sh didn't build the program. Don't share this app." >&2
fi

cat >"$contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleDevelopmentRegion</key>
	<string>en</string>
	<key>CFBundleExecutable</key>
	<string>Banana</string>
	<key>CFBundleIconFile</key>
	<string>Banana</string>
	<key>CFBundleIdentifier</key>
	<string>$identifier</string>
	<key>CFBundleInfoDictionaryVersion</key>
	<string>6.0</string>
	<key>CFBundleName</key>
	<string>Banana</string>
	<key>CFBundlePackageType</key>
	<string>APPL</string>
	<key>CFBundleShortVersionString</key>
	<string>$version</string>
	<key>CFBundleURLTypes</key>
	<array>
		<dict>
			<key>CFBundleTypeRole</key>
			<string>Viewer</string>
			<key>CFBundleURLName</key>
			<string>$identifier</string>
			<key>CFBundleURLSchemes</key>
			<array>
				<string>banana-music</string>
			</array>
		</dict>
	</array>
	<key>CFBundleVersion</key>
	<string>$version</string>
	<key>LSApplicationCategoryType</key>
	<string>public.app-category.music</string>
	<key>LSMinimumSystemVersion</key>
	<string>$minimum</string>
	<key>NSHighResolutionCapable</key>
	<true/>
	<key>NSDesktopFolderUsageDescription</key>
	<string>Banana finds and plays the music you keep on your Desktop.</string>
	<key>NSDocumentsFolderUsageDescription</key>
	<string>Banana finds and plays the music you keep in your Documents folder.</string>
	<key>NSDownloadsFolderUsageDescription</key>
	<string>Banana finds and plays the music you keep in your Downloads folder.</string>
	<key>NSRemovableVolumesUsageDescription</key>
	<string>Banana finds and plays the music you keep on external drives.</string>
	<key>NSNetworkVolumesUsageDescription</key>
	<string>Banana finds and plays the music you keep on network drives.</string>
	<key>NSFileProviderDomainUsageDescription</key>
	<string>Banana finds and plays the music you keep in iCloud Drive or another cloud folder.</string>
	<key>NSLocalNetworkUsageDescription</key>
	<string>Banana finds a Mash on your network. The Spotify app finds Banana there, so that you can pair it with Soloist.</string>
</dict>
</plist>
EOF
plutil -lint -s "$contents/Info.plist"

chmod -R u=rwX,go=rX "$work/disk/Banana.app"
chmod 755 "$program"
sign "$work/disk/Banana.app"
check_app "$work/disk/Banana.app"

if [ -n "$dmg" ]; then
  image=$out/Banana-$version-arm64.dmg
  [ ! -d "$image" ] || fail "$image is a folder. Move it, or choose another one with --out."
  ln -s /Applications "$work/disk/Applications"
  # ULMO packs the helper about a fifth smaller than UDZO and opens from macOS 10.15 on.
  # macOS 27 calls hdiutil deprecated and wants diskutil for this. On an older macOS, diskutil may not take a folder, and then hdiutil does it.
  make_image() {
    diskutil image create from --format ULMO --volumeName Banana "$work/disk" "$work/Banana.dmg" ||
      hdiutil create -srcfolder "$work/disk" -volname Banana -format ULMO -ov "$work/Banana.dmg"
  }
  # On GitHub, hdiutil sometimes finds the new image busy and stops (actions/runner-images#7522). Another try helps.
  tries=3
  until make_image >"$work/image.log" 2>&1; do
    tries=$((tries - 1))
    [ $tries -gt 0 ] || { cat "$work/image.log" >&2; fail "macOS can't make the disk image. The reason is above."; }
    sleep 5
  done
  if [ "$identity" != - ]; then
    codesign --sign "$identity" --timestamp --identifier "$identifier.dmg" "$work/Banana.dmg"
    codesign --verify --strict "$work/Banana.dmg"
  fi
  hdiutil verify -quiet "$work/Banana.dmg" || fail 'The disk image is damaged.'
  # What people get is the app on the disk, so that one is checked too. Nobody sees the disk, and macOS doesn't list its app as installed.
  mkdir "$work/image"
  hdiutil attach -quiet -nobrowse -noautoopen -readonly -mountpoint "$work/image" "$work/Banana.dmg" || fail "macOS can't open the disk image."
  check_app "$work/image/Banana.app"
  close_image
fi

[ ! -e "$app" ] || mv "$app" "$work/old.app"
mv "$work/disk/Banana.app" "$app"
[ -z "$dmg" ] || mv "$work/Banana.dmg" "$image"
echo "Banana $version (arm64): $app"
[ -z "$dmg" ] || printf 'Disk image: %s\nSHA-256: %s\n' "$image" "$(shasum -a 256 <"$image" | cut -d ' ' -f 1)"
[ -z "$built" ] || printf 'Commit: %s\nBackup token server: %s\n' "$commit" "${server:-none}"
[ -z "$no_seal" ] || echo "Warning: the Apple Music helper has no castLabs signature: Apple Music opens but Apple refuses to play full songs." >&2
[ "$identity" != - ] || echo 'The signature is temporary: another Mac blocks the app until its owner allows it. See docs/macos-app.md.'
