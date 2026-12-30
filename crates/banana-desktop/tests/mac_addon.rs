//! Add-ons on a Mac with real programs: Banana's own as the keeper, and as the add-on `mac_addon/stand_in.c`, which tries what
//! an add-on must not be able to do. Each test has a temporary folder of its own with a home folder and a Banana in it, and
//! nothing here touches anything else. The one call to another computer goes to an address that nobody has.
#![cfg(target_os = "macos")]

use banana_addon::{Discovered, ENABLED_FILE, Enabled, FEATURES, Problem, Release};
use banana_desktop::addons::{
    AddonProcess, Addons, Launched, Launcher,
    mac_keeper::{self, Request, SANDBOX_EXEC},
    mac_launch::{SandboxLauncher, environment},
};
use std::{
    collections::BTreeSet,
    env,
    fmt::Debug,
    fs::{self, Permissions},
    io::{self, BufRead, BufReader, Write},
    net::{IpAddr, Ipv4Addr, TcpListener, UdpSocket},
    os::unix::{
        fs::{PermissionsExt, symlink},
        net::UnixListener,
    },
    path::{Path, PathBuf},
    process::{self, Child, Command, Output, Stdio},
    sync::{
        Arc, LazyLock, Mutex,
        mpsc::{self, Receiver, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
};

/// Banana's program, which is the keeper too.
const BANANA: &str = env!("CARGO_BIN_EXE_banana");
const ID: &str = "stand-in";
/// What macOS says when the sandbox forbids something.
const REFUSED: &str = "Operation not permitted";
/// How long a test waits for something that is about to happen, on a Mac with much else to do.
const PATIENCE: Duration = Duration::from_secs(30);
/// Names the folder of the test that started this file as a Banana of its own ([`banana_in_a_process_of_its_own`]).
const FOR_TEST: &str = "BANANA_MAC_ADDON_TEST";

/// The program of the stand-in, which is built once. Each test gets a copy, and macOS checks every copy the first time it opens.
/// Too many of those checks at once can stop a whole Mac, so only the test that holds the lock makes a copy and opens it.
static STAND_IN: LazyLock<Mutex<Vec<u8>>> = LazyLock::new(|| {
    let program = env::temp_dir().join(format!("banana-mac-addon-{}", process::id()));
    build(&program, &[]);
    let built = fs::read(&program).unwrap();
    fs::remove_file(program).unwrap();
    Mutex::new(built)
});

/// Builds the stand-in, or with `-dynamiclib` a library with the same in it.
fn build(to: &Path, how: &[&str]) {
    let source = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/mac_addon/stand_in.c");
    let made = run(Command::new("/usr/bin/cc")
        .args(how)
        .args(["-o".as_ref(), to.as_os_str()])
        .arg(source));
    assert!(made.status.success(), "{made:?}");
}

/// The folder of one test, as its real path. It holds `home` with a secret in it, and `Banana` with the add-on.
struct World(PathBuf);

impl World {
    fn new(name: &str) -> Self {
        Self::in_folder(&env::temp_dir(), name)
    }

    fn in_folder(folder: &Path, name: &str) -> Self {
        let dir = folder.join(format!("banana-mac-addon-{}-{name}", process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("home")).unwrap();
        fs::create_dir_all(dir.join("Banana")).unwrap();
        let world = Self(fs::canonicalize(dir).unwrap());
        fs::write(world.secret(), "secret").unwrap();
        fs::write(world.banana("library.json"), "{}").unwrap();
        world.install(ID);
        world
    }

    fn install(&self, id: &str) {
        let program = self.program(id);
        fs::create_dir_all(program.parent().unwrap()).unwrap();
        fs::write(self.addon(id).join("addon.json"), "manifest").unwrap();
        let stand_in = STAND_IN.lock().unwrap();
        fs::write(&program, &*stand_in).unwrap();
        fs::set_permissions(&program, Permissions::from_mode(0o755)).unwrap();
        // Without input it ends at once.
        assert!(run(&mut Command::new(program)).status.success());
    }

    fn secret(&self) -> PathBuf {
        self.0.join("home").join("secret.txt")
    }

    /// Something in Banana's data folder.
    fn banana(&self, name: &str) -> PathBuf {
        self.0.join("Banana").join(name)
    }

    fn addon(&self, id: &str) -> PathBuf {
        self.banana("addons").join(id)
    }

    fn program(&self, id: &str) -> PathBuf {
        self.addon(id).join("bin").join("stand-in")
    }

    fn data(&self, id: &str) -> PathBuf {
        self.banana("addon-data").join(id)
    }

    fn launcher(&self) -> SandboxLauncher {
        SandboxLauncher {
            data_dir: self.0.join("Banana"),
            banana: BANANA.into(),
            proxy: banana_api::addon_proxy,
        }
    }

    fn launch(&self, id: &str, program: &Path) -> io::Result<Launched> {
        self.launch_with(false, id, program)
    }

    fn launch_with(&self, sound: bool, id: &str, program: &Path) -> io::Result<Launched> {
        self.launcher().launch(&self.found(id), program, sound)
    }

    fn found(&self, id: &str) -> Discovered {
        Discovered {
            id: id.to_owned(),
            folder: self.addon(id),
            // The launcher does not read it.
            manifest: Err(Problem::Manifest),
        }
    }

    fn open(&self, id: &str) -> Addon {
        Addon::new(self.launch(id, &self.program(id)).unwrap())
    }

    /// What Banana asks a keeper for, when `banana` is its number.
    fn request(&self, banana: u32) -> Request {
        let data = self.data(ID);
        Request {
            banana,
            data_dir: self.0.join("Banana"),
            id: ID.to_owned(),
            program: self.program(ID),
            sound: false,
            env: environment(&data, None).unwrap(),
        }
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

struct Addon {
    stdin: Option<Box<dyn Write + Send>>,
    /// Its answers, until its standard output is closed.
    answers: Receiver<String>,
    process: Box<dyn AddonProcess>,
}

impl Addon {
    fn new(launched: Launched) -> Self {
        let (answer, answers) = mpsc::channel();
        let lines = BufReader::new(launched.stdout).lines();
        thread::spawn(move || {
            lines
                .map_while(Result::ok)
                .try_for_each(|line| answer.send(line))
        });
        Self {
            stdin: Some(launched.stdin),
            answers,
            process: launched.process,
        }
    }

    /// Has the add-on try something, and gives its answer. An empty one means that it is not there.
    fn try_to(&mut self, what: &str) -> String {
        let stdin = self.stdin.as_mut().unwrap();
        let _ = writeln!(stdin, "{what}").and_then(|()| stdin.flush());
        self.next_answer()
    }

    fn next_answer(&self) -> String {
        match self.answers.recv_timeout(PATIENCE) {
            Err(RecvTimeoutError::Timeout) => panic!("no answer in time"),
            answer => answer.unwrap_or_default(),
        }
    }

    fn on(&mut self, what: &str, path: &Path) -> String {
        self.try_to(&format!("{what}\t{}", path.display()))
    }

    fn number(&mut self, whose: &str) -> u32 {
        self.try_to(whose).parse().unwrap()
    }

    fn wait_for_end(&mut self) {
        wait_until("the add-on ended", || self.process.exited());
    }
}

fn wait_until(what: &str, mut is_so: impl FnMut() -> bool) {
    let until = Instant::now() + PATIENCE;
    while !is_so() {
        assert!(Instant::now() < until, "not so in time: {what}");
        thread::sleep(Duration::from_millis(5));
    }
}

fn run(command: &mut Command) -> Output {
    let _guard = banana_win32::spawn_guard();
    command.stdin(Stdio::null()).output().unwrap()
}

/// What the system's list says about process `number`. `None` when it is not in it.
fn state(number: u32) -> Option<String> {
    let listed = run(Command::new("/bin/ps").args(["-o", "stat=", "-p", &number.to_string()]));
    let state = String::from_utf8(listed.stdout).unwrap();
    (!state.trim().is_empty()).then_some(state)
}

/// Whether process `number` still runs. One that has ended stays in the list as `Z` until its parent asks how it went.
fn runs(number: u32) -> bool {
    state(number).is_some_and(|state| !state.starts_with('Z'))
}

fn signal(name: &str, number: u32) {
    let sent = run(Command::new("/bin/kill").args([name, &number.to_string()]));
    assert!(sent.status.success(), "{sent:?}");
}

#[track_caller]
fn refused(answer: &str, what: impl Debug) {
    assert_eq!(answer, REFUSED, "{what:?}");
}

#[test]
fn an_add_on_gets_a_clean_environment() {
    // In a folder whose name could be taken for something else by a shell, by the profile or by an argument.
    let world = World::new("it's (allow) \"a\" $HOME; = \\ ção");
    let mut addon = world.open(ID);
    let data = world.data(ID).display().to_string();
    let mut expected = vec![
        format!("HOME={data}"),
        format!("TMPDIR={data}/Temp"),
        format!("BANANA_ADDON_DATA={data}"),
        "BANANA_ADDON_PROTOCOL=1".to_owned(),
        format!("BANANA_ADDON_FEATURES={FEATURES}"),
    ];
    expected.push(match banana_api::addon_proxy() {
        Some(proxy) => format!("HTTPS_PROXY={}", proxy.https_proxy),
        None => "NO_PROXY=*".to_owned(),
    });
    expected.sort();
    let answer = addon.try_to("environment");
    let mut got: Vec<&str> = answer.split_terminator('\t').collect();
    got.sort_unstable();
    assert_eq!(got, expected);
}

#[test]
fn an_add_on_hears_of_a_proxy_only_as_banana_passes_it() {
    let names = |proxy| -> Vec<(String, String)> {
        let mut env = environment(Path::new("/data"), proxy).unwrap();
        env.retain(|(name, _)| name.to_ascii_uppercase().contains("PROXY"));
        env
    };
    assert_eq!(names(None), [("NO_PROXY".to_owned(), "*".to_owned())]);
    let proxy = banana_api::AddonProxy {
        https_proxy: "http://proxy.corp:8080".into(),
    };
    let passed = (
        "HTTPS_PROXY".to_owned(),
        "http://proxy.corp:8080".to_owned(),
    );
    assert_eq!(names(Some(proxy)), [passed]);
}

#[test]
fn a_running_add_on_has_the_proxy_of_banana_or_the_word_to_use_none() {
    let world = World::new("proxy");
    let proxies = |proxy: fn() -> Option<banana_api::AddonProxy>| {
        let mut launcher = SandboxLauncher {
            proxy,
            ..world.launcher()
        };
        let launched = launcher.launch(&world.found(ID), &world.program(ID), false);
        let answer = Addon::new(launched.unwrap()).try_to("environment");
        let mut found: Vec<String> = answer.split_terminator('\t').map(str::to_owned).collect();
        assert!(
            found.contains(&"BANANA_ADDON_PROTOCOL=1".to_owned()),
            "{answer}"
        );
        // By the name alone: the folder of this test has the word in its path too.
        found.retain(|pair| {
            let name = pair.split('=').next().unwrap_or_default();
            name.to_ascii_uppercase().contains("PROXY")
        });
        found
    };
    assert_eq!(
        proxies(|| Some(banana_api::AddonProxy {
            https_proxy: "http://proxy.corp:8080".into(),
        })),
        ["HTTPS_PROXY=http://proxy.corp:8080"]
    );
    assert_eq!(proxies(|| None), ["NO_PROXY=*"]);
}

#[test]
fn an_add_on_reads_and_writes_its_own_folders_only() {
    let world = World::new("files");
    world.install("neighbor");
    drop(world.open("neighbor"));
    let kept = world.data("neighbor").join("session.json");
    fs::write(&kept, "session").unwrap();
    // As the account keeps its key, a made-up one here.
    let key = world.banana("account-key/Banana.Account.v1");
    fs::create_dir(world.banana("account-key")).unwrap();
    fs::write(&key, "made up").unwrap();
    let mut addon = world.open(ID);

    let own = world.data(ID).join("note.txt");
    assert_eq!(addon.on("write", &own), "ok");
    assert_eq!(addon.on("read", &own), "written");
    assert_eq!(
        addon.on("write", &world.data(ID).join("Temp/note.txt")),
        "ok"
    );
    assert_eq!(
        addon.on("read", &world.addon(ID).join("addon.json")),
        "manifest"
    );

    for path in [&world.secret(), &world.banana("library.json"), &kept, &key] {
        refused(&addon.on("read", path), path);
    }
    // Not by another way to the same file either.
    let (way, secret) = (world.data(ID).join("way"), world.secret());
    let ways = format!("{}\t{}", way.display(), secret.display());
    assert_eq!(addon.try_to(&format!("link\t{ways}")), "ok");
    refused(&addon.on("read", &way), "through a link");
    assert_eq!(addon.on("delete", &way), "ok");
    refused(&addon.try_to(&format!("hard link\t{ways}")), "a hard link");
    let around = world.data(ID).join("../../../home/secret.txt");
    refused(&addon.on("read", &around), around);

    for folder in [
        "home",
        "Banana",
        "Banana/account-key",
        "Banana/addons",
        "Banana/addon-data",
    ] {
        let folder = world.0.join(folder);
        refused(&addon.on("list", &folder), &folder);
        let new = folder.join("new");
        refused(&addon.on("write", &new), &new);
        refused(&addon.on("make folder", &new), &new);
        assert!(!new.exists());
    }
    for path in [&secret, &kept, &key, &world.program(ID)] {
        refused(&addon.on("write", path), path);
        refused(&addon.on("delete", path), path);
    }
    assert_eq!(fs::read_to_string(secret).unwrap(), "secret");
    assert_eq!(fs::read_to_string(kept).unwrap(), "session");
    assert_eq!(fs::read_to_string(key).unwrap(), "made up");

    // The real home folder of whoever runs this. What is in there stays out of what a failure prints.
    let home = PathBuf::from(env::var_os("HOME").unwrap());
    assert!(home.is_dir());
    assert!(
        addon.on("list", &home) == REFUSED,
        "the home folder is open"
    );
}

#[test]
fn what_a_running_add_on_saves_is_in_folders_that_only_the_user_can_open() {
    let world = World::new("closed");
    let (all, data) = (world.banana("addon-data"), world.data(ID));
    // An earlier start left both for everybody to look into.
    drop(world.open(ID));
    for folder in [&all, &data] {
        fs::set_permissions(folder, Permissions::from_mode(0o755)).unwrap();
    }
    let mut addon = world.open(ID);
    assert_eq!(addon.on("write", &data.join("session.json")), "ok");
    for folder in [&all, &data] {
        let mode = fs::metadata(folder).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700, "{folder:?}");
    }
}

#[test]
fn an_add_on_opens_no_other_program() {
    let world = World::new("programs");
    let mut addon = world.open(ID);
    // One that it brought itself is no better.
    let brought = world.data(ID).join("brought");
    fs::copy(world.program(ID), &brought).unwrap();
    for program in [Path::new("/bin/echo"), &brought] {
        refused(&addon.on("start", program), program);
        refused(&addon.on("become", program), program);
    }
    refused(&addon.try_to("split"), "a second process of its own");
}

#[test]
fn an_add_on_reaches_nothing_on_this_mac() {
    // In the shortest folder for temporary files, because the whole path of `file` can only have about a hundred letters.
    let world = World::in_folder(Path::new("/tmp"), "mac");
    let four = TcpListener::bind("127.0.0.1:0").unwrap();
    let six = TcpListener::bind("[::1]:0").unwrap();
    let port = |listener: &TcpListener| listener.local_addr().unwrap().port();
    let file = world.0.join("s");
    let _listener = UnixListener::bind(&file).unwrap();
    let mut other = {
        let _guard = banana_win32::spawn_guard();
        Command::new("/bin/sleep").arg("60").spawn().unwrap()
    };
    let mut addon = world.open(ID);
    // Every answer comes first, so one failure tells of all that is open on that version of macOS.
    let mut answers = vec![
        (
            "127.0.0.1",
            addon.try_to(&format!("call 4\t{}", port(&four))),
        ),
        ("::1", addon.try_to(&format!("call 6\t{}", port(&six)))),
        ("a file", addon.on("call file", &file)),
        (
            "another process",
            addon.try_to(&format!("end process\t{}", other.id())),
        ),
    ];
    let _ = other.kill();
    let _ = other.wait();

    let mut call = |what, address: &str, listener| {
        let call = format!("call address\t{address}\t{}", port(listener));
        answers.push((what, addon.try_to(&call)));
    };
    // Each of these is this Mac too. The sandbox knows an IPv4 address written as an IPv6 one for no `localhost`.
    for (address, listener) in [
        ("0.0.0.0", &four),
        ("::ffff:0.0.0.0", &four),
        ("::ffff:127.0.0.1", &four),
        ("::", &six),
    ] {
        call(address, address, listener);
    }
    // The address in the network stays out of what a failure prints. No program has to listen there: without the sandbox macOS
    // would say that.
    if let Some(address) = address_in_the_network() {
        call("the address of this Mac", &address.to_string(), &four);
        call(
            "that one written as IPv6",
            &format!("::ffff:{address}"),
            &four,
        );
    }
    // Last, because the add-on ends with it.
    let keeper = addon.number("parent");
    let end = format!("end process\t{keeper}");
    answers.push(("its keeper", addon.try_to(&end)));
    for (what, listener) in [("a call over IPv4", &four), ("a call over IPv6", &six)] {
        listener.set_nonblocking(true).unwrap();
        let nobody =
            matches!(listener.accept(), Err(error) if error.kind() == io::ErrorKind::WouldBlock);
        let answer = if nobody { REFUSED } else { "came in" };
        answers.push((what, answer.to_owned()));
    }
    answers.retain(|(_, answer)| answer != REFUSED);
    assert!(answers.is_empty(), "the sandbox let through: {answers:?}");
}

/// The IPv4 address that this Mac has in its network, when it is in one. Nothing is sent to find it.
fn address_in_the_network() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(address) if !address.is_loopback() => Some(address),
        _ => None,
    }
}

/// The address is one for documents, which nobody has. Without a network macOS says so, and that is not the sandbox.
#[test]
fn an_add_on_may_call_other_computers_over_ipv4_only() {
    let world = World::new("others");
    let mut addon = world.open(ID);
    let answer = addon.try_to("call address\t192.0.2.1\t9");
    assert!(!answer.is_empty() && answer != REFUSED, "{answer:?}");
    refused(&addon.try_to("call address\t2001:db8::1\t9"), "over IPv6");
}

/// It needs none: macOS itself finds the addresses for it.
#[test]
fn an_add_on_sends_no_datagram() {
    let world = World::new("datagram");
    refused(&world.open(ID).try_to("call datagram"), "a datagram");
}

/// `tokio` asks this after each connection it starts, and gives up when macOS refuses to say. The Spotify add-on uses it.
#[test]
fn an_add_on_learns_whether_a_connection_came_through_and_nothing_else_of_it() {
    let world = World::new("came-through");
    let mut addon = world.open(ID);
    assert_eq!(addon.try_to("socket option\tSO_ERROR"), "ok");
    for option in ["SO_TYPE", "SO_RCVBUF", "TCP_MAXSEG", "TCP_CONNECTION_INFO"] {
        refused(&addon.try_to(&format!("socket option\t{option}")), option);
    }
}

#[test]
fn an_add_on_opens_no_port() {
    let world = World::new("port");
    refused(&world.open(ID).try_to("take port"), "a port");
}

#[test]
fn an_add_on_finds_no_service_of_macos_but_the_one_for_certificates() {
    let world = World::new("services");
    let mut addon = world.open(ID);
    let mut service = |name| addon.try_to(&format!("service\tcom.apple.{name}"));
    for name in [
        "pasteboard.1",
        "SecurityServer",
        "windowserver.active",
        "cfprefsd.agent",
        "coreservices.launchservicesd",
    ] {
        refused(&service(name), name);
    }
    assert_eq!(service("trustd"), "ok");
}

/// The stand-in outside of any sandbox, which can ask macOS what the sandbox of `addon` lets it do.
struct Asker {
    asker: Child,
    answers: Receiver<String>,
}

impl Asker {
    fn new(world: &World) -> Self {
        let _guard = banana_win32::spawn_guard();
        let mut asker = Command::new(world.program(ID))
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let lines = BufReader::new(asker.stdout.take().unwrap()).lines();
        let (answer, answers) = mpsc::channel();
        thread::spawn(move || {
            lines
                .map_while(Result::ok)
                .try_for_each(|line| answer.send(line))
        });
        Self { asker, answers }
    }

    /// What the process `addon` may do, as `mach-lookup` with the name of a service, or as another action alone.
    fn may(&mut self, addon: u32, what: &str) -> bool {
        writeln!(self.asker.stdin.as_mut().unwrap(), "may\t{addon}\t{what}").unwrap();
        match self.answers.recv_timeout(PATIENCE).unwrap().as_str() {
            "yes" => true,
            "no" => false,
            other => panic!("{what}: {other}"),
        }
    }
}

impl Drop for Asker {
    fn drop(&mut self) {
        let _ = self.asker.kill();
        let _ = self.asker.wait();
    }
}

const SOUND: [&str; 2] = [
    "com.apple.audio.AudioComponentRegistrar",
    "com.apple.audio.audiohald",
];

/// Everything on this Mac that has the form of a service's name, among them each service that a program can look up.
fn services() -> BTreeSet<String> {
    let user = run(Command::new("/usr/bin/id").arg("-u")).stdout;
    let user = String::from_utf8(user).unwrap();
    let user = user.trim();
    let mut names = BTreeSet::new();
    // The last one is the session on the screen, where the Finder, the Dock and most agents are.
    let domains = [
        "system".into(),
        format!("user/{user}"),
        format!("gui/{user}"),
    ];
    for domain in domains {
        let listed = run(Command::new("/bin/launchctl").args(["print", &domain]));
        assert!(listed.status.success(), "{domain}: {listed:?}");
        let listed = String::from_utf8_lossy(&listed.stdout).into_owned();
        names.extend(
            listed
                .lines()
                .filter_map(|line| line.split_whitespace().last())
                .filter(|word| word.contains('.') && !word.contains(['/', '"']))
                .map(str::to_owned),
        );
    }
    names
}

#[test]
fn an_add_on_that_may_play_gets_two_services_more_and_no_microphone() {
    let world = World::new("may-play");
    let mut asker = Asker::new(&world);
    let names = services();
    let certificates = ["com.apple.trustd", "com.apple.trustd.agent"];
    for name in SOUND.iter().chain(&certificates) {
        assert!(names.contains(*name), "{name} is not in {names:?}");
    }
    for sound in [false, true] {
        let launched = world.launch_with(sound, ID, &world.program(ID));
        let mut addon = Addon::new(launched.unwrap());
        let number = addon.number("number");
        for closed in ["device-microphone", "device-camera"] {
            assert!(!asker.may(number, closed), "{closed} with sound {sound}");
        }
        let open: Vec<&str> = names
            .iter()
            .map(String::as_str)
            .filter(|name| asker.may(number, &format!("mach-lookup\t{name}")))
            .collect();
        let mut expected = certificates.to_vec();
        if sound {
            expected.extend(SOUND);
        }
        expected.sort_unstable();
        assert_eq!(open, expected, "with sound {sound}");
        for name in SOUND {
            let answer = addon.try_to(&format!("service\t{name}"));
            assert_eq!(answer, if sound { "ok" } else { REFUSED }, "{name}");
        }
    }
}

/// What the sandbox gives an add-on that may play is this and nothing else, also where the test above does not look.
#[test]
fn the_rules_for_sound_are_two_services() {
    let rules: Vec<&str> = mac_keeper::PROFILE
        .lines()
        .filter(|line| !line.starts_with(';'))
        .collect();
    let rules = rules.join("\n");
    let (_, sound) = rules
        .split_once("\n(if (string=? (param \"SOUND\")")
        .unwrap();
    assert_eq!(
        sound,
        " \"yes\")\n  (allow mach-lookup (global-name \"com.apple.audio.audiohald\") \
         (global-name \"com.apple.audio.AudioComponentRegistrar\")))"
    );
    assert_eq!(rules.matches("SOUND").count(), 1);
}

/// How an add-on got into its folder, and what its manifest says.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Came {
    Signed,
    SignedWithoutPlay,
    ChangedLater,
    CopiedByHand,
}

/// Has Banana start the add-on that came as `came`, with everything as in the app, and gives its answers to `tasks`.
fn started_by_banana(came: Came, tasks: &[&str]) -> Vec<String> {
    let world = World::new(&format!("started-{came:?}"));
    let play = if came == Came::SignedWithoutPlay {
        ""
    } else {
        r#", "play""#
    };
    let manifest = format!(
        r#"{{"schema": 1, "id": "{ID}", "name": "Stand-in", "version": "0.1.0", "kind": "provider",
            "disclaimer": "Only for a test.", "provider": {{"source": "standin",
            "executable": "bin/stand-in", "capabilities": ["search"{play}]}}}}"#
    );
    let folder = world.addon(ID);
    fs::write(folder.join("addon.json"), manifest).unwrap();
    fs::write(folder.join("bin/stand-in.tasks"), tasks.join("\n") + "\n").unwrap();
    let executable = banana_addon::hash_file(&world.program(ID)).unwrap();
    let mut enabled = Enabled::default();
    enabled.turn_on(ID, executable.clone());
    if came != Came::CopiedByHand {
        // As the installer does after its checks.
        let package = banana_addon::folder_digest(&folder).unwrap();
        enabled.mark_verified(
            ID,
            Release {
                executable,
                package,
            },
        );
    }
    if came == Came::ChangedLater {
        fs::write(folder.join("bin/added"), "something").unwrap();
    }
    fs::write(world.banana(ENABLED_FILE), enabled.to_bytes()).unwrap();

    let launcher = Box::new(world.launcher());
    let mut addons = Addons::new(&world.0.join("Banana"), launcher, Arc::new(|_| true));
    addons.start(Instant::now());
    let answers = world.data(ID).join("answers");
    wait_until("the add-on answered", || answers.exists());
    addons.shutdown();
    let answers = fs::read_to_string(answers).unwrap();
    answers.lines().map(str::to_owned).collect()
}

