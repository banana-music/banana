# The interface

The interface is the page in `ui/`: one `index.html`, ES modules under `ui/js/`, stylesheets under `ui/styles/`, two web fonts and two SoundCloud logo images. There is no framework, no bundler and no build step. The desktop app embeds the files at compile time and serves them from memory.

## Layout

`ui/index.html` loads one script, `ui/js/main.js`, which imports everything else and wires the page together. The HTML also links every stylesheet and preloads every module and the two fonts of the first screen, so they load in parallel.

| Folder in `ui/js/` | What it holds |
|---|---|
| top level | `main.js`, `state.js` (shared state), `router.js` (the current view), `host.js` (the only link to the app), feature modules such as `actions.js`, `radio.js` and `shortcuts.js` |
| `host/` | `commands.js` sends commands, `snapshot.js` applies the app's queue snapshots, `preview.js` simulates playback when there is no app |
| `views/` | One module per screen, such as `home.js`, `library.js`, `album.js`, `artist.js`, `playlist.js`, `search.js`, `settings.js` and `sidebar.js`, plus the Apple, SoundCloud and Spotify pages. `views/index.js` picks the view for the route and draws it |
| `player/` | The player bar, Now playing, the mini and fullscreen players, sliders and the song change animation |
| `logic/` | Pure functions with no DOM: cleaning data from the app, search ranking, playlists, colors, settings |
| `ui/` | Small DOM helpers: `dom.js`, menus, toasts, icons, and `art.js` and `artRegistry.js` for covers |
| `browse/` | Requests and responses for the Apple browse pages |

Views draw by building HTML strings and replacing the view's content. Clicks and keys reach the page through listeners that `main.js` installs, never through `onclick` attributes, which the CSP blocks.

## Selecting songs

Ctrl or Cmd plus a click toggles one row. Shift plus a click selects a range. From the keyboard, use Ctrl+Space (Shift+Space on a Mac) to toggle a row, Shift+Up or Shift+Down to extend the range, and Tab to reach the actions. Ctrl+A selects the current list, including rows that Up next has yet to draw. Escape clears the selection.

`selection.js` keeps one selection at a time. A local playlist uses the stored slot and song ID so removing one copy leaves the others alone. Up next uses the entry key from the host. Both queue views share those keys. For playback, `batch.js` passes the songs in display order to the player. Likes and local playlist additions use each eligible song once. Apple Favorites stay read-only. Liked songs reads them when you open it, at most once a minute, and lists a favorite that is also a Banana like only once under All.

With Apple Music picked, Liked songs has a switch between Favorites and Library. Library is the same list as Library > Songs > Apple Music (`appleLibraryBody`), and the two lists are never mixed. `likedAppleList` in the listener's data keeps the last choice. The library reads 100 songs, then 25 more each time the listener comes within 1,500 px of the end, up to 2,000. `drawMoreSongs` adds only the new rows, because drawing a long table again takes most of a second. Sort, filter, Play and Shuffle cover the loaded songs. While a filter or a sort is on, only Load more reads further.

A heart is also filled for a song that is only a favorite at Apple. Rows, cards, the players, menus, the L shortcut and the selection bar all go by `isHearted`. `AB.favorites` holds the catalog ids of the favorites list, which the library page reads once if nothing has read it yet. While it is not known, the heart shows the like in Banana alone. A click on a heart that is filled only by Apple sends `unfavoriteSong`, never a library change, and any answer but `removed` fills it again. `drawHearts` changes the hearts in place. The rows of the Favorites list have no heart, and their menu offers to remove the favorite.

## Dragging songs

Drag a song, selection, album or playlist card onto a local playlist, the New playlist button or the line in Up next. Drag a queue or local playlist row vertically to reorder it. Drag it sideways out of the list to copy songs elsewhere. Sorted playlists need Original order for reordering; `reorderBlock` gives the reason, shown only when somebody tries to move a song.

With focus on a row or card, press Ctrl+Shift+Enter (Cmd+Shift+Enter on Mac) to choose a destination. Arrow keys move through the menu, Enter adds the songs and Escape cancels. Alt+Up and Alt+Down reorder rows within their list. Queue moves stay within the same source.

