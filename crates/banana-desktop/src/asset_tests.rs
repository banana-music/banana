//! The UI asset table: what the window serves, how it answers, and that the
//! table tracks the `ui/` folder exactly. The expected values below are written
//! out again here on purpose, so a change to a policy, a type or a header has to
//! change this file too.

use crate::config::*;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

const ORIGIN: &str = "banana://localhost";

/// The policy from the Wave 6 contract, section 4.
const CONTRACT_CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; \
img-src 'self'; font-src 'self'; connect-src 'none'; media-src 'self'; object-src 'none'; \
frame-src 'none'; worker-src 'none'; base-uri 'none'; form-action 'none'; \
frame-ancestors 'none'";

/// Files in `ui/` that are shipped beside the fonts but never served.
const NOT_SERVED: &[&str] = &["fonts/OFL-Inter.txt", "fonts/OFL-SpaceGrotesk.txt"];

/// The only file types the window serves, and their exact `Content-Type`.
const EXT_MIME: &[(&str, &str)] = &[
    ("html", "text/html; charset=utf-8"),
    ("js", "text/javascript; charset=utf-8"),
    ("css", "text/css; charset=utf-8"),
    ("woff2", "font/woff2"),
    ("svg", "image/svg+xml"),
    ("png", "image/png"),
];

fn ui_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui")
}

fn ext_of(rel: &str) -> &str {
    rel.rsplit_once('.').map_or("", |(_, ext)| ext)
}

fn mime_of_ext(ext: &str) -> Option<&'static str> {
    EXT_MIME
        .iter()
        .find(|(known, _)| *known == ext)
        .map(|(_, mime)| *mime)
}

/// Every header every UI response must carry, with the policy spelled out here.
fn expected_headers(mime: Option<&'static str>) -> Vec<(&'static str, &'static str)> {
    let mut headers = Vec::new();
    if let Some(mime) = mime {
        headers.push(("Content-Type", mime));
    }
    headers.push(("Content-Security-Policy", CONTRACT_CSP));
    headers.push(("X-Content-Type-Options", "nosniff"));
    headers.push(("Cache-Control", "no-store"));
    headers.push(("Referrer-Policy", "no-referrer"));
    headers
}

/// The relative path under `ui/` that a table URL comes from.
fn file_of(url: &str) -> String {
    let path = url
        .strip_prefix(ORIGIN)
        .and_then(|p| p.strip_prefix('/'))
        .unwrap_or_else(|| panic!("{url} is not under {ORIGIN}/"));
    if path.is_empty() { "index.html" } else { path }.to_owned()
}

/// Every file under `ui/` as a `/`-separated relative path. Fails on anything
/// `include_bytes!` could follow out of the folder or that a URL cannot name.
fn walk_ui() -> Vec<String> {
    fn walk(dir: &Path, prefix: &str, out: &mut Vec<String>) {
        for entry in fs::read_dir(dir).expect("ui/ is readable") {
            let entry = entry.expect("ui/ entry");
            let name = entry
                .file_name()
                .into_string()
                .expect("ui/ names are UTF-8");
            let rel = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            };
            assert!(!name.starts_with('.'), "ui/{rel}: dotfiles are not allowed");
            assert!(!name.contains('\\'), "ui/{rel}: backslash in a name");
            assert!(!name.contains(".."), "ui/{rel}: '..' in a name");
            assert!(
                name.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')),
                "ui/{rel}: only ASCII letters, digits, '.', '_' and '-' are allowed",
            );
            let meta = fs::symlink_metadata(entry.path()).expect("ui/ entry metadata");
            assert!(
                !meta.file_type().is_symlink(),
                "ui/{rel} is a symlink or junction; include_bytes! would follow it out of ui/",
            );
            if meta.is_dir() {
                walk(&entry.path(), &rel, out);
            } else {
                assert!(meta.is_file(), "ui/{rel} is not a regular file");
                out.push(rel);
            }
        }
    }
    let mut files = Vec::new();
    walk(&ui_dir(), "", &mut files);
    files.sort();
    files
}

