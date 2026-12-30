//! The job of a Mac with real programs of the system: `sh`, `sleep`, `env` and `printf`. Every process is started here and is
//! ended here, and nothing else is touched.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread::sleep;
use std::time::{Duration, Instant};

use crate::spawn::command;
use crate::{KillOnCloseJob, SpawnRequest, SpawnedProcess, spawn_guard, spawn_in_job};

/// How long a test waits for something that is about to happen, on a Mac with much else to do.
const PATIENCE: Duration = Duration::from_secs(30);
/// Makes [`banana_in_a_process_of_its_own`] do something.
const FOR_TEST: &str = "BANANA_MAC_JOB_TEST";
/// A helper that says its number and the one of a program it starts, and does not end when its input does.
const TWO: &str = "/bin/sleep 300 & echo $$ $!; wait";

fn os(args: &[&str]) -> Vec<OsString> {
    args.iter().map(OsString::from).collect()
}

fn start(job: &KillOnCloseJob, exe: &str, args: &[&str]) -> SpawnedProcess {
    let request = SpawnRequest {
        exe: Path::new(exe),
        args: &os(args),
        env: &[],
    };
    spawn_in_job(job, &request).expect("spawn")
}

fn shell(job: &KillOnCloseJob, script: &str) -> SpawnedProcess {
    start(job, "/bin/sh", &["-c", script])
}

fn read_all(mut file: File) -> String {
    let mut text = String::new();
    file.read_to_string(&mut text).expect("read");
    text
}

/// The numbers in the first line that a process writes.
fn numbers(from: impl Read) -> Vec<u32> {
    let mut line = String::new();
    BufReader::new(from).read_line(&mut line).expect("line");
    line.split_whitespace()
        .map(|number| number.parse().expect("number"))
        .collect()
}

/// Whether process `number` still runs. One that has ended stays in the list as `Z` until its parent asks how it went.
fn runs(number: u32) -> bool {
    let state = listed(number);
    !state.is_empty() && !state.starts_with('Z')
}

/// How macOS lists process `number`. Empty when it is not in the list.
fn listed(number: u32) -> String {
    let _guard = spawn_guard();
    let output = Command::new("/bin/ps")
        .args(["-o", "stat=", "-p", &number.to_string()])
        .output()
        .expect("ps");
    let state = String::from_utf8(output.stdout).expect("text");
    state.trim().to_owned()
}

fn signal(name: &str, number: u32) {
    let _guard = spawn_guard();
    let sent = Command::new("/bin/kill")
        .args([name, &number.to_string()])
        .status()
        .expect("kill");
    assert!(sent.success(), "{name} {number}");
}

