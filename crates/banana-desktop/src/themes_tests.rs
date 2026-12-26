use super::*;
use banana_os::Frame;
use serde_json::json;
use std::path::PathBuf;

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("banana-themes-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join(THEMES_DIR)).unwrap();
        Self(dir)
    }

    fn put(&self, folder: &str, bytes: impl AsRef<[u8]>) {
        let dir = self.0.join(THEMES_DIR).join(folder);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(THEME_FILE), bytes).unwrap();
    }

    fn put_theme(&self, id: &str) {
        self.put(id, theme(id, json!({})).to_string());
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn theme(id: &str, colors: Value) -> Value {
    json!({"id": id, "name": "Sea", "author": "Someone", "version": "1.0.0", "base": "dark", "colors": colors})
}

fn parsed(value: &Value) -> Result<Theme, Refusal> {
    parse(value.to_string().as_bytes(), "sea")
}

/// The problem and detail of a dark theme with these colors.
fn refused(colors: Value) -> (ThemeProblem, String) {
    let (problem, detail) = parsed(&theme("sea", colors)).unwrap_err();
    (problem, detail.unwrap_or_default())
}

fn repo(path: &str) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    fs::read_to_string(root.join(path)).unwrap()
}

/// The declarations of the first rule for `selector` in tokens.css.
fn tokens(selector: &str) -> BTreeMap<String, String> {
    let css = repo("ui/styles/tokens.css");
    let body = css.split_once(&format!("{selector}{{")).unwrap().1;
    let mut body = body.split_once('}').unwrap().0.to_owned();
    while let Some((before, rest)) = body.split_once("/*") {
        body = format!("{before}{}", rest.split_once("*/").unwrap().1);
    }
    body.split(';')
        .filter_map(|line| line.trim().split_once(':'))
        .filter(|(name, _)| name.starts_with("--"))
        .map(|(name, value)| (name.to_owned(), value.trim().to_owned()))
        .collect()
}

#[test]
fn the_list_holds_the_page_s_own_colors() {
    let (dark, light) = (tokens(":root"), tokens(":root.light"));
    for Variable(name, _, on_dark, on_light) in VARIABLES {
        assert_eq!(
            dark.get(*name).map(String::as_str),
            Some(*on_dark),
            "{name}"
        );
        assert_eq!(light.get(*name).map(String::as_str), *on_light, "{name}");
    }
    // Every other variable is left out for a reason. A new color in tokens.css has to be decided on here.
    let others: Vec<_> = dark
        .keys()
        .filter(|name| variable(name).is_none() && !name.starts_with("--dc-"))
        .map(String::as_str)
        .collect();
    assert_eq!(
        others,
        [
            "--apple-ink",
            "--applemusic",
            "--bar",
            "--circle-off-o",
            "--display",
            "--ease",
            "--lastfm",
            "--np",
            "--pad",
            "--set-btn",
            "--set-btn-line",
            "--set-hover",
            "--set-sel",
            "--set-tip",
            "--set-tip-line",
            "--set-warn",
            "--shadow",
            "--sidebar",
            "--t",
            "--t-fast",
            "--t-throw",
            "--t-trail",
            "--ui"
        ]
    );
}

#[test]
fn the_built_in_colors_pass_their_own_rules() {
    for base in [ThemeBase::Dark, ThemeBase::Light] {
        for Variable(name, ..) in VARIABLES {
            assert!(color(name, base, &Colors::new()).is_some(), "{name}");
        }
        for name in SURFACES.iter().chain(LAYERS) {
            assert!(variable(name).is_some(), "{name}");
        }
        assert_eq!(unreadable(base, &Colors::new()), None, "{base:?}");
    }
}

#[test]
fn the_sample_theme_is_accepted() {
    let theme = parse(repo("docs/themes/harbor/theme.json").as_bytes(), "harbor").unwrap();
    assert_eq!(
        (theme.name.as_str(), theme.base),
        ("Harbor", ThemeBase::Dark)
    );
    assert!(theme.colors.len() > 30);
}

