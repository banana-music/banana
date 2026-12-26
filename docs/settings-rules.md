# Settings rules

Follow this sheet every time you add or change anything in Settings. MUST means no exceptions. If a rule can't be met, stop and ask Nate before you build it.

## 1. Before you draw anything

1. Search Settings for a row that already does it. Extend that row instead of adding one.
2. Pick the tab by what the setting is about:

| Tab | It holds |
|---|---|
| Accounts | Signing in, services, add-ons, what syncs |
| Playback | What plays next, how songs start, end and follow each other, lyrics, history |
| Audio quality | Output device, format, equalizer |
| Library | Folders and scanning |
| Appearance | Colors, zoom, what is on screen, motion |
| Shortcuts | Keys |
| Integrations | Other apps that show or receive what you play |
| System | Windows, updates, storage, legal |

3. Put it in the card with the rows it belongs to, next to the closest one.
4. A setting that only helps one service or add-on MUST live inside that service's row, never in a row of its own. Soloist inside Spotify is the example.
5. A setting that belongs to an add-on MUST NOT show anywhere while that add-on isn't installed. Installed is not the same as connected: once it's installed, the setting shows, signed in or not.
6. MUST ask Nate first for: a ninth tab, removing or moving a setting, or a new kind of control.

## 2. One row, always the same

```
[icon]  Name  (i) (!)                         [control]
        second line, only if something changes
```

- MUST be one row per setting: icon, name, small marks, space, control on the right edge.
- MUST line up: icons share one left edge, names share one left edge, controls share one right edge, across every card of the tab.
- Row 52 px high. 60 px when it has a second line or a 36 px tile. Rows inside an opened list 48 px, or 36 px in the shortcut lists. In a card 520 px wide or narrower, a row can be taller when its controls wrap below the name.
- 18 px padding left and right, 12 px between parts, 8 px between a name and its marks.
- The name says what it is in sentence case, in about five words, seven at most. No full stop.
- The second line is only for things that change: an account name, a status, a problem. Never for help.
- MUST NOT add a heading above a card. The icon and the name already say it.

## 3. Icons over text

- MUST use an icon for every button. No text buttons.
- MUST give every icon a name: the same words in `aria-label` and in the tooltip on hover and on keyboard focus.
- MUST look in the icon list in section 9 first. On a button, a choice or a mark, one icon means one thing everywhere. Never give one a new meaning.
- A new icon MUST come from Lucide, outline, drawn at 24 x 24, and be added to section 9 in the same pull request.
- If two choices would get icons that look alike, or people would have to guess, use a short word or number: `1 wk`, `48`, `24`.

Words stay for these, and only these: the name of the row, the left menu, menus that open (icon and words), values and numbers, names of keys, problems, credits another company asks for, a question that sends data or deletes something, `Keep my account`, and the word in section 6.

## 4. Pick the control

| You need | Use |
|---|---|
| On or off | Switch |
| 2 to 5 choices that have clear icons or short values | Segmented control |
| More than 5, or long names | Dropdown |
| A number people set by feel | Slider, with its value beside it |
| Do something once | 36 px round button |
| Two or more rare actions | One ··· button with a menu |
| Several settings people set once | A row with an arrow that opens them |
| Something that can never change | Lock icon, no switch |

- MUST NOT have more than two round buttons in a row, plus one ··· button, switch, dropdown or slider.
- Options that only work while a switch is on MUST hide while it is off.

## 5. Help goes behind a mark

Put it right after the name. The full text shows on hover and focus. One or two sentences.

| Mark | It means |
|---|---|
| `info` | How it works, or why it can't change now |
| `triangle-alert`, amber | A risk. Word for word, never shortened |
| `send` | This sends something out of Banana. Say what, and to whom |
| `folder` | Only for songs from your folders |
| Service logo with a slash | Not used for that service |
| Service logos | Only for those services |
| `circle-check` | Everything is fine, like "Banana is up to date." |

- MUST have a `send` mark on every setting that sends what someone plays or likes out of Banana. Options under that setting don't repeat it.
- At most two marks on a row. No text under the name as help.
- When a press sends data right away, what gets sent MUST be visible, not behind a mark.

## 6. Press once to ask

- MUST be used for every button that signs out, disconnects, clears or removes something.
- First press: the icon becomes its word with an x. Second press, on the word: it happens. The x, Esc or any other press takes it back.
- Not needed when nothing of the listener's is lost, like Clear cache.
- A trash can is only for things that are really deleted. Taking a folder off the list is `folder-minus`.

## 7. Every state, before you call it done

Rest, hover, keyboard focus, pressed, working, done, can't be used, and what it looks like when it fails.

- Working: the icon turns, or a spinning `refresh-cw` takes its place. Done: a check for 1.6 seconds.
- Can't be used: faded, and a mark after the name says why.
- Needs the listener: a yellow dot on the button.
- Not set up yet: a dashed ring. Set up and on: a yellow check on the button. Set up and off: a slash through the icon.
- Failed: the reason in words on the second line. Never only a color or an icon.