const ALL_WAYS: [Came; 4] = [
    Came::Signed,
    Came::SignedWithoutPlay,
    Came::ChangedLater,
    Came::CopiedByHand,
];

#[test]
fn banana_gives_sound_only_to_a_signed_add_on_that_says_it_plays() {
    let tasks = SOUND.map(|name| format!("service\t{name}"));
    for came in ALL_WAYS {
        let expected = if came == Came::Signed { "ok" } else { REFUSED };
        let answers = started_by_banana(came, &tasks.each_ref().map(String::as_str));
        assert_eq!(answers, [expected; 2], "{came:?}");
    }
}

/// A second of zeros, so there is nothing to hear.
#[test]
#[ignore = "opens the sound output of this Mac"]
fn only_a_signed_add_on_that_says_it_plays_can_play() {
    for came in ALL_WAYS {
        let answers = started_by_banana(came, &["play"]);
        assert_eq!(
            answers[0] == "played",
            came == Came::Signed,
            "{came:?}: {answers:?}"
        );
    }
}

#[test]
fn an_add_on_does_not_learn_the_name_of_this_mac() {
    let world = World::new("name");
    let mut addon = world.open(ID);
    for what in ["hostname", "bootsessionuuid", "boottime"] {
        refused(&addon.try_to(&format!("ask\tkern.{what}")), what);
    }
    assert_eq!(addon.try_to("ask\tkern.osversion"), "ok");
}

