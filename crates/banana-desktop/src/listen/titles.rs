#[cfg(test)]
mod tests {
    use super::super::*;
    use crate::library_worker::Indexes;
    use banana_library::{ScanCache, scan};
    use std::fs;
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    struct Music(PathBuf);

    impl Music {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("banana-titles-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(dir.join("music")).unwrap();
            Self(dir)
        }

        /// A copy of a test file under another name.
        fn add(&self, fixture: &str, name: &str) {
            let from = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../banana-library/tests/fixtures/good")
                .join(fixture);
            fs::copy(from, self.0.join("music").join(name)).unwrap();
        }

        fn scan(&self, previous: &ScanCache) -> ScanCache {
            let roots = [self.0.join("music")];
            let art = self.0.join("art");
            scan(&roots, previous, &art, &AtomicBool::new(false), |_| {}).cache
        }
    }

    impl Drop for Music {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// A guest in a Mash with this library, and the id and title of each of its songs.
    fn guest(music: &Music, cache: &ScanCache) -> (Listen, Router, Vec<(LocalId, String)>) {
        let (library, paths, art) = cache
            .snapshot(&[music.0.join("music")], &music.0.join("art"))
            .expect("the saved library fits its folder");
        let indexes = Indexes::new();
        indexes.swap(paths, art);
        let mut listen = Listen::new(mpsc::channel().0, None);
        listen.read_titles_from(Some(Arc::clone(&indexes)));
        let sockets = vec![std::net::SocketAddrV4::new(
            std::net::Ipv4Addr::LOCALHOST,
            9,
        )];
        let link = net::join_on(Code::parse("ABC-DEF").expect("a code"), sockets, |_| {})
            .expect("a guest");
        let mut side = following(link);
        side.joined = true;
        side.add_all = true;
        listen.role = Role::Following(Box::new(side));
        let songs = library
            .songs
            .iter()
            .map(|song| {
                (
                    LocalId::parse(&song.id).unwrap(),
                    song.title.as_str().to_owned(),
                )
            })
            .collect();
        (listen, Router::new(banana_host::HostMode::Demo), songs)
    }

    /// Adds the songs in one press, and tells how many went to the host and why the last one that didn't stayed here.
    fn add(
        listen: &mut Listen,
        router: &mut Router,
        songs: &[(LocalId, String)],
    ) -> (u32, Option<&'static str>) {
        let before = own_adds(listen).asked;
        for (n, (id, title)) in songs.iter().enumerate() {
            let song = Song::bounded(title, "Banana Synth", None, Some(1_000));
            listen.handle(
                ListenMsg::Page(PageRequest::Add {
                    song: Box::new(song),
                    local: Some(id.clone()),
                    follows: n + 1 < songs.len(),
                    left: 0,
                }),
                router,
            );
        }
        let start = Instant::now();
        loop {
            listen.step(router, Instant::now());
            let adds = own_adds(listen);
            let sent = adds.asked - before;
            let stayed = adds.of - sent.min(adds.of);
            let why = adds.refused.last().copied();
            let answered = adds.answer.and_then(|answer| answer.why);
            if sent as usize == songs.len()
                || stayed > 0 && (sent + stayed) as usize == songs.len()
                || answered.is_some()
            {
                return (sent, why.or(answered));
            }
            assert!(start.elapsed() < Duration::from_secs(20), "no answer");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn own_adds(listen: &mut Listen) -> &OwnAdds {
        match &listen.role {
            Role::Following(following) => &following.heard.adds,
            _ => panic!("not a guest"),
        }
    }

    #[test]
    fn a_guest_adds_a_song_whose_title_is_also_its_file_name() {
        let music = Music::new("tagged");
        music.add("tone.mp3", "440 Hz Tone.mp3");
        let cache = music.scan(&ScanCache::default());
        let (mut listen, mut router, songs) = guest(&music, &cache);
        assert_eq!(songs[0].1, "440 Hz Tone", "the tag's title");
        assert_eq!(add(&mut listen, &mut router, &songs), (1, None));
    }

    #[test]
    fn a_song_the_library_named_after_its_file_stays_here() {
        let music = Music::new("untagged");
        music.add("untagged.flac", "Holiday at Sam's 2026.flac");
        let cache = music.scan(&ScanCache::default());
        let (mut listen, mut router, songs) = guest(&music, &cache);
        assert_eq!(songs[0].1, "Holiday at Sam's 2026", "the file's name");
        assert_eq!(add(&mut listen, &mut router, &songs), (0, Some("untitled")));
    }
}
