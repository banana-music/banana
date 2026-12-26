//! Starts a helper process inside a [`KillOnCloseJob`] from its first instruction, with exactly three inherited handles.
//!
//! `std::process::Command` starts a process and only then can the caller assign it to a job, so a child that starts its own
//! children immediately escapes the job for a moment. Here the child is created with `CreateProcessW` and an extended startup
//! block instead:
//!
//! * `PROC_THREAD_ATTRIBUTE_JOB_LIST` puts the new process in the job as part of its creation;
//! * `PROC_THREAD_ATTRIBUTE_HANDLE_LIST` limits inheritance to the three pipe ends given as standard handles, so no other handle
//!   of Banana (a socket, a file, another helper's pipe) can leak into the child;
//! * the environment is the exact block the caller passes (`CREATE_UNICODE_ENVIRONMENT`) and no console window is created. A
//!   sandboxed child gets no console at all.
//!
//! The pipes are anonymous, the parent's ends are not inheritable, and the creation of the pipes and the process is serialised
//! by a lock so two simultaneous spawns from this crate cannot pick up each other's child ends.

use std::ffi::{OsStr, OsString, c_void};
use std::fs::File;
use std::io;
use std::mem::{size_of, size_of_val};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use windows::Win32::Foundation::{
    HANDLE, HANDLE_FLAG_INHERIT, HANDLE_FLAGS, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::Security::{SECURITY_ATTRIBUTES, SECURITY_CAPABILITIES, SID_AND_ATTRIBUTES};
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DETACHED_PROCESS,
    DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess,
    InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST,
    PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, PROCESS_INFORMATION, STARTF_USESTDHANDLES,
    STARTUPINFOEXW, STARTUPINFOW, TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
};
use windows::core::{PCWSTR, PWSTR};

use crate::KillOnCloseJob;
use crate::sandbox::Sandbox;

static SPAWN_LOCK: Mutex<()> = Mutex::new(());

/// Held while a process is being started anywhere in Banana. `spawn_in_job` holds it around its pipes and `CreateProcessW`;
/// any other code that starts a process (for example `std::process::Command`, which hands every inheritable handle to the
/// child) must hold it in a named binding until the start returns, so it cannot start while this module's pipe ends are
/// inheritable. That covers the runtime code of every crate and the test code of this crate and of every crate that depends
/// on it (`every_process_start_holds_a_named_spawn_guard`).
#[derive(Debug)]
pub struct SpawnGuard {
    _held: MutexGuard<'static, ()>,
}

/// Takes the process-wide spawn lock. Keep it only around the spawn call itself.
pub fn spawn_guard() -> SpawnGuard {
    SpawnGuard {
        _held: SPAWN_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    }
}

/// What to start. The caller has already checked that `exe` is absolute and that the arguments are the exact list wanted.
#[derive(Clone, Debug)]
pub struct SpawnRequest<'a> {
    /// Full path of the executable. Also becomes the first element of the command line.
    pub exe: &'a Path,
    /// Arguments after the executable, one element each. They are quoted so the child sees exactly this list.
    pub args: &'a [OsString],
    /// The complete environment of the child. Nothing is inherited from the parent.
    pub env: &'a [(OsString, OsString)],
}

/// A started process and the parent's ends of its three pipes.
#[derive(Debug)]
pub struct SpawnedProcess {
    pub process: ChildProcess,
    /// Write end of the child's standard input. Closing it (dropping the `File`) is the child's end-of-input.
    pub stdin: File,
    /// Read end of the child's standard output.
    pub stdout: File,
    /// Read end of the child's standard error.
    pub stderr: File,
}

/// Owner of a started process handle. Dropping it only closes the handle; it does not end the process (the job does).
#[derive(Debug)]
pub struct ChildProcess {
    handle: OwnedHandle,
    id: u32,
}

impl ChildProcess {
    pub fn id(&self) -> u32 {
        self.id
    }

    fn raw(&self) -> HANDLE {
        HANDLE(self.handle.as_raw_handle())
    }

