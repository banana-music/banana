//! Windows-only tests for `spawn_in_job`. Every child is a short-lived system tool started here; nothing else is touched.

use std::ffi::OsString;
use std::fs::File;
use std::io::{Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{ERROR_BROKEN_PIPE, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Security::SECURITY_ATTRIBUTES;
use windows::Win32::System::Pipes::{CreatePipe, PeekNamedPipe};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};

use crate::{KillOnCloseJob, SpawnRequest, SpawnedProcess, spawn_in_job};

fn cmd_exe() -> PathBuf {
    let root = std::env::var_os("SystemRoot").expect("SystemRoot is set on Windows");
    PathBuf::from(root).join("System32").join("cmd.exe")
}

fn os(args: &[&str]) -> Vec<OsString> {
    args.iter().map(OsString::from).collect()
}

fn system_env() -> Vec<(OsString, OsString)> {
    let root = std::env::var_os("SystemRoot").expect("SystemRoot");
    let mut path = PathBuf::from(&root).join("System32").into_os_string();
    path.push(";");
    path.push(&root);
    vec![
        (OsString::from("SystemRoot"), root),
        (OsString::from("PATH"), path),
    ]
}

fn start(job: &KillOnCloseJob, args: &[&str], env: &[(OsString, OsString)]) -> SpawnedProcess {
    let exe = cmd_exe();
    let args = os(args);
    spawn_in_job(
        job,
        &SpawnRequest {
            exe: &exe,
            args: &args,
            env,
        },
    )
    .expect("spawn")
}

fn read_all(mut file: File) -> String {
    let mut text = String::new();
    file.read_to_string(&mut text).expect("read");
    text
}

/// True when the process with this id has ended (or cannot be opened because it is gone) within `limit`.
#[allow(unsafe_code)]
fn gone_within(pid: u32, limit: Duration) -> bool {
    // SAFETY: OpenProcess only takes an id and access flags; a failure means there is no such process any more.
    let Ok(handle) = (unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            false,
            pid,
        )
    }) else {
        return true;
    };
    // SAFETY: `handle` was just returned by OpenProcess and is owned here until it is closed below by the OwnedHandle.
    let owned = unsafe { OwnedHandle::from_raw_handle(handle.0) };
    let millis = u32::try_from(limit.as_millis()).expect("limit");
    // SAFETY: the handle is open and owned by `owned` for the whole call.
    let state = unsafe { WaitForSingleObject(HANDLE(owned.as_raw_handle()), millis) };
    state == WAIT_OBJECT_0
}

#[test]
fn a_child_and_its_own_child_are_in_the_job_and_die_with_it() {
    let job = KillOnCloseJob::new().expect("job");
    // cmd starts ping as its very first action, so ping is a grandchild created in the first milliseconds.
    let mut spawned = start(
        &job,
        &["/c", "ping", "-n", "60", "127.0.0.1"],
        &system_env(),
    );
    let started = Instant::now();
    let mut ids = Vec::new();
    while started.elapsed() < Duration::from_secs(10) {
        ids = job.process_ids().expect("ids");
        if ids.len() >= 2 {
            break;
        }
        sleep(Duration::from_millis(10));
    }
    assert!(
        ids.contains(&spawned.process.id()),
        "the child is in the job: {ids:?}"
    );
    assert!(ids.len() >= 2, "its child is in the job too: {ids:?}");
    assert!(matches!(spawned.process.try_wait(), Ok(None)));

    drop(job);
    for id in &ids {
        assert!(
            gone_within(*id, Duration::from_secs(10)),
            "process {id} must end when the job closes"
        );
    }
    // Windows reports a process ended by its job with exit code 0, so only the end itself is checked.
    spawned.process.wait().expect("wait");
}

#[test]
fn the_three_pipes_carry_input_output_and_errors() {
    let job = KillOnCloseJob::new().expect("job");
    let SpawnedProcess {
        mut process,
        mut stdin,
        stdout,
        stderr,
    } = start(&job, &["/c", "sort"], &system_env());
    stdin.write_all(b"hello pipe\r\n").expect("write");
    drop(stdin);
    assert_eq!(read_all(stdout).trim(), "hello pipe");
    assert_eq!(read_all(stderr), "");
    assert_eq!(process.wait().expect("wait"), 0);

    let SpawnedProcess {
        mut process,
        stdin,
        stdout,
        stderr,
    } = start(&job, &["/c", "echo oops 1>&2"], &system_env());
    drop(stdin);
    assert_eq!(read_all(stdout), "");
    assert_eq!(read_all(stderr).trim(), "oops");
    assert_eq!(process.wait().expect("wait"), 0);
}

