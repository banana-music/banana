//! Windows-only tests for the kill-on-close job. Each test starts its own short-lived `ping` child, never touches another process.

use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use crate::KillOnCloseJob;

/// A child that would run for about a minute if left alone.
fn long_child() -> Child {
    // Any spawn in the program holds the spawn guard, so it cannot inherit another test's pipe ends.
    let _spawn = crate::spawn_guard();
    Command::new("ping")
        .args(["-n", "60", "127.0.0.1"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("ping is part of Windows")
}

fn exits_within(child: &mut Child, limit: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < limit {
        if matches!(child.try_wait(), Ok(Some(_))) {
            return true;
        }
        sleep(Duration::from_millis(50));
    }
    false
}

#[test]
fn dropping_the_job_ends_the_child() {
    let mut child = long_child();
    let job = KillOnCloseJob::new().expect("job");
    job.assign(&child).expect("assign");
    assert!(
        matches!(child.try_wait(), Ok(None)),
        "still running while the job is held"
    );
    drop(job);
    assert!(
        exits_within(&mut child, Duration::from_secs(10)),
        "the child must end when the job closes"
    );
}

#[test]
fn a_child_outside_the_job_is_left_alone() {
    let mut inside = long_child();
    let mut outside = long_child();
    let job = KillOnCloseJob::new().expect("job");
    job.assign(&inside).expect("assign");
    drop(job);
    assert!(exits_within(&mut inside, Duration::from_secs(10)));
    assert!(
        matches!(outside.try_wait(), Ok(None)),
        "an unassigned process is not in the job"
    );
    outside.kill().expect("clean up the control child");
    let _ = outside.wait();
}

#[test]
fn the_job_can_move_between_threads_and_children_can_be_added_later() {
    let mut first = long_child();
    let second = long_child();
    let job = KillOnCloseJob::new().expect("job");
    job.assign(&first).expect("assign first");
    let (job, mut second) = std::thread::spawn(move || {
        job.assign(&second)
            .expect("assign second from another thread");
        (job, second)
    })
    .join()
    .expect("thread");
    drop(job);
    assert!(exits_within(&mut first, Duration::from_secs(10)));
    assert!(exits_within(&mut second, Duration::from_secs(10)));
}

#[test]
fn assigning_an_exited_child_reports_an_error_instead_of_panicking() {
    let _spawn = crate::spawn_guard();
    let mut child = Command::new("cmd")
        .args(["/c", "exit", "0"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("cmd");
    child.wait().expect("wait");
    let job = KillOnCloseJob::new().expect("job");
    // Windows may still accept a handle to a finished process; either answer is fine, a panic is not.
    let _ = job.assign(&child);
}