/// Blackout is part of the page, so nothing checks it when Banana runs. It has to pass the rules for everybody's themes here.
#[test]
fn blackout_passes_the_rules_for_every_theme() {
    let file = repo("ui/js/logic/blackout.js");
    let body = file.split_once("BLACKOUT_FILE = ").unwrap().1;
    let body = body.split_once("\n};").unwrap().0.to_owned() + "}";
    let theme = parse(body.as_bytes(), "blackout").unwrap();
    assert_eq!(
        (theme.name.as_str(), theme.base),
        ("Blackout", ThemeBase::Dark)
    );
    // The page uses the values as they stand there, in the one form the host sends.
    let own: ThemeFile = serde_json::from_str(&body).unwrap();
    for (name, value) in &own.colors {
        assert_eq!(value.as_str(), Some(theme.colors[name.as_str()].as_str()));
    }
    for name in ["--bg", "--side-bg", "--np-bg", "--bar-bg", "--s1"] {
        assert_eq!(theme.colors[name], "#000000", "{name}");
    }
    // A folder can't take the id the page gives it.
    assert!(!is_id("banana:blackout"));
}

/// Christmas is part of the page too, and passes the same rules.
#[test]
fn christmas_passes_the_rules_for_every_theme() {
    let file = repo("ui/js/logic/christmas.js");
    let body = file.split_once("CHRISTMAS_FILE = ").unwrap().1;
    let body = body.split_once("\n};").unwrap().0.to_owned() + "}";
    let theme = parse(body.as_bytes(), "christmas").unwrap();
    assert_eq!(
        (theme.name.as_str(), theme.base),
        ("Christmas", ThemeBase::Dark)
    );
    let own: ThemeFile = serde_json::from_str(&body).unwrap();
    for (name, value) in &own.colors {
        assert_eq!(value.as_str(), Some(theme.colors[name.as_str()].as_str()));
    }
    // The window frame is painted with the page's background before the page loads.
    assert_eq!(theme.colors["--bg"], "#0b1524");
    assert!(!is_id("banana:christmas"));
}

/// The window shows its own background until the page draws, so each has to be the color the page gives `--bg`.
#[test]
fn the_window_backgrounds_are_the_page_s_own() {
    let built_in = |path: &str| {
        let file = repo(path);
        let value = file.split_once("\"--bg\": \"").unwrap().1;
        value.split_once('"').unwrap().0.to_owned()
    };
    for (frame, background, page) in [
        (
            Frame::Dark,
            banana_os::DARK_BACKGROUND,
            tokens(":root")["--bg"].clone(),
        ),
        (
            Frame::Light,
            banana_os::LIGHT_BACKGROUND,
            tokens(":root.light")["--bg"].clone(),
        ),
        (
            Frame::Black,
            banana_os::BLACK_BACKGROUND,
            built_in("ui/js/logic/blackout.js"),
        ),
        (
            Frame::Christmas,
            banana_os::CHRISTMAS_BACKGROUND,
            built_in("ui/js/logic/christmas.js"),
        ),
    ] {
        assert_eq!(frame.background(), background, "{frame:?}");
        let (red, green, blue, alpha) = background;
        assert_eq!(
            format!("#{red:02x}{green:02x}{blue:02x}"),
            page.to_lowercase()
        );
        assert_eq!(alpha, 255, "{page}");
    }
}