#[test]
fn arguments_arrive_exactly_and_the_environment_is_only_what_was_passed() {
    let job = KillOnCloseJob::new().expect("job");
    let mut env = system_env();
    env.push((OsString::from("BANANA_S0_ONE"), OsString::from("1 2")));
    let SpawnedProcess {
        mut process,
        stdin,
        stdout,
        ..
    } = start(&job, &["/c", "set"], &env);
    drop(stdin);
    let text = read_all(stdout);
    assert!(text.contains("BANANA_S0_ONE=1 2"), "{text}");
    assert!(text.contains("SystemRoot="), "{text}");
    assert!(text.contains("PATH="), "{text}");
    for leaked in ["USERPROFILE=", "APPDATA=", "USERNAME=", "COMPUTERNAME="] {
        assert!(!text.contains(leaked), "{leaked} leaked: {text}");
    }
    assert_eq!(process.wait().expect("wait"), 0);

    let SpawnedProcess {
        mut process,
        stdin,
        stdout,
        ..
    } = start(&job, &["/c", "echo", "a b", "c"], &system_env());
    drop(stdin);
    assert_eq!(read_all(stdout).trim(), "\"a b\" c");
    assert_eq!(process.wait().expect("wait"), 0);
}

#[test]
fn exit_codes_and_kill() {
    let job = KillOnCloseJob::new().expect("job");
    let mut quick = start(&job, &["/c", "exit", "7"], &system_env());
    assert_eq!(quick.process.wait().expect("wait"), 7);
    assert_eq!(quick.process.try_wait().expect("try"), Some(7));
    assert!(
        quick.process.kill().is_ok(),
        "killing an ended process is fine"
    );

    let mut long = start(
        &job,
        &["/c", "ping", "-n", "60", "127.0.0.1"],
        &system_env(),
    );
    assert_eq!(long.process.try_wait().expect("try"), None);
    long.process.kill().expect("kill");
    assert_eq!(long.process.wait().expect("wait"), 1);
}

#[test]
fn bad_input_is_refused_before_anything_starts() {
    let job = KillOnCloseJob::new().expect("job");
    let exe = cmd_exe();
    let nul = os(&["bad\0arg"]);
    let ok = os(&["/c", "exit", "0"]);
    let bad_env = vec![(OsString::from("A=B"), OsString::from("x"))];
    assert!(
        spawn_in_job(
            &job,
            &SpawnRequest {
                exe: &exe,
                args: &nul,
                env: &[]
            }
        )
        .is_err()
    );
    assert!(
        spawn_in_job(
            &job,
            &SpawnRequest {
                exe: &exe,
                args: &ok,
                env: &bad_env
            }
        )
        .is_err()
    );
    assert!(
        spawn_in_job(
            &job,
            &SpawnRequest {
                exe: &PathBuf::from("C:\\no\\such\\dir\\x.exe"),
                args: &ok,
                env: &[]
            }
        )
        .is_err()
    );
    assert!(job.process_ids().expect("ids").is_empty());
}

/// An inheritable anonymous pipe, as any other part of the program might hold.
#[allow(unsafe_code)]
fn inheritable_pipe() -> (OwnedHandle, OwnedHandle) {
    let attributes = SECURITY_ATTRIBUTES {
        nLength: u32::try_from(size_of::<SECURITY_ATTRIBUTES>()).expect("size"),
        lpSecurityDescriptor: std::ptr::null_mut(),
        bInheritHandle: true.into(),
    };
    let mut read = HANDLE::default();
    let mut write = HANDLE::default();
    // SAFETY: valid locations for the two handles and a fully initialised SECURITY_ATTRIBUTES that outlives the call.
    unsafe { CreatePipe(&mut read, &mut write, Some(&raw const attributes), 0) }.expect("pipe");
    // SAFETY: CreatePipe just returned these handles; nothing else owns them.
    unsafe {
        (
            OwnedHandle::from_raw_handle(read.0),
            OwnedHandle::from_raw_handle(write.0),
        )
    }
}

/// True once every write end of the pipe is closed (the read end reports a broken pipe), within `limit`.
#[allow(unsafe_code)]
fn pipe_breaks_within(read: &OwnedHandle, limit: Duration) -> bool {
    let started = Instant::now();
    while started.elapsed() < limit {
        // SAFETY: the read handle is open and owned by the caller; a null buffer with zero size only peeks at the state.
        let peek =
            unsafe { PeekNamedPipe(HANDLE(read.as_raw_handle()), None, 0, None, None, None) };
        if let Err(e) = peek {
            return e.code() == ERROR_BROKEN_PIPE.to_hresult();
        }
        sleep(Duration::from_millis(25));
    }
    false
}

