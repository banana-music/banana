//! The runner against a fake Soloist: a launcher whose processes end when a test says so, and a WebSocket server that
//! answers like Soloist. No Spotify account and no real Soloist are needed.

use super::protocol::{Command, Event, Status};
use super::runner::*;
use super::unpack::tests::download;
use super::ws::server;
use crate::tests::PATIENCE;
use std::ffi::OsString;
use std::io::{self, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

pub(crate) const KEY: &str = "sk-Secret-Key-123";
/// What the fake programs start with: the fake launcher takes only these bytes as "signed by Spotify".
const SIGNED: &[u8] = b"MZ signed by Spotify";

#[derive(Debug, Default)]
pub(crate) struct FakeRun {
    /// The program that was opened.
    pub exe: PathBuf,
    pub args: Vec<String>,
    pub stdin: Vec<u8>,
    pub output: Vec<u8>,
    pub exit: Option<i32>,
    pub killed: bool,
    /// Whether the program's file was still there then.
    pub there_when_killed: bool,
}

#[derive(Debug)]
struct FakeProcess(Arc<Mutex<FakeRun>>);

struct Stdin(Arc<Mutex<FakeRun>>);

impl Write for Stdin {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().stdin.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Process for FakeProcess {
    fn take_stdin(&mut self) -> Option<Box<dyn Write + Send>> {
        Some(Box::new(Stdin(Arc::clone(&self.0))))
    }
    fn output(&mut self) -> Vec<u8> {
        self.0.lock().unwrap().output.clone()
    }
    fn try_wait(&mut self) -> Option<i32> {
        let run = self.0.lock().unwrap();
        if run.killed { Some(1) } else { run.exit }
    }
    fn kill(&mut self) {
        let mut run = self.0.lock().unwrap();
        run.killed = true;
        run.there_when_killed = run.exe.exists();
    }
}

/// Every start the runner asked for, newest last.
#[derive(Clone, Default)]
pub(crate) struct Runs(Arc<Mutex<Vec<Arc<Mutex<FakeRun>>>>>);

impl Runs {
    pub fn count(&self) -> usize {
        self.0.lock().unwrap().len()
    }
    pub fn last(&self) -> Arc<Mutex<FakeRun>> {
        Arc::clone(
            self.0
                .lock()
                .unwrap()
                .last()
                .expect("something was started"),
        )
    }
    pub fn end_last(&self, code: i32) {
        self.last().lock().unwrap().exit = Some(code);
    }
    fn args(&self) -> Vec<String> {
        self.last().lock().unwrap().args.clone()
    }
}

struct FakeLauncher {
    runs: Runs,
}

impl Launcher for FakeLauncher {
    fn check(&mut self, exe: &Path) -> Result<(), LaunchError> {
        match std::fs::read(exe) {
            Err(_) => Err(LaunchError::NotFound),
            Ok(bytes) if bytes == SIGNED => Ok(()),
            Ok(bytes) if bytes == b"slow" => Err(LaunchError::Slow),
            Ok(_) => Err(LaunchError::NotSpotify),
        }
    }
    fn launch(
        &mut self,
        exe: &Path,
        args: &[OsString],
        _keep_output: bool,
    ) -> Result<Box<dyn Process>, LaunchError> {
        self.check(exe)?;
        let run = Arc::new(Mutex::new(FakeRun {
            exe: exe.to_owned(),
            args: args
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect(),
            ..FakeRun::default()
        }));
        self.runs.0.lock().unwrap().push(Arc::clone(&run));
        Ok(Box::new(FakeProcess(run)))
    }
}

pub(crate) struct Setup {
    pub dir: PathBuf,
    /// What the listener downloaded.
    pub download: PathBuf,
    pub runs: Runs,
}

impl Drop for Setup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

pub(crate) fn setup(name: &str) -> Setup {
    let dir = std::env::temp_dir().join(format!("banana-soloist-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("soloist_release");
    let holds = [("CHANGELOG.md", &b"# Soloist"[..]), (PROGRAM, SIGNED)];
    std::fs::write(&file, download(&holds)).unwrap();
    Setup {
        dir,
        download: file,
        runs: Runs::default(),
    }
}

/// The fake launcher, for a Soloist that something else makes.
pub(crate) fn launcher(setup: &Setup) -> Box<dyn Launcher> {
    Box::new(FakeLauncher {
        runs: setup.runs.clone(),
    })
}

pub(crate) fn soloist(setup: &Setup) -> Soloist {
    Soloist::new(
        setup.dir.join("Soloist"),
        Box::new(FakeLauncher {
            runs: setup.runs.clone(),
        }),
    )
}

/// Guide step 1: the download is taken in and `--version` answers.
fn taken_in(setup: &Setup) -> Soloist {
    let mut soloist = soloist(setup);
    soloist
        .take_download(&setup.download, Instant::now())
        .unwrap();
    setup.runs.end_last(0);
    soloist.poll(Instant::now());
    soloist
}

/// Set up and paired, as after the four steps of the guide.
pub(crate) fn paired(setup: &Setup) -> Soloist {
    let mut soloist = taken_in(setup);
    soloist
        .save_key(Zeroizing::new(KEY.into()), Instant::now())
        .unwrap();
    setup.runs.end_last(0);
    soloist.poll(Instant::now());
    soloist.pair(Instant::now()).unwrap();
    setup.runs.end_last(0);
    soloist.poll(Instant::now());
    assert_eq!(soloist.state(), State::Stopped);
    assert!(soloist.is_set_up());
    soloist
}

pub(crate) enum Out {
    Text(String),
    Close,
}

/// How the fake Soloist signs in with its stored session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Login {
    /// Before anyone connects.
    Done,
    /// This long after Banana connected. Spotify's documentation: clients connect and get `auth_state`, and get
    /// another one with `logged_in: true` after the login.
    After(Duration),
    /// Never: the session is gone.
    Never,
}

/// A WebSocket server that follows Spotify's documentation of Soloist's API: `auth_state` on every connection, with a
/// `playback_state` snapshot after it once a user is signed in, and later an `auth_state` when that changes. Then
/// whatever the test sends. One made with [`playing_soloist`] also answers commands.
pub(crate) struct FakeSoloist {
    pub port: u16,
    pub commands: Arc<Mutex<Vec<String>>>,
    pub out: Sender<Out>,
}

pub(crate) fn fake_soloist(logged_in: bool) -> FakeSoloist {
    serve_soloist(if logged_in { Login::Done } else { Login::Never }, false)
}

/// A fake that carries out `activate`, `set_volume` and `play`: it says at once that it took the command, and what
/// changed comes after that, as documented.
pub(crate) fn playing_soloist(login: Login) -> FakeSoloist {
    serve_soloist(login, true)
}

fn serve_soloist(login: Login, answers: bool) -> FakeSoloist {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let commands = Arc::new(Mutex::new(Vec::new()));
    let (out, from_test) = mpsc::channel::<Out>();
    let heard = Arc::clone(&commands);
    let answer = out.clone();
    thread::spawn(move || serve(&listener, login, answers, &heard, &from_test, &answer));
    FakeSoloist {
        port,
        commands,
        out,
    }
}

pub(crate) fn auth_state(logged_in: bool) -> String {
    format!(
        r#"{{"type":"auth_state","logged_in":{logged_in},"is_active":false,"device_name":"Banana"}}"#
    )
}

/// A `playback_state` snapshot. An empty `uri` is no song, as documented.
pub(crate) fn snapshot(status: &str, uri: &str, is_active: bool) -> String {
    let kind = if uri.is_empty() { "" } else { "track" };
    format!(
        r#"{{"type":"playback_state","status":"{status}","audio_quality":{{"tier":"unknown","source_bit_depth":null}},"item":{{"uri":"{uri}","entity_type":"{kind}","decorations":{{}}}},"position":{{"position_ms":0,"timestamp_ms":1800000000000,"speed":0.0}},"volume":40,"is_active":{is_active},"available_actions":{{}}}}"#
    )
}

/// What Soloist sends for one command.
fn answers_to(command: &str) -> Vec<String> {
    let command: serde_json::Value = serde_json::from_str(command).unwrap();
    let name = command["command"].as_str().unwrap();
    let mut said = vec![format!(r#"{{"type":"command_result","command":"{name}"}}"#)];
    match (name, command["uri"].as_str()) {
        ("activate", _) => said.extend([
            // Only dispatched so far: a snapshot in between still says how things were.
            snapshot("idle", "", false),
            r#"{"type":"device_changed","is_active":true,"device_name":"Banana"}"#.into(),
        ]),
        ("play", Some(uri)) => said.extend([
            format!(
                r#"{{"type":"track_changed","item":{{"uri":"{uri}","entity_type":"track","decorations":{{"playback":{{"duration_ms":200000}}}}}}}}"#
            ),
            snapshot("buffering", uri, true),
            r#"{"type":"playback_changed","status":"playing"}"#.into(),
            snapshot("playing", uri, true),
        ]),
        _ => {}
    }
    said
}

fn serve(
    listener: &TcpListener,
    login: Login,
    answers: bool,
    heard: &Arc<Mutex<Vec<String>>>,
    from_test: &Receiver<Out>,
    answer: &Sender<Out>,
) {
    while let Ok(mut stream) = server::accept(listener) {
        let logged_in = login == Login::Done;
        if server::write_text(&mut stream, &auth_state(logged_in)).is_err() {
            continue;
        }
        if logged_in {
            let _ = server::write_text(&mut stream, &snapshot("idle", "", false));
        }
        if let Login::After(wait) = login {
            let answer = answer.clone();
            thread::spawn(move || {
                thread::sleep(wait);
                let _ = answer.send(Out::Text(auth_state(true)));
                let _ = answer.send(Out::Text(snapshot("idle", "", false)));
            });
        }
        let mut reader: TcpStream = stream.try_clone().unwrap();
        let heard = Arc::clone(heard);
        let answer = answer.clone();
        thread::spawn(move || {
            while let Ok(Some(text)) = server::read_text(&mut reader) {
                if answers {
                    for said in answers_to(&text) {
                        let _ = answer.send(Out::Text(said));
                    }
                }
                heard.lock().unwrap().push(text);
            }
        });
        loop {
            match from_test.recv() {
                Ok(Out::Text(text)) => {
                    let _ = server::write_text(&mut stream, &text);
                }
                Ok(Out::Close) => {
                    let _ = stream.shutdown(std::net::Shutdown::Both);
                    break;
                }
                Err(_) => return,
            }
        }
    }
}

pub(crate) fn write_port(setup: &Setup, port: u16) {
    let data = setup.dir.join("Soloist").join("data");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("ws.port"), format!("{port}\n")).unwrap();
}

/// Polls with real time until `done`, for at most `PATIENCE`.
pub(crate) fn poll_until(soloist: &mut Soloist, done: impl Fn(&Soloist) -> bool) {
    let until = Instant::now() + PATIENCE;
    while !done(soloist) {
        assert!(Instant::now() < until, "still {:?}", soloist.view());
        soloist.poll(Instant::now());
        thread::sleep(Duration::from_millis(5));
    }
}

/// Waits until the fake heard `count` commands.
pub(crate) fn heard(fake: &FakeSoloist, count: usize) -> Vec<String> {
    let until = Instant::now() + PATIENCE;
    loop {
        let commands = fake.commands.lock().unwrap().clone();
        if commands.len() >= count {
            return commands;
        }
        assert!(Instant::now() < until, "heard only {commands:?}");
        thread::sleep(Duration::from_millis(5));
    }
}

/// Starts a paired Soloist against a fresh fake and waits until it is ready.
pub(crate) fn start_ready(setup: &Setup, soloist: &mut Soloist) -> FakeSoloist {
    let fake = fake_soloist(true);
    soloist.start(Instant::now()).unwrap();
    write_port(setup, fake.port);
    poll_until(soloist, |s| s.state() == State::Ready);
    fake
}

/// A started, connected and signed-in Soloist with its fake.
pub(crate) fn ready(setup: &Setup) -> (Soloist, FakeSoloist) {
    let mut soloist = paired(setup);
    let fake = start_ready(setup, &mut soloist);
    (soloist, fake)
}

#[test]
fn a_soloist_that_never_says_whether_it_is_signed_in_is_given_up() {
    let setup = setup("no-auth");
    let mut soloist = paired(&setup);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    // Answers the handshake, then says nothing.
    let silent = thread::spawn(move || {
        let stream = server::accept(&listener).unwrap();
        thread::sleep(Duration::from_secs(1));
        drop(stream);
    });
    let start = Instant::now();
    soloist.start(start).unwrap();
    write_port(&setup, port);
    poll_until(&mut soloist, Soloist::connected_for_tests);
    assert_eq!(soloist.state(), State::Starting);
    soloist.poll(start + Duration::from_secs(31));
    assert_eq!(soloist.state(), State::NoWebSocket);
    silent.join().unwrap();
}

#[test]
fn nothing_is_set_up_at_first_and_soloist_is_wanted_by_default() {
    let setup = setup("first");
    let soloist = soloist(&setup);
    let view = soloist.view();
    assert_eq!(view.state, State::NotSetUp);
    assert!(view.use_soloist);
    assert!(!view.program && !view.key_saved && !view.paired);
    assert!(!soloist.is_ready());
    assert_eq!(setup.runs.count(), 0);
}

#[test]
fn the_download_is_taken_in_and_its_build_date_read() {
    let setup = setup("download");
    let mut soloist = soloist(&setup);
    soloist
        .take_download(&setup.download, Instant::now())
        .unwrap();
    let program = setup.dir.join("Soloist").join("program").join(PROGRAM);
    assert_eq!(std::fs::read(&program).unwrap(), SIGNED);
    assert_eq!(soloist.state(), State::Checking);
    assert_eq!(setup.runs.args(), ["--version"]);
    setup.runs.last().lock().unwrap().output = b"soloist 2.1.1 built 2026-12-20T10:00:00Z".to_vec();
    setup.runs.end_last(0);
    assert!(soloist.poll(Instant::now()));
    let view = soloist.view();
    assert_eq!(view.state, State::NotSetUp);
    assert!(view.program);
    assert_eq!(view.build_date.as_deref(), Some("2026-12-20"));
    assert!(view.days_left.is_some());
    // The bare program is not taken, and the one before stays.
    let exe = setup.dir.join("soloist.exe");
    std::fs::write(&exe, SIGNED).unwrap();
    assert_eq!(
        soloist.take_download(&exe, Instant::now()),
        Err(Problem::NotSoloist)
    );
    assert!(soloist.view().program);
    // A date followed by other than plain letters is read, or passed over, without a panic.
    assert_eq!(
        super::runner::build_date("2026\u{fffd}\u{fffd}\u{fffd}"),
        None
    );
    assert_eq!(
        super::runner::build_date("\u{fffd}2026-12-20\u{fffd}").as_deref(),
        Some("2026-12-20")
    );
}

/// A Mac that is slow to say who signed Soloist has not said that it was somebody else, and nothing is wrong with the key.
#[test]
fn a_check_that_takes_too_long_says_so_and_nothing_else() {
    let setup = setup("slow");
    let mut soloist = soloist(&setup);
    let now = Instant::now();
    let slow = setup.dir.join("slow.zip");
    std::fs::write(&slow, download(&[(PROGRAM, b"slow")])).unwrap();
    assert_eq!(soloist.take_download(&slow, now), Err(Problem::CheckSlow));
    assert!(!soloist.view().program);

    soloist.take_download(&setup.download, now).unwrap();
    setup.runs.last().lock().unwrap().exit = Some(0);
    soloist.poll(now);
    let answer = |soloist: &mut Soloist, exit| {
        setup.runs.last().lock().unwrap().exit = Some(exit);
        soloist.poll(now);
        soloist.view().problem
    };
    let slow = super::runner::SLOW_CHECK;
    soloist.save_key(Zeroizing::new(KEY.into()), now).unwrap();
    assert_eq!(answer(&mut soloist, slow), Some(Problem::CheckSlow));
    soloist.save_key(Zeroizing::new(KEY.into()), now).unwrap();
    assert_eq!(answer(&mut soloist, 0), None);
    soloist.pair(now).unwrap();
    assert_eq!(answer(&mut soloist, slow), Some(Problem::CheckSlow));
    assert!(soloist.view().key_saved);
    soloist.pair(now).unwrap();
    assert_eq!(answer(&mut soloist, 0), None);
    soloist.start(now).unwrap();
    assert_eq!(answer(&mut soloist, slow), Some(Problem::CheckSlow));
    assert!(soloist.view().paired);
}

/// The same when the Mac is slow before Banana opens a Soloist that it took in earlier: nothing opens, nothing is lost.
#[test]
fn a_check_that_takes_too_long_before_a_start_opens_nothing() {
    let setup = setup("slow-start");
    let mut soloist = paired(&setup);
    let program = setup.dir.join("Soloist").join("program").join(PROGRAM);
    std::fs::write(program, b"slow").unwrap();
    let (opened, now) = (setup.runs.count(), Instant::now());
    let key = Zeroizing::new(KEY.into());
    assert_eq!(soloist.save_key(key, now), Err(Problem::CheckSlow));
    assert_eq!(soloist.pair(now), Err(Problem::CheckSlow));
    assert_eq!(soloist.start(now), Err(Problem::CheckSlow));
    assert_eq!(soloist.view().problem, Some(Problem::CheckSlow));
    assert_eq!(setup.runs.count(), opened);
    assert!(soloist.is_set_up());
}

#[test]
fn only_soloist_signed_by_spotify_is_taken_in() {
    let setup = setup("signed");
    let mut soloist = soloist(&setup);
    let unsigned = setup.dir.join("unsigned.zip");
    std::fs::write(&unsigned, download(&[(PROGRAM, b"MZ someone else")])).unwrap();
    assert_eq!(
        soloist.take_download(&unsigned, Instant::now()),
        Err(Problem::NotSpotify)
    );
    let other = setup.dir.join("other.zip");
    std::fs::write(&other, download(&[("readme.txt", b"hi")])).unwrap();
    assert_eq!(
        soloist.take_download(&other, Instant::now()),
        Err(Problem::NotSoloist)
    );
    assert_eq!(
        soloist.take_download(&setup.dir.join("missing.zip"), Instant::now()),
        Err(Problem::NotFound)
    );
    let view = soloist.view();
    assert!(!view.program);
    assert_eq!(view.problem, Some(Problem::NotFound));
    assert!(
        !setup
            .dir
            .join("Soloist")
            .join("program")
            .join(PROGRAM)
            .exists()
    );
    assert_eq!(setup.runs.count(), 0);
}

/// The folders for Soloist on a Mac, which are only the user's.
#[cfg(target_os = "macos")]
mod mac_folders {
    use super::*;
    use crate::addons::mac_data::tests::{add_list, has_list, lock, take_lock_off};
    use std::fs::{self, Permissions};
    use std::os::unix::fs::{PermissionsExt, symlink};

    fn open_to_all(folder: &Path) {
        fs::set_permissions(folder, Permissions::from_mode(0o755)).unwrap();
    }

    fn mode(folder: &Path) -> u32 {
        fs::metadata(folder).unwrap().permissions().mode() & 0o777
    }

    /// The names in `folder`, in order.
    fn names(folder: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn only_the_user_can_open_the_folders_also_when_they_were_there_before() {
        let setup = setup("private");
        let mut soloist = soloist(&setup);
        let folder = setup.dir.join("Soloist");
        let folders = [folder.clone(), folder.join("program")];
        for what in ["new", "there before"] {
            soloist
                .take_download(&setup.download, Instant::now())
                .unwrap();
            for folder in &folders {
                assert_eq!(mode(folder), 0o700, "{what}: {folder:?}");
                open_to_all(folder);
            }
        }
    }

    /// Puts a link at `place` that leads to a folder of somebody else, and has Banana take in a download.
    fn a_link_is_refused(setup: &Setup, place: &Path) {
        // It has the names that Banana would close, delete or write, one level down as well.
        let theirs = setup.dir.join("theirs");
        let inner = theirs.join("program");
        fs::create_dir_all(&inner).unwrap();
        for folder in [&theirs, &inner] {
            fs::write(folder.join("soloist.new"), "theirs").unwrap();
            open_to_all(folder);
        }
        symlink(&theirs, place).unwrap();

        let refused = soloist(setup).take_download(&setup.download, Instant::now());
        assert_eq!(refused, Err(Problem::StartFailed));
        assert_eq!(setup.runs.count(), 0);
        assert_eq!(fs::read_link(place).unwrap(), theirs);
        assert_eq!(names(&theirs), ["program", "soloist.new"]);
        assert_eq!(names(&inner), ["soloist.new"]);
        for folder in [&theirs, &inner] {
            assert_eq!(mode(folder), 0o755, "{folder:?}");
            let file = folder.join("soloist.new");
            assert_eq!(fs::read_to_string(file).unwrap(), "theirs");
        }
    }

    #[test]
    fn a_link_in_place_of_the_folder_is_refused_and_what_it_leads_to_stays() {
        let setup = setup("link");
        a_link_is_refused(&setup, &setup.dir.join("Soloist"));
    }

    #[test]
    fn a_link_in_place_of_the_folder_of_the_program_is_refused_before_anything_changes() {
        let setup = setup("link-program");
        let folder = setup.dir.join("Soloist");
        fs::create_dir(&folder).unwrap();
        open_to_all(&folder);
        a_link_is_refused(&setup, &folder.join("program"));
        assert_eq!(names(&folder), ["program"]);
        assert_eq!(mode(&folder), 0o755);
    }

    #[test]
    fn a_file_in_place_of_a_folder_is_refused_before_anything_changes() {
        let setup = setup("file");
        let folder = setup.dir.join("Soloist");
        fs::create_dir(&folder).unwrap();
        open_to_all(&folder);
        fs::write(folder.join("program"), "a file").unwrap();
        let refused = soloist(&setup).take_download(&setup.download, Instant::now());
        assert_eq!(refused, Err(Problem::StartFailed));
        assert_eq!(names(&folder), ["program"]);
        assert_eq!(fs::read(folder.join("program")).unwrap(), b"a file");
        assert_eq!(mode(&folder), 0o755);
    }

    /// The four folders, each of which somebody can put a link in the place of.
    const PLACES: [&str; 4] = [
        "Soloist",
        "Soloist/program",
        "Soloist/data",
        "Soloist/cache",
    ];

    /// Puts a link at `place`, also when something is there, and gives the folder of somebody else that it leads to. That
    /// one has a program that would start, and the names that Banana would write or delete, one level down as well.
    fn linked(setup: &Setup, place: &Path) -> PathBuf {
        let theirs = setup.dir.join("theirs");
        let inner = theirs.join("program");
        fs::create_dir_all(&inner).unwrap();
        for folder in [&theirs, &inner] {
            fs::write(folder.join(PROGRAM), SIGNED).unwrap();
            for name in ["soloist.json", "soloist.json.tmp", "ws.port", "ws.addr"] {
                fs::write(folder.join(name), "theirs").unwrap();
            }
            open_to_all(folder);
        }
        if place.exists() {
            fs::rename(place, setup.dir.join("before")).unwrap();
        }
        symlink(&theirs, place).unwrap();
        theirs
    }

    /// Everything in `folder`, with its permissions and what each file holds.
    fn all_of(folder: &Path) -> Vec<(PathBuf, u32, Vec<u8>)> {
        let mut all = vec![(folder.to_owned(), mode(folder), Vec::new())];
        for name in names(folder) {
            let path = folder.join(name);
            if path.is_dir() {
                all.extend(all_of(&path));
            } else {
                all.push((path.clone(), mode(&path), fs::read(&path).unwrap()));
            }
        }
        all
    }

    #[test]
    fn a_link_in_place_of_the_new_settings_goes_and_what_it_leads_to_stays() {
        let setup = setup("link-settings");
        let folder = setup.dir.join("Soloist");
        fs::create_dir(&folder).unwrap();
        let theirs = setup.dir.join("theirs");
        fs::write(&theirs, "theirs").unwrap();
        let link = || symlink(&theirs, folder.join("soloist.json.tmp")).unwrap();
        let saved = |what: &str| {
            assert_eq!(fs::read(&theirs).unwrap(), b"theirs", "{what}");
            assert_eq!(names(&folder), ["program", "soloist.json"], "{what}");
            let file = folder.join("soloist.json");
            assert!(fs::symlink_metadata(&file).unwrap().is_file(), "{what}");
            assert_eq!(mode(&file), 0o600, "{what}");
            super::soloist(&setup).view()
        };
        let mut soloist = soloist(&setup);

        link();
        soloist
            .take_download(&setup.download, Instant::now())
            .unwrap();
        assert!(saved("a download").program);

        link();
        soloist.set_use(false);
        assert!(!saved("the choice").use_soloist);
    }

    #[test]
    fn with_a_link_in_place_of_a_folder_nothing_starts_and_what_it_leads_to_stays() {
        for place in PLACES {
            let setup = setup(&format!("links-{}", place.replace('/', "-")));
            let mut soloist = paired(&setup);
            let link = setup.dir.join(place);
            let theirs = linked(&setup, &link);
            let (before, runs) = (all_of(&theirs), setup.runs.count());
            let stays = |what: &str| {
                assert_eq!(all_of(&theirs), before, "{place}: {what}");
                assert_eq!(fs::read_link(&link).unwrap(), theirs, "{place}: {what}");
                assert_eq!(setup.runs.count(), runs, "{place}: {what}");
            };
            let refused = Err(Problem::StartFailed);
            let now = Instant::now();

            assert_eq!(soloist.start(now), refused, "{place}");
            stays("a start");
            assert_eq!(soloist.state(), State::Stopped, "{place}");
            assert_eq!(soloist.pair(now), refused, "{place}");
            stays("a pairing");
            let key = Zeroizing::new(KEY.into());
            assert_eq!(soloist.save_key(key, now), refused, "{place}");
            stays("a key");
            let download = soloist.take_download(&setup.download, now);
            assert_eq!(download, refused, "{place}");
            stays("a download");
            soloist.set_use(false);
            stays("the choice");
            assert!(!soloist.wanted(), "{place}");
        }
    }

    type Start = fn(&mut Soloist, &Setup) -> Result<(), Problem>;

    /// Every way to start the program, by name.
    fn starts() -> [(&'static str, Start); 4] {
        [
            ("a start", |soloist, _| soloist.start(Instant::now())),
            ("a pairing", |soloist, _| soloist.pair(Instant::now())),
            ("a key", |soloist, _| {
                soloist.save_key(Zeroizing::new(KEY.into()), Instant::now())
            }),
            ("a download", |soloist, setup| {
                soloist.take_download(&setup.download, Instant::now())
            }),
        ]
    }

    #[test]
    fn before_each_start_the_folders_are_closed_and_lose_their_access_lists() {
        let setup = setup("lists");
        let mut soloist = paired(&setup);
        let folder = setup.dir.join("Soloist");
        let folders = [folder.clone(), folder.join("program")];
        let closed_by = |what: &str, start: &mut dyn FnMut()| {
            for folder in &folders {
                open_to_all(folder);
                add_list(folder);
            }
            let runs = setup.runs.count();
            start();
            assert_eq!(setup.runs.count(), runs + 1, "{what}");
            for folder in &folders {
                assert!(!has_list(folder), "{what}: {folder:?}");
                assert_eq!(mode(folder), 0o700, "{what}: {folder:?}");
            }
        };
        for (what, start) in starts() {
            closed_by(what, &mut || start(&mut soloist, &setup).unwrap());
            soloist.stop();
        }
        // Once more after it ended by itself.
        soloist.start(Instant::now()).unwrap();
        setup.runs.end_last(1);
        soloist.poll(Instant::now());
        assert!(soloist.went_wrong());
        closed_by("a start after a crash", &mut || {
            soloist.start(Instant::now()).unwrap();
        });
    }

    #[test]
    fn a_download_that_is_refused_has_closed_the_folders_before_it_was_checked() {
        let setup = setup("list-refused");
        let mut soloist = paired(&setup);
        let folder = setup.dir.join("Soloist");
        let folders = [folder.clone(), folder.join("program")];
        for folder in &folders {
            add_list(folder);
        }
        let runs = setup.runs.count();
        fs::write(&setup.download, download(&[(PROGRAM, b"MZ of somebody")])).unwrap();
        let refused = soloist.take_download(&setup.download, Instant::now());
        assert_eq!(refused, Err(Problem::NotSpotify));
        assert_eq!(setup.runs.count(), runs);
        assert_eq!(folders.map(|folder| has_list(&folder)), [false; 2]);
    }

    #[test]
    fn nothing_starts_while_a_folder_cannot_be_closed() {
        for place in ["Soloist", "Soloist/program"] {
            let setup = setup(&format!("open-{}", place.replace('/', "-")));
            let mut soloist = paired(&setup);
            let folder = setup.dir.join(place);
            add_list(&folder);
            lock(&folder);
            let runs = setup.runs.count();
            let refused = starts().map(|(what, start)| (what, start(&mut soloist, &setup)));
            let list = has_list(&folder);
            take_lock_off(&folder);
            for (what, refused) in refused {
                assert_eq!(refused, Err(Problem::StartFailed), "{place}: {what}");
            }
            assert!(list, "{place}");
            assert_eq!(setup.runs.count(), runs, "{place}");
            // It starts again once the folder can be closed.
            soloist.start(Instant::now()).unwrap();
            assert!(!has_list(&folder), "{place}");
        }
    }

    #[test]
    fn what_a_link_in_place_of_a_folder_leads_to_keeps_its_access_list() {
        for place in PLACES {
            let setup = setup(&format!("list-{}", place.replace('/', "-")));
            let mut soloist = paired(&setup);
            let theirs = linked(&setup, &setup.dir.join(place));
            for folder in [&theirs, &theirs.join("program")] {
                add_list(folder);
            }
            for (what, start) in starts() {
                let refused = start(&mut soloist, &setup);
                assert_eq!(refused, Err(Problem::StartFailed), "{place}: {what}");
            }
            for folder in [&theirs, &theirs.join("program")] {
                assert!(has_list(folder), "{place}: {folder:?}");
                assert_eq!(mode(folder), 0o755, "{place}: {folder:?}");
            }
        }
    }

    #[test]
    fn remove_deletes_a_link_in_place_of_a_folder_and_not_what_it_leads_to() {
        for place in PLACES {
            let setup = setup(&format!("unlink-{}", place.replace('/', "-")));
            let mut soloist = paired(&setup);
            let theirs = linked(&setup, &setup.dir.join(place));
            fs::create_dir(theirs.join("data")).unwrap();
            fs::write(theirs.join("data").join("key"), "theirs").unwrap();
            let before = all_of(&theirs);
            soloist.remove().unwrap();
            assert_eq!(all_of(&theirs), before, "{place}");
            let left = fs::symlink_metadata(setup.dir.join("Soloist"));
            assert_eq!(left.unwrap_err().kind(), io::ErrorKind::NotFound, "{place}");
            assert_eq!(soloist.state(), State::NotSetUp, "{place}");
        }
    }

    #[test]
    fn remove_keeps_the_choice_in_a_folder_of_its_own_where_a_link_was() {
        let setup = setup("unlink-choice");
        let mut soloist = paired(&setup);
        soloist.set_use(false);
        let folder = setup.dir.join("Soloist");
        let theirs = linked(&setup, &folder);
        let before = all_of(&theirs);
        soloist.remove().unwrap();
        assert_eq!(all_of(&theirs), before);
        assert!(fs::symlink_metadata(&folder).unwrap().is_dir());
        assert_eq!(names(&folder), ["soloist.json"]);
        assert!(!super::soloist(&setup).view().use_soloist);
    }
}

#[test]
fn the_key_goes_to_standard_input_only() {
    let setup = setup("key");
    let mut soloist = taken_in(&setup);
    for bad in ["", "has space", "tab\tkey", "\u{e9}", &"x".repeat(4097)] {
        assert_eq!(
            soloist.save_key(Zeroizing::new(bad.into()), Instant::now()),
            Err(Problem::KeyInvalid)
        );
    }
    let before = setup.runs.count();
    soloist
        .save_key(Zeroizing::new(KEY.into()), Instant::now())
        .unwrap();
    assert_eq!(setup.runs.count(), before + 1);
    assert_eq!(soloist.state(), State::SavingKey);
    let data = setup.dir.join("Soloist").join("data");
    assert_eq!(
        setup.runs.args(),
        ["setup-api-key", "--data-dir", &data.to_string_lossy()]
    );
    assert_eq!(
        setup.runs.last().lock().unwrap().stdin,
        format!("{KEY}\n").as_bytes()
    );
    setup.runs.end_last(0);
    assert!(soloist.poll(Instant::now()));
    assert_eq!(soloist.state(), State::NotPaired);
    assert!(soloist.view().key_saved);
    // The key is nowhere but in the input it was written to.
    let saved = std::fs::read_to_string(setup.dir.join("Soloist").join("soloist.json")).unwrap();
    assert!(!saved.contains(KEY));
    assert!(!format!("{soloist:?}").contains(KEY));
    assert!(
        !serde_json::to_string(&soloist.view())
            .unwrap()
            .contains(KEY)
    );
    for run in setup.runs.0.lock().unwrap().iter() {
        assert!(!run.lock().unwrap().args.iter().any(|arg| arg.contains(KEY)));
    }
}

#[test]
fn a_key_that_was_not_saved_says_so() {
    let setup = setup("key-failed");
    let mut soloist = taken_in(&setup);
    soloist
        .save_key(Zeroizing::new(KEY.into()), Instant::now())
        .unwrap();
    setup.runs.end_last(1);
    soloist.poll(Instant::now());
    assert_eq!(soloist.view().problem, Some(Problem::KeyNotSaved));
    assert_eq!(soloist.state(), State::NotSetUp);
    // One that hangs is stopped.
    let start = Instant::now();
    soloist.save_key(Zeroizing::new(KEY.into()), start).unwrap();
    soloist.poll(start + Duration::from_secs(31));
    assert!(setup.runs.last().lock().unwrap().killed);
    assert_eq!(soloist.view().problem, Some(Problem::KeyNotSaved));
}

#[test]
fn pairing_names_banana_and_ends_paired() {
    let setup = setup("pair");
    let mut soloist = taken_in(&setup);
    soloist
        .save_key(Zeroizing::new(KEY.into()), Instant::now())
        .unwrap();
    setup.runs.end_last(0);
    soloist.poll(Instant::now());
    soloist.pair(Instant::now()).unwrap();
    assert_eq!(soloist.state(), State::Pairing);
    let pair = setup.runs.args();
    assert_eq!(&pair[..2], ["--device-name", "Banana"]);
    assert_eq!(pair.last().map(String::as_str), Some("--pair"));
    setup.runs.end_last(0);
    soloist.poll(Instant::now());
    assert!(soloist.view().paired);
    assert_eq!(soloist.state(), State::Stopped);
    soloist.start(Instant::now()).unwrap();
    assert_eq!(soloist.state(), State::Starting);
    let start = setup.runs.args();
    let at = start.iter().position(|a| a == "--ws").unwrap();
    assert_eq!(start[at + 1], "127.0.0.1:0");
    assert!(start.windows(2).any(|w| w == ["--initial-volume", "40"]));
}

#[test]
fn a_pairing_that_fails_or_finds_an_old_build_says_so() {
    let setup = setup("pair-failed");
    let mut soloist = taken_in(&setup);
    soloist
        .save_key(Zeroizing::new(KEY.into()), Instant::now())
        .unwrap();
    setup.runs.end_last(0);
    soloist.poll(Instant::now());
    soloist.pair(Instant::now()).unwrap();
    setup.runs.end_last(1);
    soloist.poll(Instant::now());
    assert_eq!(soloist.state(), State::NotPaired);
    assert_eq!(soloist.view().problem, Some(Problem::PairFailed));
    let start = Instant::now();
    soloist.pair(start).unwrap();
    soloist.poll(start + Duration::from_secs(11 * 60));
    assert!(setup.runs.last().lock().unwrap().killed);
    assert_eq!(soloist.view().problem, Some(Problem::PairFailed));
    soloist.pair(Instant::now()).unwrap();
    setup.runs.end_last(EXPIRED_EXIT);
    soloist.poll(Instant::now());
    assert_eq!(soloist.state(), State::Expired);
}

#[test]
fn a_started_soloist_becomes_ready_and_carries_commands_and_events() {
    let setup = setup("ready");
    let (mut soloist, fake) = ready(&setup);
    assert!(soloist.is_ready());
    assert!(soloist.send(&Command::Activate));
    fake.out
        .send(Out::Text(
            r#"{"type":"playback_changed","status":"paused"}"#.into(),
        ))
        .unwrap();
    // The snapshot that comes with the connection is first.
    let mut events = Vec::new();
    while events.len() < 2 {
        poll_until(&mut soloist, |s| !s.events_is_empty_for_tests());
        events.extend(soloist.take_events());
    }
    assert!(matches!(
        events[..],
        [
            Event::State {
                status: Status::Idle,
                item: None,
                is_active: Some(false),
                ..
            },
            Event::PlaybackChanged(Status::Paused)
        ]
    ));
    assert_eq!(heard(&fake, 1)[0], Command::Activate.to_json());
}

#[test]
fn a_login_that_comes_after_the_connection_is_waited_for() {
    let setup = setup("late-login");
    let mut soloist = paired(&setup);
    let fake = playing_soloist(Login::After(Duration::from_millis(300)));
    soloist.start(Instant::now()).unwrap();
    write_port(&setup, fake.port);
    poll_until(&mut soloist, |s| s.state() != State::Starting);
    assert_eq!(soloist.state(), State::Ready);
    assert!(soloist.view().paired, "the pairing is kept");
}

#[test]
fn a_session_that_is_gone_asks_for_pairing_again_after_two_starts() {
    let setup = setup("logged-out");
    let mut soloist = paired(&setup);
    let starts_without_a_login = |soloist: &mut Soloist| {
        let fake = fake_soloist(false);
        let start = Instant::now();
        soloist.start(start).unwrap();
        write_port(&setup, fake.port);
        poll_until(soloist, Soloist::signed_out_for_tests);
        assert_eq!(soloist.state(), State::Starting, "it may still sign in");
        soloist.poll(start + Duration::from_secs(31));
        assert!(setup.runs.last().lock().unwrap().killed);
    };
    // Once can be a PC without internet.
    starts_without_a_login(&mut soloist);
    assert_eq!(soloist.state(), State::Stopped);
    assert_eq!(soloist.view().problem, Some(Problem::StartFailed));
    assert!(soloist.view().paired);
    // Also counted when Banana was closed in between.
    let mut soloist = self::soloist(&setup);
    starts_without_a_login(&mut soloist);
    assert_eq!(soloist.state(), State::NotPaired);
    assert!(!soloist.view().paired);
}

#[test]
fn a_logout_while_it_runs_asks_for_pairing_and_a_replaced_session_does_not() {
    let setup = setup("logout");
    let (mut soloist, fake) = ready(&setup);
    let say = |text: String| fake.out.send(Out::Text(text)).unwrap();
    say(auth_state(false));
    poll_until(&mut soloist, |s| s.state() == State::Starting);
    say(auth_state(true));
    poll_until(&mut soloist, |s| s.state() == State::Ready);
    assert!(soloist.view().paired);
    say(auth_state(false));
    poll_until(&mut soloist, |s| s.state() == State::Starting);
    soloist.poll(Instant::now() + Duration::from_secs(11));
    assert_eq!(soloist.state(), State::NotPaired);
}

#[test]
fn soloist_without_its_websocket_is_stopped() {
    let setup = setup("no-port");
    let mut soloist = paired(&setup);
    let start = Instant::now();
    soloist.start(start).unwrap();
    soloist.poll(start + Duration::from_secs(5));
    assert_eq!(soloist.state(), State::Starting);
    soloist.poll(start + Duration::from_secs(16));
    assert_eq!(soloist.state(), State::NoWebSocket);
    assert!(setup.runs.last().lock().unwrap().killed);
    assert!(!soloist.is_ready());
}

#[test]
fn an_old_port_file_is_not_used() {
    let setup = setup("stale-port");
    let mut soloist = paired(&setup);
    write_port(&setup, 1);
    soloist.start(Instant::now()).unwrap();
    assert!(
        !setup
            .dir
            .join("Soloist")
            .join("data")
            .join("ws.port")
            .exists()
    );
}

#[test]
fn a_lost_connection_is_made_again_once() {
    let setup = setup("reconnect");
    let (mut soloist, fake) = ready(&setup);
    fake.out.send(Out::Close).unwrap();
    poll_until(&mut soloist, |s| s.reconnected_for_tests());
    poll_until(&mut soloist, |s| {
        s.state() == State::Ready && s.connected_for_tests()
    });
    fake.out.send(Out::Close).unwrap();
    poll_until(&mut soloist, |s| s.state() == State::NoWebSocket);
    assert!(setup.runs.last().lock().unwrap().killed);
}

#[test]
fn soloist_that_ends_shows_why() {
    let setup = setup("ended");
    let (mut soloist, _fake) = ready(&setup);
    setup.runs.end_last(EXPIRED_EXIT);
    soloist.poll(Instant::now());
    assert_eq!(soloist.state(), State::Expired);
    assert!(!soloist.is_ready());

    let _fake = start_ready(&setup, &mut soloist);
    setup.runs.end_last(1);
    soloist.poll(Instant::now());
    assert_eq!(soloist.state(), State::Stopped);
    assert_eq!(soloist.view().problem, Some(Problem::Ended));
}

#[test]
fn turning_soloist_off_stops_it_and_is_remembered() {
    let setup = setup("off");
    let (mut soloist, _fake) = ready(&setup);
    soloist.set_use(false);
    assert!(setup.runs.last().lock().unwrap().killed);
    assert!(!soloist.wanted());
    let again = self::soloist(&setup);
    assert!(!again.view().use_soloist);
    assert!(again.view().paired);
}

#[test]
fn remove_deletes_the_program_key_and_session_and_keeps_the_choice() {
    let setup = setup("remove");
    let (mut soloist, _fake) = ready(&setup);
    soloist.set_use(false);
    soloist.remove().unwrap();
    assert_eq!(soloist.state(), State::NotSetUp);
    assert!(!setup.dir.join("Soloist").join("data").exists());
    assert!(!setup.dir.join("Soloist").join("program").exists());
    let view = self::soloist(&setup).view();
    assert!(!view.program && !view.key_saved && !view.paired && !view.use_soloist);
}

/// On a Mac, ending a program also waits until macOS has checked it, which has to come before its file goes away.
#[test]
fn remove_deletes_the_program_only_after_it_has_ended_it() {
    let setup = setup("remove-order");
    let mut soloist = soloist(&setup);
    soloist
        .take_download(&setup.download, Instant::now())
        .unwrap();
    assert_eq!(soloist.state(), State::Checking);
    soloist.remove().unwrap();
    let version = setup.runs.last();
    let version = version.lock().unwrap();
    assert!(version.killed && version.there_when_killed);
    assert!(!version.exe.exists());
}

#[cfg(windows)]
#[test]
fn a_remove_that_fails_says_so_and_can_be_done_again() {
    use std::os::windows::fs::OpenOptionsExt;
    let setup = setup("remove-held");
    let (mut soloist, _fake) = ready(&setup);
    let data = setup.dir.join("Soloist").join("data");
    std::fs::create_dir_all(&data).unwrap();
    let file = data.join("held");
    std::fs::write(&file, b"made up").unwrap();
    // No sharing at all, as a program that still has the file open would hold it.
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&file)
        .unwrap();
    assert!(soloist.remove().is_err());
    let view = soloist.view();
    assert_eq!(view.problem, Some(Problem::RemoveFailed));
    assert!(view.program && view.key_saved && view.paired);
    assert!(self::soloist(&setup).view().key_saved);
    drop(held);
    soloist.remove().unwrap();
    assert_eq!(soloist.view().problem, None);
    assert!(!data.exists());
}