fn assert_404(method: &str, uri: &str) {
    let (status, headers, body) = serve_ui_asset(method, uri);
    assert_eq!(status, 404, "{method} {uri}");
    assert_eq!(headers, expected_headers(None), "{method} {uri}");
    assert!(body.is_empty(), "{method} {uri}");
}

// ---- policy ------------------------------------------------------------------------------------------

#[test]
fn the_csp_is_the_contract_policy_exactly() {
    assert_eq!(CSP_HEADER, CONTRACT_CSP);
    let directives: Vec<&str> = CSP_HEADER.split("; ").collect();
    let names: Vec<&str> = directives
        .iter()
        .map(|d| d.split(' ').next().expect("directive name"))
        .collect();
    assert_eq!(
        names,
        [
            "default-src",
            "script-src",
            "style-src",
            "img-src",
            "font-src",
            "connect-src",
            "media-src",
            "object-src",
            "frame-src",
            "worker-src",
            "base-uri",
            "form-action",
            "frame-ancestors"
        ]
    );
    for directive in &directives {
        for loose in [
            "unsafe-inline",
            "unsafe-eval",
            "unsafe-hashes",
            "strict-dynamic",
            "data:",
            "blob:",
            "filesystem:",
            "http:",
            "https:",
            "wss:",
            "*",
            "nonce-",
            "sha256-",
        ] {
            assert!(!directive.contains(loose), "{directive} allows {loose}");
        }
    }
    // `media-src` is the artist page's motion header, served from memory on the app's own origin.
    for open in [
        "script-src",
        "style-src",
        "img-src",
        "font-src",
        "media-src",
    ] {
        assert!(
            directives.contains(&format!("{open} 'self'").as_str()),
            "{open} is exactly 'self'"
        );
    }
    for closed in [
        "default-src",
        "connect-src",
        "object-src",
        "frame-src",
        "worker-src",
        "base-uri",
        "form-action",
        "frame-ancestors",
    ] {
        assert!(
            directives.contains(&format!("{closed} 'none'").as_str()),
            "{closed} is exactly 'none'"
        );
    }
}

/// The art route is the one documented exception to the full header set: its images carry no
/// CSP or Referrer-Policy and cache for a year (`art_tests.rs` pins those headers exactly,
/// `nosniff` included, which `script-src 'self'` makes load-bearing). A miss is not an image:
/// it falls through to the ordinary UI 404 and gets every header.
#[test]
fn an_art_miss_is_the_ui_404_with_the_full_header_set() {
    use crate::art::{ArtMap, response_parts, serve_art};
    let uri = "banana://localhost/art/0123456789abcdef0123456789abcdef.jpg";
    assert!(serve_art(&ArtMap::default(), "GET", uri).is_none());
    let (status, headers, body) = response_parts("GET", uri, None);
    assert_eq!(status, 404);
    assert_eq!(headers, expected_headers(None));
    assert!(body.is_empty());
}

// ---- the table ---------------------------------------------------------------------------------------

#[test]
fn the_table_is_well_formed() {
    assert!(!UI_ASSETS.is_empty());
    let urls: Vec<&str> = UI_ASSETS.iter().map(|(url, _, _)| *url).collect();
    let mut sorted = urls.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(urls, sorted, "sorted by URL, no duplicates");
    for (url, mime, body) in UI_ASSETS {
        let path = url
            .strip_prefix(ORIGIN)
            .unwrap_or_else(|| panic!("{url} is not under {ORIGIN}"));
        assert!(path.starts_with('/'), "{url}");
        assert!(url.is_ascii(), "{url}");
        for bad in ["?", "#", "%", "\\", "..", "//", "/./"] {
            assert!(!path.contains(bad), "{url} contains {bad:?}");
        }
        if path != "/" {
            assert!(!path.ends_with('/'), "{url}: no directory URLs");
            assert!(!path.ends_with("/index.html"), "{url}: no index files");
        }
        assert_ne!(
            *url,
            format!("{ORIGIN}/index.html"),
            "/index.html is not served"
        );
        assert_eq!(
            Some(*mime),
            mime_of_ext(ext_of(path)).or((path == "/").then_some("text/html; charset=utf-8")),
            "{url}"
        );
        assert!(!body.is_empty(), "{url} is empty");
    }
    assert!(urls.contains(&INITIAL_URL), "the root is served");
}