#[test]
fn only_the_three_pipe_ends_are_inherited() {
    // A handle that something else in Banana holds, inheritable, while the helper starts. The guard keeps every other spawn in
    // the program (other tests included) from running while this handle can be inherited.
    let job = KillOnCloseJob::new().expect("job");
    let exe = cmd_exe();
    let args = os(&["/c", "ping", "-n", "60", "127.0.0.1"]);
    let env = system_env();
    let (read, spawned) = {
        let guard = crate::spawn_guard();
        let (read, write) = inheritable_pipe();
        let spawned = crate::spawn::spawn_locked(
            &guard,
            &job,
            &SpawnRequest {
                exe: &exe,
                args: &args,
                env: &env,
            },
            None,
        )
        .expect("spawn");
        drop(write);
        (read, spawned)
    };
    assert!(
        pipe_breaks_within(&read, Duration::from_secs(3)),
        "the helper must not hold a copy of an unrelated handle"
    );
    drop(spawned);
    drop(job);

    // The same test with std's Command shows the check can fail: that child does inherit the handle.
    let (read, mut child) = {
        let _guard = crate::spawn_guard();
        let (read, write) = inheritable_pipe();
        let child = Command::new(cmd_exe())
            .args(["/c", "ping", "-n", "20", "127.0.0.1"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn");
        drop(write);
        (read, child)
    };
    let inherited = !pipe_breaks_within(&read, Duration::from_millis(750));
    child.kill().expect("clean up the control child");
    let _ = child.wait();
    assert!(
        inherited,
        "control: a plain std spawn inherits the unrelated handle, so the check above is meaningful"
    );
}

#[test]
fn two_simultaneous_spawns_do_not_share_pipe_ends() {
    let job = std::sync::Arc::new(KillOnCloseJob::new().expect("job"));
    let handles: Vec<_> = (0..4)
        .map(|i| {
            let job = std::sync::Arc::clone(&job);
            std::thread::spawn(move || {
                let word = format!("worker{i}");
                let SpawnedProcess {
                    mut process,
                    stdin,
                    stdout,
                    ..
                } = start(&job, &["/c", "echo", &word], &system_env());
                drop(stdin);
                let out = read_all(stdout);
                process.wait().expect("wait");
                (word, out)
            })
        })
        .collect();
    for h in handles {
        let (word, out) = h.join().expect("thread");
        assert_eq!(out.trim(), word);
    }
}

#[test]
fn a_spawn_waits_while_another_part_of_the_program_holds_the_spawn_guard() {
    let job = std::sync::Arc::new(KillOnCloseJob::new().expect("job"));
    let guard = crate::spawn_guard();
    let (tx, rx) = std::sync::mpsc::channel();
    let worker = {
        let job = std::sync::Arc::clone(&job);
        std::thread::spawn(move || {
            let SpawnedProcess {
                mut process,
                stdin,
                stdout,
                ..
            } = start(&job, &["/c", "echo", "guarded"], &system_env());
            drop(stdin);
            let out = read_all(stdout);
            process.wait().expect("wait");
            tx.send(out).expect("send");
        })
    };
    assert!(
        rx.recv_timeout(Duration::from_millis(400)).is_err(),
        "the spawn must not start while the guard is held"
    );
    drop(guard);
    let out = rx.recv_timeout(Duration::from_secs(10)).expect("spawn ran");
    assert_eq!(out.trim(), "guarded");
    worker.join().expect("thread");
}

fn rust_files(dir: &std::path::Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("readable dir").flatten() {
        let path = entry.path();
        if path.is_dir() {
            if entry.file_name() != "target" {
                rust_files(&path, out);
            }
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// How far above a call site the guard may be taken.
const GUARD_REACH: usize = 20;

/// The source with comment lines blanked, so doc text about `std::process` neither marks a file nor counts as a call.
fn code_lines(source: &str) -> Vec<&str> {
    source
        .lines()
        .map(|l| {
            if l.trim_start().starts_with("//") {
                ""
            } else {
                l
            }
        })
        .collect()
}

/// A file names std's process `Command`: directly, in a `use` group, through an alias, or through the `process` module.
fn names_std_command(code: &[&str]) -> bool {
    let joined = code.join("\n");
    let module = concat!("std::", "process");
    if joined.contains(&format!("{module}::Command"))
        || joined.contains(&format!("use {module};"))
        || joined.contains(&format!("{module} as "))
    {
        return true;
    }
    if joined
        .match_indices(&format!("{module}::{{"))
        .any(|(at, _)| {
            joined[at..]
                .split('}')
                .next()
                .is_some_and(|group| group.contains("Command"))
        })
    {
        return true;
    }
    // A `use std::{..}` group, nested or over several lines, that brings in the process module or anything in it.
    let open = concat!("std", "::{");
    joined.match_indices(open).any(|(at, _)| {
        let group = balanced_group(&joined[at + open.len()..]);
        group
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .any(|word| word == "process")
    })
}

/// The text of a brace group up to its matching close brace (or the end), given the text after the open brace.
fn balanced_group(after_open: &str) -> &str {
    let mut depth = 1usize;
    for (at, c) in after_open.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return &after_open[..at];
                }
            }
            _ => {}
        }
    }
    after_open
}

/// Index of the first line of an inline test module (`#[cfg(test)]` then `mod`), or the end of the file.
fn inline_tests_from(code: &[&str]) -> usize {
    (0..code.len())
        .find(|&i| {
            code[i].trim() == "#[cfg(test)]"
                && code[i + 1..]
                    .iter()
                    .map(|l| l.trim())
                    .find(|l| !l.is_empty())
                    .is_some_and(|l| {
                        l.starts_with("mod ")
                            || l.starts_with("pub mod ")
                            || l.starts_with("pub(crate) mod ")
                    })
        })
        .unwrap_or(code.len())
}

/// Test code by its path: a `tests` folder, `tests.rs` or `*_tests.rs`.
fn is_test_path(path: &std::path::Path) -> bool {
    path.components().any(|c| c.as_os_str() == "tests")
        || path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n == "tests.rs" || n.ends_with("_tests.rs"))
}

