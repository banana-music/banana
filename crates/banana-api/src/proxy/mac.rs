//! The proxy set in macOS, in System Settings under Network, Details, Proxies.
//!
//! `scutil --proxy` tells it: Apple's own program, on every Mac, which reads the settings of the network in use and changes
//! nothing. The call behind it, `SCDynamicStoreCopyProxies`, would need `unsafe` code, which this crate forbids. The names
//! are those of `SCSchemaDefinitions.h`.

use super::{AddonProxy, ThisPc, for_addon, proxy_at};
use std::{
    io::Read as _,
    net::{Ipv4Addr, Ipv6Addr},
    process::{Child, Command, ExitStatus, Stdio},
    sync::{Mutex, OnceLock, PoisonError, mpsc},
    thread,
    time::{Duration, Instant},
};
use ureq::Proxy;

const SCUTIL: &str = "/usr/sbin/scutil";
/// How long an answer may take, with the end of the program. It takes about 3 ms, and a request
/// waits for it.
const LIMIT: Duration = Duration::from_millis(500);
/// How long nobody asks again after a question without an answer, so several requests in a row wait for one.
const PAUSE: Duration = Duration::from_secs(5);

type Log = Box<dyn Fn(&str) + Send + Sync>;
static LOG: OnceLock<Log> = OnceLock::new();

/// Where a line goes when macOS doesn't tell its proxies. The line is a fixed one, without an address or a name. Only the
/// first call counts.
pub fn log_proxy_to(log: impl Fn(&str) + Send + Sync + 'static) {
    let _ = LOG.set(Box::new(log));
}

/// The last answer to one question.
struct Answers {
    last: Mutex<Option<Answer>>,
    /// The line for the log when there is no answer.
    failure: &'static str,
}

struct Answer {
    at: Instant,
    text: Option<String>,
}

impl Answers {
    const fn new(failure: &'static str) -> Self {
        Self {
            last: Mutex::new(None),
            failure,
        }
    }

    /// The answer for someone who came at `came`. Whoever comes while the question is being asked waits here and gets the
    /// same answer. Whoever comes later asks again, except shortly after a failure.
    fn get(&self, came: Instant, ask: impl FnOnce() -> Option<String>) -> Option<String> {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(answer) = &*last
            && (answer.at >= came || (answer.text.is_none() && answer.at.elapsed() < PAUSE))
        {
            return answer.text.clone();
        }
        let text = ask();
        let failed_before = last.as_ref().is_some_and(|answer| answer.text.is_none());
        *last = Some(Answer {
            at: Instant::now(),
            text: text.clone(),
        });
        drop(last);
        // One line for a row of failures.
        if text.is_none()
            && !failed_before
            && let Some(log) = LOG.get()
        {
            log(self.failure);
        }
        text
    }
}

/// What macOS says of its proxies.
pub(super) fn settings() -> Option<String> {
    static ANSWERS: Answers = Answers::new("proxy: the settings of macOS could not be read");
    #[cfg(test)]
    tests::QUESTIONS.with(|questions| questions.set(questions.get() + 1));
    ANSWERS.get(Instant::now(), || ask(SCUTIL, &["--proxy"]))
}

/// What `program` prints. None when it fails or has not ended after [`LIMIT`], also when it has printed everything by then.
fn ask(program: &str, args: &[&str]) -> Option<String> {
    let deadline = Instant::now() + LIMIT;
    let mut asked = {
        let _guard = banana_win32::spawn_guard();
        Command::new(program)
            .args(args)
            .env_clear()
            .current_dir("/")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?
    };
    let mut printed = asked.stdout.take()?;
    let (tell, told) = mpsc::channel();
    thread::spawn(move || {
        let mut text = String::new();
        let read = printed.read_to_string(&mut text);
        let _ = tell.send(read.is_ok().then_some(text));
    });
    let text = told.recv_timeout(LIMIT).ok().flatten();
    let Some(ended) = ended_by(&mut asked, deadline) else {
        let _ = asked.kill();
        // Even now it may take its time to end, and nobody waits for that but this thread.
        thread::spawn(move || asked.wait());
        return None;
    };
    text.filter(|_| ended.success())
}

/// How `program` ended. None when it still runs at `deadline`.
fn ended_by(program: &mut Child, deadline: Instant) -> Option<ExitStatus> {
    loop {
        if let Some(ended) = program.try_wait().ok()? {
            return Some(ended);
        }
        if Instant::now() >= deadline {
            return None;
        }
        thread::sleep(Duration::from_millis(1));
    }
}