#[test]
fn an_add_on_does_not_learn_which_mac_this_is() {
    let world = World::new("which");
    let mut addon = world.open(ID);
    for call in ["gethostuuid", "getfsstat", "getfsstat64"] {
        refused(&addon.try_to(&format!("system call\t{call}")), call);
    }
}

#[test]
fn an_add_on_runs_no_code_from_a_file_but_its_program() {
    let world = World::new("code");
    let mut addon = world.open(ID);
    // Where an add-on can put a library, and where it can come with one.
    for folder in [world.data(ID), world.addon(ID)] {
        let library = folder.join("library");
        build(&library, &["-dynamiclib"]);
        let answer = addon.on("load", &library);
        // By the sandbox. macOS does not always know that, and can name the signature of the library instead.
        assert!(answer.contains("blocked mmap()"), "{answer}");
    }
}

/// Banana ends the group when somebody has ended the keeper by force.
#[test]
fn an_add_on_cannot_leave_the_group_of_its_keeper() {
    let world = World::new("group");
    let mut addon = world.open(ID);
    for call in ["setsid", "setpgid"] {
        refused(&addon.try_to(&format!("system call\t{call}")), call);
    }
    refused(&addon.on("start over", &world.program(ID)), "posix_spawn");
}

#[test]
fn an_add_on_cannot_put_a_link_in_place_of_its_folder() {
    let world = World::new("place");
    let (data, home) = (world.data(ID), world.0.join("home"));
    let mut addon = world.open(ID);
    let inside = data.join("Temp");
    assert_eq!(addon.on("delete", &inside), "ok");
    refused(&addon.on("delete", &data), "delete");
    for elsewhere in [data.with_extension("old"), data.join("inside")] {
        let moved = format!("move\t{}\t{}", data.display(), elsewhere.display());
        assert_ne!(addon.try_to(&moved), "ok");
    }
    refused(&addon.on("permissions", &data), "permissions");
    let link = format!("link\t{}\t{}", data.display(), home.display());
    assert_ne!(addon.try_to(&link), "ok");
    drop(addon);
    // The next start is as good as the first one.
    let mut addon = world.open(ID);
    assert!(inside.is_dir());
    refused(&addon.on("read", &world.secret()), "the second time");
}

