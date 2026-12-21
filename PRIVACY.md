# Banana Privacy Policy

Last updated: December 21, 2026

This policy explains what the Banana app does with information. It describes the code in the public Banana repository as of the date above. It does not cover GitHub, SoundCloud, Spotify, Discord, Apple or Microsoft. Those services have their own policies, linked at the bottom.

## The short version

- Banana has no Banana accounts, no servers of its own, no analytics, no advertising and no crash or diagnostic uploads. It does not upload your music files or your listening history to the Banana project.
- Most information stays on your PC in `%LOCALAPPDATA%\Banana`.
- Banana talks to other services only for features you use. The main ones are SoundCloud for public links and artwork, GitHub for optional add-ons, and services you reach through an add-on you installed.
- Discord sharing is off by default. Add-ons are optional. Nothing from them runs unless you install or turn one on.

## What stays on your PC

Banana keeps its files in `%LOCALAPPDATA%\Banana` unless you chose another data folder with a test build.

| File or folder | What it holds |
| --- | --- |
| `prefs.json` | App settings such as volume, mute, keep in tray, media keys, resume, sound and output choices, artwork preference, folder watching, the Discord switch and whether the first-run tour was dismissed. |
| `library.json` | The music folder paths you added, up to 16. |
| `library-cache.json` | A scan cache: file paths, file sizes and modification times, tags read from your files (title, album, artist, genre, release date, track and disc numbers, duration), cover references and counts of skipped files. |
| `art\` | Cached cover images taken from your files or their folders. Banana does not look up local covers online. The cache is capped at about 512 MB. |
| `playback.json` | Resume state when you leave Resume on: the current local song ID, its position, upcoming local song IDs, shuffle and repeat. It is removed when you turn Resume off or clear the queue. |
| `logs\webview.log` and `logs\webview.old.log` | A small log about the app window, with times and fixed event words for slow responses, window rebuilds and WebView2 failures. Banana does not upload it. |
| `addons\` and `addons.json` | Optional add-on files, which add-ons are on, file hashes used to check them, and records of signed official releases. |
| `WebView2\` | Browser profiles for the interface and embedded players. |

The interface uses browser `localStorage` in its WebView2 profile (`%LOCALAPPDATA%\Banana\WebView2\ui`) under the key `banana.ui.v1`. It can hold:

- page settings such as theme, accent, zoom, layout and playback preferences;
- liked local song IDs;
- Apple and SoundCloud like records you created, including a catalogue ID or public link, title, artist, album, duration and when you liked it;
- followed artists, recently played items, play counts and per-song play counts;
- local playlists, playlist folders, sort order and sidebar state;
- the saved resume hint used by the page.

A second key, `banana.sleepTimer.v1`, holds a sleep timer while one is active, so an active timer can survive a reload or restart. Banana removes it when the timer ends or is cancelled. A session storage entry holds Apple playlists you saved for the current app session only and is cleared when the app closes.

If you turn on **Open Banana when Windows starts**, Banana writes its executable path to the per-user Windows registry value `Banana` under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`. Turning the switch off deletes that value. Banana records it nowhere else.

If you install an add-on, the add-on gets its own Windows AppContainer data folder under `%LOCALAPPDATA%\Packages`. Banana exposes the folder to the add-on as `BANANA_ADDON_DATA`. The add-on may keep its own settings or sign-in there.

Banana only reads your music files. It does not edit them.

## How to delete this information

1. Quit Banana.
2. If you turned on **Open Banana when Windows starts**, turn that switch off first, so Windows does not open Banana again at your next sign-in.
3. Delete `%LOCALAPPDATA%\Banana`.
4. For each add-on, use **Uninstall** in Settings, or remove its AppContainer data under `%LOCALAPPDATA%\Packages`. Uninstall stops the add-on, deletes its folder and removes its sandbox data, including any sign-in it stored.

Inside the app you can also use **Clear cache** to delete cached artwork, **Disconnect** or **Uninstall** for add-ons, and the **Resume** and **Discord** switches. Turning off Resume deletes `playback.json`.