#[test]
fn colors_are_plain_hex_and_come_out_in_one_form() {
    let colors =
        json!({"--hover": "#FFF1", "--accent": "#5fD3c4", "--b1": "#123", "--b3": "#12345678"});
    let theme = parsed(&theme("sea", colors)).unwrap();
    let got: Vec<_> = theme.colors.iter().map(|(k, v)| (*k, v.as_str())).collect();
    assert_eq!(
        got,
        [
            ("--accent", "#5fd3c4"),
            ("--b1", "#112233"),
            ("--b3", "#12345678"),
            ("--hover", "#ffffff11"),
        ]
    );
    for bad in [
        json!("red"),
        json!("url(https://example.test/x.png)"),
        json!("var(--bg)"),
        json!("rgb(1,2,3)"),
        json!("#12"),
        json!("#12345"),
        json!("#1234567"),
        json!("#+12345"),
        json!("#12345g"),
        json!("#\u{e9}\u{e9}\u{e9}"),
        json!("#123456;}body{display:none"),
        json!(" #123456"),
        json!(""),
        json!(7),
        json!(null),
        json!(["#123456"]),
    ] {
        assert_eq!(
            refused(json!({"--b1": bad})),
            (ThemeProblem::BadColor, "--b1".into()),
            "{bad}"
        );
    }
    // Text and surfaces are opaque: a see-through one has no contrast to check.
    for name in ["--bg", "--text", "--accent"] {
        assert_eq!(
            refused(json!({name: "#11111180"})),
            (ThemeProblem::BadColor, name.into())
        );
    }
}

#[test]
fn only_listed_variables_are_taken() {
    for name in [
        "--dc-blurple",
        "--lastfm",
        "--apple-ink",
        "--shadow",
        "--display",
        "--sidebar",
        "--ui-zoom",
        "color",
        "bg",
        "--BG",
        "--bg ",
        "__proto__",
        "",
    ] {
        assert_eq!(
            refused(json!({name: "#123456"})),
            (ThemeProblem::UnknownVariable, name.into())
        );
    }
    let long = "--x\u{202e}\n".repeat(400);
    assert_eq!(refused(json!({long: "#123456"})).1.chars().count(), MAX_ID);
}

#[test]
fn a_theme_nobody_could_read_is_refused() {
    let low = |colors| {
        let (problem, detail) = refused(colors);
        assert_eq!(problem, ThemeProblem::LowContrast);
        detail
    };
    assert_eq!(low(json!({"--text": "#0E0D0B"})), "--text");
    // Settings has its own surfaces, not only the page's background.
    assert_eq!(low(json!({"--s2": "#F5F1E6"})), "--text");
    assert_eq!(low(json!({"--text2": "#4A4640"})), "--text2");
    assert_eq!(low(json!({"--faint": "#38342B"})), "--faint");
    assert_eq!(low(json!({"--on-accent": "#FFD23F"})), "--on-accent");
    // A layer that hides what is under it counts as well.
    assert_eq!(low(json!({"--hover": "#F5F1E6"})), "--hover");
    // One color can break others that follow it.
    let mut light = theme("sea", json!({"--b3": "#000000", "--text2": "#E0D8C8"}));
    light["base"] = json!("light");
    assert_eq!(parsed(&light).unwrap_err().0, ThemeProblem::LowContrast);
}

#[test]
fn a_theme_that_hides_the_outline_a_switch_or_the_focused_item_is_refused() {
    let low = |colors| {
        let (problem, detail) = refused(colors);
        assert_eq!(problem, ThemeProblem::LowContrast);
        detail
    };
    assert_eq!(low(json!({"--ring": "#24211A"})), "--ring");
    // The player bar is a background too.
    assert_eq!(
        low(json!({"--bar-bg": "#000000", "--ring": "#4A4640"})),
        "--ring"
    );
    assert_eq!(low(json!({"--knob-on": "#FFD23F"})), "--knob-on");
    assert_eq!(low(json!({"--knob-on": "#1A181300"})), "--knob-on");
    assert_eq!(low(json!({"--knob-off": "#2C2820"})), "--knob-off");
    assert_eq!(low(json!({"--knob-off": "#D8D2C400"})), "--knob-off");
    assert_eq!(low(json!({"--hover2": "#F5F1E600"})), "--hover2");
    // Its own outline and knob color keep the other rules quiet, so the accent is the one that fails.
    let gone = json!({"--accent": "#24211A", "--on-accent": "#F5F1E6", "--ring": "#FFD23F", "--knob-on": "#F5F1E6"});
    assert_eq!(low(gone), "--accent");
    // A see-through color counts as what is seen: a thick enough white still shows.
    assert!(parsed(&theme("sea", json!({"--knob-off": "#FFFFFF80"}))).is_ok());
}

