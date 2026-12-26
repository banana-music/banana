//! Reads the color themes in the `themes` folder of the data folder (docs/themes.md).
//!
//! A theme file is untrusted. It can only give plain hex colors to the variables in [`VARIABLES`], and a theme that would
//! make text hard to read, or hide the keyboard outline or a switch, is refused, so nobody can lock themselves out of
//! Settings with one. Nothing here writes a file; [`folder`] only makes the empty folder.

use crate::config::{self, UiHeaders};
use banana_ipc::{GalleryPreview, RefusedTheme, Theme, ThemeBase, ThemeList, ThemeProblem};
use serde::Deserialize;
use serde_json::{Map, Value};
use std::{
    borrow::Cow,
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::Arc,
};

/// The folder in the data folder that holds one folder per theme.
pub const THEMES_DIR: &str = "themes";
pub(crate) const THEME_FILE: &str = "theme.json";
/// The page reads the themes of this start from here, so the first frame already has the chosen colors.
const INSTALLED_URL: &str = "banana://localhost/js/installedThemes.js";
/// The most theme folders read. With every field at its longest they still fit one page message.
pub(crate) const MAX_THEMES: usize = 24;
/// The most names looked at in the themes folder.
const MAX_ENTRIES: usize = 256;
pub(crate) const MAX_THEME_BYTES: usize = 16 * 1024;
const MAX_ID: usize = 40;
const MAX_TEXT: usize = 60;
const MAX_VERSION: usize = 20;
/// The contrast text needs, and the lower one for hints, placeholders and accent text.
const TEXT_CONTRAST: f64 = 4.5;
const HINT_CONTRAST: f64 = 3.0;
/// The contrast of the keyboard outline with what it is drawn on, and of a switch's knob with the track when it is on.
const OUTLINE_CONTRAST: f64 = 3.0;
/// The same for an off switch's knob, and for the highlight of the focused menu item. Low, so that Banana's own colors
/// pass: these refuse a color that is see-through or the same as what is under it.
const KNOB_CONTRAST: f64 = 1.5;
const HOVER_CONTRAST: f64 = 1.1;
/// How far the accent color has to be from every background, as a distance in OKLab, which counts hue too: yellow on beige
/// has a contrast of 1.05 and is still easy to see. The closest of Banana's own colors are 0.137 apart, and two colors that
/// look the same are less than 0.02 apart.
const ACCENT_DISTANCE: f64 = 0.07;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// Must be opaque.
    Solid,
    /// May be see-through.
    Any,
}
use Kind::{Any, Solid};

