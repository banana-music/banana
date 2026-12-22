use super::*;
use crate::protocol::ArtworkUrl;
use std::collections::HashMap;
use std::sync::Mutex;

const MASTER: &str = "https://mvod.itunes.apple.com/assets/a/P1_default.m3u8";

/// The shape of Apple's master playlist: trick play lines first, then H.264 and HEVC renditions with quoted lists.
const PLAYLIST: &str = r#"#EXTM3U
#EXT-X-VERSION:7
#EXT-X-I-FRAME-STREAM-INF:BANDWIDTH=1,CODECS="avc1.640028",RESOLUTION=1920x1080,URI="iframes.m3u8"
#EXT-X-STREAM-INF:AVERAGE-BANDWIDTH=9,BANDWIDTH=4500417,CODECS="avc1.640028",RESOLUTION=1920x1080
low1080.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=10983387,CODECS="avc1.640028",RESOLUTION=1920x1080
high1080.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=3453172,CODECS="hvc1.2.20000000.L123.B0",RESOLUTION=1920x1080
hevc1080.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=4465941,CODECS="avc1.64001f",RESOLUTION=1280x720
high720.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=3474146,CODECS="avc1.64001f,mp4a.40.2",RESOLUTION=1280x720
low720.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=900000,CODECS="avc1.64001f",RESOLUTION=640x360
low360.m3u8
"#;

fn media(file: &str) -> String {
    format!(
        "#EXTM3U\n#EXT-X-MAP:URI=\"{file}\",BYTERANGE=\"898@0\"\n#EXTINF:4.5,\n#EXT-X-BYTERANGE:20@898\n{file}\n#EXTINF:4.5,\n{file}\n#EXT-X-ENDLIST\n"
    )
}

fn clip() -> Vec<u8> {
    b"\0\0\0\x18ftypiso5clip".to_vec()
}

#[derive(Default)]
struct Files {
    bodies: HashMap<String, Vec<u8>>,
    asked: Mutex<Vec<String>>,
}

impl Files {
    fn with(entries: &[(&str, Vec<u8>)]) -> Self {
        let folder = &MASTER[..MASTER.rfind('/').unwrap() + 1];
        Self {
            bodies: entries
                .iter()
                .map(|(name, body)| (format!("{folder}{name}"), body.clone()))
                .collect(),
            asked: Mutex::default(),
        }
    }

    fn asked(&self) -> Vec<String> {
        self.asked
            .lock()
            .unwrap()
            .iter()
            .map(|url| url.rsplit('/').next().unwrap().to_owned())
            .collect()
    }
}

impl ArtFetcher for Files {
    fn fetch(&self, _: &ArtworkUrl) -> Result<Vec<u8>, ArtError> {
        Err(ArtError::Fetch)
    }

    fn fetch_motion(
        &self,
        url: &MotionUrl,
        _: u64,
        wanted: &dyn Fn() -> bool,
    ) -> Result<Vec<u8>, ArtError> {
        self.asked.lock().unwrap().push(url.as_str().to_owned());
        if !wanted() {
            return Err(ArtError::Fetch);
        }
        self.bodies
            .get(url.as_str())
            .cloned()
            .ok_or(ArtError::Fetch)
    }
}

fn served() -> Files {
    Files::with(&[
        ("P1_default.m3u8", PLAYLIST.into()),
        ("low1080.m3u8", media("low1080.mp4").into()),
        ("low720.m3u8", media("low720.mp4").into()),
        ("low1080.mp4", clip()),
        ("low720.mp4", clip()),
    ])
}

fn master() -> MotionUrl {
    MotionUrl::parse(MASTER).unwrap()
}

#[test]
fn a_wide_header_plays_the_lowest_rate_1080p_h264_file() {
    let files = served();
    assert_eq!(fetch_clip(&files, &master(), true, &|| true), Ok(clip()));
    assert_eq!(
        files.asked(),
        ["P1_default.m3u8", "low1080.m3u8", "low1080.mp4"]
    );
}

#[test]
fn a_narrow_header_plays_the_lowest_rate_720p_h264_file() {
    let files = served();
    assert_eq!(fetch_clip(&files, &master(), false, &|| true), Ok(clip()));
    assert_eq!(files.asked()[1..], ["low720.m3u8", "low720.mp4"]);
}

#[test]
fn a_missing_size_takes_the_nearest_below_and_then_the_nearest_above() {
    let only = |sizes: &str| {
        let text = format!(
            "#EXTM3U\n{}",
            sizes
                .split(' ')
                .map(|size| format!(
                    "#EXT-X-STREAM-INF:BANDWIDTH=5,CODECS=\"avc1.1\",RESOLUTION={size}x9\n{size}.m3u8\n"
                ))
                .collect::<String>()
        );
        pick_variant(&text, NARROW_WIDTH)
    };
    assert_eq!(only("640 1024 1920").as_deref(), Some("1024.m3u8"));
    assert_eq!(only("1920 1440").as_deref(), Some("1440.m3u8"));
    // Nothing wider than 1080p is taken.
    assert_eq!(only("3840"), None);
}

#[test]
fn encrypted_or_split_playlists_are_refused() {
    let plain = media("a.mp4");
    assert_eq!(single_file(&plain).as_deref(), Some("a.mp4"));
    let none = plain.replace("#EXTM3U\n", "#EXTM3U\n#EXT-X-KEY:METHOD=NONE\n");
    assert_eq!(single_file(&none).as_deref(), Some("a.mp4"));
    let keyed = plain.replace(
        "#EXTM3U\n",
        "#EXTM3U\n#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"skd://k\"\n",
    );
    assert_eq!(single_file(&keyed), None);
    let split = plain.replace("a.mp4\n#EXT-X-ENDLIST", "b.mp4\n#EXT-X-ENDLIST");
    assert_eq!(single_file(&split), None);
    assert_eq!(single_file("#EXTM3U\n#EXTINF:1,\nseg.ts\n"), None);
}

#[test]
fn a_file_elsewhere_or_not_an_mp4_is_never_played() {
    let elsewhere = Files::with(&[
        ("P1_default.m3u8", PLAYLIST.into()),
        ("low1080.m3u8", media("https://example.com/x.mp4").into()),
    ]);
    assert_eq!(
        fetch_clip(&elsewhere, &master(), true, &|| true),
        Err(ArtError::Fetch)
    );
    assert_eq!(elsewhere.asked().len(), 2, "the other host is never asked");

    let text = Files::with(&[
        ("P1_default.m3u8", PLAYLIST.into()),
        ("low1080.m3u8", media("low1080.mp4").into()),
        ("low1080.mp4", b"<html>nope</html>".to_vec()),
    ]);
    assert_eq!(
        fetch_clip(&text, &master(), true, &|| true),
        Err(ArtError::Fetch)
    );
}

#[test]
fn only_plain_addresses_on_apples_video_host_parse() {
    assert!(MotionUrl::parse(MASTER).is_some());
    for bad in [
        "http://mvod.itunes.apple.com/a.m3u8",
        "https://mvod.itunes.apple.com.example.com/a.m3u8",
        "https://user@mvod.itunes.apple.com/a.m3u8",
        "https://mvod.itunes.apple.com:8443/a.m3u8",
        "https://mvod.itunes.apple.com/a.m3u8?x=1",
        "https://mvod.itunes.apple.com/../a.m3u8",
        "https://mvod.itunes.apple.com//a.m3u8",
    ] {
        assert!(MotionUrl::parse(bad).is_none(), "{bad}");
    }
    assert!(master().join("../secret").is_none());
    assert!(master().join("/root.mp4").is_none());
}