#[track_caller]
fn wait_until(what: &str, mut is_so: impl FnMut() -> bool) {
    let until = Instant::now() + PATIENCE;
    while !is_so() {
        assert!(Instant::now() < until, "not in time: {what}");
        sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_child_and_its_own_child_die_with_the_job() {
    let job = KillOnCloseJob::new().expect("job");
    let keeper = Arc::clone(&job.keeper);
    let mut spawned = shell(&job, TWO);
    let two = numbers(&spawned.stdout);
    // The shell, `arch` and the program are one process.
    assert_eq!(two[0], spawned.process.id());
    assert!(two.iter().all(|number| runs(*number)) && runs(keeper.group));
    assert_eq!(spawned.process.try_wait().expect("try"), None);

    drop(job);
    for number in two {
        wait_until("a process of the job ended", || !runs(number));
    }
    assert_eq!(listed(keeper.group), "");
    assert_eq!(spawned.process.wait().expect("wait"), 128 + 9);
    assert_eq!(keeper.told.load(Ordering::Relaxed), 0, "the keeper did it");
}

#[test]
fn what_a_child_leaves_behind_dies_with_the_job() {
    let job = KillOnCloseJob::new().expect("job");
    let mut spawned = shell(&job, "/bin/sleep 300 & echo $!; exit 3");
    let left = numbers(&spawned.stdout)[0];
    assert_eq!(spawned.process.wait().expect("wait"), 3);
    assert!(runs(left));
    drop(job);
    wait_until("the program left behind ended", || !runs(left));
}

#[test]
fn a_job_leaves_another_one_alone() {
    let first = KillOnCloseJob::new().expect("job");
    let second = KillOnCloseJob::new().expect("job");
    let mut inside = start(&first, "/bin/sleep", &["300"]);
    let mut outside = start(&second, "/bin/sleep", &["300"]);
    drop(first);
    assert_eq!(inside.process.wait().expect("wait"), 128 + 9);
    assert_eq!(outside.process.try_wait().expect("try"), None);
}

#[test]
fn the_three_pipes_are_the_childs_alone() {
    let job = KillOnCloseJob::new().expect("job");
    let SpawnedProcess {
        mut process,
        mut stdin,
        stdout,
        stderr,
    } = shell(&job, "read -r line; echo \"got $line\"; echo oops >&2; cat");
    stdin.write_all(b"hello pipe\nmore\n").expect("write");
    // Its input ends here, while the lifeline is still open.
    drop(stdin);
    assert_eq!(read_all(stdout), "got hello pipe\nmore\n");
    assert_eq!(read_all(stderr), "oops\n");
    assert_eq!(process.wait().expect("wait"), 0);
    assert!(!job.keeper.ended());
}

#[test]
fn arguments_arrive_exactly_and_the_environment_is_only_what_was_passed() {
    let job = KillOnCloseJob::new().expect("job");
    let odd = ["a b", "", "-e", "$HOME", "\"*'", "é\n", "x=y"];
    let mut args = vec!["%s|"];
    args.extend(odd);
    let printed = start(&job, "/usr/bin/printf", &args);
    assert_eq!(read_all(printed.stdout), format!("{}|", odd.join("|")));

    // A folder with a `=` in its name, which `env` would take for a variable.
    let folder = std::env::temp_dir().join(format!("banana-mac-job={}", std::process::id()));
    fs::create_dir_all(&folder).expect("folder");
    let exe = folder.join("env");
    std::os::unix::fs::symlink("/usr/bin/env", &exe).expect("link");
    let env = [("BANANA_ONE", "1 2=3"), ("EMPTY", "")]
        .map(|(name, value)| (OsString::from(name), OsString::from(value)));
    let request = SpawnRequest {
        exe: &exe,
        args: &[],
        env: &env,
    };
    let mut listed = spawn_in_job(&job, &request).expect("spawn");
    assert_eq!(read_all(listed.stdout), "BANANA_ONE=1 2=3\nEMPTY=\n");
    assert_eq!(listed.process.wait().expect("wait"), 0);
    fs::remove_dir_all(folder).expect("remove");
}

#[test]
fn exit_codes_and_kill() {
    let job = KillOnCloseJob::new().expect("job");
    let mut quick = shell(&job, "exit 7");
    assert_eq!(quick.process.wait().expect("wait"), 7);
    assert_eq!(quick.process.try_wait().expect("try"), Some(7));
    assert!(quick.process.kill().is_ok(), "an ended process is fine");

    let mut long = start(&job, "/bin/sleep", &["300"]);
    assert_eq!(long.process.try_wait().expect("try"), None);
    long.process.kill().expect("kill");
    assert_eq!(long.process.wait().expect("wait"), 128 + 9);
}

#[test]
fn bad_input_is_refused_before_anything_starts() {
    let job = KillOnCloseJob::new().expect("job");
    let refused = |exe: &str, args: &[&str], name: &str| {
        let request = SpawnRequest {
            exe: Path::new(exe),
            args: &os(args),
            env: &[(OsString::from(name), OsString::from("x"))],
        };
        spawn_in_job(&job, &request).is_err()
    };
    assert!(!refused("/bin/sh", &["-c", "exit 0"], "A"));
    assert!(refused("/bin/sh", &["bad\0arg"], "A"));
    assert!(refused("/bin/sh", &[], "A=B"));
    assert!(refused("/bin/sh", &[], ""));
    assert!(refused("/no/such/folder/x", &[], "A"));
    assert!(refused("/bin", &[], "A"));
    assert!(refused("bin/sh", &[], "A"));
    // A file that nobody may run.
    assert!(refused("/etc/hosts", &[], "A"));
}

/// The same command as [`spawn_in_job`] starts, from a shell that has file 9 and file 57 open and not marked to be closed.
#[test]
fn only_the_three_pipes_are_inherited() {
    let open_files = |closes: bool| {
        let args = os(&[
            "-c",
            "for file in 0 1 2 9 57; do [ -e /dev/fd/$file ] && echo $file; done; :",
        ]);
        let request = SpawnRequest {
            exe: Path::new("/bin/sh"),
            args: &args,
            env: &[],
        };
        let ours = command(&request).expect("command");
        let mut outer = Command::new("/bin/bash");
        outer.args(["-c", "exec 9</dev/null 57</dev/null; exec \"$@\"", "outer"]);
        if closes {
            outer.arg(ours.get_program()).args(ours.get_args());
        } else {
            outer.arg(request.exe).args(request.args);
        }
        let _guard = spawn_guard();
        let output = outer.stdin(Stdio::null()).output().expect("shell");
        String::from_utf8(output.stdout).expect("text")
    };
    assert_eq!(open_files(true), "0\n1\n2\n");
    assert_eq!(open_files(false), "0\n1\n2\n9\n57\n", "the check can fail");
}

#[test]
fn a_polite_signal_does_not_end_the_keeper() {
    let job = KillOnCloseJob::new().expect("job");
    let mut spawned = shell(&job, TWO);
    let two = numbers(&spawned.stdout);
    // Nothing tells when the keeper is ready to ignore them, but it started before the helper did.
    sleep(Duration::from_millis(500));
    for name in ["-HUP", "-INT", "-TERM"] {
        signal(name, job.keeper.group);
    }
    sleep(Duration::from_millis(200));
    assert!(!job.keeper.ended());
    assert_eq!(spawned.process.try_wait().expect("try"), None);
    // The helper itself can be asked to end.
    signal("-TERM", two[0]);
    assert_eq!(spawned.process.wait().expect("wait"), 128 + 15);
}

#[test]
fn a_child_does_not_go_on_without_its_keeper() {
    for asked in [true, false] {
        let job = KillOnCloseJob::new().expect("job");
        let mut spawned = shell(&job, TWO);
        let two = numbers(&spawned.stdout);
        signal("-KILL", job.keeper.group);
        // Not `ended`, which would already end the group.
        wait_until("the keeper ended", || !runs(job.keeper.group));
        let keeper = Arc::clone(&job.keeper);
        if asked {
            wait_until("the child ended", || {
                spawned.process.try_wait().expect("try") == Some(128 + 9)
            });
        } else {
            drop(job);
            assert_eq!(spawned.process.wait().expect("wait"), 128 + 9);
        }
        wait_until("its own child ended", || !runs(two[1]));
        // The number is free now, so it was told once and not again.
        assert_eq!(spawned.process.try_wait().expect("try"), Some(128 + 9));
        assert_eq!(keeper.told.load(Ordering::Relaxed), 1);
    }
}

#[test]
fn a_keeper_that_hangs_ends_with_its_group_and_leaves_no_trace() {
    let job = KillOnCloseJob::new().expect("job");
    let keeper = Arc::clone(&job.keeper);
    let mut spawned = shell(&job, TWO);
    let two = numbers(&spawned.stdout);
    signal("-STOP", keeper.group);
    drop(job);
    assert_eq!(keeper.told.load(Ordering::Relaxed), 1);
    assert_eq!(listed(keeper.group), "", "nobody asked how it ended");
    assert_eq!(spawned.process.wait().expect("wait"), 128 + 9);
    wait_until("its own child ended", || !runs(two[1]));
}

/// Another process that is Banana to its helper. Dropping it kills it, as `kill -9` does.
struct OtherBanana(Child);

impl Drop for OtherBanana {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Not a test by itself. [`a_child_ends_with_a_banana_that_is_killed`] starts this file again for it, and then it starts a
/// helper, writes the numbers of the processes to the file it was given, and stays.
#[test]
fn banana_in_a_process_of_its_own() {
    let Some(about) = std::env::var_os(FOR_TEST).map(PathBuf::from) else {
        return;
    };
    let job = KillOnCloseJob::new().expect("job");
    let spawned = shell(&job, TWO);
    let two = numbers(&spawned.stdout);
    let ready = about.with_extension("new");
    fs::write(
        &ready,
        format!("{} {} {}", job.keeper.group, two[0], two[1]),
    )
    .expect("write");
    fs::rename(ready, about).expect("rename");
    sleep(PATIENCE * 2);
}

#[test]
fn a_child_ends_with_a_banana_that_is_killed() {
    let about = std::env::temp_dir().join(format!("banana-mac-job-{}", std::process::id()));
    let banana = {
        let _guard = spawn_guard();
        Command::new(std::env::current_exe().expect("test exe"))
            .args(["--exact", "job_mac_tests::banana_in_a_process_of_its_own"])
            .arg("--test-threads=1")
            .env(FOR_TEST, &about)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("another Banana")
    };
    let banana = OtherBanana(banana);
    wait_until("the helper is there", || about.exists());
    let all = numbers(File::open(&about).expect("numbers"));
    fs::remove_file(about).expect("remove");
    assert_eq!(all.len(), 3);
    assert!(all.iter().all(|number| runs(*number)), "{all:?}");
    drop(banana);
    for number in all {
        wait_until("it ended with its Banana", || !runs(number));
    }
}