/// The name a `let` binds to `spawn_guard()` on this line, if any.
fn guard_binding(line: &str) -> Option<&str> {
    let rest = line.trim_start().strip_prefix("let ")?;
    if !line.contains(concat!("spawn_guard", "()")) {
        return None;
    }
    let rest = rest.strip_prefix("mut ").unwrap_or(rest);
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(rest.len());
    Some(&rest[..end])
}

/// Call sites in `code[from..to]` that start a process (`Command`'s `spawn`, `output` and `status`, which take no arguments,
/// unlike an HTTP builder's `status(code)`), and the ones that do not hold a named guard taken in the lines above and not
/// dropped before the call. `let _ = spawn_guard();` drops the guard at once, so it does not count.
fn unguarded_spawns(code: &[&str], from: usize, to: usize) -> (usize, Vec<usize>) {
    let calls = [
        concat!(".", "spawn()"),
        concat!(".", "output()"),
        concat!(".", "status()"),
    ];
    let mut found = 0;
    let mut unguarded = Vec::new();
    for i in from..to {
        if !calls.iter().any(|c| code[i].contains(c)) {
            continue;
        }
        found += 1;
        let start = i.saturating_sub(GUARD_REACH).max(from);
        let held = (start..i).rev().find_map(|g| {
            let name = guard_binding(code[g])?;
            let dropped = code[g + 1..i]
                .iter()
                .any(|l| l.contains(&format!("drop({name})")));
            Some(name != "_" && !dropped)
        });
        if held != Some(true) {
            unguarded.push(i + 1);
        }
    }
    (found, unguarded)
}

/// The spawn rule (banana-desktop main.rs): every process start holds `spawn_guard`, so the helper's pipe ends are never
/// inherited by another child. The scan covers the runtime code of every crate, since any of them can run inside the desktop
/// process, and the test code of banana-win32 and of every crate that depends on it (their tests can start the helper). Other
/// crates' tests run in their own test binaries, which never hold the helper's pipes.
#[test]
fn every_process_start_holds_a_named_spawn_guard() {
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates folder");
    let mut crate_count = 0;
    let mut command_files = 0;
    let mut spawns = 0;
    let mut unguarded = Vec::new();
    for entry in std::fs::read_dir(crates).expect("crates folder").flatten() {
        let manifest = entry.path().join("Cargo.toml");
        let Ok(text) = std::fs::read_to_string(&manifest) else {
            continue;
        };
        crate_count += 1;
        let helper_can_run = entry.file_name() == "banana-win32" || text.contains("banana-win32");
        let mut files = Vec::new();
        rust_files(&entry.path(), &mut files);
        for file in files {
            let source = std::fs::read_to_string(&file).expect("readable source");
            let code = code_lines(&source);
            if !names_std_command(&code) {
                continue;
            }
            command_files += 1;
            let end = match (helper_can_run, is_test_path(&file)) {
                (true, _) => code.len(),
                (false, true) => 0,
                (false, false) => inline_tests_from(&code),
            };
            let (found, missing) = unguarded_spawns(&code, 0, end);
            spawns += found;
            unguarded.extend(
                missing
                    .into_iter()
                    .map(|l| format!("{}:{l}", file.display())),
            );
        }
    }
    assert!(crate_count >= 13, "every crate is scanned: {crate_count}");
    assert!(
        command_files >= 6,
        "the scan found the files that start processes: {command_files}"
    );
    assert!(
        spawns >= 6,
        "the scan found the known process starts: {spawns}"
    );
    assert!(
        unguarded.is_empty(),
        "process starts without a named guard: {unguarded:#?}"
    );
}