#[test]
fn an_add_on_does_not_open_when_something_else_is_in_place_of_its_folder() {
    let world = World::new("links");
    let home = world.0.join("home");
    let opens = || world.launch(ID, &world.program(ID)).is_ok();
    let (all, data) = (world.banana("addon-data"), world.data(ID));

    fs::create_dir(home.join(ID)).unwrap();
    symlink(&home, &all).unwrap();
    assert!(!opens(), "a link in place of the folder of all");
    fs::remove_file(&all).unwrap();

    fs::create_dir(&all).unwrap();
    for target in [&home, &all, Path::new("/nowhere")] {
        symlink(target, &data).unwrap();
        assert!(!opens(), "a link to {target:?}");
        fs::remove_file(&data).unwrap();
    }
    fs::write(&data, "a file").unwrap();
    assert!(!opens(), "a file");
    fs::remove_file(&data).unwrap();
    assert_eq!(fs::read_dir(home.join(ID)).unwrap().count(), 0);
    assert!(opens());
}

/// Uninstall moves the folder first. After that not even an add-on that is in it can change anything there.
#[test]
fn an_add_on_loses_its_folder_when_it_moves() {
    let world = World::new("moved");
    let mut addon = world.open(ID);
    assert_eq!(addon.on("go to", &world.data(ID)), "ok");
    assert_eq!(addon.try_to("write\tnote.txt"), "ok");
    let moved = world.banana("addon-data").join(format!(".removed-{ID}"));
    fs::rename(world.data(ID), &moved).unwrap();
    for what in [
        "write\tnote.txt",
        "write\tnew.txt",
        "make folder\tnew",
        "delete\tTemp",
    ] {
        refused(&addon.try_to(what), what);
    }
    assert!(moved.join("note.txt").is_file() && moved.join("Temp").is_dir());
}