Banana has no server copy of this information, so deleting it on your PC removes it from Banana. Records held by other services, such as GitHub, SoundCloud, Spotify or Discord, are not deleted by this and need to be handled through those services.

## Who Banana contacts

### SoundCloud

Banana contacts SoundCloud when you use a public SoundCloud link:

- When you paste a public link, Banana asks SoundCloud's oEmbed service for the title, uploader and cover address. The request includes the public link. If a cover is offered, Banana downloads it from SoundCloud's picture server (a host ending in `sndcdn.com`).
- When SoundCloud search results come through an installed add-on, Banana downloads their covers from the same picture server. The covers stay in memory only.
- When you play a SoundCloud link, a hidden SoundCloud player runs in its own WebView2 window. It loads SoundCloud's player script and player page from `w.soundcloud.com` and passes the public track or playlist link. SoundCloud then handles the stream, and it receives normal web request information such as your IP address, browser details and the link you played. SoundCloud's own policies apply to that.

The separate SoundCloud widget profile is `%LOCALAPPDATA%\Banana\WebView2\soundcloud`. Banana has no SoundCloud account sign-in in this code.

### GitHub

Banana contacts GitHub for optional official add-ons only:

- When you click **Install** or **Update** for an add-on listed in Settings, Banana asks GitHub for that add-on's newest release and downloads the signed file list and files. The repositories are fixed in Banana: `banana-music/banana-soundcloud` and `banana-music/banana-spotify`.
- Once per launch, if an official add-on is installed, Banana checks GitHub for its newest release and reads its signed file list and manifest. It does not download or install the add-on from that check, and it does not start anything.

Banana sends the request with the user agent `Banana`. It does not send a GitHub account token or information about your library. GitHub receives normal request details such as your IP address, the time and the requested address. With no official add-on installed, Banana makes no add-on update request.

Banana does not have an automatic update check for Banana itself in this code. The **Check for updates automatically** switch is locked off.

### Add-ons you choose to install

