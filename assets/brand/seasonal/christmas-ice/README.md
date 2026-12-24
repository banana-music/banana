# Christmas ice logo ("Frozen")

A seasonal version of the Waveform mark: ice-blue bars with white snow caps, a shine stripe on each bar and a holly
sprig where the stem normally is. The app icon puts it on a night-blue tile (#0E1B2C) with a few snow dots. It's for
dark backgrounds only. The Christmas color theme uses it. Nothing turns it on by date.

The files are the designer's pack as delivered, laid out like `assets/brand/`. The SVG files are the source.

| Cut | Use it at | What it keeps |
|---|---|---|
| Full | 64 px and up | Nine bars with the ice gradient, snow caps with a drip, shine stripes, holly and snow dots on the tile |
| Medium | 33 to 63 px | Seven bars with the ice gradient and flat snow caps |
| Small | 32 px and below | Five bars in flat ice blue #6EC1F5 with flat snow caps |

Colors: ice #A8DCFF, #6EC1F5 and #2F7FD0 (top to bottom), snow #FFFFFF, holly leaves #2E9F62, berries #E5383B.

## Files

- `logo/svg/`, `logo/png/<cut>/`: the mark on a transparent background, PNGs 256 to 2048 px wide.
- `app-icons/svg/icon-frozen-<cut>.svg`, `app-icons/png/icon-frozen-<size>.png`: the app icon, 16 to 1024 px.
- `app-icons/windows/icon-frozen.ico`: the pack's icon file, 16, 24, 32, 48, 64, 128 and 256 px.
- `app-icons/windows/icon-frozen-app.ico`: what Banana embeds (icon 3 in `banana.rc`). It's the pack's file plus the
  sizes Windows asks for at 125% and 150% scaling: 20 and 30 px from the small cut, 36 and 40 px from the medium cut,
  drawn from the pack's own SVG files at exactly that size. The other sizes are the entries of `icon-frozen.ico`, byte for byte.
