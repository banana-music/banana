//! Soloist's launcher on a Mac with real programs: a keeper, and in the place of Soloist `mac_soloist/stand_in.c`, which these
//! tests build and sign themselves. Nothing here needs Spotify's program, an account or the internet.
#![cfg(target_os = "macos")]

use banana_desktop::addons::mac_keeper;
use banana_desktop::soloist::mac_launch::{
    self, CHECK_LIMIT, FIRST_OPENING_LIMIT, KeeperLauncher, REQUIREMENT, Request, SLOW_EXIT,
};
use banana_desktop::soloist::runner::SLOW_CHECK;
use banana_desktop::soloist::{LaunchError, Launcher, Problem, Process, Soloist, State};
use std::{
    env,
    ffi::OsString,
    fs::{self, Permissions},
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, Write},
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::{self, Child, Command, Output, Stdio},
    sync::LazyLock,
    thread,
    time::{Duration, Instant},
};

/// Banana's own program, whose keeper opens only what Spotify signed.
const BANANA: &str = env!("CARGO_BIN_EXE_banana");
/// The name in the signature of the stand-in, and a requirement that only it meets.
const NAME: &str = "com.banana.stand-in";
const OURS: &str = r#"identifier "com.banana.stand-in""#;
/// How long a test waits for something that must happen, on a Mac with much else to do.
const PATIENCE: Duration = Duration::from_secs(60);
/// Tells this file, started again by a test, what it is for: a keeper, or a Banana with the folder of that test.
const FOR_TEST: &str = "BANANA_MAC_SOLOIST_TEST";
/// The exit code of the tests' keeper when it opened nothing because Banana wanted the end first. Banana's own gives 1.
const OPENED_NOTHING: i32 = 70;

/// The folder of the two programs that every test opens: the signed stand-in, and the keeper, which is this file. macOS checks
/// each new program the first time it opens. When the file goes away meanwhile, the service that checks can crash, and after
/// some of those crashes nothing opens on that Mac. So no test deletes these two, and the next run opens the same ones.
static PROGRAMS: LazyLock<PathBuf> = LazyLock::new(|| {
    let this = env::current_exe().unwrap();
    // Named after all that they are made from.
    let mut made_from = DefaultHasher::new();
    this.hash(&mut made_from);
    include_str!("mac_soloist.rs").hash(&mut made_from);
    include_str!("mac_soloist/stand_in.c").hash(&mut made_from);
    // Cargo's folder for tests, so that nothing piles up among the temporary files of the user.
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("mac_soloist-{:016x}", made_from.finish()));
    if !folder.exists() {
        let unfinished = folder.with_extension(process::id().to_string());
        fs::create_dir_all(&unfinished).unwrap();
        fs::set_permissions(&unfinished, Permissions::from_mode(0o700)).unwrap();
        let stand_in = unfinished.join("soloist");
        let source = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/mac_soloist/stand_in.c");
        done(
            Command::new("/usr/bin/cc")
                .arg("-o")
                .arg(&stand_in)
                .arg(source),
        );
        sign(&stand_in, NAME);
        // A keeper has to be a program without arguments of its own. This one finds what a test wants it to do first in the
        // folder of that test, which has a link to it.
        let keeper = unfinished.join("keeper");
        let script = format!(
            "#!/bin/sh\ncd \"${{0%/*}}\" && . ./first\n{FOR_TEST}=keeper exec '{}' --exact this_file_as_a_keeper --nocapture\n",
            this.display()
        );
        fs::write(&keeper, script).unwrap();
        fs::set_permissions(&keeper, Permissions::from_mode(0o700)).unwrap();
        // It replaces nothing: when another run was first, that one's programs are as good.
        let _ = fs::rename(&unfinished, &folder);
    }
    fs::canonicalize(folder).unwrap()
});

static STAND_IN: LazyLock<PathBuf> = LazyLock::new(|| PROGRAMS.join("soloist"));

fn run(command: &mut Command) -> Output {
    let _guard = banana_win32::spawn_guard();
    command.stdin(Stdio::null()).output().unwrap()
}

fn done(command: &mut Command) {
    let output = run(command);
    assert!(output.status.success(), "{output:?}");
}

/// Signs `program` with no certificate, as anybody can, under any name.
fn sign(program: &Path, name: &str) {
    done(
        Command::new("/usr/bin/codesign")
            .args(["--force", "--sign", "-", "--identifier", name])
            .arg(program),
    );
}