/// R1: the table plus the two license texts is the `ui/` folder, no more and no less.
#[test]
fn the_table_equals_the_ui_folder_exactly() {
    let files = walk_ui();
    for skipped in NOT_SERVED {
        assert!(
            files.iter().any(|f| f == skipped),
            "NOT_SERVED lists ui/{skipped}, which is not there"
        );
    }
    for file in &files {
        let ext = ext_of(file);
        assert!(
            mime_of_ext(ext).is_some() || NOT_SERVED.contains(&file.as_str()),
            "ui/{file} has no allowed type ({ext:?}) and is not in NOT_SERVED"
        );
    }
    let served: BTreeSet<String> = files
        .iter()
        .filter(|f| !NOT_SERVED.contains(&f.as_str()))
        .cloned()
        .collect();
    let table: BTreeSet<String> = UI_ASSETS.iter().map(|(url, _, _)| file_of(url)).collect();
    assert_eq!(
        table.len(),
        UI_ASSETS.len(),
        "two table URLs map to one file"
    );
    let extra: Vec<_> = table.difference(&served).collect();
    let missing: Vec<_> = served.difference(&table).collect();
    assert!(extra.is_empty(), "in the table, not in ui/: {extra:?}");
    assert!(missing.is_empty(), "in ui/, not in the table: {missing:?}");
    for skipped in NOT_SERVED {
        assert!(!table.contains(*skipped), "{skipped} must not be served");
    }
    assert!(table.contains("index.html"), "ui/index.html is the page");
    // The embedded bytes are the files on disk now (a stale build would differ).
    for (url, _, body) in UI_ASSETS {
        let on_disk = if *url == INITIAL_URL {
            stamped_index()
        } else {
            fs::read(ui_dir().join(file_of(url))).expect("read the ui file")
        };
        assert!(
            on_disk == *body,
            "{url}: the embedded bytes differ from ui/"
        );
    }
}

// ---- answers -----------------------------------------------------------------------------------------

#[test]
fn every_asset_answers_get_with_its_type_and_the_full_header_set() {
    for (url, mime, body) in UI_ASSETS {
        let (status, headers, served) = serve_ui_asset("GET", url);
        assert_eq!(status, 200, "GET {url}");
        assert_eq!(headers, expected_headers(Some(mime)), "GET {url}");
        assert!(served == *body, "GET {url}");
        for method in ["HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS", "get"] {
            assert_404(method, url);
        }
    }
}

#[test]
fn each_extension_has_its_exact_type() {
    let mut seen = BTreeSet::new();
    for (url, mime, _) in UI_ASSETS {
        let file = file_of(url);
        let ext = ext_of(&file);
        assert_eq!(Some(*mime), mime_of_ext(ext), "{url}");
        let (_, headers, _) = serve_ui_asset("GET", url);
        assert_eq!(
            headers[0],
            ("Content-Type", mime_of_ext(ext).expect("known"))
        );
        seen.insert(ext.to_owned());
    }
    // The one hard requirement: scripts are exactly this, so module loading works under nosniff.
    assert_eq!(MIME_JS, "text/javascript; charset=utf-8");
    assert_eq!(MIME_CSS, "text/css; charset=utf-8");
    assert_eq!(MIME_HTML, "text/html; charset=utf-8");
    assert_eq!(MIME_WOFF2, "font/woff2");
    assert_eq!(MIME_SVG, "image/svg+xml");
    assert_eq!(MIME_PNG, "image/png");
    for ext in ["html", "js", "css", "woff2", "svg", "png"] {
        assert!(seen.contains(ext), "no .{ext} file is served");
    }
}