/// One color variable a theme may set, with its value in `ui/styles/tokens.css`: dark, then light where it differs.
/// A test compares the values with that file.
struct Variable(&'static str, Kind, &'static str, Option<&'static str>);

/// Left out on purpose: the colors of other brands (`--dc-*`, `--lastfm`, `--applemusic`, `--apple-ink`) and everything that is no color.
#[rustfmt::skip]
const VARIABLES: &[Variable] = &[
    Variable("--bg", Solid, "#0E0D0B", Some("#F7F3EA")),
    Variable("--s1", Solid, "#12110E", Some("#FBF8F1")),
    Variable("--s2", Solid, "#14120F", Some("#F3EEE3")),
    Variable("--s3", Solid, "#161410", Some("#EFE9DD")),
    Variable("--s4", Solid, "#1A1814", Some("#EAE3D5")),
    Variable("--s5", Solid, "#1F1C16", Some("#E3DBCB")),
    Variable("--b1", Any, "#1F1C16", Some("#E6DFD1")),
    Variable("--b2", Solid, "#24211A", Some("#D9D0BE")),
    Variable("--b3", Any, "#38342B", Some("#CDC3AE")),
    Variable("--text", Solid, "#F5F1E6", Some("#1A1813")),
    Variable("--text2", Solid, "#A39C8A", Some("#5A5446")),
    Variable("--faint", Solid, "#8E8778", Some("#6B6454")),
    Variable("--accent", Solid, "#FFD23F", None),
    Variable("--on-accent", Solid, "#1A1813", None),
    Variable("--accent-text", Solid, "#FFD23F", Some("#7A5C00")),
    Variable("--accent-soft", Any, "rgba(255,210,63,.13)", Some("rgba(255,210,63,.28)")),
    Variable("--ring", Solid, "var(--accent)", Some("var(--accent-text)")),
    Variable("--hover", Any, "rgba(245,241,230,.05)", Some("rgba(26,24,19,.05)")),
    Variable("--hover2", Any, "rgba(245,241,230,.09)", Some("rgba(26,24,19,.08)")),
    Variable("--scrim", Any, "rgba(14,13,11,.86)", Some("rgba(247,243,234,.9)")),
    Variable("--track-off", Any, "#2C2820", Some("#C9BFAA")),
    Variable("--knob-off", Any, "#D8D2C4", Some("#FFFFFF")),
    Variable("--knob-on", Any, "#1A1813", None),
    Variable("--side-bg", Solid, "var(--bg)", Some("var(--s1)")),
    Variable("--np-bg", Solid, "var(--s2)", Some("var(--s1)")),
    Variable("--bar-bg", Solid, "var(--s3)", Some("var(--s1)")),
    Variable("--bar-line", Any, "var(--b2)", Some("var(--b1)")),
    Variable("--text-soft", Solid, "#C9C2B1", Some("var(--text2)")),
    Variable("--nav-text", Solid, "var(--text-soft)", Some("var(--text)")),
    Variable("--nav-on", Solid, "#221F17", Some("var(--s5)")),
    Variable("--row-hover", Any, "#1C1B1A", Some("var(--hover)")),
    Variable("--ghost-bg", Any, "rgba(245,241,230,.04)", Some("transparent")),
    Variable("--ghost-line", Any, "rgba(245,241,230,.25)", Some("var(--b3)")),
    Variable("--chip-bg", Any, "rgba(245,241,230,.08)", Some("transparent")),
    Variable("--chip-line", Any, "rgba(245,241,230,.16)", Some("var(--b3)")),
    Variable("--circle", Any, "rgba(0,0,0,.28)", Some("var(--s3)")),
    Variable("--circle-off", Any, "#5E584A", Some("var(--text)")),
    Variable("--field", Any, "rgba(26,24,21,.83)", Some("var(--s3)")),
    Variable("--field-line", Any, "#292520", Some("var(--b2)")),
    Variable("--placeholder", Solid, "var(--faint)", Some("var(--text2)")),
    Variable("--kbd-bg", Any, "transparent", Some("var(--s4)")),
    Variable("--kbd-line", Any, "var(--b3)", Some("var(--b2)")),
    Variable("--src-dot", Any, "#2A2620", Some("var(--s5)")),
    Variable("--src-ring", Any, "#1A1814", Some("var(--s3)")),
    Variable("--q-div", Any, "#3A352C", Some("var(--b3)")),
    Variable("--src-pill", Any, "rgba(255,255,255,.05)", Some("var(--hover)")),
    Variable("--src-pill-on", Any, "rgba(255,255,255,.10)", Some("var(--hover2)")),
    Variable("--ctl-line", Any, "#2A2620", Some("var(--b2)")),
    Variable("--ctl-sel", Solid, "#24211A", Some("var(--s5)")),
];

/// What text sits on.
const SURFACES: &[&str] = &[
    "--bg",
    "--s1",
    "--s2",
    "--s3",
    "--s4",
    "--s5",
    "--b2",
    "--side-bg",
    "--np-bg",
    "--bar-bg",
    "--nav-on",
    "--ctl-sel",
];
/// What can lie between a surface and the main text.
const LAYERS: &[&str] = &[
    "--hover",
    "--hover2",
    "--row-hover",
    "--accent-soft",
    "--scrim",
    "--ghost-bg",
    "--chip-bg",
    "--circle",
    "--field",
    "--kbd-bg",
    "--src-pill",
    "--src-pill-on",
];
const TEXTS: &[(&str, f64)] = &[
    ("--text", TEXT_CONTRAST),
    ("--text2", TEXT_CONTRAST),
    ("--text-soft", TEXT_CONTRAST),
    ("--nav-text", TEXT_CONTRAST),
    ("--faint", HINT_CONTRAST),
    ("--placeholder", HINT_CONTRAST),
    ("--accent-text", HINT_CONTRAST),
];

type Colors = BTreeMap<&'static str, String>;
pub(crate) type Refusal = (ThemeProblem, Option<String>);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ThemeFile {
    id: String,
    name: String,
    author: String,
    version: String,
    base: FileBase,
    #[serde(default)]
    colors: Map<String, Value>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
enum FileBase {
    Dark,
    Light,
}

/// The themes folder, made first when it isn't there yet.
pub fn folder(data_dir: &Path) -> io::Result<PathBuf> {
    let dir = data_dir.join(THEMES_DIR);
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// The themes in `<data_dir>/themes`, by folder name. A folder that is a link is passed over.
pub fn read(data_dir: &Path) -> ThemeList {
    let dir = data_dir.join(THEMES_DIR);
    let Ok(entries) = fs::read_dir(&dir) else {
        return ThemeList::default();
    };
    let mut folders: Vec<_> = entries
        .take(MAX_ENTRIES)
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.file_name())
        .collect();
    folders.sort();
    let mut list = ThemeList {
        more: folders.len() > MAX_THEMES,
        ..ThemeList::default()
    };
    for folder in folders.iter().take(MAX_THEMES) {
        match load(&dir, &folder.to_string_lossy()) {
            Ok(theme) => list.themes.push(theme),
            Err((problem, detail)) => list.refused.push(RefusedTheme {
                folder: shown(&folder.to_string_lossy()),
                problem,
                detail,
            }),
        }
    }
    list
}

fn load(dir: &Path, folder: &str) -> Result<Theme, Refusal> {
    if !is_id(folder) {
        return Err((ThemeProblem::BadId, None));
    }
    let path = dir.join(folder).join(THEME_FILE);
    // A link could lead anywhere, so only a real file is opened.
    if !fs::symlink_metadata(&path).is_ok_and(|found| found.is_file()) {
        return Err((ThemeProblem::NoFile, None));
    }
    let mut bytes = Vec::new();
    File::open(&path)
        .and_then(|file| {
            file.take(MAX_THEME_BYTES as u64 + 1)
                .read_to_end(&mut bytes)
        })
        .map_err(|_| (ThemeProblem::NoFile, None))?;
    parse(&bytes, folder)
}

pub(crate) fn parse(bytes: &[u8], folder: &str) -> Result<Theme, Refusal> {
    if bytes.len() > MAX_THEME_BYTES {
        return Err((ThemeProblem::TooLarge, None));
    }
    // Some editors put a byte order mark first.
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let file: ThemeFile =
        serde_json::from_slice(bytes).map_err(|_| (ThemeProblem::BadFile, None))?;
    if file.id != folder {
        return Err((ThemeProblem::WrongId, None));
    }
    let mut colors = Colors::new();
    for (name, value) in &file.colors {
        let Some(Variable(name, kind, ..)) = variable(name) else {
            return Err((ThemeProblem::UnknownVariable, Some(shown(name))));
        };
        let color = value.as_str().and_then(hex).filter(|color| match kind {
            Solid => color[3] == 255,
            Any => true,
        });
        let Some([r, g, b, a]) = color else {
            return Err((ThemeProblem::BadColor, Some((*name).to_owned())));
        };
        let alpha = if a == 255 {
            String::new()
        } else {
            format!("{a:02x}")
        };
        colors.insert(*name, format!("#{r:02x}{g:02x}{b:02x}{alpha}"));
    }
    let base = match file.base {
        FileBase::Dark => ThemeBase::Dark,
        FileBase::Light => ThemeBase::Light,
    };
    if let Some(name) = unreadable(base, &colors) {
        return Err((ThemeProblem::LowContrast, Some(name.to_owned())));
    }
    Ok(Theme {
        id: file.id,
        name: text(&file.name, "name")?,
        author: text(&file.author, "author")?,
        version: version(&file.version)?,
        base,
        colors,
    })
}

/// Lower case letters, digits and single hyphens inside. Nothing that could name another folder.
pub(crate) fn is_id(id: &str) -> bool {
    (1..=MAX_ID).contains(&id.len())
        && id.split('-').all(|part| {
            !part.is_empty() && part.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9'))
        })
}

/// Control characters, invisible ones and the ones that turn the direction of the text around them.
fn is_unprintable(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{ad}'
                | '\u{61c}'
                | '\u{180e}'
                | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{2069}'
                | '\u{feff}'
        )
}

/// Text from outside, cut to a length that fits a line of Settings.
pub(crate) fn shown(value: &str) -> String {
    value
        .chars()
        .filter(|c| !is_unprintable(*c))
        .take(MAX_ID)
        .collect()
}

fn text(value: &str, field: &str) -> Result<String, Refusal> {
    let value = value.trim();
    if value.is_empty() || value.chars().count() > MAX_TEXT || value.chars().any(is_unprintable) {
        return Err((ThemeProblem::BadText, Some(field.to_owned())));
    }
    Ok(value.to_owned())
}

fn version(value: &str) -> Result<String, Refusal> {
    let plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'+' | b'-');
    if !(1..=MAX_VERSION).contains(&value.len()) || !value.bytes().all(plain) {
        return Err((ThemeProblem::BadText, Some("version".to_owned())));
    }
    Ok(value.to_owned())
}

