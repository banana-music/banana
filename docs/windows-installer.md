# Windows installer

`tools/windows/package.ps1` builds Banana and packs it into one file, `target\installer\Banana-Setup-<version>.exe`. It only builds. It does not publish, upload or tag anything, and public installers are still on hold in [FEASIBILITY-AND-RIGHTS.md](FEASIBILITY-AND-RIGHTS.md).

```
powershell -ExecutionPolicy Bypass -File tools\windows\package.ps1
```

Run it from a checkout with no uncommitted changes. You need Git, Rust with the MSVC tools, Node.js 22 and internet access. The script fetches the rest into `target\`: Inno Setup by a pinned hash, castLabs Electron by the pins in `apps/apple-player/lib/pins.js`, and Microsoft's WebView2 bootstrapper, whose Microsoft signature it checks. Set `BANANA_DISCORD_CLIENT_ID` first if the build should offer Discord status.

Cargo's downloads go to a new folder on the system drive that only your account can open, and the script deletes it afterwards. To keep them for the next build, pass `-CargoHome <folder>`. The script creates that folder the same way if it is missing. If it exists, make sure no other account can write to it, because whatever is in there can end up in the installer. The same goes for the checkout. The script stops if a folder above the checkout or above your user profile holds a `node_modules` or a `.cargo\config`, since npm and Cargo would use them. It checks before the helper setup, before the build and before it collects the licences. It does not notice a folder that appears while one of those steps runs, and it does not check inside your own profile.

The version lives in one place, `[workspace.package]` in `Cargo.toml`. Settings, the file properties of `banana.exe`, the installer and the uninstall entry all read it from there.

## What the installer does

- It installs for the current user in `%LOCALAPPDATA%\Programs\Banana` and never asks for administrator rights.
- It adds Banana to the Start menu and to the installed apps list. A desktop shortcut is optional.
- If the WebView2 runtime is missing, it runs Microsoft's bootstrapper, which downloads the runtime for this user. If that fails, setup stops and says why.
- A newer installer closes a running Banana, replaces the program and leaves `%LOCALAPPDATA%\Banana` and the saved sign-ins alone, so everything Banana has saved stays.
- Uninstalling closes Banana, removes the program and removes its **Open Banana when Windows starts** entry. The listener's data stays. [PRIVACY.md](../PRIVACY.md#how-to-delete-this-information) lists how to delete it.
- There is no automatic updater.

## The Apple helper

The installer puts the helper in `apple-player\` beside `banana.exe`. `scripts/stage.mjs` copies the Electron build, compares it with the pinned manifest and adds only the files the helper loads. It refuses anything named like MusicKit JS or the Widevine component. Both load at runtime from Apple and Google.

Before it compiles Banana, the script writes the SHA-256 of every helper file to a list that becomes part of `banana.exe`. Before each start of the helper, Banana compares the folder with that list (`crates/banana-apple/src/integrity.rs`). If a file is missing, changed or added, the helper does not start and the Apple Music card says that it couldn't finish starting up. Installing Banana again repairs it. A build made without `package.ps1` has no list and refuses a helper placed next to it. Debug builds with `apple-dev` use the development copy without this check.

The check catches damage, half finished updates and a swapped helper. It does not stop malware that already runs as the same user, because that can replace `banana.exe` too.

## Signing

An unsigned build works for testing. The script has a hook for each of the two signatures a release needs:

| Signature | Option | Without it |
|---|---|---|
| Code signature on `banana.exe`, the helper, setup and the uninstaller | `-SignCommand 'signtool sign /fd sha256 /tr <timestamp address> /td sha256 $f'` | Windows SmartScreen warns about an unknown publisher |
| castLabs EVS signature on the helper | `-EvsSign`, with `castlabs-evs` installed and an EVS account signed in | Apple refuses the licence for full songs. Search, library and sign-in don't need it |

An EVS signature is a small file, `electron.exe.sig`, that fits one exact `electron.exe`. If you already have one for the pinned build, pass it with `-VmpSignature <path>`. That only works without `-SignCommand`, because a code signature changes `electron.exe`, and so would a new icon or name. The script can't tell whether the signature is valid; play a full Apple song to find out. Keep the file out of Git and out of `node_modules`, where `verify-dist` reports it as an extra file.

The order matters and the script keeps it: code signature on the helper, EVS signature, hash list, build, code signature on Banana, setup.

## Testing an installer

`-AppName "Banana Test"` changes the folder under `Programs`, the shortcuts, the uninstall entry and the file name. It does not change the program itself: `banana.exe` still uses the normal data folder and closes itself if another Banana is running. On a PC where you use Banana, test in Windows Sandbox, or with a build whose window class, instance name and data folder are renamed.

`package.ps1` includes the licence texts of every crate linked into `banana.exe`. If a new crate ships without one, the script stops and names it. Add the text to `tools/windows/licenses/` and to `EXTRA` in `licenses.mjs`.