fn stamped_index() -> Vec<u8> {
    fs::read_to_string(ui_dir().join("index.html"))
        .expect("ui/index.html")
        .replace(
            "data-app-version=\"\"",
            concat!("data-app-version=\"", env!("CARGO_PKG_VERSION"), "\""),
        )
        .into_bytes()
}

#[test]
fn root_serves_index_html_and_index_html_is_not_served() {
    let (status, headers, body) = serve_ui_asset("GET", INITIAL_URL);
    assert_eq!(status, 200);
    assert_eq!(headers, expected_headers(Some("text/html; charset=utf-8")));
    let index = stamped_index();
    assert!(body == index.as_slice());
    assert_404("GET", &format!("{ORIGIN}/index.html"));
    assert_404("GET", "banana://localhost/Index.html");
}

#[test]
fn every_other_url_is_the_same_404() {
    for uri in [
        "banana://evil.com/",
        "https://banana.evil.com/",
        "https://banana.localhost/",
        "about:blank",
        "banana://LOCALHOST/",
        "BANANA://localhost/",
        "banana://localhost",
        "banana://localhost:80/",
        "banana://localhost/x",
        "banana://localhost/favicon.ico",
        "banana://localhost/?key=value",
        "banana://localhost/#fragment",
        "banana://localhost//",
        "banana://localhost/index.html",
        "banana://localhost/index.html?x",
        "banana://localhost/js",
        "banana://localhost/js/",
        "banana://localhost/JS/state.js",
        "banana://localhost/js/state.js?x",
        "banana://localhost/js/state.js#x",
        "banana://localhost/js/state.js/",
        "banana://localhost/js/State.js",
        "banana://localhost/js/%73tate.js",
        "banana://localhost/js/state%2ejs",
        "banana://localhost/js/%2e%2e/js/state.js",
        "banana://localhost/js/../js/state.js",
        "banana://localhost/js/./state.js",
        "banana://localhost/%2e%2e/index.html",
        "banana://localhost/%2E%2E%2Fui/index.html",
        "banana://localhost/js\\state.js",
        "banana://localhost/js%5Cstate.js",
        "banana://localhost/styles/",
        "banana://localhost/fonts/",
        "banana://localhost/fonts/inter-latin.woff2?v=1",
        "banana://localhost/fonts/inter-latin.woff2#x",
        "banana://localhost/fonts/../index.html",
        "banana://localhost/fonts/%2e%2e/Cargo.toml",
        "banana://localhost/fonts/OFL-Inter.txt",
        "banana://localhost/fonts/OFL-SpaceGrotesk.txt",
        "banana://localhost/banana.html",
        "banana://localhost/Cargo.toml",
        "https://banana.localhost/fonts/inter-latin.woff2",
        "banana://evil.com/fonts/inter-latin.woff2",
        "https://LOCALHOST/",
        "data:text/html,hello",
        "javascript:void(0)",
        "https://example.com/",
        "https://banana.localhost:443/",
        "file:///tmp/index.html",
        "",
    ] {
        assert_404("GET", uri);
    }
}

