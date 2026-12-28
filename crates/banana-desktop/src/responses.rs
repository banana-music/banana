//! Answers the page's requests in wry's types, from what `config`, `art`, `listener` and `themes` hold. Only builds for
//! Windows and macOS have wry, so only they have this module.

use crate::{
    art::{self, ArtReader},
    config,
    listener::SavedPage,
    themes::InstalledThemes,
};
use std::borrow::Cow;

/// Every file the page can ask for. The listener's saved document and the installed themes take the place of the empty
/// modules in the repository, covers and motion clips come from the art reader, and the rest is the interface itself.
#[derive(Debug)]
pub struct PageFiles {
    saved: SavedPage,
    themes: InstalledThemes,
    art: ArtReader,
}

impl PageFiles {
    pub fn new(saved: SavedPage, themes: InstalledThemes, art: ArtReader) -> Self {
        Self { saved, themes, art }
    }

    /// Calls `reply` once with the answer: before this returns, or from the art reader's thread for a cover or a clip,
    /// so no file read runs on the calling thread.
    pub fn answer(
        &self,
        request: &wry::http::Request<Vec<u8>>,
        reply: impl FnOnce(wry::http::Response<Cow<'static, [u8]>>) + Send + 'static,
    ) {
        let uri = request.uri().to_string();
        let method = request.method().as_str().to_owned();
        if let Some(module) = self
            .saved
            .serve(&method, &uri)
            .or_else(|| self.themes.serve(&method, &uri))
        {
            reply(ui_response(module));
        } else if let Some(key) = art::match_media_request(&method, &uri) {
            let range = request
                .headers()
                .get("Range")
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned);
            self.art
                .submit_clip(key, range, move |clip| reply(clip_response(clip)));
        } else if art::is_art_request(&method, &uri) {
            let (reply_method, reply_uri) = (method.clone(), uri.clone());
            self.art.submit(&method, &uri, move |served| {
                reply(ui_response(art::response_parts(
                    &reply_method,
                    &reply_uri,
                    served,
                )));
            });
        } else {
            reply(ui_response(art::response_parts(&method, &uri, None)));
        }
    }
}

pub fn ui_response(
    (status, headers, body): (u16, config::UiHeaders, Cow<'static, [u8]>),
) -> wry::http::Response<Cow<'static, [u8]>> {
    let mut response = wry::http::Response::builder().status(status);
    for &(name, value) in headers {
        response = response.header(name, value);
    }
    response.body(body).expect("static UI response is valid")
}