    #[allow(unsafe_code)]
    fn exit_code(&self) -> io::Result<i32> {
        let mut code = 0u32;
        // SAFETY: the process handle is owned by `self` and open, and `code` is a valid location for the exit code.
        unsafe { GetExitCodeProcess(self.raw(), &mut code) }.map_err(io::Error::other)?;
        Ok(i32::from_ne_bytes(code.to_ne_bytes()))
    }

    /// `Some(exit code)` once the process has ended, `None` while it runs.
    #[allow(unsafe_code)]
    pub fn try_wait(&mut self) -> io::Result<Option<i32>> {
        // SAFETY: the process handle is owned by `self` and open; a zero timeout only polls it.
        let state = unsafe { WaitForSingleObject(self.raw(), 0) };
        match state {
            WAIT_OBJECT_0 => self.exit_code().map(Some),
            WAIT_TIMEOUT => Ok(None),
            _ => Err(io::Error::last_os_error()),
        }
    }

    /// Waits for the process to end and returns its exit code.
    #[allow(unsafe_code)]
    pub fn wait(&mut self) -> io::Result<i32> {
        // SAFETY: the process handle is owned by `self` and open; INFINITE (u32::MAX) waits until it is signalled.
        let state = unsafe { WaitForSingleObject(self.raw(), u32::MAX) };
        if state == WAIT_OBJECT_0 {
            self.exit_code()
        } else {
            Err(io::Error::last_os_error())
        }
    }

    /// Ends the process and waits up to `limit` until Windows has let go of it, so its files can be deleted.
    #[allow(unsafe_code)]
    pub fn kill_and_wait(&mut self, limit: Duration) -> io::Result<()> {
        self.kill()?;
        let millis = u32::try_from(limit.as_millis()).unwrap_or(u32::MAX - 1);
        // SAFETY: the process handle is owned by `self` and open; the wait is bounded.
        match unsafe { WaitForSingleObject(self.raw(), millis) } {
            WAIT_OBJECT_0 => Ok(()),
            WAIT_TIMEOUT => Err(io::ErrorKind::TimedOut.into()),
            _ => Err(io::Error::last_os_error()),
        }
    }

    /// Ends the process. A process that has already ended is not an error.
    #[allow(unsafe_code)]
    pub fn kill(&mut self) -> io::Result<()> {
        // SAFETY: the process handle is owned by `self` and open, and was created with terminate access.
        match unsafe { TerminateProcess(self.raw(), 1) } {
            Ok(()) => Ok(()),
            Err(e) => {
                if matches!(self.try_wait(), Ok(Some(_))) {
                    Ok(())
                } else {
                    Err(io::Error::other(e))
                }
            }
        }
    }
}

fn has_nul(s: &OsStr) -> bool {
    s.encode_wide().any(|c| c == 0)
}

/// Appends `arg` to `cmd` with the quoting that `CommandLineToArgvW` (and the C runtime) undo exactly.
fn push_arg(cmd: &mut Vec<u16>, arg: &OsStr) {
    let wide: Vec<u16> = arg.encode_wide().collect();
    let needs_quotes = wide.is_empty()
        || wide
            .iter()
            .any(|c| matches!(*c, 0x20 | 0x09 | 0x0A | 0x0B | 0x22));
    if !needs_quotes {
        cmd.extend_from_slice(&wide);
        return;
    }
    cmd.push(u16::from(b'"'));
    let mut backslashes = 0usize;
    for c in wide {
        if c == u16::from(b'\\') {
            backslashes += 1;
            continue;
        }
        if c == u16::from(b'"') {
            // Backslashes before a quote are doubled, and the quote itself is escaped.
            cmd.extend(std::iter::repeat_n(u16::from(b'\\'), backslashes * 2 + 1));
        } else {
            cmd.extend(std::iter::repeat_n(u16::from(b'\\'), backslashes));
        }
        backslashes = 0;
        cmd.push(c);
    }
    // Backslashes at the end must not escape the closing quote.
    cmd.extend(std::iter::repeat_n(u16::from(b'\\'), backslashes * 2));
    cmd.push(u16::from(b'"'));
}

/// The command line: the quoted executable path, then each argument.
fn command_line(exe: &Path, args: &[OsString]) -> Vec<u16> {
    let mut cmd = Vec::new();
    // The executable path is always quoted. A Windows path holds no quote character, and a file path does not end in a backslash.
    cmd.push(u16::from(b'"'));
    cmd.extend(exe.as_os_str().encode_wide());
    cmd.push(u16::from(b'"'));
    for arg in args {
        cmd.push(u16::from(b' '));
        push_arg(&mut cmd, arg);
    }
    cmd.push(0);
    cmd
}