## Lyrics

`player/lyrics.js` draws the lyrics of the song playing, both in the Now playing panel and in full screen. The Lyrics button in each place turns them on. In the panel they replace the cover and Up next, and the choice is saved. A warning about an unavailable song stays above them.

The page asks the app once per queue entry, and only while a view is open. Each view keeps one element, so a redraw of the panel does not lose its scroll position or focus. Synced lyrics follow the playback clock, and clicking a line seeks to it. Scrolling by hand stops the following for a few seconds. With Reduce motion on, the view jumps instead of gliding.

In the panel, synced lines slide up at each change, the current line's letters fill and lift in a wave, it swells gently, and an instrumental gap shows three dots. `player/lyricsMotion.js` holds the design's numbers and math and is kept byte for byte as delivered; `player/lyricsPanel.js` applies it. Only the current line is split into letters and redrawn each frame, and the loop stops when nothing moves. `player/lyricsLetters.js` draws those letters on one canvas, from a sheet where each is drawn once; the spans under it only hold the line's shape. Keep new motion here on `transform`, `translate` and `opacity` without `composite: 'add'`, and still blur on the text inside a line: anything else makes the page redraw on every frame of the screen. Joined and right-to-left scripts stay whole and fill without the wave. With reduced motion nothing moves or fills: the current line turns bright as a whole when it becomes current.