/// Every real URL, bent every way a request could try: each variant must be a 404.
#[test]
fn near_misses_of_every_asset_are_404() {
    for (url, _, _) in UI_ASSETS {
        let path = &url[ORIGIN.len()..];
        if path == "/" {
            continue;
        }
        let rel = &path[1..];
        let mut variants = vec![
            format!("{url}?x"),
            format!("{url}?"),
            format!("{url}#x"),
            format!("{url}/"),
            format!("{url}."),
            format!("{url} "),
            format!("{url}%00"),
            format!("{ORIGIN}//{rel}"),
            format!("{ORIGIN}/./{rel}"),
            format!("{ORIGIN}/x/../{rel}"),
            format!("{ORIGIN}/%2e%2e/{rel}"),
            format!("{ORIGIN}/{}", rel.replace('/', "%2f")),
            format!("{ORIGIN}/{}", rel.replace('/', "\\")),
            format!("https://banana.localhost/{rel}"),
            format!("http://banana.localhost/{rel}"),
            format!("{}{path}", ORIGIN.replace("localhost", "LOCALHOST")),
            format!("{}{path}", ORIGIN.replace("banana", "BANANA")),
        ];
        let upper = path.to_ascii_uppercase();
        if upper != path {
            variants.push(format!("{ORIGIN}{upper}"));
        }
        // The first letter of the last part, percent-encoded.
        if let Some((dir, name)) = rel.rsplit_once('/') {
            let (first, rest) = name.split_at(1);
            variants.push(format!("{ORIGIN}/{dir}/%{:02x}{rest}", first.as_bytes()[0]));
            variants.push(format!("{ORIGIN}/{dir}/"));
        }
        for variant in variants {
            assert_404("GET", &variant);
        }
    }
}

// ---- the page the table ships ------------------------------------------------------------------------

#[test]
fn the_fonts_are_woff2_and_the_styles_reference_each_one() {
    let css: Vec<&str> = UI_ASSETS
        .iter()
        .filter(|(url, _, _)| url.ends_with(".css"))
        .map(|(_, _, body)| std::str::from_utf8(body).expect("css is UTF-8"))
        .collect();
    let mut fonts = 0;
    for (url, _, body) in UI_ASSETS {
        if !url.ends_with(".woff2") {
            continue;
        }
        fonts += 1;
        assert!(body.starts_with(b"wOF2"), "{url} is WOFF2");
        let path = &url[ORIGIN.len()..];
        assert!(
            css.iter()
                .any(|sheet| sheet.contains(&format!("url({path})"))
                    || sheet.contains(&format!("url(\"{path}\")"))
                    || sheet.contains(&format!("url('{path}')"))),
            "{url} is not referenced by any served stylesheet"
        );
    }
    assert!(fonts >= 4, "the four bundled typefaces are served");
}

#[test]
fn the_page_has_no_meta_csp() {
    // R2: the header is the only policy. A second policy in the page can only be stricter
    // by accident or confusing on purpose.
    for (url, mime, body) in UI_ASSETS {
        if *mime != MIME_HTML {
            continue;
        }
        let text = std::str::from_utf8(body).expect("html is UTF-8");
        assert!(
            !text.to_ascii_lowercase().contains("http-equiv"),
            "{url} declares a http-equiv meta policy"
        );
    }
}

#[test]
fn the_version_in_the_page_matches_the_crate_version() {
    let (_, _, body) = serve_ui_asset("GET", INITIAL_URL);
    let text = std::str::from_utf8(body).expect("html is UTF-8");
    let (_, version) = text
        .split_once("data-app-version=\"")
        .expect("version slot");
    assert_eq!(
        version.split_once('"').expect("end of slot").0,
        env!("CARGO_PKG_VERSION")
    );
}

// ---- CSP rules the page must follow ------------------------------------------------------------------

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '$'
}

/// `onclick="`, `onload='` and friends: an event-handler attribute.
fn has_event_handler_attribute(text: &str) -> bool {
    text.match_indices("on").any(|(i, _)| {
        let before = text[..i].chars().next_back();
        if !before.is_some_and(|c| c.is_whitespace() || c == '"' || c == '\'') {
            return false;
        }
        let rest = &text[i + 2..];
        let letters = rest.chars().take_while(char::is_ascii_lowercase).count();
        letters >= 2
            && rest[letters..].starts_with('=')
            && rest[letters + 1..]
                .chars()
                .next()
                .is_some_and(|c| matches!(c, '"' | '\'' | '\\' | '$'))
    })
}