#[test]
fn nothing_an_add_on_leaves_keeps_its_data_from_being_removed() {
    let world = World::new("remove");
    let data = world.data(ID);
    let mut addon = world.open(ID);
    let folder = data.join("closed");
    assert_eq!(addon.on("make folder", &folder), "ok");
    assert_eq!(addon.on("write", &folder.join("file")), "ok");
    refused(&addon.on("lock", &folder.join("file")), "a lock");
    refused(&addon.on("refuse delete", &folder.join("file")), "a rule");
    let link = format!(
        "link\t{}\t{}",
        folder.join("home").display(),
        world.0.join("home").display()
    );
    assert_eq!(addon.try_to(&link), "ok");
    assert_eq!(addon.on("permissions", &folder), "ok");
    drop(addon);
    world.launcher().remove_sandbox(ID).unwrap();
    assert!(fs::symlink_metadata(&data).is_err());
    assert_eq!(fs::read_to_string(world.secret()).unwrap(), "secret");
    assert!(world.program(ID).is_file());
}

#[test]
fn an_add_on_ends_when_banana_says_so_and_no_other_does() {
    let world = World::new("end");
    world.install("neighbor");
    let (mut addon, mut other) = (world.open(ID), world.open("neighbor"));
    let (number, keeper) = (addon.number("number"), addon.number("parent"));
    assert!(!addon.process.exited());
    // It pays no attention to the end of its input, nor to a signal.
    assert_eq!(addon.try_to("stay"), "ok");
    addon.stdin = None;
    signal("-TERM", number);
    // One for every process that is called banana gets to the keeper too, which has not done its work yet.
    signal("-TERM", keeper);
    thread::sleep(Duration::from_millis(200));
    assert!(runs(number) && !addon.process.exited());

    addon.process.kill();
    addon.wait_for_end();
    assert!(!runs(number) && !runs(keeper));
    assert_eq!(addon.next_answer(), "");
    addon.process.kill();
    assert!(addon.process.exited());

    let (number, keeper) = (other.number("number"), other.number("parent"));
    assert!(runs(number));
    drop(other);
    wait_until("the other one ended", || !runs(number));
    // Nothing is left of its keeper either, which only this process could keep in the list.
    wait_until("the list is clean", || state(keeper).is_none());
}

