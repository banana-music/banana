# Make a color theme

A color theme changes Banana's colors. It is a folder with one text file in it, `theme.json`. It can't change fonts, sizes or pictures, and it can't run code.

Two color themes come with Banana. Blackout is true black. It also turns off the light that covers throw on the page and the moving background in full screen. Christmas is night blue with ice and snow. It also puts the Christmas logo in the sidebar, on the title bar, the taskbar button and the tray, and lets light snow fall behind the page. On a Mac it goes in the sidebar, the menu bar and, while Banana is open, the Dock. It only changes when you pick it or leave it, never by the date. A theme of your own can't do any of that, because it can only change colors.

## Get themes from the gallery

On Windows or a Mac, open Settings > Appearance and press the shop button beside **Color theme**. **Install** a theme, then choose it under **Color theme**. When the gallery has a newer version of it, **Update** appears; nothing changes until you press it. **Remove** deletes it. Banana updates and removes only a theme it installed that you have not edited.

The gallery's themes are in [banana-themes](https://github.com/banana-music/banana-themes). To add yours, follow the steps there.

## Try the sample

1. In Banana, open Settings > Appearance and press the folder button beside **Color theme**. Your `themes` folder opens.
2. Copy [`docs/themes/harbor`](themes/harbor) into it. You now have `themes\harbor\theme.json`.
3. Go back to Banana and choose Harbor under **Color theme**.

Banana looks in the folder when it starts and each time you come back to its window. Save a change to the file, switch to Banana and you see it.

## Make your own

Copy the `harbor` folder, rename it and change `id` to the new folder name. Then change the colors.

```json
{
  "id": "my-theme",
  "name": "My theme",
  "author": "Your name",
  "version": "1.0.0",
  "base": "dark",
  "colors": {
    "--bg": "#101418",
    "--accent": "#FF8A5C",
    "--on-accent": "#1A0E08",
    "--accent-text": "#FF8A5C"
  }
}
```

| Field | What goes in it |
|---|---|
| `id` | The folder name: small letters, digits and single hyphens, 40 characters at most |
| `name`, `author` | 1 to 60 characters |
| `version` | Up to 20 letters, digits, dots, `+` and `-` |
| `base` | `dark` or `light`. Every color you leave out comes from this built-in theme, and the window frame follows it |
| `colors` | Color variables and their values |

A color is `#RGB`, `#RRGGBB`, or one of those with an alpha value at the end, such as `#E8F0FA17`. Names like `red`, `rgb()` and `var()` don't work.

## The colors

| Variables | Where you see them |
|---|---|
| `--bg`, `--side-bg`, `--np-bg`, `--bar-bg` | The page, the sidebar, the Now playing panel and the player bar |
| `--s1` to `--s5` | Cards, menus and Settings, from the lowest layer to the highest |
| `--b1`, `--b2`, `--b3`, `--bar-line` | Lines and borders. `--b2` is also a background in the search menu |
| `--text`, `--text-soft`, `--text2`, `--faint`, `--placeholder`, `--nav-text` | Text, from the strongest to hints |
| `--accent`, `--on-accent` | Main buttons and switches, and what is written on them |
| `--accent-text`, `--accent-soft`, `--ring` | Accent color as text, as a light wash, and around the focused control |
| `--hover`, `--hover2`, `--row-hover`, `--nav-on` | Rows and buttons under the pointer, and the current page in the sidebar |
| `--track-off`, `--knob-off`, `--knob-on` | Sliders and switches |
| `--ghost-bg`, `--ghost-line`, `--chip-bg`, `--chip-line`, `--circle`, `--circle-off` | Outlined buttons, chips and round buttons |
| `--field`, `--field-line`, `--kbd-bg`, `--kbd-line`, `--src-dot`, `--src-ring`, `--src-pill`, `--src-pill-on` | The search field and what is in it |
| `--ctl-line`, `--ctl-sel`, `--q-div`, `--scrim` | Controls in Integrations, the line in Up next and the shade behind buttons on covers |

Backgrounds, text and accent colors have to be solid. Lines, hover colors and washes may be see-through. The built-in values are in [`ui/styles/tokens.css`](../ui/styles/tokens.css).

Full screen stays dark in every theme and shows the current cover. It takes only the accent colors from yours, so pick an accent that also shows on black. If **Accent color** is set to From album art, the cover's color replaces your accent.

## When Banana refuses a theme

Settings names the folder and the reason. For a color, it says "a color would be too hard to see" and names the one to change. The usual reasons:

- **Hard to read.** `--text`, `--text2`, `--text-soft` and `--nav-text` need a contrast of 4.5 to 1 on every background, and so does `--on-accent` on `--accent`. `--faint`, `--placeholder` and `--accent-text` need 3 to 1.
- **Hides the outline or a switch.** `--ring` needs 3 to 1 on every background, and so does `--knob-on` on `--accent`. `--knob-off` needs 1.5 to 1 on `--track-off`, and `--hover2` 1.1 to 1 on every background. `--accent` has to be a clearly different color from every background; hue counts, so yellow on beige is fine.
- **Wrong name.** The folder name and `id` have to be the same.
- **A color it can't use.** Check the `#` and the number of digits.
- **Not a valid theme file.** Look for a missing comma or quote, or a field that is not in the table above.

The file can be 16 KB at most, and Banana reads the first 24 folders. If the theme you chose is removed or breaks, Banana shows its own colors until the theme is back. When the reason is a color that is too hard to see, it also says so in a message.

The checks are in `crates/banana-desktop/src/themes.rs`.