/// A Unicode environment block: `NAME=value\0` for each variable (sorted by name, ignoring case), then a final `\0`.
fn environment_block(env: &[(OsString, OsString)]) -> io::Result<Vec<u16>> {
    let mut sorted: Vec<&(OsString, OsString)> = env.iter().collect();
    sorted.sort_by_key(|(name, _)| name.to_string_lossy().to_uppercase());
    let mut block = Vec::new();
    for (name, value) in sorted {
        if name.is_empty()
            || has_nul(name)
            || has_nul(value)
            || name.to_string_lossy().contains('=')
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid environment variable",
            ));
        }
        block.extend(name.encode_wide());
        block.push(u16::from(b'='));
        block.extend(value.encode_wide());
        block.push(0);
    }
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    Ok(block)
}

/// One anonymous pipe: the end the child gets (inheritable) and the end Banana keeps (not inheritable).
struct Pipe {
    child: OwnedHandle,
    parent: OwnedHandle,
}

#[allow(unsafe_code)]
fn pipe(parent_reads: bool) -> io::Result<Pipe> {
    let attributes = SECURITY_ATTRIBUTES {
        nLength: u32::try_from(size_of::<SECURITY_ATTRIBUTES>())
            .map_err(|_| io::Error::other("security attributes size"))?,
        lpSecurityDescriptor: std::ptr::null_mut(),
        bInheritHandle: true.into(),
    };
    let mut read = HANDLE::default();
    let mut write = HANDLE::default();
    // SAFETY: `read` and `write` are valid locations for the two new handles, and `attributes` is a fully initialised
    // SECURITY_ATTRIBUTES that outlives the call. Both new handles are inheritable.
    unsafe { CreatePipe(&mut read, &mut write, Some(&raw const attributes), 0) }
        .map_err(io::Error::other)?;
    // SAFETY: CreatePipe just returned these two handles; nothing else owns them, so each OwnedHandle closes its own once.
    let (read, write) = unsafe {
        (
            OwnedHandle::from_raw_handle(read.0),
            OwnedHandle::from_raw_handle(write.0),
        )
    };
    let (parent, child) = if parent_reads {
        (read, write)
    } else {
        (write, read)
    };
    // SAFETY: the parent's end is an open handle owned by `parent`. Clearing its inherit flag keeps it out of any child.
    unsafe {
        windows::Win32::Foundation::SetHandleInformation(
            HANDLE(parent.as_raw_handle()),
            HANDLE_FLAG_INHERIT.0,
            HANDLE_FLAGS(0),
        )
    }
    .map_err(io::Error::other)?;
    Ok(Pipe { child, parent })
}

/// Owns the attribute list buffer and deletes the list when dropped.
struct AttributeList {
    buffer: Vec<u64>,
}

impl AttributeList {
    fn pointer(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        LPPROC_THREAD_ATTRIBUTE_LIST(self.buffer.as_mut_ptr().cast::<c_void>())
    }

    #[allow(unsafe_code)]
    fn new(attributes: u32) -> io::Result<Self> {
        let mut size = 0usize;
        // SAFETY: a null list with a valid size location only asks for the required size; the call is expected to report
        // ERROR_INSUFFICIENT_BUFFER, which is why the result is ignored.
        let _ = unsafe { InitializeProcThreadAttributeList(None, attributes, None, &mut size) };
        if size == 0 {
            return Err(io::Error::other("attribute list size"));
        }
        // The buffer is only turned into an `AttributeList` once the list in it is initialised, so `Drop` never deletes a list
        // that was not.
        let mut buffer = vec![0u64; size.div_ceil(size_of::<u64>())];
        let pointer = LPPROC_THREAD_ATTRIBUTE_LIST(buffer.as_mut_ptr().cast::<c_void>());
        // SAFETY: `pointer` addresses a zeroed buffer of at least `size` bytes, aligned for 8 bytes, that stays alive (and is
        // not moved: a Vec's heap block does not move when the Vec does) while the list is used. The attribute count matches
        // the number of UpdateProcThreadAttribute calls made later. On failure the buffer is dropped without a delete call.
        unsafe { InitializeProcThreadAttributeList(Some(pointer), attributes, None, &mut size) }
            .map_err(io::Error::other)?;
        Ok(Self { buffer })
    }