#[test]
fn colors_that_differ_in_hue_are_far_apart_in_oklab() {
    let of = |a, b| distance(built_in(a).unwrap(), built_in(b).unwrap());
    assert!((of("#000", "#fff") - 1.0).abs() < 1e-3);
    assert!(of("#E3DBCB", "#E3DBCB") < 1e-9);
    assert!(of("#E3DBCB", "#E8E0CF") < 0.02);
    // Banana's yellow on its darkest beige: hardly any contrast, and still easy to tell apart.
    assert!(contrast(built_in("#FFD23F").unwrap(), built_in("#E3DBCB").unwrap()) < 1.1);
    assert!((of("#FFD23F", "#D9D0BE") - 0.137).abs() < 0.001);
}

#[test]
fn the_contrast_formula_is_the_usual_one() {
    let of = |a, b| contrast(built_in(a).unwrap(), built_in(b).unwrap());
    assert!((of("#000", "#fff") - 21.0).abs() < 1e-9);
    assert!((of("#777777", "#ffffff") - 4.478).abs() < 0.001);
    assert!((of("#fff", "#fff") - 1.0).abs() < 1e-9);
}

#[test]
fn the_other_fields_are_checked() {
    let with = |key: &str, value: Value| {
        let mut theme = theme("sea", json!({}));
        theme[key] = value;
        parsed(&theme)
    };
    let problem = |key, value| with(key, value).unwrap_err();
    assert_eq!(problem("id", json!("lake")).0, ThemeProblem::WrongId);
    for (key, value) in [
        ("name", json!("  ")),
        ("name", json!("x".repeat(61))),
        ("name", json!("Sea\u{202e}gnp")),
        ("name", json!("Sea\u{61c}gnp")),
        ("name", json!("Sea\u{ad}gnp")),
        ("name", json!("Sea\u{180e}gnp")),
        ("author", json!("a\nb")),
        ("version", json!("")),
        ("version", json!("1 0")),
        ("version", json!("1".repeat(21))),
    ] {
        assert_eq!(
            problem(key, value),
            (ThemeProblem::BadText, Some(key.to_owned()))
        );
    }
    for (key, value) in [
        ("base", json!("blue")),
        ("name", json!(3)),
        ("colors", json!([])),
        ("css", json!("body{display:none}")),
        ("font", json!("https://example.test/a.woff2")),
    ] {
        assert_eq!(problem(key, value), (ThemeProblem::BadFile, None), "{key}");
    }
    assert_eq!(with("name", json!(" \u{6d77} ")).unwrap().name, "\u{6d77}");
    for bytes in [&b"{"[..], b"", b"\xff\xfe", b"[]"] {
        assert_eq!(parse(bytes, "sea").unwrap_err().0, ThemeProblem::BadFile);
    }
    let mut marked = b"\xEF\xBB\xBF".to_vec();
    marked.extend(theme("sea", json!({})).to_string().bytes());
    assert!(parse(&marked, "sea").is_ok());
    assert!(parse("[".repeat(MAX_THEME_BYTES).as_bytes(), "sea").is_err());
}

#[test]
fn an_id_cannot_name_another_folder() {
    for good in ["sea", "a", "deep-sea-2"] {
        assert!(is_id(good), "{good}");
    }
    let long = "a".repeat(MAX_ID + 1);
    for bad in [
        "", ".", "..", "../x", "..\\x", "a/b", "a\\b", "C:", "c:x", "a.b", "A", "a b", "-a", "a-",
        "a--b", "a\0", "\u{e4}", &long,
    ] {
        assert!(!is_id(bad), "{bad:?}");
    }
}

