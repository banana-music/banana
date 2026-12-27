//! Names Banana's helper programs in the Windows Volume mixer.
//!
//! The Apple Music player and the SoundCloud widget make their sound in processes of their own, so the mixer lists them by the
//! names in those programs' files: "Electron" and "Microsoft Edge WebView2". An audio session has a display name and an icon of
//! its own that the mixer shows instead, and any program of the same user can set them. The files stay exactly as they are,
//! which matters for the Apple player: its signature covers every byte of its program.
//!
//! Only sessions of processes that this process started, directly or through another one, are named. Volume and mute are never
//! read or changed. Windows says when a session or a device appears, so nothing runs in between.

use std::collections::HashMap;
use std::io;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, PROPERTYKEY};
use windows::Win32::Media::Audio::{
    DEVICE_STATE, DEVICE_STATE_ACTIVE, EDataFlow, ERole, IAudioSessionControl,
    IAudioSessionControl2, IAudioSessionManager2, IAudioSessionNotification,
    IAudioSessionNotification_Impl, IMMDeviceEnumerator, IMMNotificationClient,
    IMMNotificationClient_Impl, MMDeviceEnumerator, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::core::{HSTRING, Interface, PCWSTR, PWSTR, Ref, Result, implement};

/// How long to let a burst of changes settle, for example when a dock with several outputs is plugged in.
const SETTLE: Duration = Duration::from_millis(50);
/// Deeper than any process tree Banana starts.
const MAX_DEPTH: usize = 8;

/// The name the mixer shows for a helper program.
#[derive(Clone, Copy, Debug)]
pub struct HelperName {
    /// The file name of the program, such as `BananaMusicPlayer.exe`.
    pub program: &'static str,
    pub name: &'static str,
}

enum Change {
    Session,
    Devices,
}

/// Starts naming the audio sessions of this process's helpers, for as long as this process runs. They get the icon with
/// resource id 1 of this program.
pub fn name_helper_sessions(names: &'static [HelperName]) -> io::Result<()> {
    let icon = format!("{},-1", std::env::current_exe()?.display());
    std::thread::Builder::new()
        .name("audio-names".into())
        .spawn(move || run(names, &HSTRING::from(icon)))
        .map(|_| ())
}

#[allow(unsafe_code)]
fn run(names: &[HelperName], icon: &HSTRING) {
    // SAFETY: no reserved pointer. The thread lives as long as the process, so COM is never released on it.
    if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
        return;
    }
    let (tx, rx) = mpsc::channel();
    let watcher: IMMNotificationClient = watch::DeviceWatcher(tx.clone()).into();
    // SAFETY: COM is initialised on this thread; the enumerator is a plain in-process COM object.
    let Ok(devices) = (unsafe {
        CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
    }) else {
        return;
    };
    // SAFETY: both objects live until the process ends, so the registration never outlives them.
    let _ = unsafe { devices.RegisterEndpointNotificationCallback(&watcher) };
    let created: IAudioSessionNotification = watch::SessionWatcher(tx).into();
    let mut outputs = Vec::new();
    watch_outputs(&devices, &created, &mut outputs);
    loop {
        // Listing all processes takes 20 ms on a busy PC, and there can be ten outputs. One list does for all of them.
        let mut processes = None;
        for output in &outputs {
            let _ = name_sessions(output, names, icon, &mut processes);
        }
        match next_change(&rx) {
            None => return,
            Some(true) => watch_outputs(&devices, &created, &mut outputs),
            Some(false) => {}
        }
    }
}

/// Waits for a change and swallows the ones right behind it. `Some(true)` when the devices changed.
fn next_change(changes: &Receiver<Change>) -> Option<bool> {
    let mut devices = matches!(changes.recv().ok()?, Change::Devices);
    while let Ok(change) = changes.recv_timeout(SETTLE) {
        devices |= matches!(change, Change::Devices);
    }
    Some(devices)
}

/// Asks every active output to report new sessions, in place of the outputs asked before.
#[allow(unsafe_code)]
fn watch_outputs(
    devices: &IMMDeviceEnumerator,
    created: &IAudioSessionNotification,
    outputs: &mut Vec<IAudioSessionManager2>,
) {
    for old in outputs.drain(..) {
        // SAFETY: `created` was registered with this manager below.
        let _ = unsafe { old.UnregisterSessionNotification(created) };
    }
    // SAFETY: plain calls on live COM objects; nothing is borrowed beyond them.
    unsafe {
        let Ok(found) = devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else {
            return;
        };
        for at in 0..found.GetCount().unwrap_or(0) {
            let manager = found
                .Item(at)
                .and_then(|device| device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None));
            if let Ok(manager) = manager
                && manager.RegisterSessionNotification(created).is_ok()
            {
                outputs.push(manager);
            }
        }
    }
}