/// The folder of one test, as its real path.
struct World(PathBuf);

impl World {
    fn new(name: &str) -> Self {
        Self::with_keeper(name, ":")
    }

    /// `first` is what the keeper of the tests does before it becomes one.
    fn with_keeper(name: &str, first: &str) -> Self {
        // With a space, as `Application Support` has one.
        let folder = env::temp_dir().join(format!("banana mac-soloist-{}-{name}", process::id()));
        fs::create_dir(&folder).unwrap();
        fs::set_permissions(&folder, Permissions::from_mode(0o700)).unwrap();
        let world = Self(fs::canonicalize(folder).unwrap());
        // Only a link: the program stays when this folder goes.
        symlink(PROGRAMS.join("keeper"), world.keeper()).unwrap();
        fs::write(world.0.join("first"), first).unwrap();
        world
    }

    fn keeper(&self) -> PathBuf {
        self.0.join("keeper")
    }

    /// Where the stand-in writes about itself.
    fn about(&self) -> PathBuf {
        self.0.join("about")
    }

    /// A launcher for what these tests signed.
    fn launcher(&self) -> KeeperLauncher {
        KeeperLauncher {
            banana: self.keeper(),
            requirement: OURS,
            limit: CHECK_LIMIT,
        }
    }

    fn args(&self, what: &str) -> Vec<OsString> {
        vec![what.into(), self.about().into_os_string()]
    }

    fn open(&self, what: &str) -> Box<dyn Process> {
        self.launcher()
            .launch(&STAND_IN, &self.args(what), false)
            .unwrap()
    }

    /// What the stand-in wrote, once it has.
    fn read(&self) -> String {
        wait_until("the stand-in wrote", || self.about().exists());
        fs::read_to_string(self.about()).unwrap()
    }

    fn numbers(&self) -> (u32, u32) {
        let about = self.read();
        let number = |name: &str| said(&about, name)[0].parse().unwrap();
        (number("number"), number("parent"))
    }
}

impl Drop for World {
    fn drop(&mut self) {
        // After a test that failed, macOS may still check a program in here.
        if !thread::panicking() {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

fn said<'a>(about: &'a str, name: &str) -> Vec<&'a str> {
    about
        .lines()
        .filter_map(|line| line.strip_prefix(name)?.strip_prefix('='))
        .collect()
}

#[track_caller]
fn wait_until(what: &str, mut is_so: impl FnMut() -> bool) {
    let until = Instant::now() + PATIENCE;
    while !is_so() {
        assert!(Instant::now() < until, "not so in time: {what}");
        thread::sleep(Duration::from_millis(5));
    }
}

fn exit_code(process: &mut dyn Process) -> i32 {
    let mut code = None;
    wait_until("it ended", || {
        code = process.try_wait();
        code.is_some()
    });
    code.unwrap()
}

/// Whether process `number` still runs. One that has ended stays in the list as `Z` until its parent asks how it went.
fn runs(number: u32) -> bool {
    let listed = run(Command::new("/bin/ps").args(["-o", "stat=", "-p", &number.to_string()]));
    let state = String::from_utf8(listed.stdout).unwrap();
    !state.trim().is_empty() && !state.starts_with('Z')
}

/// Not a test: the keeper of the tests, which is Banana's own but for the signature it asks for.
#[test]
fn this_file_as_a_keeper() {
    if env::var_os(FOR_TEST).is_some_and(|what| what == "keeper") {
        // One that has no time for its check when the test left this file.
        let slow = env::var_os("BANANA_MAC_SOLOIST_SLOW").is_some();
        let limit = if slow { Duration::ZERO } else { CHECK_LIMIT };
        process::exit(match mac_launch::keep(OURS, limit) {
            Ok(code) => code.into(),
            Err(error) if error.kind() == io::ErrorKind::BrokenPipe => OPENED_NOTHING,
            Err(_) => 1,
        });
    }
}

/// Not a test: a Banana that opens the stand-in for a test, and then does nothing.
#[test]
fn this_file_as_a_banana() {
    let Some(folder) = env::var_os(FOR_TEST).filter(|what| what != "keeper") else {
        return;
    };
    let world = std::mem::ManuallyDrop::new(World(folder.into()));
    let program = env::var_os("BANANA_MAC_SOLOIST_PROGRAM").unwrap();
    let _soloist = world
        .launcher()
        .launch(Path::new(&program), &world.args("stay"), false)
        .unwrap();
    thread::sleep(PATIENCE * 2);
}

#[test]
fn soloist_gets_its_arguments_and_little_else() {
    let world = World::new("little");
    let mut soloist = world.open("look");
    assert_eq!(exit_code(&mut *soloist), 0);
    let about = world.read();
    let file = world.about().display().to_string();
    assert_eq!(said(&about, "argument"), ["look", &file]);
    assert_eq!(said(&about, "file"), ["0", "1", "2"]);
    assert_eq!(said(&about, "folder"), ["/"]);
    let mut names: Vec<_> = said(&about, "environment")
        .iter()
        .map(|line| line.split('=').next().unwrap())
        // macOS puts this one into every program itself.
        .filter(|name| *name != "__CF_USER_TEXT_ENCODING")
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["HOME", "TMPDIR"]);
}