fn variable(name: &str) -> Option<&'static Variable> {
    VARIABLES.iter().find(|variable| variable.0 == name)
}

/// `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa`.
fn hex(value: &str) -> Option<[u8; 4]> {
    let digits = value.strip_prefix('#')?;
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let wide = match digits.len() {
        3 | 4 => digits.chars().flat_map(|c| [c, c]).collect(),
        6 | 8 => digits.to_owned(),
        _ => return None,
    };
    let mut color = [255; 4];
    for (at, part) in color.iter_mut().enumerate().take(wide.len() / 2) {
        *part = u8::from_str_radix(&wide[at * 2..at * 2 + 2], 16).ok()?;
    }
    Some(color)
}

/// A built-in value from [`VARIABLES`]: hex, `rgba(...)` or `transparent`. Alpha runs from 0 to 1.
fn built_in(value: &str) -> Option<[f64; 4]> {
    if value == "transparent" {
        return Some([0.0; 4]);
    }
    if let Some([r, g, b, a]) = hex(value) {
        return Some([
            f64::from(r),
            f64::from(g),
            f64::from(b),
            f64::from(a) / 255.0,
        ]);
    }
    let inside = value.strip_prefix("rgba(")?.strip_suffix(')')?;
    let mut parts = inside.split(',').map(str::parse::<f64>);
    let mut color = [0.0; 4];
    for part in &mut color {
        *part = parts.next()?.ok()?;
    }
    Some(color)
}