    /// # Safety
    ///
    /// `value` must point to `size` bytes that stay valid and unchanged until `CreateProcessW` has returned.
    #[allow(unsafe_code)]
    unsafe fn set(&mut self, attribute: u32, value: *const c_void, size: usize) -> io::Result<()> {
        let pointer = self.pointer();
        // SAFETY: the list was initialised in `new` and is still alive; the caller guarantees `value` and `size`.
        unsafe {
            UpdateProcThreadAttribute(
                pointer,
                0,
                attribute as usize,
                Some(value),
                size,
                None,
                None,
            )
        }
        .map_err(io::Error::other)
    }
}

impl Drop for AttributeList {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        let pointer = self.pointer();
        // SAFETY: an `AttributeList` exists only after `new` initialised the list in its buffer, and the list is deleted
        // exactly once, here.
        unsafe { DeleteProcThreadAttributeList(pointer) };
    }
}

/// Starts `request` inside `job`. The child is in the job before its first instruction, and the only handles it inherits are
/// the three pipe ends that become its standard input, output and error.
pub fn spawn_in_job(
    job: &KillOnCloseJob,
    request: &SpawnRequest<'_>,
) -> io::Result<SpawnedProcess> {
    let guard = spawn_guard();
    spawn_locked(&guard, job, request, None)
}

/// [`spawn_in_job`] inside the AppContainer `sandbox`: the child also gets the container's token, which holds only the
/// container SID and its `internetClient` capability. The executable must be readable by the container
/// ([`Sandbox::grant_read`]).
pub fn spawn_sandboxed_in_job(
    job: &KillOnCloseJob,
    request: &SpawnRequest<'_>,
    sandbox: &Sandbox,
) -> io::Result<SpawnedProcess> {
    let guard = spawn_guard();
    spawn_locked(&guard, job, request, Some(sandbox))
}