#[test]
fn the_folder_is_read_within_its_limits() {
    let dir = Scratch::new("read");
    dir.put_theme("sea");
    dir.put("Bad Name", "{}");
    dir.put("other", theme("sea", json!({})).to_string());
    dir.put("huge", " ".repeat(MAX_THEME_BYTES + 1));
    fs::create_dir_all(dir.0.join(THEMES_DIR).join("empty")).unwrap();
    // A folder where the file goes, and a loose file where a folder goes.
    fs::create_dir_all(dir.0.join(THEMES_DIR).join("odd").join(THEME_FILE)).unwrap();
    fs::write(dir.0.join(THEMES_DIR).join("notes.txt"), "x").unwrap();
    let list = read(&dir.0);
    let ids: Vec<_> = list.themes.iter().map(|theme| theme.id.as_str()).collect();
    assert_eq!(ids, ["sea"]);
    let problems: Vec<_> = list
        .refused
        .iter()
        .map(|one| (one.folder.as_str(), one.problem))
        .collect();
    assert_eq!(
        problems,
        [
            ("Bad Name", ThemeProblem::BadId),
            ("empty", ThemeProblem::NoFile),
            ("huge", ThemeProblem::TooLarge),
            ("odd", ThemeProblem::NoFile),
            ("other", ThemeProblem::WrongId),
        ]
    );
    assert!(!list.more);
    for n in 0..MAX_THEMES {
        dir.put_theme(&format!("a{n:02}"));
    }
    let list = read(&dir.0);
    assert_eq!(list.themes.len() + list.refused.len(), MAX_THEMES);
    assert!(list.more);
}

#[test]
fn no_themes_folder_is_an_empty_list() {
    let dir = Scratch::new("none");
    fs::remove_dir_all(dir.0.join(THEMES_DIR)).unwrap();
    assert_eq!(read(&dir.0), ThemeList::default());
}

/// Every theme at its longest still fits one message to the page.
#[test]
fn a_full_list_fits_one_message() {
    let colors: Colors = VARIABLES
        .iter()
        .map(|variable| (variable.0, "#rrggbbaa".to_owned()))
        .collect();
    let list = ThemeList {
        themes: (0..MAX_THEMES)
            .map(|_| Theme {
                id: "a".repeat(MAX_ID),
                name: "\u{1f34c}".repeat(MAX_TEXT),
                author: "\u{1f34c}".repeat(MAX_TEXT),
                version: "1".repeat(MAX_VERSION),
                base: ThemeBase::Light,
                colors: colors.clone(),
            })
            .collect(),
        refused: Vec::new(),
        more: true,
    };
    assert!(banana_ipc::encode(&banana_ipc::Outbound::Themes(list)).is_ok());
}

#[test]
fn the_module_is_one_string_and_only_for_its_address() {
    let list = ThemeList {
        refused: vec![RefusedTheme {
            folder: "a\"b".into(),
            problem: ThemeProblem::BadId,
            detail: None,
        }],
        ..ThemeList::default()
    };
    let page = InstalledThemes::new(&list, false);
    let (status, _, body) = page.serve("GET", INSTALLED_URL).unwrap();
    assert_eq!(status, 200);
    assert_eq!(
        std::str::from_utf8(&body).unwrap(),
        r#"export const THEMES = JSON.parse("{\"themes\":[],\"refused\":[{\"folder\":\"a\\\"b\",\"problem\":\"badId\"}],\"more\":false}");
export const GALLERY = false;
"#
    );
    assert!(page.serve("POST", INSTALLED_URL).is_none());
    assert!(
        page.serve("GET", "banana://localhost/js/saved.js")
            .is_none()
    );
}