An add-on is a separate program. Banana only connects to one when you install it (or copy its folder into Banana's add-ons folder) and turn it on. Official add-ons are downloaded from their GitHub releases. Other add-ons are not installed by Banana, and Banana does not vouch for them.

While an add-on is on, Banana sends it what it needs for the task: search text you type, artist or collection requests, track IDs and playback controls, or account status and sign-in requests. The add-on answers with results and status. The add-on runs in its own AppContainer with internet access and one writable folder, so it can contact its own service and keep its own data there.

An add-on's network activity is between that add-on and the service it talks to. The official SoundCloud and Spotify add-ons are marked **Unofficial** in the app, and each add-on shows its own disclaimer. Read an add-on's own information before using it. Spotify sign-in has one extra feature described next.

### Spotify and the sign-in window

Spotify is available only through the optional official `spotify-librespot` add-on, which the app labels **Spotify (unofficial)**. If you install it, turn it on and choose **Connect**, the add-on starts Spotify's device sign-in flow.

For that add-on, Banana opens Spotify's verification page in a separate WebView2 window with its own temporary profile folder, `%LOCALAPPDATA%\Banana\WebView2\spotify-signin`. The window loads only HTTPS pages on Spotify hosts. It allows one popup attempt for Google, Facebook or Apple sign-in, so that provider's page would load there if you choose that route. Banana's window has no connection to Banana's page and does not read or keep what you type, your password or page cookies. When sign-in finishes, is cancelled, times out or the window is closed, Banana clears the window data and deletes that profile folder. If the window fails to open, Banana may open the same waiting Spotify address in your default browser instead.

The add-on, not Banana, completes the sign-in and keeps the resulting Spotify sign-in in its own AppContainer folder. **Disconnect** asks the add-on to sign out. **Uninstall** removes the add-on's sandbox data. Spotify, and any sign-in provider you choose, receive normal web request data and handle the account under their own policies.

### Discord

The Discord switch is optional and off by default. It works only in a build that includes a Discord application ID; otherwise Settings shows it as unavailable.

When the switch is on and Discord is running on the same PC, Banana sends the current song to the Discord app through Discord's local named pipe. The information is the song title, artist, album, whether it is playing or paused, and the playback position and length used to draw a time bar. Banana makes no internet request for this and sends no Banana account, token, library or history. When nothing is playing, or you turn the switch off, Banana clears the activity. This version sends no cover art and no links.

Discord receives that information on your PC and may share it according to your Discord activity settings and Discord's privacy policy. Banana does not control what Discord does with it. Turning the switch off stops further updates.

### Microsoft Edge WebView2

Banana displays its interface, the SoundCloud widget and the Spotify sign-in window using the Microsoft Edge WebView2 Runtime, which is part of Microsoft's software. Banana has no Microsoft integration that sends your information. Microsoft's runtime is Microsoft software and may handle its own updates or diagnostics under Microsoft's privacy statement.

### Apple Music is switched off

The Apple Music integration in this code is switched off. Both of its gates are false, so Banana does not start the Apple helper, does not send requests to Apple and does not load MusicKit in current builds.

The repository includes a separate command-line tool, `banana-musickit-token`, for developers. If someone runs it and pipes a token into it, it stores that Apple developer token in Windows Credential Manager. Running it with `--remove` deletes the token. The normal app does not call Apple.

### Links you open

Banana opens some links in your default browser, such as a SoundCloud page, a song page, an add-on homepage or an add-on sign-in link. Those sites receive normal browser request data under their own policies.

## Sign-ins and accounts

- **Banana:** no Banana account or sign-in exists.
- **SoundCloud:** Banana itself has no SoundCloud sign-in in this code. Public SoundCloud links play through SoundCloud's widget.
- **Spotify:** only through the optional Spotify add-on and its sign-in window described above. The add-on holds any sign-in it stores.
- **Apple Music:** switched off, as described above. A developer token stored with `banana-musickit-token` lives in Windows Credential Manager until it is removed with `--remove` or deleted there.
- **Other add-ons:** an add-on may offer its own Connect button. Banana passes the request and shows the status the add-on reports; the add-on handles the sign-in and keeps any credentials in its own sandbox folder.
- **GitHub:** no sign-in. Add-on downloads and update checks are anonymous.

## What Banana does not do

- No Banana servers, accounts, cloud sync, analytics, tracking pixels, advertising or crash uploads.
- No upload of your music files, library, playlists or listening history to the Banana project.
- No online lookup for covers of your local files. Banana uses cover art inside your files or image files in your music folders, as shown in Settings.
- No selling or renting of personal information.

## Your rights

Depending on where you live, you may have rights over personal data about you. These can include asking for access, correction, deletion, a copy, information about who it is shared with, and the ability to withdraw consent or object to certain uses. In Brazil, the LGPD (Law 13.709/2018) gives people rights such as confirmation of processing, access, correction, anonymization, blocking or deletion of unnecessary or excessive data, portability where applicable, deletion of data processed with consent, information about sharing, and the right to petition the ANPD.

This policy does not claim that Banana or the Banana project complies with the LGPD or any other privacy law. Most information Banana keeps is on your own PC and under your control, so you can use the steps above to reach, correct or delete it. Some information is held by other services, and requests about it should go to those services. For anything you need to raise with the Banana project, use the GitHub Issues page linked below. Issues are public, so do not post private information there.

## Other services' policies

These links open the privacy policies of the services named in this policy. They are provided for convenience and are not part of this policy.

- [Apple Privacy Policy](https://www.apple.com/legal/privacy/)
- [Apple Music and Privacy](https://www.apple.com/legal/privacy/data/en/apple-music/)
- [SoundCloud Privacy Policy](https://soundcloud.com/pages/privacy)
- [Spotify Privacy Policy](https://www.spotify.com/legal/privacy-policy/)
- [GitHub Privacy Statement](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement)
- [Discord Privacy Policy](https://discord.com/privacy)
- [Microsoft Privacy Statement](https://privacy.microsoft.com/privacystatement)

## Changes to this policy

Banana is early software, so its data practices can change as features change. This policy is updated in the Banana repository with a new date at the top. The public code and its commit history show what each version does.

## Contact

Use the Banana GitHub Issues page: [https://github.com/banana-music/banana/issues](https://github.com/banana-music/banana/issues)

Issues are public. Do not include personal information such as your email address, account details or private file paths.
