//! A Windows Job Object that kills every process in it when its last handle closes.
//!
//! The Apple Music helper is an Electron process tree. If Banana crashes or is killed, an orphaned helper would keep playing
//! audio and keep its single-instance lock, so the next start would exit with code 5. Putting the helper in a job with
//! `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` makes Windows end the whole tree when Banana's handle goes away, however Banana ends.
//!
//! Known limit: a process can start children before it is assigned. [`KillOnCloseJob::assign`] runs right after the spawn,
//! and Electron starts its child processes tens of milliseconds later, so in practice the whole tree is covered.

use std::io;
use std::mem::size_of;
use std::os::windows::io::AsRawHandle;
use std::process::Child;

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};
use windows::core::PCWSTR;

/// An unnamed job object that terminates its processes when the last handle to it is closed (when this value drops).
#[derive(Debug)]
pub struct KillOnCloseJob {
    handle: HANDLE,
}

// SAFETY: a job object handle is a kernel object reference. Windows allows using it from any thread, and this type only
// uses it for AssignProcessToJobObject and CloseHandle, both safe to call from a thread other than the creating one.
#[allow(unsafe_code)]
unsafe impl Send for KillOnCloseJob {}
// SAFETY: see above. No interior state is touched through a shared reference except the kernel-synchronised handle.
#[allow(unsafe_code)]
unsafe impl Sync for KillOnCloseJob {}

impl KillOnCloseJob {
    /// Creates the job and sets the kill-on-close limit.
    #[allow(unsafe_code)]
    pub fn new() -> io::Result<Self> {
        // SAFETY: no security attributes and no name are passed, so the call keeps no pointer and the job is unnamed and private.
        let handle = unsafe { CreateJobObjectW(None, PCWSTR::null()) }.map_err(io::Error::other)?;
        let job = Self { handle };

        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let len = u32::try_from(size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>())
            .map_err(|_| io::Error::other("job information size"))?;
        // SAFETY: `info` is a fully initialised JOBOBJECT_EXTENDED_LIMIT_INFORMATION that outlives the call, `len` is its exact
        // size, and the information class matches the structure type. The call copies the data and keeps no pointer.
        unsafe {
            SetInformationJobObject(
                job.handle,
                JobObjectExtendedLimitInformation,
                std::ptr::from_ref(&info).cast(),
                len,
            )
        }
        .map_err(io::Error::other)?;
        Ok(job)
    }

    /// Puts a freshly spawned child (and, from then on, everything it starts) in the job.
    #[allow(unsafe_code)]
    pub fn assign(&self, child: &Child) -> io::Result<()> {
        let process = HANDLE(child.as_raw_handle());
        // SAFETY: `self.handle` is the live job handle owned by this value, and `process` is the process handle that `child`
        // owns for at least the duration of this call (std keeps it open until the Child is dropped or waited).
        unsafe { AssignProcessToJobObject(self.handle, process) }.map_err(io::Error::other)
    }
}

impl Drop for KillOnCloseJob {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        // SAFETY: the handle was created in `new`, is owned by this value and is closed exactly once, here.
        // Closing the last handle is what makes Windows terminate the processes in the job.
        let _ = unsafe { CloseHandle(self.handle) };
    }
}