## 8. Look and motion

- MUST use the color variables. No plain colors, so every color theme works. Check dark and light.
- Yellow is only for on, chosen in the left menu, connected, needs you, the Banana mark, and the main answer to a question. One yellow button per question.
- Amber is only for risk. No other colors, except a service's own tile.
- MUST NOT use gradients, glows, or shadows on cards and rows. Only menus, tooltips and the window have a shadow.
- Corners: window 16, card 14, menu 14, dropdown and segmented control 12, tile 10, round button fully round.
- Motion is 120 to 160 ms and only answers a press or a hover. Nothing moves by itself, except the icon of a check that is running. Reduce animations MUST stop all of it.
- MUST fit: at 980 x 680 a tab shows everything without scrolling while its lists are closed. If yours doesn't fit, put rows that people set once in a list that opens.

## 9. Icon list

Buttons, choices and marks:

| Icon | It means |
|---|---|
| `log-out` | Sign out |
| `log-in` | Sign in |
| `check` | Add them |
| `x` | Not now, Cancel |
| `plug` | Connect |
| `unplug` | Disconnect |
| `mic-vocal` | Soloist |
| `link` | Pair again |
| `refresh-cw` | Check for update, Check now, Rescan now |
| `rotate-cw` | Restart |
| `power` | Turn on, Turn off |
| `download` | Install, Update |
| `more` | More |
| `computer` (laptop) | On this computer |
| `lock` | Always on |
| `infinity` | Until I undo |
| `undo` | Undo |
| `trash-2` | Clear recently played, Uninstall |
| `noPick` | Off, None |
| `music` | Track, Song |
| `album` | Album, From album art |
| `artist` | Artist |
| `equal` | Match source, Match |
| `bars(1)` | Fast |
| `bars(2)` | Balanced |
| `bars(3)` | Best |
| `folder-minus` | Remove |
| `folder-plus` | Add folder |
| `folder-open` | Open themes folder |
| `store` | Browse |
| `moon` | Dark |
| `sun` | Light |
| `monitor` | Match system |
| Banana mark | Logo, Banana |
| `TIMEBAR` | Bar |
| `timer` | Elapsed |
| `eye` | Show |
| `eye-off` | Hide |
| `play` | Playing |
| `pause` | Paused |
| `brush-cleaning` | Clear cache |
| `file-text` | Terms of Service |
| `shield` | Privacy Policy |
| `external` | Open release page |
| `circle-check` | Banana is up to date |
| `info` | How it works |
| `triangle-alert` | Risk |
| `send` | Sends something |
| `folder` | Only for songs from your folders |
| `plus`, `minus` | Zoom in, Zoom out |
| `down` | Opens a list |

At the start of a row, the icon says what the row is about. Reuse one from the same tab only for the same subject. The left menu uses: `user-round` Accounts, `circle-play` Playback, `audio-lines` Audio quality, `library` Library, `palette` Appearance, `keyboard` Shortcuts, `blocks` Integrations, `monitor` System.

New icon paths are in `icons.js` in the handoff. The rest are in `ui/js/ui/icons.js`.

## 10. Copy this

A switch with help:

```html
<div class="row">
  <span class="lead">ICON</span>
  <span class="lb"><span id="lbl-KEY">Name of it</span>
    <button class="gl" aria-label="One short sentence.">INFO ICON<span class="tip l wide" aria-hidden="true">One short sentence.</span></button>
  </span>
  <span class="sp"></span>
  <button class="sw" role="switch" data-set="KEY" aria-checked="false" aria-labelledby="lbl-KEY"><i></i></button>
</div>
```

A round button:

```html
<button class="ib" data-act="ACTION" aria-label="Check now">ICON<span class="tip r" aria-hidden="true">Check now</span></button>
```

The class names are the ones in `settings-design.css`. If the app names them differently, use the app's.

**Example.** You add "Skip silence" for local songs.

- Wrong: a new "Silence" heading, a line of help under the name, and an "Enable" button.
- Right: a row in the top card of Playback, after Crossfade. Its own icon, "Skip silence", a `folder` mark for "Only for songs from your folders.", a switch.

## 11. Before you open the pull request

- [ ] The setting is in the right tab and card, and nothing else does the same
- [ ] If it belongs to an add-on, it sits in that service's row and is gone without the add-on
- [ ] Icon, name, marks, control, in that order, lined up with the rows around it
- [ ] No text button. Every icon has a name on hover, on focus and for screen readers
- [ ] Help, risk and sending are behind the right mark, and risk text is word for word
- [ ] Signs out, disconnects, clears or removes? It asks first
- [ ] Every state in section 7 exists
- [ ] It works with the keyboard alone: Tab reaches it, arrows move inside a choice, focus comes back after a redraw
- [ ] Dark, light and one color theme checked in the running app at 980 x 680, and at 120% zoom
- [ ] The tab still fits without scrolling
- [ ] A test covers it, and FEATURES.md is updated
- [ ] A new icon is in section 9