/// A motion clip, or a part of it. One that is not held gets the ordinary 404.
pub fn clip_response(clip: Option<art::ClipBody>) -> wry::http::Response<Cow<'static, [u8]>> {
    let Some(clip) = clip else {
        return ui_response(art::response_parts("GET", art::MEDIA_PREFIX, None));
    };
    let mut response = wry::http::Response::builder()
        .status(clip.status)
        .header("Content-Type", "video/mp4")
        .header("X-Content-Type-Options", "nosniff")
        .header("Cache-Control", "no-store")
        .header("Accept-Ranges", "bytes");
    if let Some(range) = &clip.range {
        response = response.header("Content-Range", range);
    }
    response
        .body(Cow::Owned(clip.bytes))
        .expect("clip response is valid")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        art::{ArtFile, ArtKind, ArtMap, ArtSources, MemoryArt},
        listener::{ListenerData, SAVED_URL},
        themes,
    };
    use std::{
        path::PathBuf,
        sync::{Arc, mpsc},
        thread,
        time::Duration,
    };

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("banana-files-{}-{tag}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// The page's files on a first start: nothing saved, no themes, and the gallery offered.
    fn first_start(dir: &Scratch, memory: Arc<MemoryArt>) -> PageFiles {
        with_covers(dir, ArtMap::default(), memory)
    }

    /// The same with these covers in the library.
    fn with_covers(dir: &Scratch, covers: ArtMap, memory: Arc<MemoryArt>) -> PageFiles {
        let (listener, _) = ListenerData::open(&dir.0);
        let sources = ArtSources::new(Arc::new(covers), memory);
        PageFiles::new(
            listener.page(),
            InstalledThemes::new(&themes::read(&dir.0), true),
            ArtReader::spawn_without_copies(Arc::new(sources)).unwrap(),
        )
    }

    /// The answer to one request, and whether it came before `answer` returned.
    fn ask(
        files: &PageFiles,
        method: &str,
        uri: &str,
        range: Option<&str>,
    ) -> (wry::http::Response<Cow<'static, [u8]>>, bool) {
        let mut request = wry::http::Request::builder().method(method).uri(uri);
        if let Some(range) = range {
            request = request.header("Range", range);
        }
        let caller = thread::current().id();
        let (answers, answer) = mpsc::channel();
        files.answer(&request.body(Vec::new()).unwrap(), move |response| {
            let _ = answers.send((response, thread::current().id() == caller));
        });
        answer.recv_timeout(Duration::from_secs(5)).unwrap()
    }

    #[test]
    fn the_saved_document_and_the_themes_are_this_start_s_and_not_the_empty_files() {
        let dir = Scratch::new("modules");
        let files = first_start(&dir, Arc::default());
        for (uri, own) in [
            (
                SAVED_URL,
                r#"SAVED = {state: "fresh", data: null, earlier: true};"#,
            ),
            (
                "banana://localhost/js/installedThemes.js",
                "GALLERY = true;",
            ),
        ] {
            let (module, at_once) = ask(&files, "GET", uri, None);
            assert_eq!(module.status(), 200, "{uri}");
            assert_eq!(sent(&module), expected(config::JS_HEADERS), "{uri}");
            assert!(
                std::str::from_utf8(module.body()).unwrap().contains(own),
                "{uri}"
            );
            assert!(at_once, "{uri}");
            // The interface holds an empty module at the same address, which would answer here instead.
            let (status, _, empty) = config::serve_ui_asset("GET", uri);
            assert_eq!(status, 200, "{uri}");
            assert!(!std::str::from_utf8(empty).unwrap().contains(own), "{uri}");
        }
    }

    #[test]
    fn the_rest_of_the_interface_is_served_at_once_and_an_unknown_address_is_the_ordinary_404() {
        let dir = Scratch::new("interface");
        let files = first_start(&dir, Arc::default());
        for uri in [
            config::INITIAL_URL,
            "banana://localhost/js/main.js",
            "banana://localhost/js/state.js",
        ] {
            let (status, headers, body) = config::serve_ui_asset("GET", uri);
            assert_eq!(status, 200, "{uri}");
            let (file, at_once) = ask(&files, "GET", uri, None);
            assert_eq!(file.status(), 200, "{uri}");
            assert_eq!(sent(&file), expected(headers), "{uri}");
            assert_eq!(&file.body()[..], body, "{uri}");
            assert!(at_once, "{uri}");
        }
        let (_, not_found, _) = config::serve_ui_asset("GET", "banana://localhost/nothing.js");
        for (method, uri) in [
            ("GET", "banana://localhost/nothing.js"),
            ("GET", "banana://localhost/../Cargo.toml"),
            ("GET", "banana://elsewhere/js/main.js"),
            ("POST", config::INITIAL_URL),
            ("POST", SAVED_URL),
        ] {
            let (missing, _) = ask(&files, method, uri, None);
            assert_eq!(missing.status(), 404, "{method} {uri}");
            assert_eq!(sent(&missing), expected(not_found), "{method} {uri}");
            assert!(missing.body().is_empty(), "{method} {uri}");
        }
    }

    #[test]
    fn covers_and_clips_come_from_the_art_reader_s_thread() {
        let dir = Scratch::new("art");
        let memory = Arc::new(MemoryArt::default());
        let page = |path: String| format!("banana://localhost{path}");
        let cover = page(memory.insert("cover", ArtKind::Png, b"cover".to_vec()));
        let clip = memory.put_motion_clip(memory.begin_motion(), b"0123456789".to_vec());
        let clip = page(clip.unwrap());
        let files = first_start(&dir, Arc::clone(&memory));

        let (served, at_once) = ask(&files, "GET", &cover, None);
        assert_eq!(served.status(), 200);
        assert_eq!(served.headers()["Content-Type"], "image/png");
        assert_eq!(&served.body()[..], b"cover");
        assert!(!at_once);

        let (whole, at_once) = ask(&files, "GET", &clip, None);
        assert_eq!(whole.status(), 200);
        assert_eq!(whole.headers()["Content-Type"], "video/mp4");
        assert_eq!(&whole.body()[..], b"0123456789");
        assert!(!at_once);
        // Seeking: the video element asks for the part it needs.
        let (part, _) = ask(&files, "GET", &clip, Some("bytes=4-6"));
        assert_eq!(part.status(), 206);
        assert_eq!(part.headers()["Content-Range"], "bytes 4-6/10");
        assert_eq!(&part.body()[..], b"456");

        for unknown in [
            format!("{}{}.png", art::ART_PREFIX, "0".repeat(32)),
            format!("{}{}.mp4", art::MEDIA_PREFIX, "0".repeat(32)),
        ] {
            assert_eq!(ask(&files, "GET", &unknown, None).0.status(), 404);
        }
    }

    /// A list asks for the small copy of a cover from the library, at an address of its own.
    #[test]
    fn a_small_cover_is_answered_too_and_is_the_cover_while_it_has_no_copy() {
        let dir = Scratch::new("small");
        let name = "0123456789abcdef".repeat(2);
        let page = |file: &str| format!("{}{file}", art::ART_PREFIX);
        let path = dir.0.join(format!("{name}.png"));
        std::fs::write(&path, b"the cover").unwrap();
        let (key, kind) = art::match_art_request("GET", &page(&format!("{name}.png"))).unwrap();
        let covers = ArtMap::default();
        covers.replace([(key, ArtFile { path, kind })]);
        let files = with_covers(&dir, covers, Arc::default());

        let small = page(&format!("{name}.small.png"));
        let (served, at_once) = ask(&files, "GET", &small, None);
        assert_eq!(served.status(), 200);
        assert_eq!(served.headers()["Content-Type"], "image/png");
        assert_eq!(&served.body()[..], b"the cover");
        assert!(!at_once);

        std::fs::write(dir.0.join(format!("{name}.small.jpg")), b"copy\xFF\xD9").unwrap();
        let (served, _) = ask(&files, "GET", &small, None);
        assert_eq!(served.headers()["Content-Type"], "image/jpeg");
        assert_eq!(&served.body()[..], b"copy\xFF\xD9");

        for unknown in [
            format!("{}.small.png", "0".repeat(32)),
            format!("{name}.small.jpg"),
            format!("{name}.tiny.png"),
        ] {
            assert_eq!(ask(&files, "GET", &page(&unknown), None).0.status(), 404);
        }
    }

    /// The response's headers as the web view gets them, in alphabetical order.
    fn sent(response: &wry::http::Response<Cow<'static, [u8]>>) -> Vec<(String, String)> {
        let mut sent: Vec<_> = response
            .headers()
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_str().unwrap().to_owned()))
            .collect();
        sent.sort();
        sent
    }

    fn expected(headers: &[(&str, &str)]) -> Vec<(String, String)> {
        let mut expected: Vec<_> = headers
            .iter()
            .map(|(name, value)| (name.to_lowercase(), (*value).to_owned()))
            .collect();
        expected.sort();
        expected
    }

    #[test]
    fn a_ui_response_carries_the_status_the_headers_and_the_body_it_was_given() {
        let (status, headers, body) = config::serve_ui_asset("GET", config::INITIAL_URL);
        assert_eq!(status, 200);
        let page = ui_response((status, headers, Cow::Borrowed(body)));
        assert_eq!(page.status(), 200);
        assert_eq!(sent(&page), expected(headers));
        // The page's one policy travels only as a header.
        assert_eq!(
            page.headers()["Content-Security-Policy"],
            config::CSP_HEADER
        );
        assert_eq!(&page.body()[..], body);

        let missing = ui_response((404, &[("Cache-Control", "no-store")], Cow::Borrowed(b"")));
        assert_eq!(missing.status(), 404);
        assert_eq!(sent(&missing), expected(&[("Cache-Control", "no-store")]));
        assert!(missing.body().is_empty());
    }

    #[test]
    fn a_clip_response_is_a_seekable_video_and_a_missing_clip_is_the_ordinary_404() {
        const VIDEO: [(&str, &str); 4] = [
            ("Content-Type", "video/mp4"),
            ("X-Content-Type-Options", "nosniff"),
            ("Cache-Control", "no-store"),
            ("Accept-Ranges", "bytes"),
        ];
        let whole = clip_response(Some(art::serve_clip(b"0123456789", None)));
        assert_eq!(whole.status(), 200);
        assert_eq!(sent(&whole), expected(&VIDEO));
        assert_eq!(&whole.body()[..], b"0123456789");

        let part = clip_response(Some(art::serve_clip(b"0123456789", Some("bytes=2-4"))));
        assert_eq!(part.status(), 206);
        let mut headers = VIDEO.to_vec();
        headers.push(("Content-Range", "bytes 2-4/10"));
        assert_eq!(sent(&part), expected(&headers));
        assert_eq!(&part.body()[..], b"234");

        let (status, headers, body) = config::serve_ui_asset("GET", art::MEDIA_PREFIX);
        let missing = clip_response(None);
        assert_eq!((missing.status().as_u16(), status), (404, 404));
        assert_eq!(sent(&missing), expected(headers));
        assert_eq!(&missing.body()[..], body);
    }
}