/// What the page shows for a variable: the theme's color, or the base's own. A base value that names another variable
/// follows that one, as in the stylesheet.
fn color(name: &str, base: ThemeBase, colors: &Colors) -> Option<[f64; 4]> {
    if let Some(own) = colors.get(name) {
        return built_in(own);
    }
    let Variable(_, _, dark, light) = variable(name)?;
    let value = match base {
        ThemeBase::Dark => dark,
        ThemeBase::Light => light.as_ref().unwrap_or(dark),
    };
    match value.strip_prefix("var(").and_then(|v| v.strip_suffix(')')) {
        Some(other) => color(other, base, colors),
        None => built_in(value),
    }
}

fn over(top: [f64; 4], under: [f64; 4]) -> [f64; 4] {
    let mix = |at: usize| top[at] * top[3] + under[at] * (1.0 - top[3]);
    [mix(0), mix(1), mix(2), 1.0]
}

/// One sRGB channel, 0 to 255, as linear light from 0 to 1.
fn linear(value: f64) -> f64 {
    let value = value / 255.0;
    if value <= 0.040_45 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

fn luminance(color: [f64; 4]) -> f64 {
    0.2126 * linear(color[0]) + 0.7152 * linear(color[1]) + 0.0722 * linear(color[2])
}

/// The WCAG contrast ratio of two opaque colors, from 1 to 21.
fn contrast(a: [f64; 4], b: [f64; 4]) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// How different two opaque colors look: the distance between them in OKLab, 0 to about 1.
fn distance(a: [f64; 4], b: [f64; 4]) -> f64 {
    let oklab = |color: [f64; 4]| {
        let [r, g, b] = [linear(color[0]), linear(color[1]), linear(color[2])];
        let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
        let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
        let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
        [
            0.210_454_255_3 * l + 0.793_617_785 * m - 0.004_072_046_8 * s,
            1.977_998_495_1 * l - 2.428_592_205 * m + 0.450_593_709_9 * s,
            0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766 * s,
        ]
    };
    let (a, b) = (oklab(a), oklab(b));
    (0..3).map(|at| (a[at] - b[at]).powi(2)).sum::<f64>().sqrt()
}

/// The first color variable that would make text, the keyboard outline or a switch too hard to see somewhere.
fn unreadable(base: ThemeBase, colors: &Colors) -> Option<&'static str> {
    // A name without a color is a mistake in the lists here. Refusing is the safe answer, and a test covers every name.
    let too_low = |text: &str, under: Option<[f64; 4]>, least: f64| match (
        color(text, base, colors),
        under,
    ) {
        (Some(text), Some(under)) => contrast(text, under) < least,
        _ => true,
    };
    if too_low(
        "--on-accent",
        color("--accent", base, colors),
        TEXT_CONTRAST,
    ) {
        return Some("--on-accent");
    }
    for surface in SURFACES {
        let surface = color(surface, base, colors);
        for (text, least) in TEXTS {
            if too_low(text, surface, *least) {
                return Some(text);
            }
        }
        for layer in LAYERS {
            let under = color(layer, base, colors)
                .zip(surface)
                .map(|(layer, surface)| over(layer, surface));
            if too_low("--text", under, TEXT_CONTRAST) {
                return Some(layer);
            }
        }
    }
    // The keyboard outline, the switches and the focused menu item, each as it is seen on what is under it.
    let seen = |name: &str, under: Option<[f64; 4]>| {
        color(name, base, colors)
            .zip(under)
            .map(|(top, under)| over(top, under))
    };
    let faint = |name: &str, under: Option<[f64; 4]>, least: f64| {
        seen(name, under)
            .zip(under)
            .is_none_or(|(top, under)| contrast(top, under) < least)
    };
    for surface in SURFACES {
        let surface = color(surface, base, colors);
        if faint("--ring", surface, OUTLINE_CONTRAST) {
            return Some("--ring");
        }
        let accent = seen("--accent", surface);
        if accent
            .zip(surface)
            .is_none_or(|(accent, surface)| distance(accent, surface) < ACCENT_DISTANCE)
        {
            return Some("--accent");
        }
        if faint("--knob-on", accent, OUTLINE_CONTRAST) {
            return Some("--knob-on");
        }
        if faint("--knob-off", seen("--track-off", surface), KNOB_CONTRAST) {
            return Some("--knob-off");
        }
        if faint("--hover2", surface, HOVER_CONTRAST) {
            return Some("--hover2");
        }
    }
    None
}