Every lyrics view reads its clock from `lyricsTime()` in `player/lyricsOffset.js`: the song's place plus the song's lyrics timing, which the listener moves in 250 ms steps with the small control under the lines (or in the bottom corner of the one-line full screen mode), or with `[` and `]`. A click on a line seeks to its time less the timing. The desktop saves the timing per song (see [ipc.md](ipc.md#lyrics-timing)).

In full screen, synced lyrics get a mode of their own: the player leaves and only the line being sung shows (`player/fullscreenLyrics.js`). `logic/fullscreenLyricsMotion.js` is the design's own code and returns every letter's look for a place in the song, so change the motion there and nowhere else. `logic/fullscreenLyricsLines.js` prepares the lines: it splits them into letters, or into whole words where the letters of a script join. Lyrics without times keep the list beside the cover, and so do SoundCloud songs, whose uploader and logo must stay in sight. Esc closes Up next when focus is in it, then this mode, then full screen.

Where the words of a line have times, `logic/lyricWords.js` works out how far the line has been sung, and both views give that to the design's motion as its progress in place of the steady pace. The motion files stay as delivered. The fill and the wave each get their own progress, so both stand at the letter being sung. A word without an end lasts until the next word starts. If the last word has no end, it fills in a quarter of a second. Lines without word times are drawn as before, and a time is never guessed.

A local song's lyrics come from the file's tags or a `.lrc` file with the same name beside it. With **Find lyrics online** on (Settings, Playback; on by default) other songs are looked up on LRCLIB as soon as they play, and the next song in Up next ahead of time, so lyrics are usually there when the view opens. For an Apple Music song LRCLIB has nothing for, Apple is asked next while the listener is signed in. The view says while it is looking and when LRCLIB cannot be reached, and names LRCLIB or Apple Music under lyrics from there.

## Talking to the host

Only `ui/js/host.js` may use `window.banana`, the object that `crates/banana-ipc/src/bridge.js` puts on the page. A test fails if any other file names it.

- `send(op, payload)` in `host.js` sends a command. `window.banana` has one method per allowed operation, and the app rejects anything else.
- `connectHost()` registers the listener for the app's replies. Each reply is a typed message, such as a queue snapshot, a library page, settings or a notice, and `host.js` hands it to the module that owns it.
- `live` is `false` when the page runs without the app, for example in a plain browser or in tests. The page then plays the built-in demo songs silently through `host/preview.js`.

The message format is shared with the Rust side. See [ipc.md](ipc.md) before you add or change a message.

## Color themes

A color theme from the listener's PC ([themes.md](themes.md)) is a set of values for the color variables in `tokens.css`. `ui/js/themes.js` sets them on `<html>` with `style.setProperty`, as `appearance.js` does for the accent from the album cover, and turns on the `light` class when the theme's base is light. A new color in `tokens.css` has to be added to `VARIABLES` in `crates/banana-desktop/src/themes.rs` or left out there on purpose; a test compares the two. Use a variable for every color in the shell. A plain color stays as it is when a theme changes the rest, so the ones that exist are listed in `ui/styles/themes.css`, which applies only while a theme is on.

Blackout is built in: `ui/js/logic/blackout.js` holds its colors in the format of a theme file, and a Rust test puts them through the same checks. Its id, `banana:blackout`, can't be a folder name. It alone puts the class `blackout` on `<html>`, for the rules at the end of `themes.css`, and sends `black` with `windowTheme` for a black window frame.

Christmas works the same way from `ui/js/logic/christmas.js`, with the id `banana:christmas`. It puts the class `christmas` on `<html>` for `styles/christmas.css` and sends `christmas` with `windowTheme`. The desktop then paints the frame night blue and swaps the window, taskbar and tray icons for icon 3 in `banana.rc` (`assets/brand/seasonal/christmas-ice`). `ui/js/christmas.js` swaps the sidebar mark for the pack's medium cut and adds the snow layers behind the main area and full screen. The snow is three tiles moved by CSS transforms. It stops with reduced motion and while the page is hidden. When `listener.json` has Christmas saved, the window starts with its frame and icons before the page loads. The exe, Start menu and shortcut icons stay yellow. On a Mac `mac_tray_icon.rs` and `mac_app_icon.rs` do the same for the menu bar and the Dock, and the app's own icon stays yellow.

## Styles and the CSP

`ui/styles/tokens.css` defines the design tokens (colors, font stacks, layout sizes) and `base.css` the font faces and base rules. Each other stylesheet covers one area, for example `sidebar.css`, `tracks.css`, `player.css`, `settings.css` and `responsive.css`. Order matters: `index.html` links them in cascade order, and `tests/ui/componentStyles.mjs` loads the component sheets in that same order for tests that span several sheets.

The app serves every file with this Content Security Policy, set in `crates/banana-desktop/src/config.rs`:

```
default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; font-src 'self';
connect-src 'none'; media-src 'self'; object-src 'none'; frame-src 'none'; worker-src 'none';
base-uri 'none'; form-action 'none'; frame-ancestors 'none'
```

So the page has no inline scripts or styles, no `style` or event handler attributes, no remote files and no network requests. Covers come from the app's own `/art/` route. An artist page's motion header comes from the `/media/` route: the app downloads Apple's clip into memory and drops it when the page is left. `tests/ui/static.test.mjs` checks the shipped files for these rules.

## Adding a file

- A new module needs an `import` from an existing module and a `<link rel="modulepreload">` line in `index.html`. The static test fails if the preload list and the module files differ.
- The installer joins the modules into one file ([windows-installer.md](windows-installer.md#the-page-in-one-file)), so a module can't be loaded later with `import()` and can't use `import.meta`.
- A new stylesheet needs a `<link rel="stylesheet">` line in `index.html` at the right place in the cascade.
- Only these kinds of file may ship: `.js`, `.css`, `.woff2`, the font licence texts and the SoundCloud logo images. `build.rs` fails on an unknown extension, and the static test fails on an unexpected file.
- Rebuild the app (`cargo run -p banana-desktop`) to see a change in the window, because the files are embedded.

## UI tests

The interface tests live in `tests/ui/` and run with `npm test` on Node's built-in runner. They import the real page modules in Node. `tests/ui/env.mjs` installs minimal stand-ins for the browser, so a test can call a view's render function and check the HTML it builds.

- Larger areas have a folder of helpers and fixtures next to their test file, for example `tests/ui/appleLibrary/` and `tests/ui/appleHome/`.
- `tests/ui/static.test.mjs` checks the page files themselves: no inline code, local stylesheets only, the full preload list and the allowed file types.
- Some tests read Rust source as text, for example the browse limits in `crates/banana-desktop/src/apple/worker.rs`. Keep those names where the tests look for them.

These tests do not render pixels. Check visual changes in the running app.