/// `spawn_in_job` for a caller that already holds the spawn guard (the guard is the proof).
#[allow(unsafe_code)]
pub(crate) fn spawn_locked(
    _guard: &SpawnGuard,
    job: &KillOnCloseJob,
    request: &SpawnRequest<'_>,
    sandbox: Option<&Sandbox>,
) -> io::Result<SpawnedProcess> {
    if has_nul(request.exe.as_os_str()) || request.args.iter().any(|a| has_nul(a)) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "nul in the executable or an argument",
        ));
    }
    let mut exe: Vec<u16> = request.exe.as_os_str().encode_wide().collect();
    exe.push(0);
    let mut command = command_line(request.exe, request.args);
    let environment = environment_block(request.env)?;

    let stdin = pipe(false)?;
    let stdout = pipe(true)?;
    let stderr = pipe(true)?;

    let job_handles = [job.raw()];
    let inherited = [
        HANDLE(stdin.child.as_raw_handle()),
        HANDLE(stdout.child.as_raw_handle()),
        HANDLE(stderr.child.as_raw_handle()),
    ];
    let mut capability = SID_AND_ATTRIBUTES::default();
    let capabilities = sandbox.map(|sandbox| sandbox.capabilities(&mut capability));
    let mut attributes = AttributeList::new(if capabilities.is_some() { 3 } else { 2 })?;
    // SAFETY: `job_handles` and `inherited` are locals that outlive the CreateProcessW call below, and the sizes are those of
    // the arrays.
    unsafe {
        attributes.set(
            PROC_THREAD_ATTRIBUTE_JOB_LIST,
            job_handles.as_ptr().cast(),
            size_of_val(&job_handles),
        )?;
        attributes.set(
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
            inherited.as_ptr().cast(),
            size_of_val(&inherited),
        )?;
    }
    if let Some(capabilities) = &capabilities {
        // SAFETY: `capabilities` is a local that outlives the CreateProcessW call below; the SIDs it points at belong to
        // `sandbox` and `capability`, which outlive it too.
        unsafe {
            attributes.set(
                PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
                std::ptr::from_ref(capabilities).cast(),
                size_of::<SECURITY_CAPABILITIES>(),
            )?;
        }
    }

    let mut startup = STARTUPINFOEXW::default();
    startup.StartupInfo.cb = u32::try_from(size_of::<STARTUPINFOEXW>())
        .map_err(|_| io::Error::other("startup info size"))?;
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup.StartupInfo.hStdInput = inherited[0];
    startup.StartupInfo.hStdOutput = inherited[1];
    startup.StartupInfo.hStdError = inherited[2];
    startup.lpAttributeList = attributes.pointer();

    // A hidden console is a conhost.exe that runs as long as the child does. An add-on speaks through its pipes alone and
    // needs none. The other children keep theirs, or a console program that one of them starts would open a window.
    let console = if sandbox.is_some() {
        DETACHED_PROCESS
    } else {
        CREATE_NO_WINDOW
    };
    let mut info = PROCESS_INFORMATION::default();
    // SAFETY: `exe` and `command` are NUL-terminated UTF-16 buffers (the command line may be modified by the call, so it is a
    // mutable copy); `environment` is a complete Unicode block ending in two NULs; `startup` is an initialised STARTUPINFOEXW
    // whose `cb` is its own size and whose attribute list is initialised and holds the job and the three inherited handles; and
    // `info` is a valid location for the result. Every buffer outlives the call.
    unsafe {
        CreateProcessW(
            PCWSTR(exe.as_ptr()),
            Some(PWSTR(command.as_mut_ptr())),
            None,
            None,
            true,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | console,
            Some(environment.as_ptr().cast()),
            PCWSTR::null(),
            (&raw const startup).cast::<STARTUPINFOW>(),
            &mut info,
        )
    }
    .map_err(io::Error::other)?;

    // SAFETY: CreateProcessW returned these two handles to us; nothing else owns them. The thread handle is not needed.
    let (process, _thread) = unsafe {
        (
            OwnedHandle::from_raw_handle(info.hProcess.0),
            OwnedHandle::from_raw_handle(info.hThread.0),
        )
    };
    // The child has its own copies of its ends now; the parent's copies are closed when the three `Pipe`s drop here.
    Ok(SpawnedProcess {
        process: ChildProcess {
            handle: process,
            id: info.dwProcessId,
        },
        stdin: File::from(stdin.parent),
        stdout: File::from(stdout.parent),
        stderr: File::from(stderr.parent),
    })
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    fn quoted(arg: &str) -> String {
        let mut cmd = Vec::new();
        push_arg(&mut cmd, OsStr::new(arg));
        String::from_utf16(&cmd).expect("utf16")
    }

    #[test]
    fn arguments_are_quoted_so_the_child_sees_the_same_list() {
        assert_eq!(quoted("plain"), "plain");
        assert_eq!(quoted(""), "\"\"");
        assert_eq!(quoted("a b"), "\"a b\"");
        assert_eq!(quoted("say \"hi\""), "\"say \\\"hi\\\"\"");
        assert_eq!(quoted("C:\\dir\\"), "C:\\dir\\");
        assert_eq!(quoted("C:\\my dir\\"), "\"C:\\my dir\\\\\"");
        assert_eq!(quoted("a\\\"b c"), "\"a\\\\\\\"b c\"");
        assert_eq!(quoted("--data-dir=C:\\x y"), "\"--data-dir=C:\\x y\"");
    }

    #[test]
    fn the_environment_block_is_sorted_terminated_and_checked() {
        let env = vec![
            (OsString::from("b"), OsString::from("2")),
            (OsString::from("A"), OsString::from("1")),
        ];
        let block = environment_block(&env).expect("block");
        let text = String::from_utf16(&block).expect("utf16");
        assert_eq!(text, "A=1\0b=2\0\0");
        assert_eq!(environment_block(&[]).expect("empty"), [0, 0]);
        for bad in [("", "x"), ("A=B", "x"), ("A\0", "x"), ("A", "x\0")] {
            let env = vec![(OsString::from(bad.0), OsString::from(bad.1))];
            assert!(environment_block(&env).is_err(), "{bad:?}");
        }
    }
}