#[test]
fn the_key_reaches_soloist_on_its_standard_input_and_nowhere_else() {
    let world = World::new("key");
    let mut soloist = world.open("read");
    let mut stdin = soloist.take_stdin().unwrap();
    assert!(soloist.take_stdin().is_none());
    stdin.write_all(b"sk-Secret-Key-123\n").unwrap();
    drop(stdin);
    // It only gets there once its input has ended.
    let about = world.read();
    assert_eq!(said(&about, "input"), ["sk-Secret-Key-123"]);
    assert_eq!(about.matches("sk-Secret-Key-123").count(), 1);
    assert_eq!(exit_code(&mut *soloist), 0);
}

#[test]
fn the_exit_code_of_soloist_arrives_and_only_the_version_is_read() {
    let world = World::new("codes");
    // 10 is a build that is too old.
    for code in [0, 10, 3] {
        let mut args = world.args("end");
        args.push(code.to_string().into());
        let mut soloist = world.launcher().launch(&STAND_IN, &args, false).unwrap();
        assert_eq!(exit_code(&mut *soloist), code);
        assert_eq!(soloist.try_wait(), Some(code));
    }
    let mut version = world
        .launcher()
        .launch(&STAND_IN, &["--version".into()], true)
        .unwrap();
    assert_eq!(exit_code(&mut *version), 0);
    let output = String::from_utf8(Process::output(&mut *version)).unwrap();
    assert!(output.contains("(20261220)"), "{output}");
    let mut talking = world.open("talk");
    assert_eq!(exit_code(&mut *talking), 0);
    assert!(Process::output(&mut *talking).is_empty());
}

#[test]
fn soloist_is_gone_once_it_is_ended() {
    for what in ["stay", "quiet"] {
        let world = World::new(what);
        let mut soloist = world.open(what);
        let (number, keeper) = world.numbers();
        assert!(runs(number) && runs(keeper));
        assert_eq!(soloist.try_wait(), None);
        soloist.kill();
        // Asked at once: ending it waits until it is gone.
        assert!(soloist.try_wait().is_some(), "{what}");
        assert!(!runs(number) && !runs(keeper), "{what}");
        soloist.kill();
    }
    // Dropping it is enough.
    let world = World::new("dropped");
    let soloist = world.open("stay");
    let (number, keeper) = world.numbers();
    drop(soloist);
    assert!(!runs(number) && !runs(keeper));
}

#[test]
fn the_first_opening_of_a_program_ends_by_itself_and_music_is_ended_at_once() {
    let world = World::new("first");
    // The output is kept as for `--version`, which is the first thing that a new program is opened for.
    let mut version = world
        .launcher()
        .launch(&STAND_IN, &world.args("late"), true)
        .unwrap();
    let opened = world.0.join("about.new");
    wait_until("it was opened", || {
        opened.exists() || world.about().exists()
    });
    version.kill();
    assert!(world.about().exists(), "it was ended by force");
    assert_eq!(version.try_wait(), Some(0));

    fs::remove_file(world.about()).unwrap();
    let mut music = world.open("stay");
    world.read();
    let asked = Instant::now();
    music.kill();
    assert!(asked.elapsed() < FIRST_OPENING_LIMIT);
    assert!(music.try_wait().is_some());
}

/// A Banana in a process of its own, and the keepers it had when the test last looked. macOS can hold a program back for
/// minutes before its first instruction, and such a keeper does not end by itself, so dropping this ends them too.
struct OtherBanana {
    banana: Child,
    keepers: Vec<u32>,
}