/// The scan itself, on sources it must catch. `@` stands for the call dot and `#` splits the guard name, so these lines never
/// match in this file.
#[test]
fn the_spawn_scan_catches_unnamed_guards_aliases_and_every_call_kind() {
    let check = |source: &str| {
        let source = source.replace('@', ".").replace('#', "");
        let code = code_lines(&source);
        let to = code.len();
        (names_std_command(&code), unguarded_spawns(&code, 0, to))
    };
    let guarded = "use std::process::Command;\nfn f() {\n    let guard = spawn_#guard();\n    Command::new(\"x\")\n        @spawn()\n        .unwrap();\n    drop(guard);\n}\n";
    assert_eq!(check(guarded), (true, (1, vec![])));
    // `let _ =` drops the guard on the spot.
    let unnamed = "use std::process::Command;\nfn f() {\n    let _ = spawn_#guard();\n    Command::new(\"x\")@status();\n}\n";
    assert_eq!(check(unnamed), (true, (1, vec![4])));
    // An alias does not hide the call.
    let alias = "use std::process::Command as Cmd;\nfn f() {\n    Cmd::new(\"x\")@output();\n}\n";
    assert_eq!(check(alias), (true, (1, vec![3])));
    // A guard dropped before the call does not cover it.
    let early = "use std::process;\nfn f() {\n    let g = spawn_#guard();\n    drop(g);\n    process::Command::new(\"x\")@spawn();\n}\n";
    assert_eq!(check(early), (true, (1, vec![5])));
    // A use group over several lines, and a guard too far above.
    let far = format!(
        "use std::process::{{\n    Child,\n    Command,\n}};\nfn f() {{\n    let g = spawn_#guard();\n{}    Command::new(\"x\")@spawn();\n}}\n",
        "    step();\n".repeat(GUARD_REACH)
    );
    assert_eq!(check(&far), (true, (1, vec![7 + GUARD_REACH])));
    // Security (16597d4): a nested `use std::{..}` group names Command too, on one line or over several.
    let nested =
        "use std::{fs, process::Command};\nfn f() {\n    Command::new(\"x\")@spawn();\n}\n";
    assert_eq!(check(nested), (true, (1, vec![3])));
    let nested_lines = "use std::{\n    fs,\n    process::{Child, Command},\n};\nfn f() {\n    Command::new(\"x\")@output();\n}\n";
    assert_eq!(check(nested_lines), (true, (1, vec![6])));
    let module =
        "use std::{io, process};\nfn f() {\n    process::Command::new(\"x\")@status();\n}\n";
    assert_eq!(check(module), (true, (1, vec![3])));
    assert!(!check("use std::{fs, io};\nfn f() {}\n").0);
    // A response builder's status code is not a process start.
    let http = "use std::process::Command;\nfn f() {\n    Response::builder()@status(200);\n}\n";
    assert_eq!(check(http), (true, (0, vec![])));
    // A file that only takes the process id is not about starting processes.
    assert!(!check("fn f() -> u32 {\n    std::process::id()\n}\n").0);
    // Runtime code of a crate without banana-win32 is scanned up to its inline tests.
    let runtime = "fn f() {}\n#[cfg(test)]\nmod tests {\n    fn t() {}\n}\n";
    assert_eq!(inline_tests_from(&code_lines(runtime)), 1);
    assert!(is_test_path(std::path::Path::new("crates/x/tests/cli.rs")));
    assert!(is_test_path(std::path::Path::new(
        "crates/x/src/roots_tests.rs"
    )));
    assert!(!is_test_path(std::path::Path::new("crates/x/src/main.rs")));
}