#[test]
fn an_add_on_that_ends_by_itself_has_ended() {
    let world = World::new("by-itself");
    let mut addon = world.open(ID);
    let keeper = addon.number("parent");
    addon.stdin = None;
    addon.wait_for_end();
    assert!(!runs(keeper));

    // Also when it has closed its standard error long before, which does not end it.
    let mut addon = world.open(ID);
    assert_eq!(addon.try_to("close errors"), "ok");
    thread::sleep(Duration::from_millis(200));
    let number = addon.number("number");
    assert!(runs(number) && !addon.process.exited());
    addon.stdin = None;
    addon.wait_for_end();
    let mut addon = world.open(ID);
    let number = addon.number("number");
    assert_eq!(addon.try_to("close errors"), "ok");
    assert_eq!(addon.try_to("stay"), "ok");
    drop(addon);
    wait_until("the quiet one ended", || !runs(number));
}

/// Nobody reads that, but it must not fill up either: then the add-on would stand still.
#[test]
fn an_add_on_can_say_a_lot_on_its_standard_error() {
    let world = World::new("noise");
    assert_eq!(world.open(ID).try_to("noise"), "ok");
}

#[test]
fn an_add_on_does_not_go_on_without_its_keeper() {
    let world = World::new("keeper");
    let mut addon = world.open(ID);
    let (number, keeper) = (addon.number("number"), addon.number("parent"));
    assert_eq!(addon.try_to("stay"), "ok");
    signal("-KILL", keeper);
    addon.wait_for_end();
    wait_until("the add-on ended", || !runs(number));
}

