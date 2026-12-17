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

/// The spawn rule holds for test code too. In banana-win32 and in every crate that depends on it (the crates whose process
/// can start the helper), each `std::process::Command` is built right after `spawn_guard` is taken. A crate without
/// banana-win32 never has the helper's pipe ends in its process, so it is not scanned.
#[test]
fn every_std_spawn_where_the_helper_can_run_holds_the_spawn_guard() {
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates folder");
    let mut scanned = Vec::new();
    let mut spawns = 0;
    let mut unguarded = Vec::new();
    for entry in std::fs::read_dir(crates).expect("crates folder").flatten() {
        let manifest = entry.path().join("Cargo.toml");
        let Ok(text) = std::fs::read_to_string(&manifest) else {
            continue;
        };
        if entry.file_name() != "banana-win32" && !text.contains("banana-win32") {
            continue;
        }
        scanned.push(entry.file_name().to_string_lossy().into_owned());
        let mut files = Vec::new();
        rust_files(&entry.path(), &mut files);
        for file in files {
            let source = std::fs::read_to_string(&file).expect("readable source");
            let lines: Vec<&str> = source.lines().collect();
            for (i, line) in lines.iter().enumerate() {
                // Split, so this line does not match itself.
                if !line.contains(concat!("Command", "::new(")) {
                    continue;
                }
                spawns += 1;
                if !lines[i.saturating_sub(6)..i]
                    .iter()
                    .any(|l| l.contains("spawn_guard()"))
                {
                    unguarded.push(format!("{}:{}", file.display(), i + 1));
                }
            }
        }
    }
    // This crate, the desktop app and the helper host (not named here: the dormant gate allows no other crate to name it).
    assert_eq!(scanned.len(), 3, "{scanned:?}");
    assert!(
        scanned.iter().any(|c| c == "banana-win32")
            && scanned.iter().any(|c| c == "banana-desktop")
    );
    assert!(spawns >= 4, "the scan found the known spawns: {spawns}");
    assert!(
        unguarded.is_empty(),
        "spawns without the guard: {unguarded:#?}"
    );
}