/// The proxy for HTTPS, as every request of Banana's is. A proxy for another protocol or SOCKS, a setup script and
/// automatic detection don't count, as on Windows. A proxy that wants a sign-in is asked without one: macOS keeps the
/// password in the Keychain, and Banana doesn't read it.
pub(super) fn proxy(settings: &str) -> Option<Proxy> {
    if value(settings, "HTTPSEnable") != Some("1") {
        return None;
    }
    let host = value(settings, "HTTPSProxy")?.trim_end_matches('/');
    let mut address = if host.parse::<Ipv6Addr>().is_ok() {
        format!("[{host}]")
    } else {
        host.to_owned()
    };
    if let Some(port) = value(settings, "HTTPSPort") {
        address = format!("{address}:{port}");
    }
    proxy_at(&address, exceptions(settings))
}

/// The same proxy for an add-on, by the rules for every add-on.
pub(super) fn addon_proxy(settings: &str, this_mac: ThisPc<'_>) -> Option<AddonProxy> {
    for_addon(&proxy(settings)?, exceptions(settings), this_mac)
}

/// The IPv4 addresses that programs on a Mac take `host` for when it isn't written in the usual four plain parts: one to
/// four parts, where the last one fills what is left, each decimal, octal after `0` or hexadecimal after `0x`. The resolver
/// of macOS reads four parts with zeros in front as decimal, and `inet_aton` reads them as octal, so there can be two.
pub(super) fn loose_addresses(host: &str) -> Vec<Ipv4Addr> {
    let decimal = || {
        let parts: Vec<u8> = host.split('.').map(decimal).collect::<Option<_>>()?;
        Some(Ipv4Addr::from(<[u8; 4]>::try_from(parts).ok()?))
    };
    [decimal(), inet_aton(host)].into_iter().flatten().collect()
}

fn decimal(part: &str) -> Option<u8> {
    // `parse` takes a plus sign.
    part.bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| part.parse().ok())?
}

fn inet_aton(host: &str) -> Option<Ipv4Addr> {
    let parts: Vec<u64> = host.split('.').map(number).collect::<Option<_>>()?;
    let (&last, first) = parts.split_last()?;
    if first.is_empty() {
        // Only its last 32 bits count.
        return Some(Ipv4Addr::from(last as u32));
    }
    let left = 32 - 8 * u32::try_from(first.len()).ok().filter(|&count| count < 4)?;
    if last >> left != 0 || first.iter().any(|&part| part > 0xff) {
        return None;
    }
    let first = first.iter().fold(0, |sum, part| sum << 8 | part);
    u32::try_from(first << left | last).ok().map(Ipv4Addr::from)
}

/// A part of an address. A number too big for 64 bits counts as the biggest one, as in C.
fn number(part: &str) -> Option<u64> {
    let hexadecimal = part.strip_prefix("0x").or_else(|| part.strip_prefix("0X"));
    let (digits, radix) = match (hexadecimal, part) {
        (Some(digits), _) => (digits, 16),
        (None, "0") => ("0", 10),
        (None, _) => part
            .strip_prefix('0')
            .map_or((part, 10), |digits| (digits, 8)),
    };
    if digits.is_empty() || !digits.chars().all(|digit| digit.is_digit(radix)) {
        return None;
    }
    Some(u64::from_str_radix(digits, radix).unwrap_or(u64::MAX))
}

/// The value of `name` in the outermost dictionary, whose lines are indented by two spaces. macOS adds one for each network
/// further in, which only counts for a program that chose that network.
fn value<'a>(settings: &'a str, name: &str) -> Option<&'a str> {
    settings.lines().find_map(|line| {
        let (key, value) = line.strip_prefix("  ")?.split_once(" : ")?;
        (key == name).then_some(value.trim())
    })
}