/// Another process that is Banana to its add-on. Dropping it kills it.
struct OtherBanana(Child);

impl OtherBanana {
    /// Runs [`banana_in_a_process_of_its_own`] in `world`, with file 9 and file 57 open and not marked to be closed.
    fn start(world: &World) -> Self {
        let _guard = banana_win32::spawn_guard();
        let test = "banana_in_a_process_of_its_own";
        let child = Command::new("/bin/bash")
            .args(["-c", r#"exec 9<"$1" 57>>"$1"; exec "$0" "${@:2}""#])
            .arg(env::current_exe().unwrap())
            .arg(world.secret())
            .args(["--exact", test, "--test-threads=1"])
            .env(FOR_TEST, &world.0)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        Self(child)
    }
}

impl Drop for OtherBanana {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Not a test by itself. [`OtherBanana::start`] starts this file again for it, and then it opens an add-on that does not end
/// when its input does, says about it what the test asks for, and stays.
#[test]
fn banana_in_a_process_of_its_own() {
    let Some(dir) = env::var_os(FOR_TEST) else {
        return;
    };
    // Not dropped, because the folder belongs to the test.
    let world = std::mem::ManuallyDrop::new(World(dir.into()));
    let mut addon = world.open(ID);
    let about = ["open files", "number", "parent", "stay"].map(|what| addon.try_to(what));
    let ready = world.0.join("ready");
    fs::write(&ready, about.join("\n")).unwrap();
    fs::rename(ready, world.0.join("about")).unwrap();
    thread::sleep(PATIENCE * 2);
}

#[test]
fn an_add_on_ends_with_a_banana_that_is_killed_and_gets_none_of_its_open_files() {
    let world = World::new("killed");
    let mut banana = OtherBanana::start(&world);
    let about = world.0.join("about");
    wait_until("the add-on is open", || about.exists());
    let about = fs::read_to_string(about).unwrap();
    let [files, number, keeper, "ok"] = about.lines().collect::<Vec<_>>()[..] else {
        panic!("{about}");
    };
    let (number, keeper): (u32, u32) = (number.parse().unwrap(), keeper.parse().unwrap());

    assert_eq!(files.trim(), "0 1 2");
    let has_secret = |process: u32| {
        let files = run(Command::new("/usr/sbin/lsof").args(["-nP", "-p", &process.to_string()]));
        let files = String::from_utf8_lossy(&files.stdout).into_owned();
        assert!(!files.is_empty(), "nothing about {process}");
        files.contains("secret.txt")
    };
    assert!(has_secret(banana.0.id()));
    assert!(!has_secret(keeper));

    assert!(runs(number) && runs(keeper));
    banana.0.kill().unwrap();
    banana.0.wait().unwrap();
    wait_until("the add-on ended", || !runs(number));
    wait_until("the keeper ended", || !runs(keeper));
}

/// Starts a keeper by hand with `request` on its lifeline. Gives what the add-on answers, and whether the keeper said that all
/// went well. `held` keeps the lifeline open, as Banana does.
fn keeper_by_hand(request: &[u8], held: bool) -> (String, bool) {
    let (end, mut lifeline) = io::pipe().unwrap();
    let mut keeper = {
        let _guard = banana_win32::spawn_guard();
        Command::new(BANANA)
            .arg(mac_keeper::ARGUMENT)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(end)
            .spawn()
            .unwrap()
    };
    lifeline.write_all(request).unwrap();
    let lifeline = held.then_some(lifeline);
    // It may be gone already.
    let _ = keeper.stdin.take().unwrap().write_all(b"number\n");
    let ended = keeper.wait_with_output().unwrap();
    drop(lifeline);
    (
        String::from_utf8(ended.stdout).unwrap(),
        ended.status.success(),
    )
}

#[test]
fn a_keeper_opens_only_what_the_banana_that_started_it_asks_for() {
    let world = World::new("by-hand");
    let line = |request: &Request| {
        let mut line = serde_json::to_vec(request).unwrap();
        line.push(b'\n');
        line
    };
    let whole = line(&world.request(process::id()));
    let (answer, went_well) = keeper_by_hand(&whole, true);
    assert!(
        answer.trim().parse::<u32>().is_ok() && went_well,
        "{answer}"
    );

    // What a program in a folder of its own could want to read.
    let home = world.0.join("home");
    fs::create_dir(home.join("bin")).unwrap();
    fs::copy(world.program(ID), home.join("bin/stand-in")).unwrap();
    symlink(&home, world.addon("a-link")).unwrap();
    let elsewhere = |id: &str| {
        line(&Request {
            id: id.to_owned(),
            program: home.join("bin/stand-in"),
            ..world.request(process::id())
        })
    };
    let cut = &whole[..whole.len() / 2];
    for (request, held, why) in [
        (
            &line(&world.request(process::id() + 1))[..],
            true,
            "another process asked",
        ),
        (&elsewhere("a-link"), true, "a link to another folder"),
        (&elsewhere("../../home"), true, "a way to another folder"),
        (&elsewhere(ID), true, "a program from another folder"),
        (cut, false, "Banana ended while it was asking"),
        (b"", false, "nobody asked"),
        (b"/bin/echo\n", true, "not a request"),
    ] {
        assert_eq!(
            keeper_by_hand(request, held),
            (String::new(), false),
            "{why}"
        );
    }
}

/// When the system starts Banana's program for somebody else, macOS takes what comes of it for Banana's own doing.
#[test]
fn a_keeper_does_nothing_for_the_system() {
    let world = World::new("system");
    let line = serde_json::to_string(&world.request(1)).unwrap();
    fs::write(world.0.join("request"), line + "\n").unwrap();
    fs::write(world.0.join("input"), "number\n").unwrap();
    // The shell ends before the request is there, and what it leaves behind gets process 1 as its parent.
    let script = r#"
        mkfifo "$1/lifeline"
        { sleep 0.5; cat "$1/request"; sleep 2; } >"$1/lifeline" &
        "$0" "$2" <"$1/input" >"$1/answer" 2<"$1/lifeline" &
        echo $! >"$1/keeper"
    "#;
    run(Command::new("/bin/bash")
        .args(["-c", script, BANANA])
        .arg(&world.0)
        .arg(mac_keeper::ARGUMENT)
        .stdout(Stdio::null())
        .stderr(Stdio::null()));
    let keeper = fs::read_to_string(world.0.join("keeper")).unwrap();
    let keeper = keeper.trim().parse().unwrap();
    wait_until("the keeper ended", || !runs(keeper));
    assert_eq!(fs::read_to_string(world.0.join("answer")).unwrap(), "");
}

#[test]
fn without_its_sandbox_an_add_on_does_not_open() {
    let world = World::new("no-sandbox");
    let request = world.request(process::id());
    let open = |tool: &str, profile: &str| -> io::Result<Output> {
        let _guard = banana_win32::spawn_guard();
        let mut addon = mac_keeper::sandboxed(Path::new(tool), profile, &request)?
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        // It may be gone already.
        let _ = addon.stdin.take().unwrap().write_all(b"number\n");
        addon.wait_with_output()
    };
    let opened = open(SANDBOX_EXEC, mac_keeper::PROFILE).unwrap();
    assert!(
        opened.status.success() && !opened.stdout.is_empty(),
        "{opened:?}"
    );
    for profile in [
        "",
        "(version 1",
        "(version 1) (deny default) (allow what-is-this)",
    ] {
        let opened = open(SANDBOX_EXEC, profile).unwrap();
        assert!(
            !opened.status.success() && opened.stdout.is_empty(),
            "{opened:?}"
        );
    }
    assert!(open("/usr/bin/no-such-tool", mac_keeper::PROFILE).is_err());

    // The sandbox refuses a program that a link leads to, and then nothing else opens it.
    let link = world.0.join("link");
    symlink(world.addon(ID), &link).unwrap();
    let mut addon = Addon::new(world.launch(ID, &link.join("bin/stand-in")).unwrap());
    assert_eq!(addon.try_to("number"), "");
    addon.wait_for_end();
}