/// Names the sessions of one output that belong to a helper. Windows only reports new sessions once they were listed, so this
/// also runs right after an output was added.
#[allow(unsafe_code)]
fn name_sessions(
    output: &IAudioSessionManager2,
    names: &[HelperName],
    icon: &HSTRING,
    processes: &mut Option<HashMap<u32, Process>>,
) -> Result<()> {
    // SAFETY: plain calls on live COM objects. The strings outlive the calls, which copy them, and no event context is given.
    unsafe {
        let sessions = output.GetSessionEnumerator()?;
        for at in 0..sessions.GetCount()? {
            let Ok(session) = sessions
                .GetSession(at)
                .and_then(|session| session.cast::<IAudioSessionControl2>())
            else {
                continue;
            };
            let Ok(process) = session.GetProcessId() else {
                continue;
            };
            // Most sessions are other programs'. Their own name is enough to pass them over.
            if process == 0 || !program_of(process).is_some_and(|name| is_helper(&name, names)) {
                continue;
            }
            let processes = processes.get_or_insert_with(running_processes);
            let Some(name) = helper_name(process, processes, names) else {
                continue;
            };
            if shown_name(&session).as_deref() != Some(name) {
                // A session that refuses must not keep the ones behind it from being named.
                let _ = session.SetDisplayName(&HSTRING::from(name), std::ptr::null());
                let _ = session.SetIconPath(icon, std::ptr::null());
            }
        }
    }
    Ok(())
}

#[allow(unsafe_code)]
fn shown_name(session: &IAudioSessionControl2) -> Option<String> {
    // SAFETY: on success the call returns a terminated string from the COM allocator, freed once here after it was copied.
    unsafe {
        let text = session.GetDisplayName().ok()?;
        let name = text.to_string().ok();
        CoTaskMemFree(Some(text.0.cast_const().cast()));
        name
    }
}

struct Process {
    parent: u32,
    program: String,
}

fn is_helper(program: &str, names: &[HelperName]) -> bool {
    names
        .iter()
        .any(|known| known.program.eq_ignore_ascii_case(program))
}

/// The name for `process` when it is one of the listed programs and this process started it.
fn helper_name(
    process: u32,
    processes: &HashMap<u32, Process>,
    names: &[HelperName],
) -> Option<&'static str> {
    let program = &processes.get(&process)?.program;
    let name = names
        .iter()
        .find(|known| known.program.eq_ignore_ascii_case(program))?
        .name;
    started_by(process, std::process::id(), processes, started_at).then_some(name)
}

/// Whether `ancestor` started `process`, directly or through others. Windows gives the id of an ended process to a new one, so a
/// parent only counts when it is older than its child.
fn started_by(
    process: u32,
    ancestor: u32,
    processes: &HashMap<u32, Process>,
    started: impl Fn(u32) -> Option<u64>,
) -> bool {
    let mut child = process;
    for _ in 0..MAX_DEPTH {
        let Some(parent) = processes.get(&child).map(|entry| entry.parent) else {
            return false;
        };
        match (started(parent), started(child)) {
            (Some(older), Some(newer)) if older <= newer => {}
            _ => return false,
        }
        if parent == ancestor {
            return true;
        }
        child = parent;
    }
    false
}

/// A handle that is closed when dropped.
struct Owned(HANDLE);

impl Drop for Owned {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        // SAFETY: the handle is owned by this value and closed once, here.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// The file name of the program that `process` runs. `None` also for a path of more than 1,024 characters, which no helper has.
#[allow(unsafe_code)]
fn program_of(process: u32) -> Option<String> {
    let mut path = [0; 1024];
    let mut length = path.len() as u32;
    // SAFETY: the handle is closed by `Owned`; `path` is live and `length` holds its size, as the call requires.
    unsafe {
        let process = Owned(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?);
        let path = PWSTR(path.as_mut_ptr());
        QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, path, &mut length).ok()?;
    }
    let path = String::from_utf16_lossy(path.get(..length as usize)?);
    path.rsplit('\\').next().map(str::to_owned)
}