/// The colors the gallery draws a theme's small picture with: what the page would show, built-in values included.
pub(crate) fn preview(theme: &Theme) -> Option<GalleryPreview> {
    let part = |name: &str| {
        let [r, g, b, _] = color(name, theme.base, &theme.colors)?;
        Some(format!("#{:02x}{:02x}{:02x}", r as u8, g as u8, b as u8))
    };
    Some(GalleryPreview {
        bg: part("--bg")?,
        side: part("--side-bg")?,
        bar: part("--bar-bg")?,
        card: part("--s4")?,
        text: part("--text")?,
        text2: part("--text2")?,
        accent: part("--accent")?,
    })
}

/// The themes found at this start, as the page's module `js/installedThemes.js`. The copy in the repository is the empty
/// one for the browser preview.
#[derive(Clone, Debug)]
pub struct InstalledThemes(Arc<str>);

impl InstalledThemes {
    /// `gallery` says whether this run offers the theme gallery.
    pub fn new(list: &ThemeList, gallery: bool) -> Self {
        // One string literal for `JSON.parse`, so nothing in it can run as code.
        let text = serde_json::to_string(list).unwrap_or_else(|_| "null".to_owned());
        Self(
            format!(
                "export const THEMES = JSON.parse({});\nexport const GALLERY = {gallery};\n",
                Value::from(text)
            )
            .into(),
        )
    }

    /// The answer for `GET` on the module's address; `None` for every other request.
    pub fn serve(&self, method: &str, uri: &str) -> Option<(u16, UiHeaders, Cow<'static, [u8]>)> {
        (method == "GET" && uri == INSTALLED_URL).then(|| {
            (
                200,
                config::JS_HEADERS,
                Cow::Owned(self.0.as_bytes().to_vec()),
            )
        })
    }
}

#[cfg(test)]
#[path = "themes_tests.rs"]
mod tests;