/// The hosts that macOS reaches without the proxy. "Exclude simple hostnames" is not among them: no host that Banana asks
/// has a name without a dot.
fn exceptions(settings: &str) -> impl Iterator<Item = &str> {
    settings
        .lines()
        .skip_while(|line| *line != "  ExceptionsList : <array> {")
        .skip(1)
        .take_while(|line| *line != "  }")
        .filter_map(|line| Some(line.split_once(" : ")?.1.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, fs, net::ToSocketAddrs as _, path::Path};

    thread_local! {
        /// How often this thread has asked for the settings of macOS.
        pub(super) static QUESTIONS: Cell<usize> = const { Cell::new(0) };
    }

    /// What `scutil --proxy` prints: `lines` with the exceptions every Mac starts with, and a network of its own further in.
    fn printed(lines: &[&str]) -> String {
        let lines: String = lines.iter().map(|line| format!("  {line}\n")).collect();
        format!(
            "<dictionary> {{\n  ExceptionsList : <array> {{\n    0 : *.local\n    1 : 169.254/16\n    2 : *.corp\n    3 : intranet.example\n  }}\n  FTPPassive : 1\n{lines}  __SCOPED__ : <dictionary> {{\n    en7 : <dictionary> {{\n      HTTPSEnable : 1\n      HTTPSPort : 9\n      HTTPSProxy : 10.9.9.9\n      HTTPSUser : other\n    }}\n  }}\n}}\n"
        )
    }

    fn https(host: &str, port: &str) -> String {
        printed(&[
            "HTTPSEnable : 1",
            &format!("HTTPSPort : {port}"),
            &format!("HTTPSProxy : {host}"),
        ])
    }

    fn read(settings: &str) -> Option<(String, u16)> {
        proxy(settings).map(|proxy| (proxy.host().to_owned(), proxy.port()))
    }

    #[test]
    fn the_https_proxy_of_macos_is_read() {
        for (host, port, expected) in [
            ("proxy.corp", "8080", ("proxy.corp", 8080)),
            ("127.0.0.1", "3128", ("127.0.0.1", 3128)),
            ("http://proxy.corp/", "8080", ("proxy.corp", 8080)),
            ("fd00::1", "8080", ("[fd00::1]", 8080)),
            ("[fd00::1]", "8080", ("[fd00::1]", 8080)),
        ] {
            let expected = Some((expected.0.to_owned(), expected.1));
            assert_eq!(read(&https(host, port)), expected, "{host}");
        }
        assert_eq!(
            read(&printed(&["HTTPSEnable : 1", "HTTPSProxy : proxy.corp"])),
            Some(("proxy.corp".into(), 80)),
            "without a port, as on Windows"
        );
        let signed =
            https("proxy.corp", "8080").replace("  FTPPassive", "  HTTPSUser : nate\n  FTPPassive");
        let signed = proxy(&signed).unwrap();
        assert_eq!((signed.host(), signed.username()), ("proxy.corp", None));
    }

    #[test]
    fn an_add_on_hears_of_the_proxy_of_macos_only_when_it_can_reach_it() {
        let this_mac = ThisPc {
            name: None,
            has_address: &|address| address.to_string() == "192.168.1.20",
            loose: loose_addresses,
        };
        let told = |settings: &str| addon_proxy(settings, this_mac).map(|proxy| proxy.https_proxy);
        let elsewhere = https("proxy.corp", "8080");
        assert_eq!(told(&elsewhere).as_deref(), Some("http://proxy.corp:8080"));
        for host in ["127.0.0.1", "localhost", "192.168.1.20"] {
            assert_eq!(told(&https(host, "3128")), None, "{host}");
        }
        // This Mac in other forms: loopback, no address and its own one in the network.
        for host in [
            "127.1",
            "127.0.1",
            "2130706433",
            "0x7f.1",
            "0X7F000001",
            "0177.1",
            "0177.0.0.1",
            "127.0.0.01",
            "0",
            "0x0",
            "192.168.276",
            "3232235796",
            "0xc0.0xa8.1.024",
            "192.168.001.020",
        ] {
            assert_eq!(told(&https(host, "3128")), None, "{host}");
        }
        // Other computers, and names that only look like a number.
        for host in ["192.168.277", "10.1", "0x0a.1", "127.example", "0x7f.corp"] {
            assert!(told(&https(host, "3128")).is_some(), "{host}");
        }
        assert_eq!(told(&elsewhere.replace("*.local", "*")), None);
        assert_eq!(told(&printed(&["HTTPSEnable : 0"])), None);
    }

    #[test]
    fn a_loose_address_is_read_as_macos_reads_it() {
        for (host, mut read) in [
            ("127.1", vec![[127, 0, 0, 1]]),
            ("127.0.1", vec![[127, 0, 0, 1]]),
            ("127.256", vec![[127, 0, 1, 0]]),
            ("127.16777215", vec![[127, 255, 255, 255]]),
            ("2130706433", vec![[127, 0, 0, 1]]),
            ("6425673729", vec![[127, 0, 0, 1]]),
            ("0x7f000001", vec![[127, 0, 0, 1]]),
            ("017700000001", vec![[127, 0, 0, 1]]),
            ("0177.0.0.1", vec![[177, 0, 0, 1], [127, 0, 0, 1]]),
            ("010.0.0.1", vec![[10, 0, 0, 1], [8, 0, 0, 1]]),
            ("127.0.08.1", vec![[127, 0, 8, 1]]),
        ] {
            let read: Vec<_> = read.drain(..).map(Ipv4Addr::from).collect();
            let ours = loose_addresses(host);
            assert_eq!(ours, read, "{host}");
            // The resolver itself, which asks nobody about a number.
            let theirs = (host, 80).to_socket_addrs().unwrap().next().unwrap();
            assert_eq!(theirs.ip(), ours[0], "{host}");
        }
        for host in [
            "",
            ".",
            "127..1",
            "127.1.",
            "0x",
            "0x.1",
            "08.1",
            "127.0x",
            "+127.1",
            "127.+0.0.1",
            "256.1",
            "1.2.3.256",
            "127.16777216",
            "1.2.3.4.5",
            "0b1.1",
            "0x7g.1",
            "proxy.corp",
            "abc",
        ] {
            assert!(loose_addresses(host).is_empty(), "{host}");
        }
    }

    #[test]
    fn what_banana_does_not_follow_is_no_proxy() {
        for lines in [
            &[][..],
            // Turned off, macOS may keep the address.
            &[
                "HTTPSEnable : 0",
                "HTTPSPort : 8080",
                "HTTPSProxy : proxy.corp",
            ],
            &["HTTPSPort : 8080", "HTTPSProxy : proxy.corp"],
            &["HTTPSEnable : 1", "HTTPSPort : 8080"],
            &[
                "HTTPEnable : 1",
                "HTTPPort : 8080",
                "HTTPProxy : proxy.corp",
            ],
            &[
                "SOCKSEnable : 1",
                "SOCKSPort : 1080",
                "SOCKSProxy : proxy.corp",
            ],
            &[
                "ProxyAutoConfigEnable : 1",
                "ProxyAutoConfigURLString : https://proxy.corp/a.pac",
            ],
            &["ProxyAutoDiscoveryEnable : 1"],
        ] {
            assert_eq!(read(&printed(lines)), None, "{lines:?}");
        }
        for (host, port) in [
            ("", "8080"),
            ("a b", "8080"),
            ("socks5://proxy.corp", "1080"),
            ("user@proxy.corp", "8080"),
            ("proxy.corp", "port"),
            ("proxy.corp", "70000"),
        ] {
            assert_eq!(read(&https(host, port)), None, "{host}:{port}");
        }
        for nothing in ["", "<dictionary> {\n}\n", "No proxy\n"] {
            assert_eq!(read(nothing), None, "{nothing:?}");
        }
    }

    #[test]
    fn hosts_on_the_list_of_macos_are_reached_directly() {
        let proxy = proxy(&https("127.0.0.1", "8080")).unwrap();
        let direct = |url: &str| proxy.is_no_proxy(&url.parse().unwrap());
        for host in ["mac.local", "a.corp", "intranet.example"] {
            assert!(direct(&format!("https://{host}/x")), "{host}");
        }
        for host in ["github.com", "corp", "en7", "10.9.9.9"] {
            assert!(!direct(&format!("https://{host}/x")), "{host}");
        }
    }

    #[test]
    fn a_program_that_fails_says_nothing() {
        assert_eq!(ask("/bin/echo", &["a", "b"]).as_deref(), Some("a b\n"));
        assert_eq!(ask("/usr/bin/false", &[]), None);
        assert_eq!(ask("/nothing/here", &[]), None);
    }

    /// In place of `scutil`: one that prints nothing, one that stops halfway, and one that prints everything, closes its
    /// output and stays.
    #[test]
    fn a_program_that_never_ends_holds_nobody_up() {
        for script in [
            "exec /bin/sleep 60",
            "echo '<dictionary> {'; exec /bin/sleep 60",
            "echo '<dictionary> {'; echo '}'; exec /bin/sleep 60 >&-",
        ] {
            let start = Instant::now();
            assert_eq!(ask("/bin/sh", &["-c", script]), None, "{script}");
            assert!(start.elapsed() < LIMIT * 6, "{script}");
        }
    }

    #[test]
    fn who_asks_at_the_same_time_shares_one_answer() {
        let answers = Answers::new("");
        let came = Instant::now();
        let first = answers.get(came, || Some("first".into()));
        assert_eq!(first.as_deref(), Some("first"));
        let waited = answers.get(came, || panic!("the answer came while this one waited"));
        assert_eq!(waited.as_deref(), Some("first"));
        thread::sleep(Duration::from_millis(1));
        let later = answers.get(Instant::now(), || Some("second".into()));
        assert_eq!(later.as_deref(), Some("second"), "a proxy may have changed");
    }

    #[test]
    fn a_failure_is_logged_once_and_not_asked_again_at_once() {
        static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());
        const LINE: &str = "proxy: only this test";
        log_proxy_to(|line| LINES.lock().unwrap().push(line.to_owned()));
        let answers = Answers::new(LINE);
        assert_eq!(answers.get(Instant::now(), || None), None);
        thread::sleep(Duration::from_millis(1));
        let soon = answers.get(Instant::now(), || panic!("asked again at once"));
        assert_eq!(soon, None);
        // As if the pause were over.
        let over = Instant::now().checked_sub(PAUSE).unwrap();
        answers.last.lock().unwrap().as_mut().unwrap().at = over;
        assert_eq!(answers.get(Instant::now(), || None), None);
        answers.last.lock().unwrap().as_mut().unwrap().at = over;
        let back = answers.get(Instant::now(), || Some("back".into()));
        assert_eq!(back.as_deref(), Some("back"));
        let lines = LINES.lock().unwrap();
        assert_eq!(lines.iter().filter(|line| *line == LINE).count(), 1);
    }

    /// The core makes these before it answers the page.
    #[test]
    fn macos_is_asked_for_a_request_and_not_for_an_agent() {
        let _lyrics = crate::lrclib::Lrclib::new("test");
        let _pictures = crate::soundcloud::HttpOEmbed::new();
        assert_eq!(QUESTIONS.get(), 0);
        let agent = ureq::Agent::new_with_defaults();
        let _request = crate::through_system_proxy(agent.get("https://a.test/"));
        let asked = usize::from(Proxy::try_from_env().is_none());
        assert_eq!(QUESTIONS.get(), asked);
    }

    /// The same for the agents of the other files, and every request of theirs asks. The Apple crate checks its own.
    #[test]
    fn every_long_lived_agent_asks_for_each_request() {
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        for (file, requests) in [
            ("banana-api/src/lrclib.rs", 1),
            ("banana-api/src/soundcloud/oembed.rs", 2),
            ("banana-desktop/src/apple/artist_look/mod.rs", 1),
        ] {
            let source = fs::read_to_string(crates.join(file)).unwrap();
            let count = |code: &str| source.matches(code).count();
            assert_eq!(count("::agent_proxy()"), 1, "{file}");
            let asks = count("::system_proxy()") + count("::through_system_proxy(");
            assert_eq!(asks, requests, "{file}");
        }
        // The account's requests ask through one function, so each of them has to go through it.
        let account = |file| {
            let folder = crates.join("banana-desktop/src/account");
            fs::read_to_string(folder.join(file)).unwrap()
        };
        let net = account("net.rs");
        assert_eq!(net.matches("::agent_proxy()").count(), 1);
        assert_eq!(net.matches("::through_system_proxy(").count(), 1);
        assert_eq!(net.matches("proxied(agent, site, request).").count(), 2);
        let pictures = account("pictures.rs");
        assert_eq!(
            pictures
                .matches("net::proxied(agent, site, request).")
                .count(),
            1
        );
        assert_eq!(pictures.matches(".call()").count(), 1);
    }

    /// Only that macOS answers in the form that is read here. The settings of this Mac stay out of what a failure prints.
    #[test]
    fn macos_answers() {
        let settings = settings().expect("scutil answers");
        assert!(settings.starts_with("<dictionary> {\n") && settings.ends_with("}\n"));
    }

    #[test]
    fn an_add_on_asks_macos_for_its_proxy() {
        let this_mac = ThisPc {
            name: None,
            has_address: &|_| false,
            loose: loose_addresses,
        };
        let before = QUESTIONS.get();
        super::super::os_addon_proxy(this_mac);
        assert_eq!(QUESTIONS.get(), before + 1);
    }
}