#[allow(unsafe_code)]
fn started_at(process: u32) -> Option<u64> {
    let (mut created, mut other) = (FILETIME::default(), [FILETIME::default(); 3]);
    let [exited, kernel, user] = &mut other;
    // SAFETY: the handle is closed by `Owned`; the four times are live, separate and written only during the call.
    unsafe {
        let process = Owned(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?);
        GetProcessTimes(process.0, &mut created, exited, kernel, user).ok()?;
    }
    Some(u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime))
}

#[allow(unsafe_code)]
fn running_processes() -> HashMap<u32, Process> {
    let mut found = HashMap::new();
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: the snapshot handle is closed by `Owned`; `entry` is live and carries its own size, as the calls require.
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).map(Owned) else {
            return found;
        };
        let mut more = Process32FirstW(snapshot.0, &mut entry).is_ok();
        while more {
            let name = &entry.szExeFile;
            let end = name.iter().position(|c| *c == 0).unwrap_or(name.len());
            found.insert(
                entry.th32ProcessID,
                Process {
                    parent: entry.th32ParentProcessID,
                    program: String::from_utf16_lossy(&name[..end]),
                },
            );
            more = Process32NextW(snapshot.0, &mut entry).is_ok();
        }
    }
    found
}

/// The two objects Windows calls when a session or a device appears. The code here is safe; `implement` writes the unsafe COM
/// glue around it.
#[allow(unsafe_code)]
mod watch {
    use super::*;

    #[implement(IAudioSessionNotification)]
    pub(super) struct SessionWatcher(pub(super) Sender<Change>);

    impl IAudioSessionNotification_Impl for SessionWatcher_Impl {
        fn OnSessionCreated(&self, _: Ref<IAudioSessionControl>) -> Result<()> {
            let _ = self.0.send(Change::Session);
            Ok(())
        }
    }

    #[implement(IMMNotificationClient)]
    pub(super) struct DeviceWatcher(pub(super) Sender<Change>);

    impl IMMNotificationClient_Impl for DeviceWatcher_Impl {
        fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
            let _ = self.0.send(Change::Devices);
            Ok(())
        }
        fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
            let _ = self.0.send(Change::Devices);
            Ok(())
        }
        fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
            let _ = self.0.send(Change::Devices);
            Ok(())
        }
        fn OnDefaultDeviceChanged(&self, _: EDataFlow, _: ERole, _: &PCWSTR) -> Result<()> {
            Ok(())
        }
        fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(entries: &[(u32, u32)]) -> HashMap<u32, Process> {
        entries
            .iter()
            .map(|(id, parent)| {
                let program = "electron.exe".to_owned();
                (
                    *id,
                    Process {
                        parent: *parent,
                        program,
                    },
                )
            })
            .collect()
    }

    #[test]
    fn only_processes_started_from_here_count() {
        // 1 started 2, which started 3. Process 9 belongs to another program.
        let processes = tree(&[(1, 0), (2, 1), (3, 2), (9, 8), (8, 0)]);
        let age = |id: u32| Some(u64::from(id));
        assert!(started_by(2, 1, &processes, age));
        assert!(started_by(3, 1, &processes, age));
        assert!(!started_by(9, 1, &processes, age));
        assert!(!started_by(1, 1, &processes, age));
        assert!(!started_by(77, 1, &processes, age));
    }

    #[test]
    fn a_parent_id_that_windows_gave_to_a_newer_process_is_no_parent() {
        let processes = tree(&[(5, 0), (6, 5)]);
        assert!(!started_by(6, 5, &processes, |id| Some(if id == 5 {
            20
        } else {
            10
        })));
        assert!(!started_by(6, 5, &processes, |_| None));
        // Two reused ids that point at each other end the walk.
        assert!(!started_by(6, 1, &tree(&[(5, 6), (6, 5)]), |_| Some(1)));
    }

    #[test]
    fn this_process_is_listed_and_older_than_its_child() {
        let processes = running_processes();
        let own = processes.get(&std::process::id()).expect("listed");
        assert!(own.program.to_ascii_lowercase().ends_with(".exe"));
        assert!(started_at(std::process::id()).is_some());
        // Asked alone it gives the same name, so a session is passed over only when the list would have done so too.
        assert_eq!(
            program_of(std::process::id()).as_deref(),
            Some(own.program.as_str())
        );
        assert_eq!(program_of(0), None);
    }

    #[test]
    fn a_helper_is_known_by_its_file_name_in_any_case() {
        let names = [HelperName {
            program: "BananaMusicPlayer.exe",
            name: "Banana Music Player",
        }];
        assert!(is_helper("bananamusicplayer.EXE", &names));
        assert!(!is_helper("chrome.exe", &names));
    }
}
