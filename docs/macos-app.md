# macOS app

`tools/macos/package.sh` builds Banana and packs it into `target/macos/Banana.app`. With `--dmg` it also makes the disk image that people install Banana from. Like the script for the [Windows installer](windows-installer.md), it doesn't publish, upload or tag anything.

The app is only for Macs with Apple silicon, from macOS 15 on. The script needs such a Mac too, and it refuses a program that isn't for Apple silicon alone, also one from `--binary`.

On macOS Banana opens, plays the listener's own files and SoundCloud links, and keeps their settings, likes and playlists. Banana accounts with Friends, and Mash, work there too. Apple Music plays when the app is packaged with its helper. Spotify and some smaller parts aren't there yet. [FEATURES.md](../FEATURES.md#not-on-a-mac-yet) lists them.

```
export BANANA_APPLE_TOKEN_SERVER=https://tokens.example.com
sh tools/macos/package.sh --vmp-signature <file> --dmg
sh tools/macos/package.sh --no-vmp-signature --no-token-server
sh tools/macos/package.sh --binary <program> --out <folder>
```

You need a Mac with Apple's Command Line Tools (`xcode-select --install`). Building Banana also needs Git, Rust, CMake, Node.js 22 and internet access: every build downloads the pinned Electron for [the Apple Music helper](#the-apple-music-helper) again, about 120 MB.

- `--vmp-signature <file>` puts castLabs' signature into the Apple Music helper. `--no-vmp-signature` builds without it. The script wants one of the two.
- `BANANA_APPLE_TOKEN_SERVER`, an environment variable, has the address of the [backup token server](apple-music.md#the-backup-token-server). `--no-token-server` builds without one. As on Windows, the script wants one of the two.
- `--binary <program>` packs a finished program instead of building Banana. The app then has no Apple Music helper, because Banana only starts one that it was built with.
- `--out <folder>` puts `Banana.app` there instead of in `target/macos`.
- `--dmg` also makes the [disk image](#the-disk-image), next to `Banana.app`.
- `BANANA_SIGN_IDENTITY`, an environment variable, names the certificate to sign with. Without it the app gets a [temporary signature](#the-temporary-signature).
- `BANANA_DISCORD_CLIENT_ID`, also an environment variable, is for a build that should offer Discord status. Without it the script gives a warning and goes on.

The script refuses to build from a checkout with uncommitted changes, as on Windows, and ends with the commit and the SHA-256 of the disk image.

## What goes into the app

- The version comes from `[workspace.package]` in `Cargo.toml`.
- The legal files are the same five as in the Windows installer. One of them has the [licence texts](#licence-texts) of every crate.
- The names of Banana's inner functions stay out of the app, so a macOS crash report names fewer of them. `target/release/banana` still has them.
- Cargo builds the program with the features `accounts`, `listen-together` and `listen-apple`, as for the Windows installer. The script refuses a program that lacks one of the first two, also one from `--binary`.
- The page is built as one file with the same pinned esbuild version as on Windows. A program supplied with `--binary` keeps the page it was built with.
- macOS remembers what a listener allowed under the identifier `io.github.banana-music.banana`. Don't change it after a release. macOS would see another app and ask for everything again.
- `Info.plist` has the scheme of the invite links to a Mash, `banana-music`, so macOS opens them with Banana. With more than one copy of the app on a Mac, macOS chooses which one gets them.
- macOS can ask before Banana reads the Desktop, Documents, Downloads, an external or network drive or a cloud folder. `Info.plist` has the sentence it shows for each of them, and one for the local network, which a Mash on one network and the pairing of Soloist use. Don't add one for something Banana doesn't use.
- Leave `NSSupportsSuddenTermination` out of `Info.plist`. With it, macOS may end Banana without a word, before its last save.

## The Apple Music helper

The helper is an app of its own, `Banana.app/Contents/Helpers/apple-player/BananaMusicPlayer.app`. What goes into it and what Banana checks before it starts the helper is the same as [on Windows](windows-installer.md#the-apple-helper), but the `.DS_Store` files that the Finder writes don't count as added. The order is not the same:

1. `stage.mjs copy` and `brand` make it from the pinned Electron, with Banana's name and icon.
2. castLabs' signature goes in, as `Electron Framework.sig` inside the helper's framework. On Windows it comes after the code signature. On a Mac it comes before it, because it is a file in the app and the code signature covers every file.
3. `codesign` signs the helper from the inside out.
4. `stage.mjs list` writes down the hash of every file, and Cargo builds Banana with that list. From here on nothing in the helper may change.
5. `codesign` signs `Banana.app` around it and leaves the helper as it is.

**castLabs' signature.** It proves to Apple's service that this Electron is a real one. Without it everything seems to work, but Apple refuses to play full songs, also with a subscription. castLabs gives it for one build of Electron, so the same file fits every Banana until `apps/apple-player/lib/pins.js` names another Electron. It doesn't fit the Windows one. To get it, make a helper with `stage.mjs copy` and `brand` and sign its folder with [castlabs-evs](https://github.com/castlabs/electron-releases/wiki/EVS) and an account there: `python3 -m castlabs_evs.vmp sign-pkg <folder>`. Keep the file outside the checkout and out of Git, as on Windows.

The script checks that the signature fits before the long build starts, and again in the finished app. That needs `castlabs-evs` for the `python3` on the PATH, but no account.

With a certificate, the helper's programs get the hardened runtime and exceptions from it. Chromium makes code while it runs, so all five programs get `allow-jit`. The plain helper and the Plugin helper also get `disable-library-validation`, for Google's Widevine component, which Google signed. Nobody has tried this with a real certificate yet, so nobody has seen that those two are the right ones.

Electron's and Chromium's licences are in the helper, in `Contents/Resources`. `THIRD-PARTY-LICENSES.txt` says so.

## The disk image

With `--dmg` the script makes `Banana-<version>-arm64.dmg`.

- The disk is called Banana. It has `Banana.app` and a link to Applications.
- It is compressed and read-only (ULMO, with an APFS disk inside). macOS opens that format from 10.15 on.
- The script checks the finished image before it replaces the old one. It opens it out of sight and looks at the app inside: the signature, only programs for Apple silicon, castLabs' signature, and the same helper files that Banana was built with. If a step fails, the old app and the old image stay.
- Without `--dmg`, an image from an earlier run stays too, with the older app in it.
- The window has no picture, and the Finder places the two icons. The usual way to arrange them controls the Finder, and macOS asks the person at the Mac to allow that.
- `--binary` works with `--dmg`, to try the script. The warnings are the same: don't share that image.

macOS fills the image as a hidden disk and closes it again, so nothing shows on the screen.

## Installing Banana from the disk image

1. Open the `.dmg` file.
2. Drag Banana onto Applications. For an update, quit Banana first and let the Finder replace the old one.
3. Eject the Banana disk. The `.dmg` file can go to the Trash.
4. Open Banana from Applications. macOS blocks a downloaded copy the first time. Click **Done**, not Move to Trash. Then open System Settings, Privacy & Security, scroll down, click **Open Anyway** and confirm. If macOS already blocks the `.dmg` file in step 1, allow it the same way. [The temporary signature](#the-temporary-signature) says why.

## The checksum file

People compare the download with `SHA256SUMS.txt` in the release, [as on Windows](windows-installer.md#the-checksum-file). The file has one line for each download. `package.sh` shows the SHA-256 of the disk image, but doesn't write the file. This prints the line of the disk image:

```
cd target/macos
shasum -a 256 Banana-0.1.0-arm64.dmg
```

Add the line to `SHA256SUMS.txt`. Every run makes a different image, even from the same app, so do it again after each run. Before you publish, download the image from the draft release and run `shasum` on that copy too.

## The temporary signature

Without a certificate, the script signs the app with no name behind the signature (`codesign --sign -`, also called ad hoc). That is enough on the Mac that built it. It has two effects:

- The signature fits only this one build. After the next build, macOS can't tell that it is the same app and asks for the folders again ([Apple's explanation](https://developer.apple.com/documentation/technotes/tn3127-inside-code-signing-requirements)).
- Another Mac blocks a downloaded copy, because macOS can't tell who made it and Apple hasn't checked it. The owner of that Mac can still allow it: try to open the app, then click **Open Anyway** in System Settings, Privacy & Security, and confirm ([Apple's steps](https://support.apple.com/en-us/102445)). Apple advises this only for an app from a source you trust. You can ask macOS without opening anything: `spctl --assess -vv Banana.app` answers `rejected`.

To avoid that block, the app needs a Developer ID certificate and [Apple's check](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution), called notarization. With `BANANA_SIGN_IDENTITY="Developer ID Application: <name> (<team>)"` the script adds the two things the check asks of a signature, the hardened runtime and a secure timestamp. It signs the disk image too, and sends neither of them to Apple. Nobody has tried this with a real certificate yet.

## Licence texts

`package.sh` collects the licence texts of every crate linked into Banana in `THIRD-PARTY-LICENSES.txt`. If a new crate ships without one, the script stops and names it. Add the text to `tools/macos/licenses/` and to `EXTRA` in `tools/macos/licenses.mjs`.

The script can't tell which crates are in a program that comes with `--binary`. It warns and makes the app without this file. Don't share that app.

## Opening at login

**Open Banana when you log in**, in Settings under System, writes `~/Library/LaunchAgents/io.github.banana-music.banana.plist`. macOS reads that folder at every login. The file stays on this Mac and holds the full path to the app's executable, which can include your account name and folder names. Banana opens with its window, as on Windows, and only one copy of it runs.

- The switch shows whether that file is there and names this app. It is locked for a program outside an app, and for an app on the disk image, on another disk or in the hidden copy macOS makes of a download that nobody moved.
- After you move the app, the switch is off and the file still names the old path. Turn it on again, and the file gets the new path. An update in the same place changes nothing.
- macOS can show a notice that Banana opens at login, and the listener can turn that off in System Settings, General, Login Items & Extensions. Banana doesn't see that, so its own switch stays on then. Banana may be listed there as `banana` until it is signed with a certificate.
- Apple's newer way, [`SMAppService`](https://developer.apple.com/documentation/servicemanagement/smappservice), goes by the app's signature. With the [temporary one](#the-temporary-signature), macOS can take every build for a new app and drop the listener's choice.

A test build (`cdp-test`) has the switch only when `BANANA_TEST_HOME` names a home folder for it, so it never changes what opens on your Mac.

## Release notices

Banana can tell you when a newer release has a disk image for Mac. **Open release page** opens that release in your browser. **Not now** dismisses that version. To stop automatic checks, turn off **Check for updates automatically** in Settings under System. You can still press **Check now** there.

## Removing the app

1. If you're signed in to a Banana account, press **Sign out** in Settings, under Accounts, while you're online. If the app is gone already, disconnect this Mac at https://bananatunes.com/settings/listening and delete the folder `account-key` in `~/Library/Application Support/Banana`.
2. If you signed in to Apple Music, sign out in Settings, under Accounts.
3. Turn off **Open Banana when you log in** in Settings if it is on. If the app is gone or the switch is off after you moved it, delete `~/Library/LaunchAgents/io.github.banana-music.banana.plist`.
4. Quit Banana with Cmd+Q. With **Keep playing when closed** on (the default), closing the main window leaves Banana running in the Dock. Turn it off in Settings under System if you want the red button and Cmd+W in the main window to quit Banana.
5. To make macOS forget which folders you allowed, run `tccutil reset All io.github.banana-music.banana`.
6. Drag `Banana.app` to the Trash.

What Banana has saved for the listener is not in the app, so it stays, and the next install finds it again. To delete that too, remove these after Banana has quit:

- `~/Library/Application Support/Banana`, Banana's own folder. It has the settings, the list of music folders, likes, playlists, play counts, the scan cache, covers, color themes, add-ons with their data, the log and, while you're signed in to SoundCloud or a Banana account, the sign-in and the key of the account. Its `apple-player` profile can hold your Apple Music sign-in. The music files are not in it.
- `~/Library/WebKit/io.github.banana-music.banana`. macOS makes this folder for the page and keeps a list of Apple's web privacy rules in it. `WebsiteDataStore` in it has the cookies and the cache of SoundCloud's player, from the last time it was used.
- `~/Library/Preferences/io.github.banana-music.banana.plist`. macOS makes this file too. It has the version of that list, the size of the folder dialog and the last folder the dialog showed.
- The folders with `io.github.banana-music.banana` in their name, in the folder that `getconf DARWIN_USER_CACHE_DIR` prints. macOS keeps compiled graphics code for the page there.
- `~/Library/Preferences/io.github.banana-music.banana.player.plist` holds the helper's text-direction and startup settings.
- Files that start with `Banana` in `~/Library/Logs/DiagnosticReports`, only if Banana crashed.

The Finder hides the Library folder. Choose **Go**, then **Go to Folder**, and paste the path.

A Banana started with `cargo run` is not in an app, so macOS uses the program's name instead: `~/Library/WebKit/banana` and `~/Library/Preferences/banana.plist`. Banana's own folder is the same.

## Missing before a release

- The parts that [aren't on a Mac yet](../FEATURES.md#not-on-a-mac-yet), or a decision to release without them.
- A try on other Macs. So far the app has run on one Mac only, with macOS 27. Download the disk image, install Banana and allow it, on macOS 15 and on the latest macOS. macOS may block the unsigned image too.
- Someone who confirms that Apple's terms allow this use of Apple Music. Without that, the first release for Mac can't have the helper.
- A decision on who keeps the castLabs account that signs [the helper](#the-apple-music-helper) for Mac. The first release with Apple Music needs that signature.