impl OtherBanana {
    fn new(world: &World) -> Self {
        let program = &*STAND_IN;
        let _guard = banana_win32::spawn_guard();
        let banana = Command::new(env::current_exe().unwrap())
            .args(["--exact", "this_file_as_a_banana", "--nocapture"])
            .env(FOR_TEST, &world.0)
            .env("BANANA_MAC_SOLOIST_PROGRAM", program)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        Self {
            banana,
            keepers: Vec::new(),
        }
    }

    /// Looks for its keepers. Each one leads a group of its own, and nothing else that Banana starts does.
    fn keepers(&mut self) -> &[u32] {
        for (number, parent, group) in processes() {
            if parent == self.banana.id() && group == number && !self.keepers.contains(&number) {
                self.keepers.push(number);
            }
        }
        &self.keepers
    }

    /// SIGKILL: nothing in that Banana gets to run any more.
    fn kill(&mut self) {
        // Stopped first, so that it starts no keeper after the look.
        run(Command::new("/bin/kill").args(["-STOP", &self.banana.id().to_string()]));
        self.keepers();
        self.banana.kill().unwrap();
        self.banana.wait().unwrap();
    }
}

impl Drop for OtherBanana {
    fn drop(&mut self) {
        if let Ok(None) = self.banana.try_wait() {
            self.kill();
        }
        let left = processes();
        for keeper in &self.keepers {
            // Only while the group is still there: its number is not given to another process before that.
            if left.iter().any(|(_, _, group)| group == keeper) {
                run(Command::new("/bin/kill").args(["-KILL", "--", &format!("-{keeper}")]));
            }
        }
    }
}

/// The number, the parent and the group of every process. None when `ps` may not run, as in some sandboxes: what a test
/// opened has to end then too, so this never panics.
fn processes() -> Vec<(u32, u32, u32)> {
    let _guard = banana_win32::spawn_guard();
    let listed = Command::new("/bin/ps")
        .args(["-axo", "pid=,ppid=,pgid="])
        .stdin(Stdio::null())
        .output();
    String::from_utf8_lossy(&listed.map(|listed| listed.stdout).unwrap_or_default())
        .lines()
        .filter_map(|line| {
            let mut numbers = line.split_whitespace().map(|number| number.parse().ok());
            Some((numbers.next()??, numbers.next()??, numbers.next()??))
        })
        .collect()
}

#[test]
fn soloist_ends_with_a_banana_that_is_killed() {
    let world = World::new("killed");
    let mut banana = OtherBanana::new(&world);
    let (number, keeper) = world.numbers();
    assert!(runs(number) && runs(keeper));
    banana.kill();
    wait_until("Soloist ended", || !runs(number));
    wait_until("its keeper ended", || !runs(keeper));
}