/// `name(` where `name` is a whole word (not `.name`-less identifiers like `retrieval(`).
fn calls(text: &str, name: &str, allow_member: bool) -> bool {
    text.match_indices(name).any(|(i, _)| {
        let before = text[..i].chars().next_back();
        let boundary = match before {
            None => true,
            Some('.') => allow_member,
            Some(c) => !is_ident(c),
        };
        boundary && text[i + name.len()..].trim_start().starts_with('(')
    })
}

/// A timer given a string to run: `setTimeout('...'`, `setInterval("..."`.
fn has_string_timer(text: &str) -> bool {
    ["setTimeout", "setInterval"].iter().any(|name| {
        text.match_indices(name).any(|(i, _)| {
            let rest = text[i + name.len()..].trim_start();
            rest.strip_prefix('(')
                .is_some_and(|args| args.trim_start().starts_with(['\'', '"', '`']))
        })
    })
}

fn has_inline_style_markup(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    [
        "style=\"",
        "style='",
        "style=\\\"",
        "style=\\'",
        "style=&quot;",
    ]
    .iter()
    .any(|p| lower.contains(p))
        || lower.contains("setattribute('style'")
        || lower.contains("setattribute(\"style\"")
}

/// Everything in one served file that the CSP would block or that the contract forbids.
fn csp_violations(name: &str, text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut add = |what: &str| out.push(format!("{name}: {what}"));
    let lower = text.to_ascii_lowercase();
    match ext_of(name) {
        "html" => {
            if lower.contains("http-equiv") {
                add("http-equiv meta policy");
            }
            for forbidden in ["<style", "<base", "<iframe", "<frame", "<object", "<embed"] {
                if lower.contains(forbidden) {
                    add(&format!("{forbidden} element"));
                }
            }
            for (i, _) in lower.match_indices("<script") {
                let tag_end = lower[i..].find('>').map_or(lower.len(), |n| i + n);
                let tag = &lower[i..tag_end];
                if !(tag.contains("type=\"module\"") && tag.contains("src=\"/")) {
                    add("a <script> that is not <script type=\"module\" src=\"/...\">");
                }
                let after = &lower[(tag_end + 1).min(lower.len())..];
                let close = after.find("</script").unwrap_or(0);
                if !after[..close].trim().is_empty() {
                    add("an inline script body");
                }
            }
            for (i, _) in lower.match_indices("<link") {
                let tag = &lower[i..lower[i..].find('>').map_or(lower.len(), |n| i + n)];
                if !tag.contains("href=\"/") || tag.contains("href=\"//") {
                    add("a <link> whose href is not a same-origin absolute path");
                }
            }
            if has_inline_style_markup(text) || lower.contains(" style=") {
                add("a style attribute");
            }
            if has_event_handler_attribute(text) {
                add("an on* event-handler attribute");
            }
            if lower.contains("javascript:") {
                add("a javascript: URL");
            }
        }
        "js" => {
            for forbidden in [
                "<script",
                "<style",
                "importscripts",
                "new worker",
                "new sharedworker",
                "serviceworker",
            ] {
                if lower.contains(forbidden) {
                    add(&format!("{forbidden:?}"));
                }
            }
            if lower.contains("javascript:") {
                add("a javascript: URL");
            }
            if lower.contains("new function") || calls(text, "eval", true) {
                add("eval or new Function");
            }
            if has_string_timer(text) {
                add("a timer given a string");
            }
            if calls(text, "import", false) {
                add("a dynamic import()");
            }
            if has_inline_style_markup(text) {
                add("a style attribute in generated HTML");
            }
            if has_event_handler_attribute(text) {
                add("an on* event-handler attribute in generated HTML");
            }
        }
        "css" => {
            if lower.contains("@import") {
                add("@import");
            }
            if lower.contains("expression(") || lower.contains("javascript:") {
                add("expression() or a javascript: URL");
            }
            for (i, _) in lower.match_indices("url(") {
                let arg = lower[i + 4..].trim_start_matches(['"', '\'', ' ']);
                if !arg.starts_with('/') || arg.starts_with("//") {
                    add("url() that is not a same-origin absolute path");
                }
            }
        }
        // An SVG is a document that can carry script, handlers, foreign
        // HTML and links of its own, so it gets the same rules.
        "svg" => {
            for forbidden in [
                "<script",
                "<foreignobject",
                "<iframe",
                "<object",
                "<embed",
                "<style",
                "@import",
            ] {
                if lower.contains(forbidden) {
                    add(&format!("{forbidden} in an SVG"));
                }
            }
            if lower.contains("javascript:") {
                add("a javascript: URL");
            }
            if has_event_handler_attribute(text) {
                add("an on* event-handler attribute");
            }
            if has_inline_style_markup(text) || lower.contains(" style=") {
                add("a style attribute");
            }
            // href and xlink:href may only point inside the same SVG.
            for quote in ['"', '\''] {
                let attr = format!("href={quote}");
                for (i, _) in lower.match_indices(&attr) {
                    if !lower[i + attr.len()..].starts_with('#') {
                        add("an SVG link that is not a #fragment in the same file");
                    }
                }
            }
            for (i, _) in lower.match_indices("url(") {
                let arg = lower[i + 4..].trim_start_matches(['"', '\'', ' ']);
                if !arg.starts_with('#') {
                    add("an SVG url() that is not a #fragment in the same file");
                }
            }
        }
        _ => {}
    }
    out
}

