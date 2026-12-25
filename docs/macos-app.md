# macOS app

`tools/macos/package.sh` builds Banana and packs it into `target/macos/Banana.app`. Like the script for the [Windows installer](windows-installer.md), it doesn't publish, upload or tag anything.

Banana doesn't run on macOS yet: outside Windows the program prints a message and closes. Until it does, `--binary` is there to try the script with another program.

```
sh tools/macos/package.sh
sh tools/macos/package.sh --binary <program> --out <folder>
```

You need a Mac with Apple's Command Line Tools (`xcode-select --install`). Building Banana also needs Rust, CMake and Node.js 22.

- `--binary <program>` packs a finished program instead of building Banana.
- `--out <folder>` puts `Banana.app` there instead of in `target/macos`.
- `BANANA_SIGN_IDENTITY`, an environment variable, names the certificate to sign with. Without it the app gets a [temporary signature](#the-temporary-signature).

## What goes into the app

- The version comes from `[workspace.package]` in `Cargo.toml`.
- The legal files are the same five as in the Windows installer. One of them has the [licence texts](#licence-texts) of every crate.
- The app opens on macOS 15 and later, on the kind of Mac that built it: Apple silicon or Intel.
- The names of Banana's inner functions stay out of the app, so a macOS crash report names fewer of them. `target/release/banana` still has them.
- macOS remembers what a listener allowed under the identifier `io.github.banana-music.banana`. Don't change it after a release. macOS would see another app and ask for everything again.
- macOS can ask before Banana reads the Desktop, Documents, Downloads, an external or network drive or a cloud folder. `Info.plist` has the sentence it shows for each of them. Don't add one for something Banana doesn't use.
- Leave `NSSupportsSuddenTermination` out of `Info.plist`. With it, macOS may end Banana without a word, before its last save.

## The temporary signature

Without a certificate, the script signs the app with no name behind the signature (`codesign --sign -`, also called ad hoc). That is enough on the Mac that built it. It has two effects:

- The signature fits only this one build. After the next build, macOS can't tell that it is the same app and asks for the folders again ([Apple's explanation](https://developer.apple.com/documentation/technotes/tn3127-inside-code-signing-requirements)).
- Another Mac blocks a downloaded copy, because macOS can't tell who made it and Apple hasn't checked it. The owner of that Mac can still allow it: try to open the app, then click **Open Anyway** in System Settings, Privacy & Security, and confirm ([Apple's steps](https://support.apple.com/en-us/102445)). Apple advises this only for an app from a source you trust.

To avoid that block, the app needs a Developer ID certificate and [Apple's check](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution), called notarization. With `BANANA_SIGN_IDENTITY="Developer ID Application: <name> (<team>)"` the script adds the two things the check asks of a signature, the hardened runtime and a secure timestamp. It doesn't send the app to Apple. Nobody has tried this with a real certificate yet.

## Licence texts

`package.sh` collects the licence texts of every crate linked into Banana in `THIRD-PARTY-LICENSES.txt`. If a new crate ships without one, the script stops and names it. Add the text to `tools/macos/licenses/` and to `EXTRA` in `tools/macos/licenses.mjs`.

The script can't tell which crates are in a program that comes with `--binary`. It warns and makes the app without this file. Don't share that app.

## Removing the app

1. Quit Banana.
2. To make macOS forget which folders you allowed, run `tccutil reset All io.github.banana-music.banana`.
3. Drag `Banana.app` to the Trash.

What Banana has saved for the listener is not in the app, so it stays. Its folder on macOS isn't decided yet.

## Missing before a release

- The Apple Music helper. The script doesn't pack it.
- One app for both kinds of Mac, or a build on each.