/// A keeper whose Banana is gone when it reads the request opens nothing. Nobody is ended by force here.
#[test]
fn a_keeper_whose_banana_is_gone_opens_nothing() {
    let world = World::with_keeper("late", ": > held");
    let (end, mut lifeline) = io::pipe().unwrap();
    // In the place of Banana, a shell that starts the keeper and ends by itself once its input does.
    let mut banana = {
        let _guard = banana_win32::spawn_guard();
        Command::new("/bin/sh")
            .args(["-c", r#""$0" "$1" & read _"#])
            .arg(world.keeper())
            .arg(mac_keeper::SOLOIST_ARGUMENT)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(end)
            .spawn()
            .unwrap()
    };
    wait_until("the keeper runs", || world.0.join("held").exists());
    drop(banana.stdin.take());
    banana.wait().unwrap();
    let request = Request {
        banana: banana.id(),
        program: STAND_IN.clone(),
        args: vec!["look".into(), world.about().display().to_string()],
        env: Vec::new(),
    };
    let mut line = serde_json::to_vec(&request).unwrap();
    line.push(b'\n');
    lifeline.write_all(&line).unwrap();
    // Only the keeper still has the other end of this pipe, and it would hand it to what it opens.
    let mut its_output = banana.stdout.take().unwrap();
    let over = thread::spawn(move || io::copy(&mut its_output, &mut io::sink()));
    wait_until("the keeper ended", || over.is_finished());
    assert!(!world.about().exists());
}

/// What a keeper does that never becomes one: it says its number and waits. If a test that fails leaves it, it ends by itself.
const NEVER_STARTS: &str = "echo $$ > held; exec /bin/sleep 120";

#[test]
fn a_test_leaves_no_keeper_that_never_started() {
    let world = World::with_keeper("held", NEVER_STARTS);
    let held = world.0.join("held");
    for killed in [false, true] {
        let mut banana = OtherBanana::new(&world);
        let mut number = String::new();
        wait_until("the keeper waits", || {
            number = fs::read_to_string(&held).unwrap_or_default();
            number.ends_with('\n')
        });
        let keeper: u32 = number.trim().parse().unwrap();
        assert_eq!(banana.keepers(), [keeper]);
        if killed {
            banana.kill();
        }
        assert!(runs(keeper));
        drop(banana);
        wait_until("the keeper is gone", || !runs(keeper));
        fs::remove_file(&held).unwrap();
    }
}

#[test]
fn soloist_ends_when_somebody_ends_its_keeper_by_force() {
    let world = World::new("keeper-killed");
    let mut soloist = world.open("stay");
    let (number, keeper) = world.numbers();
    done(Command::new("/bin/kill").args(["-KILL", &keeper.to_string()]));
    assert_ne!(exit_code(&mut *soloist), 0);
    wait_until("Soloist ended", || !runs(number));
}

/// Opens `program` and gives why Banana did not. Asserts that it did not run.
fn refused(world: &World, requirement: &'static str, program: &Path) -> LaunchError {
    let mut launcher = KeeperLauncher {
        requirement,
        ..world.launcher()
    };
    let error = launcher
        .launch(program, &world.args("look"), false)
        .unwrap_err();
    let checked = launcher.check(program).unwrap_err();
    assert_eq!(
        std::mem::discriminant(&error),
        std::mem::discriminant(&checked)
    );
    assert!(!world.about().exists());
    error
}

#[test]
fn only_the_signed_program_in_a_folder_of_the_user_alone_opens() {
    let world = World::new("signatures");
    let folder = world.0.join("program");
    fs::create_dir(&folder).unwrap();
    fs::set_permissions(&folder, Permissions::from_mode(0o700)).unwrap();
    let program = folder.join("soloist");
    let copy = || {
        let _ = fs::remove_file(&program);
        fs::copy(&*STAND_IN, &program).unwrap();
    };
    copy();
    assert!(world.launcher().check(&program).is_ok());

    // Anybody can write Spotify's name into a signature of their own.
    sign(&program, "com.spotify.soloist");
    assert!(matches!(
        refused(&world, REQUIREMENT, &program),
        LaunchError::NotSpotify
    ));
    // Apple's own programs have a certificate, but not Spotify's.
    assert!(matches!(
        KeeperLauncher::new().unwrap().check(Path::new("/bin/ls")),
        Err(LaunchError::Failed(_))
    ));
    fs::remove_file(&program).unwrap();
    fs::copy("/bin/ls", &program).unwrap();
    assert!(matches!(
        refused(&world, REQUIREMENT, &program),
        LaunchError::NotSpotify
    ));

    copy();
    sign(&program, "com.banana.another");
    assert!(matches!(
        refused(&world, OURS, &program),
        LaunchError::NotSpotify
    ));
    done(
        Command::new("/usr/bin/codesign")
            .arg("--remove-signature")
            .arg(&program),
    );
    assert!(matches!(
        refused(&world, OURS, &program),
        LaunchError::NotSpotify
    ));
    // One letter of a text in the program changed after it was signed.
    copy();
    let mut bytes = fs::read(&program).unwrap();
    let at = bytes
        .windows(9)
        .position(|part| part == b"soloist 2")
        .unwrap();
    bytes[at] = b'S';
    fs::remove_file(&program).unwrap();
    fs::write(&program, bytes).unwrap();
    fs::set_permissions(&program, Permissions::from_mode(0o700)).unwrap();
    assert!(matches!(
        refused(&world, OURS, &program),
        LaunchError::NotSpotify
    ));

    copy();
    fs::set_permissions(&folder, Permissions::from_mode(0o755)).unwrap();
    assert!(matches!(
        refused(&world, OURS, &program),
        LaunchError::Failed(error) if error.kind() == io::ErrorKind::PermissionDenied
    ));
    fs::set_permissions(&folder, Permissions::from_mode(0o700)).unwrap();
    fs::remove_file(&program).unwrap();
    assert!(matches!(
        refused(&world, OURS, &program),
        LaunchError::NotFound
    ));
    symlink(&*STAND_IN, &program).unwrap();
    assert!(matches!(
        refused(&world, OURS, &program),
        LaunchError::NotFound
    ));
}

/// Asks a keeper for the stand-in by hand, and gives its exit code. `held` keeps the lifeline open, as Banana does. Otherwise it
/// is closed before the keeper starts.
fn keeper_by_hand(world: &World, keeper: &Path, banana: u32, held: bool) -> i32 {
    let request = Request {
        banana,
        program: STAND_IN.clone(),
        args: vec!["look".into(), world.about().display().to_string()],
        env: Vec::new(),
    };
    let mut line = serde_json::to_vec(&request).unwrap();
    line.push(b'\n');
    // The pipe keeps the request until the keeper reads it.
    let (end, mut lifeline) = io::pipe().unwrap();
    lifeline.write_all(&line).unwrap();
    let lifeline = held.then_some(lifeline);
    let mut started = {
        let _guard = banana_win32::spawn_guard();
        Command::new(keeper)
            .arg(mac_keeper::SOLOIST_ARGUMENT)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(end)
            .spawn()
            .unwrap()
    };
    let code = started.wait().unwrap().code().unwrap();
    drop(lifeline);
    assert_eq!(world.about().exists(), code == 0, "{code}");
    let _ = fs::remove_file(world.about());
    code
}

#[test]
fn the_keeper_checks_the_signature_itself_and_answers_only_to_its_banana() {
    let world = World::new("by-hand");
    let this = process::id();
    assert_eq!(keeper_by_hand(&world, &world.keeper(), this, true), 0);
    assert_eq!(keeper_by_hand(&world, &world.keeper(), this + 1, true), 1);
    // Banana's own keeper: this program is signed, but not by Spotify.
    assert_eq!(keeper_by_hand(&world, BANANA.as_ref(), this, true), 1);
    // As when the program is another one after Banana looked at it.
    let mut soloist = KeeperLauncher {
        banana: BANANA.into(),
        ..world.launcher()
    }
    .launch(&STAND_IN, &world.args("look"), false)
    .unwrap();
    assert_eq!(exit_code(&mut *soloist), 1);
    assert!(!world.about().exists());
}

/// As with Remove while the keeper still checks the signature. A stand-in that is opened and killed at once has no time to write
/// anything either, so the keeper has to say that it opened none.
#[test]
fn a_keeper_that_is_ended_before_it_opens_soloist_opens_nothing() {
    let world = World::new("ended");
    let ended = keeper_by_hand(&world, &world.keeper(), process::id(), false);
    assert_eq!(ended, OPENED_NOTHING);
}

/// macOS reads the requirement and says what it asks for, so a part that is gone, changed or only one of two ways shows here
/// without Spotify's own program.
#[test]
fn banana_asks_for_a_developer_id_of_spotifys_team_and_for_soloist() {
    let read = run(Command::new("/usr/bin/csreq")
        .arg(format!("-r={REQUIREMENT}"))
        .arg("-t"));
    assert!(read.status.success(), "{read:?}");
    let asked = String::from_utf8(read.stdout).unwrap();
    let mut parts: Vec<_> = asked.trim().split(" and ").collect();
    parts.sort_unstable();
    assert_eq!(
        parts,
        [
            "anchor apple generic",
            "certificate 1[field.1.2.840.113635.100.6.2.6] /* exists */",
            "certificate leaf[field.1.2.840.113635.100.6.1.13] /* exists */",
            r#"certificate leaf[subject.OU] = "2FNC3A47ZF""#,
            r#"identifier "com.spotify.soloist""#,
        ]
    );
}

#[test]
fn a_check_that_takes_too_long_is_told_from_a_wrong_signature() {
    let world = World::with_keeper("slow", "export BANANA_MAC_SOLOIST_SLOW=1");
    let mut launcher = world.launcher();
    // Banana had the time, and its keeper did not.
    let mut soloist = launcher
        .launch(&STAND_IN, &world.args("look"), false)
        .unwrap();
    assert_eq!(exit_code(&mut *soloist), SLOW_CHECK);
    let by_hand = keeper_by_hand(&world, &world.keeper(), process::id(), true);
    assert_eq!(by_hand, i32::from(SLOW_EXIT));
    launcher.limit = Duration::ZERO;
    assert!(matches!(
        launcher.launch(&STAND_IN, &world.args("look"), false),
        Err(LaunchError::Slow)
    ));
    assert!(!world.about().exists());
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

/// Waits until the program that `soloist` took in has run and said its version. macOS still checks it before that, so nothing
/// may remove it or put another one in its place.
#[track_caller]
fn version_is_read(soloist: &mut Soloist) {
    assert_eq!(soloist.state(), State::Checking);
    wait_until("the version was read", || {
        soloist.poll(Instant::now());
        soloist.state() != State::Checking
    });
    // There is none when Banana only stopped waiting for it.
    let version = soloist.view().build_date;
    assert_eq!(version.as_deref(), Some("2026-12-20"));
}

#[test]
fn a_download_is_taken_in_opened_and_removed() {
    let world = World::new("download");
    let archive = |name: &str, program: &Path| {
        let archive = world.0.join(name);
        // The tar of macOS, with whatever it writes about a file of a Mac.
        done(
            Command::new("/usr/bin/tar")
                .arg("-czf")
                .arg(&archive)
                .arg("-C")
                .arg(program.parent().unwrap())
                .arg("soloist"),
        );
        archive
    };
    let folder = world.0.join("Soloist");
    // Made by an earlier Banana, for everybody to look into.
    fs::create_dir(&folder).unwrap();
    let mut soloist = Soloist::new(folder.clone(), Box::new(world.launcher()));
    let file = archive("soloist_release_osx_arm64.tar.gz", &STAND_IN);
    soloist.take_download(&file, Instant::now()).unwrap();
    version_is_read(&mut soloist);
    assert!(soloist.view().program);
    let program = folder.join("program").join("soloist");
    assert_eq!(fs::read(&program).unwrap(), fs::read(&*STAND_IN).unwrap());
    for path in [&folder, &folder.join("program"), &program] {
        assert_eq!(mode(path), 0o700, "{path:?}");
    }

    // The new one is not Spotify's: the one before stays.
    let other = world.0.join("other");
    fs::create_dir(&other).unwrap();
    fs::copy(&*STAND_IN, other.join("soloist")).unwrap();
    sign(&other.join("soloist"), "com.banana.another");
    let file = archive("other.tar.gz", &other.join("soloist"));
    assert_eq!(
        soloist.take_download(&file, Instant::now()),
        Err(Problem::NotSpotify)
    );
    assert_eq!(fs::read(&program).unwrap(), fs::read(&*STAND_IN).unwrap());
    let left: Vec<_> = fs::read_dir(folder.join("program"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(left, ["soloist"]);

    // Unpacked already, by the listener or by Safari.
    soloist.take_download(&STAND_IN, Instant::now()).unwrap();
    version_is_read(&mut soloist);
    soloist.remove().unwrap();
    assert!(!folder.exists());
}

/// Spotify's own program, when `BANANA_TEST_SOLOIST_TAR_GZ` names its download. It is only looked at and never opened.
#[test]
fn spotifys_own_program_is_signed_as_banana_asks() {
    let Some(download) = env::var_os("BANANA_TEST_SOLOIST_TAR_GZ") else {
        return;
    };
    let world = World::new("spotify");
    done(
        Command::new("/usr/bin/tar")
            .arg("-xzf")
            .arg(download)
            .arg("-C")
            .arg(&world.0),
    );
    let program = world.0.join("soloist");
    let mut launcher = KeeperLauncher::new().unwrap();
    launcher.check(&program).unwrap();
    // Not as long as anything else is asked for.
    for (part, other) in [
        ("2FNC3A47ZF", "2FNC3A47ZG"),
        ("com.spotify.soloist", "com.spotify.client"),
        ("6.1.13", "6.1.14"),
        ("6.2.6", "6.2.7"),
    ] {
        launcher.requirement = REQUIREMENT.replace(part, other).leak();
        assert!(launcher.check(&program).is_err(), "{other}");
    }
    // It is Spotify's for 26 MB, but for one byte.
    let mut bytes = fs::read(&program).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 1;
    fs::remove_file(&program).unwrap();
    fs::write(&program, bytes).unwrap();
    assert!(matches!(
        KeeperLauncher::new().unwrap().check(&program),
        Err(LaunchError::NotSpotify)
    ));
}