#[test]
fn the_scanner_flags_what_the_csp_blocks_and_passes_clean_files() {
    let bad_html = r#"<!doctype html><meta http-equiv="Content-Security-Policy" content="x">
<style>a{}</style><button onclick="go()" style="color:red">x</button>
<script>boot()</script><script src="/js/a.js"></script><link rel="stylesheet" href="https://x.test/a.css">
<a href="javascript:void(0)">x</a>"#;
    let found = csp_violations("index.html", bad_html).join("\n");
    for expect in [
        "http-equiv",
        "<style",
        "style attribute",
        "event-handler",
        "not <script type=\"module\"",
        "inline script body",
        "<link",
        "javascript: URL",
    ] {
        assert!(found.contains(expect), "missed {expect}:\n{found}");
    }
    let bad_js = "eval('1'); new Function('x'); setTimeout('go()', 1); const m = import(p);\n\
                  el.innerHTML = '<b onclick=\"x()\" style=\"c:d\">' + '<script>x</script>';\n\
                  el.setAttribute('style', 'a:b'); new Worker(u); const h = 'javascript:x';";
    let found = csp_violations("js/a.js", bad_js).join("\n");
    for expect in [
        "eval or new Function",
        "timer given a string",
        "dynamic import()",
        "style attribute",
        "event-handler",
        "\"<script\"",
        "\"new worker\"",
        "javascript: URL",
    ] {
        assert!(found.contains(expect), "missed {expect}:\n{found}");
    }
    let found = csp_violations(
        "styles/a.css",
        "@import 'b.css'; a{background:url(data:x)} b{background:url(//x/y)}",
    )
    .join("\n");
    assert!(
        found.contains("@import") && found.contains("url()"),
        "{found}"
    );
    let bad_svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" onload=\"x()\"><script>x()</script>\
                   <foreignObject><b>x</b></foreignObject><style>a{}</style><rect style=\"fill:red\"/>\
                   <a href=\"https://x.test/\"><use xlink:href='//x.test/a.svg#b'/></a>\
                   <rect fill=\"url(/art/x.png)\"/><a href=\"javascript:x()\">x</a></svg>";
    let found = csp_violations("assets/a.svg", bad_svg).join("\n");
    for expect in [
        "<script in an SVG",
        "<foreignobject in an SVG",
        "<style in an SVG",
        "event-handler",
        "style attribute",
        "SVG link",
        "SVG url()",
        "javascript: URL",
    ] {
        assert!(found.contains(expect), "missed {expect}:\n{found}");
    }
    let good_svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\"><defs>\
                    <linearGradient id=\"g\"><stop offset=\"0\" stop-color=\"#FFD23F\"/></linearGradient></defs>\
                    <rect fill=\"url(#g)\" width=\"24\" height=\"24\"/><use href=\"#g\"/></svg>";
    assert!(
        csp_violations("assets/a.svg", good_svg).is_empty(),
        "{:?}",
        csp_violations("assets/a.svg", good_svg)
    );

    let good_html = "<!doctype html>\n<link rel=\"stylesheet\" href=\"/styles/a.css\">\n\
                     <script type=\"module\" src=\"/js/main.js\"></script>\n<div id=\"app\"></div>";
    assert!(csp_violations("index.html", good_html).is_empty());
    let good_js = "import { S } from '/js/state.js';\nconst once = 1; const position = 2;\n\
                   el.style.setProperty('--cols', '4'); const retrieval = (x) => x;\n\
                   setTimeout(() => go(), 10); el.innerHTML = '<b class=\"x\">y</b>';\n\
                   const onwards = 'ok'; window.addEventListener('online', () => {});";
    assert!(
        csp_violations("js/a.js", good_js).is_empty(),
        "{:?}",
        csp_violations("js/a.js", good_js)
    );
    assert!(
        csp_violations(
            "styles/a.css",
            "@font-face{src:url(/fonts/a.woff2)} a{background:url(\"/art/x.jpg\")}"
        )
        .is_empty()
    );
}

/// The shipped page must run under the policy: no inline script or style, no
/// handlers, no eval, no dynamic import, no `style` attribute in generated HTML.
#[test]
fn the_shipped_files_follow_the_csp_rules() {
    let mut problems = Vec::new();
    for (url, mime, body) in UI_ASSETS {
        if *mime == MIME_WOFF2 {
            continue;
        }
        // A PNG is pixels, never parsed as markup or script; check its signature instead.
        if *mime == MIME_PNG {
            assert!(body.starts_with(b"\x89PNG\r\n\x1a\n"), "{url} is not a PNG");
            continue;
        }
        let text = std::str::from_utf8(body).unwrap_or_else(|_| panic!("{url} is not UTF-8"));
        problems.extend(csp_violations(&file_of(url), text));
    }
    assert!(
        problems.is_empty(),
        "CSP violations:\n{}",
        problems.join("\n")
    );
}

/// Banana accounts are a build switch: a normal build serves none of it and its bridge knows nothing of it.
#[cfg(not(feature = "accounts"))]
#[test]
fn accounts_leave_no_trace_in_a_normal_build() {
    for (url, _, body) in UI_ASSETS {
        let text = String::from_utf8_lossy(body);
        assert!(
            !text.contains("__bananaAccount") && !text.contains("acct-banana"),
            "{url}"
        );
    }
    assert!(!banana_ipc::BRIDGE_INIT_SCRIPT.contains("__bananaAccount"));
}

/// Listen together is a test-build switch: a normal build serves none of it and its bridge knows nothing of it.
#[cfg(not(feature = "listen-together"))]
#[test]
fn listen_together_leaves_no_trace_in_a_normal_build() {
    for (url, _, body) in UI_ASSETS {
        let text = String::from_utf8_lossy(body);
        assert!(
            !text.contains("listenTogether") && !text.contains("__bananaListen"),
            "{url}"
        );
    }
    assert!(!banana_ipc::BRIDGE_INIT_SCRIPT.contains("listenTogether"));
}
