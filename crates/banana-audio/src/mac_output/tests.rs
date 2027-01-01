use super::*;
use banana_core::sound::BitDepthChoice;
use std::collections::BTreeMap;
use std::sync::atomic::AtomicUsize;

mod busy;

const DEVICE: u32 = 80;
const NAME: &str = "coreaudio:Some DAC, 2nd one";
const ANOTHER_APP: i32 = 1;

/// A folder for one test, with the place of the notes in it.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!("banana-output-{}-{n}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        Self(folder)
    }

    fn notes(&self) -> PathBuf {
        self.0.join("output-format.txt")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn physical(rate: u32, container: u32, bits: u32, float: bool) -> Physical {
    let kind = if float {
        LinearPcmFlags::IS_FLOAT
    } else {
        LinearPcmFlags::IS_SIGNED_INTEGER
    };
    Physical {
        rate: f64::from(rate),
        id: Physical::PCM,
        flags: kind.bits() | LinearPcmFlags::IS_PACKED.bits(),
        packet_bytes: container / 4,
        packet_frames: 1,
        frame_bytes: container / 4,
        channels: 2,
        bits,
    }
}

struct FakeDevice {
    name: String,
    format: Physical,
    holder: i32,
    /// The formats it lists and those it then refuses.
    offers: Vec<Offer>,
    refuses: Vec<Physical>,
    /// Another app takes it just before Banana does.
    snatched: bool,
    /// How often macOS does not say who holds it: from now on, and once it has been taken.
    silent: usize,
    silent_once_taken: usize,
}

#[derive(Default)]
struct FakeState {
    devices: BTreeMap<u32, FakeDevice>,
    default: u32,
    /// How often macOS still names another default after Banana has let go of this one.
    default_late: usize,
    /// What was done to the devices, in order.
    done: Vec<String>,
}

/// macOS with made-up devices.
struct Fake {
    state: Mutex<FakeState>,
    notes: PathBuf,
}

impl Fake {
    /// One device at 48 kHz and 24 bits that offers 16 and 24 bits from 44.1 to 96 kHz.
    fn new(scratch: &Scratch) -> Arc<Self> {
        let offers = [(16, 16), (32, 24)].map(|(container, bits)| Offer {
            format: physical(0, container, bits, false),
            low: 44_100.0,
            high: 96_000.0,
        });
        let device = FakeDevice {
            name: NAME.into(),
            format: physical(48_000, 32, 24, false),
            holder: NOBODY,
            offers: offers.into(),
            refuses: Vec::new(),
            snatched: false,
            silent: 0,
            silent_once_taken: 0,
        };
        Arc::new(Self {
            state: Mutex::new(FakeState {
                devices: BTreeMap::from([(DEVICE, device)]),
                ..FakeState::default()
            }),
            notes: scratch.notes(),
        })
    }

    fn change(&self, change: impl FnOnce(&mut FakeDevice)) {
        change(self.state.lock().unwrap().devices.get_mut(&DEVICE).unwrap());
    }

    fn done(&self) -> Vec<String> {
        std::mem::take(&mut self.state.lock().unwrap().done)
    }

    fn now(&self) -> (Physical, i32) {
        let state = self.state.lock().unwrap();
        (state.devices[&DEVICE].format, state.devices[&DEVICE].holder)
    }

    /// What `take` returns for a file, with a stream that only says when it ends.
    fn play(
        self: &Arc<Self>,
        rate: u32,
        bits: u16,
        starts: impl Fn(&Physical) -> bool,
    ) -> Result<(Playing, Physical, Held), ExclusiveRefusal> {
        let hal: Arc<dyn Hal> = self.clone();
        let wanted = |device_rate| {
            crate::output::exclusive_candidates(
                rate,
                device_rate,
                Some(bits),
                BitDepthChoice::Source,
            )
        };
        take(&hal, &self.notes, None, wanted, |device, format| {
            assert_eq!(device, DEVICE);
            assert_eq!(self.now(), (*format, own()), "ready before it plays");
            starts(format).then(|| Playing(self.clone()))
        })
    }
}

struct Playing(Arc<Fake>);

impl Drop for Playing {
    fn drop(&mut self) {
        self.0.state.lock().unwrap().done.push("stop".into());
    }
}

impl Hal for Fake {
    fn find(&self, id: Option<&str>) -> Option<(String, u32)> {
        let state = self.state.lock().unwrap();
        state
            .devices
            .iter()
            .find(|(_, device)| id.is_none_or(|id| device.name == id))
            .map(|(number, device)| (device.name.clone(), *number))
    }

    fn default_device(&self) -> Option<u32> {
        Some(self.state.lock().unwrap().default)
    }

    fn is_default(&self, device: u32) -> bool {
        let mut state = self.state.lock().unwrap();
        if state.default != device {
            return false;
        }
        if state.devices[&device].holder == NOBODY && state.default_late > 0 {
            state.default_late -= 1;
            return false;
        }
        true
    }

    fn holder(&self, device: u32) -> Option<i32> {
        let mut state = self.state.lock().unwrap();
        let device = state.devices.get_mut(&device)?;
        if device.silent > 0 {
            device.silent -= 1;
            return None;
        }
        Some(device.holder)
    }

    fn toggle(&self, device: u32) {
        let mut state = self.state.lock().unwrap();
        let Some(device) = state.devices.get_mut(&device) else {
            return;
        };
        if device.snatched {
            device.holder = ANOTHER_APP;
        }
        let what = match device.holder {
            NOBODY => {
                device.holder = own();
                device.silent = device.silent_once_taken;
                "take"
            }
            holder if holder == own() => {
                device.holder = NOBODY;
                "free"
            }
            _ => "nothing",
        };
        state.done.push(what.into());
    }

    fn offers(&self, device: u32) -> Vec<Offer> {
        self.state.lock().unwrap().devices[&device].offers.clone()
    }

    fn format(&self, device: u32) -> Option<Physical> {
        let state = self.state.lock().unwrap();
        state.devices.get(&device).map(|device| device.format)
    }

    fn set_format(&self, device: u32, format: Physical) -> bool {
        let mut state = self.state.lock().unwrap();
        let noted = Notes(&self.notes)
            .read()
            .iter()
            .any(|note| note.given.last() == Some(&format));
        let Some(device) = state.devices.get_mut(&device) else {
            return false;
        };
        let takes = !device.refuses.contains(&format);
        if takes {
            device.format = format;
        }
        let mut what = format!("{}/{}", format.rate(), format.bits);
        if noted {
            what += " noted";
        }
        if !takes {
            what += " refused";
        }
        state.done.push(what);
        takes
    }

    fn play(
        &self,
        _: u32,
        format: &Physical,
        controls: &Arc<Controls>,
    ) -> Option<(MacStream, Pipe)> {
        self.state.lock().unwrap().done.push("play".into());
        let layout = Format::new(format.rate(), usize::try_from(format.channels).ok()?)?;
        let (_, pipe) = Render::new(layout, controls.clone());
        Some((silent_stream(None), pipe))
    }
}

/// A stream to nowhere: this kind of unit belongs to no device.
fn silent_stream(held: Option<Held>) -> MacStream {
    MacStream {
        unit: AudioUnit::new_uninitialized(IOType::GenericOutput).unwrap(),
        alive: None,
        held,
    }
}

/// Taken by the tests that open or repair a device the way the engine does. They share [`OPENING`], and a repair is left
/// out while another one has it.
static ENGINE: Mutex<()> = Mutex::new(());

#[test]
fn a_device_is_played_in_the_files_format_and_given_back_in_its_own() {
    let scratch = Scratch::new();
    let fake = Fake::new(&scratch);
    let (playing, format, held) = fake.play(44_100, 16, |_| true).unwrap();
    assert_eq!(format, physical(44_100, 16, 16, false));
    assert_eq!(fake.now(), (format, own()));
    assert_eq!(
        fake.done(),
        ["take", "44100/16 noted"],
        "the note comes before the change"
    );
    assert!(scratch.notes().exists());
    // The order in which a `MacStream` drops them.
    drop(playing);
    drop(held);
    assert_eq!(fake.done(), ["stop", "48000/24", "free"]);
    assert_eq!(fake.now(), (physical(48_000, 32, 24, false), NOBODY));
    assert!(!scratch.notes().exists());
}

#[test]
fn a_device_that_already_has_the_files_format_is_not_changed() {
    let scratch = Scratch::new();
    let fake = Fake::new(&scratch);
    let (_playing, _, held) = fake.play(48_000, 24, |_| true).unwrap();
    assert!(!scratch.notes().exists());
    drop(held);
    assert_eq!(fake.done(), ["take", "free"]);
}

#[test]
fn the_next_format_is_tried_when_the_device_refuses_one_or_does_not_play_in_it() {
    let scratch = Scratch::new();
    let fake = Fake::new(&scratch);
    fake.change(|device| device.refuses = vec![physical(44_100, 16, 16, false)]);
    let (_playing, format, held) = fake.play(44_100, 16, |_| true).unwrap();
    assert_eq!(format, physical(44_100, 32, 24, false));
    drop(held);
    assert_eq!(
        fake.done(),
        [
            "take",
            "44100/16 noted refused",
            "44100/24 noted",
            "48000/24",
            "free"
        ]
    );

    // It takes 44.1 kHz and then plays only at its own rate: Banana resamples.
    fake.change(|device| device.refuses.clear());
    let (_playing, format, held) = fake
        .play(44_100, 24, |format| format.rate() == 48_000)
        .unwrap();
    assert_eq!(format, physical(48_000, 32, 24, false));
    drop(held);
    assert_eq!(fake.now(), (physical(48_000, 32, 24, false), NOBODY));
    assert!(!scratch.notes().exists());
}

#[test]
fn a_refusal_says_why_and_leaves_the_device_as_it_was() {
    let scratch = Scratch::new();
    let before = (physical(48_000, 32, 24, false), NOBODY);
    let refused = |fake: &Arc<Fake>, starts: bool| {
        let refusal = fake.play(44_100, 16, |_| starts).err();
        assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 0, "no note");
        refusal
    };

    // None of the formats exists: the device is not even taken.
    let fake = Fake::new(&scratch);
    fake.change(|device| device.offers.clear());
    assert_eq!(refused(&fake, true), Some(ExclusiveRefusal::NoFormat));
    assert_eq!((fake.done(), fake.now()), (Vec::new(), before));

    // It lists them and refuses each.
    let fake = Fake::new(&scratch);
    fake.change(|device| {
        device.format = physical(88_200, 32, 24, false);
        device.refuses = [44_100, 88_200]
            .into_iter()
            .flat_map(|rate| [physical(rate, 16, 16, false), physical(rate, 32, 24, false)])
            .collect();
        // Its own format is the only one it would go back to.
        device.refuses.pop();
        device.offers.pop();
    });
    assert_eq!(refused(&fake, true), Some(ExclusiveRefusal::NoFormat));
    assert_eq!(fake.now(), (physical(88_200, 32, 24, false), NOBODY));

    // It takes them all and plays in none.
    let fake = Fake::new(&scratch);
    assert_eq!(refused(&fake, false), Some(ExclusiveRefusal::Failed));
    assert_eq!(fake.now(), before);

    // Another app has it, or gets it first.
    for snatched in [false, true] {
        let fake = Fake::new(&scratch);
        fake.change(|device| {
            device.snatched = snatched;
            device.holder = if snatched { NOBODY } else { ANOTHER_APP };
        });
        assert_eq!(refused(&fake, true), Some(ExclusiveRefusal::InUse));
        assert_eq!(fake.now(), (before.0, ANOTHER_APP));
        let done = fake.done();
        assert_eq!(done, vec!["nothing"; usize::from(snatched)]);
    }

    // There is no such device.
    let fake = Fake::new(&scratch);
    fake.state.lock().unwrap().devices.clear();
    assert_eq!(refused(&fake, true), Some(ExclusiveRefusal::Failed));
}

/// Banana may hold the device while macOS does not say so. Forgotten, it would stay held until Banana ends.
#[test]
fn a_device_whose_holder_is_unknown_for_a_moment_is_still_used_and_given_back() {
    let scratch = Scratch::new();
    let fake = Fake::new(&scratch);
    fake.change(|device| device.silent_once_taken = 1);
    let (_playing, format, held) = fake.play(44_100, 16, |_| true).unwrap();
    assert_eq!(fake.now(), (format, own()));
    assert_eq!(fake.done(), ["take", "44100/16 noted"]);

    fake.change(|device| device.silent = 1);
    drop(held);
    assert_eq!(fake.done(), ["48000/24", "free"]);
    assert_eq!(fake.now(), (physical(48_000, 32, 24, false), NOBODY));
    assert!(!scratch.notes().exists());
}

/// The moment ends, and a device whose holder is unknown is not toggled: that could take it from whoever has it.
#[test]
fn a_device_whose_holder_stays_unknown_is_left_alone_in_time() {
    let scratch = Scratch::new();
    let fake = Fake::new(&scratch);
    let in_time = |since: Instant| {
        let took = since.elapsed();
        assert!(took >= HOLDER_ANSWERS && took < LAST_TRY, "{took:?}");
    };
    fake.change(|device| device.silent_once_taken = usize::MAX);
    let since = Instant::now();
    let refusal = fake.play(44_100, 16, |_| true).err();
    in_time(since);
    assert_eq!(refusal, Some(ExclusiveRefusal::Failed));
    assert_eq!(fake.done(), ["take"]);

    // macOS answers again, and the next song goes on from there.
    fake.change(|device| device.silent = 0);
    let (_playing, format, held) = fake.play(44_100, 16, |_| true).unwrap();
    assert_eq!(fake.done(), ["44100/16 noted"]);
    fake.change(|device| device.silent = usize::MAX);
    let since = Instant::now();
    drop(held);
    in_time(since);
    assert_eq!(fake.done(), [""; 0]);
    assert_eq!(fake.now().0, format);
    assert!(scratch.notes().exists(), "for the next start");
}

/// The same call takes a free device and gives back one that Banana holds, so without knowing the holder it is not made.
#[test]
fn a_device_whose_holder_is_unknown_is_not_taken() {
    for holder in [NOBODY, ANOTHER_APP, own()] {
        let scratch = Scratch::new();
        let fake = Fake::new(&scratch);
        fake.change(|device| {
            device.holder = holder;
            device.silent = 1;
        });
        let before = fake.now();
        let refusal = fake.play(44_100, 16, |_| true).err();
        assert_eq!(refusal, Some(ExclusiveRefusal::Failed), "{holder}");
        assert_eq!(fake.done(), [""; 0], "{holder}");
        assert_eq!(fake.now(), before);
        assert!(!scratch.notes().exists());
    }
}

/// Without the note a crash would leave the device changed for good.
#[test]
fn a_device_is_not_changed_when_the_note_cannot_be_written() {
    let scratch = Scratch::new();
    let fake = Fake::new(&scratch);
    // A folder in the place of the file.
    fs::create_dir(scratch.notes()).unwrap();
    let refusal = fake.play(44_100, 16, |_| true).err();
    assert_eq!(refusal, Some(ExclusiveRefusal::Failed));
    assert_eq!(fake.done(), ["take", "free"]);
    assert_eq!(
        fs::read_dir(&scratch.0).unwrap().count(),
        1,
        "nothing beside it"
    );
}

/// Plays at 44.1 kHz until Banana crashes: nothing is given back but the hold, which macOS ends with the process.
fn crash(fake: &Arc<Fake>) {
    let (playing, _, held) = fake.play(44_100, 16, |_| true).unwrap();
    std::mem::forget((playing, held));
    fake.change(|device| device.holder = NOBODY);
    fake.done();
}

#[test]
fn the_next_start_puts_back_what_a_crash_left() {
    let scratch = Scratch::new();
    let notes = scratch.notes();
    let fake = Fake::new(&scratch);
    crash(&fake);
    assert_eq!(fake.now().0.rate(), 44_100);
    put_back(&*fake, Notes(&notes), &mut Vec::new());
    assert_eq!(fake.done(), ["48000/24"]);
    assert!(!notes.exists());
    put_back(&*fake, Notes(&notes), &mut Vec::new());
    assert_eq!(fake.done(), [""; 0], "only once");
}

/// The first format was taken and did not play, the note names the second one, and Banana crashes before or while the device
/// changes to it.
#[test]
fn a_crash_between_two_formats_loses_neither_the_note_nor_the_original() {
    let scratch = Scratch::new();
    let notes = scratch.notes();
    let fake = Fake::new(&scratch);
    let (first, second) = (
        physical(44_100, 16, 16, false),
        physical(44_100, 32, 24, false),
    );
    let (playing, _, mut held) = fake.play(44_100, 16, |_| true).unwrap();
    fake.change(|device| device.refuses = vec![second]);
    assert_eq!(held.change(second), Ok(false));
    std::mem::forget((playing, held));
    fake.change(|device| device.holder = NOBODY);
    assert_eq!(fake.now().0, first);
    assert_eq!(notes_of(&notes)[0].given, [first, second]);

    // The next song starts from the same note as the next start does.
    let (_playing, _, held) = fake.play(44_100, 16, |_| true).unwrap();
    assert_eq!(held.original, physical(48_000, 32, 24, false));
    std::mem::forget(held);
    fake.change(|device| device.holder = NOBODY);
    put_back(&*fake, Notes(&notes), &mut Vec::new());
    assert_eq!(fake.now().0, physical(48_000, 32, 24, false));
    assert!(!notes.exists());
}

fn notes_of(path: &Path) -> Vec<Note> {
    Notes(path).read()
}

/// After sleep macOS may have given the device to nobody or to another app.
#[test]
fn a_device_that_banana_no_longer_holds_is_noticed_and_left_to_who_holds_it() {
    for (holder, stays) in [(NOBODY, false), (ANOTHER_APP, true)] {
        let scratch = Scratch::new();
        let fake = Fake::new(&scratch);
        let (_playing, format, held) = fake.play(44_100, 16, |_| true).unwrap();
        let a_second_ago = || held.asked.set(Instant::now() - ASK_HOLDER);
        a_second_ago();
        assert!(!held.lost());
        fake.change(|device| device.holder = holder);
        assert!(!held.lost(), "it asks once a second");
        a_second_ago();
        assert!(held.lost());
        fake.done();
        drop(held);
        let now = if stays {
            format
        } else {
            physical(48_000, 32, 24, false)
        };
        assert_eq!(fake.now(), (now, holder));
        assert!(!fake.done().contains(&"free".to_owned()));
        assert_eq!(scratch.notes().exists(), stays);
    }
}

/// macOS may leave a question open while the device is still Banana's: the song goes on. Only a long silence ends it.
#[test]
fn a_device_is_not_lost_because_macos_does_not_say_who_holds_it() {
    let scratch = Scratch::new();
    let fake = Fake::new(&scratch);
    let (_playing, _, held) = fake.play(44_100, 16, |_| true).unwrap();
    let a_second_later = || {
        held.asked.set(Instant::now() - ASK_HOLDER);
        held.lost()
    };
    // One answer starts the count again.
    for _ in 0..2 {
        fake.change(|device| device.silent = 4);
        for _ in 0..4 {
            assert!(!a_second_later());
            assert!(!held.lost(), "it asks once a second");
        }
        assert!(!a_second_later());
        assert_eq!(fake.now().1, own());
    }
    fake.change(|device| device.silent = usize::MAX);
    let lost: Vec<_> = (0..5).map(|_| a_second_later()).collect();
    assert_eq!(lost, [false, false, false, false, true]);

    // After a silence the first answer counts, not the silence.
    fake.change(|device| {
        device.silent = 1;
        device.holder = ANOTHER_APP;
    });
    held.unanswered.set(0);
    assert!(!a_second_later());
    assert!(a_second_later());
}

/// The worker opens the output again when its stream says that it failed.
#[test]
fn a_stream_fails_when_its_device_is_no_longer_bananas() {
    let scratch = Scratch::new();
    let fake = Fake::new(&scratch);
    let (_playing, _, held) = fake.play(44_100, 16, |_| true).unwrap();
    let mut stream = silent_stream(Some(held));
    let mut a_second_later = || {
        let held = stream.held.as_mut().unwrap();
        held.asked.set(Instant::now() - ASK_HOLDER);
        stream.failed()
    };
    assert!(!a_second_later());
    fake.change(|device| device.holder = NOBODY);
    assert!(a_second_later());
}

#[test]
fn a_device_that_refuses_its_old_format_is_asked_twice_and_keeps_its_note() {
    let scratch = Scratch::new();
    let fake = Fake::new(&scratch);
    let (_playing, _, held) = fake.play(44_100, 16, |_| true).unwrap();
    fake.change(|device| device.refuses = vec![physical(48_000, 32, 24, false)]);
    fake.done();
    drop(held);
    assert_eq!(
        fake.done(),
        ["48000/24 refused", "48000/24 refused", "free"]
    );
    assert!(scratch.notes().exists());
}

/// One device that does not take its old format must not keep the others from getting theirs. It is not asked again before
/// each song, because that can take seconds.
#[test]
fn a_device_that_stays_stuck_does_not_keep_the_others_from_their_old_format() {
    const OTHER: u32 = DEVICE + 1;
    let scratch = Scratch::new();
    let notes = scratch.notes();
    let fake = Fake::new(&scratch);
    crash(&fake);
    fake.change(|device| device.refuses = vec![physical(48_000, 32, 24, false)]);
    let mut stuck = Vec::new();
    put_back(&*fake, Notes(&notes), &mut stuck);
    assert_eq!(fake.done(), ["48000/24 refused"]);
    assert_eq!(stuck, [NAME]);

    // Another device was left changed too, and is only plugged in now.
    let other = "coreaudio:Another DAC";
    let left = Note {
        device: other.into(),
        ..notes_of(&notes)[0].clone()
    };
    assert!(Notes(&notes).put(other, Some(left)));
    let device = FakeDevice {
        name: other.into(),
        format: physical(44_100, 16, 16, false),
        holder: NOBODY,
        offers: Vec::new(),
        refuses: Vec::new(),
        snatched: false,
        silent: 0,
        silent_once_taken: 0,
    };
    fake.state.lock().unwrap().devices.insert(OTHER, device);
    put_back(&*fake, Notes(&notes), &mut stuck);
    assert_eq!(fake.done(), ["48000/24"], "only the other one is asked");
    let now = fake.format(OTHER);
    assert_eq!(now, Some(physical(48_000, 32, 24, false)));
    let waiting: Vec<_> = notes_of(&notes).into_iter().map(|n| n.device).collect();
    assert_eq!(waiting, [NAME]);

    // At the next start both are left changed, and the stuck one comes first.
    let left = Note {
        device: other.into(),
        ..notes_of(&notes)[0].clone()
    };
    assert!(Notes(&notes).put(other, Some(left)));
    let changed = physical(44_100, 16, 16, false);
    let mut state = fake.state.lock().unwrap();
    state.devices.get_mut(&OTHER).unwrap().format = changed;
    drop(state);
    put_back(&*fake, Notes(&notes), &mut Vec::new());
    assert_eq!(fake.done(), ["48000/24 refused", "48000/24"]);
}

/// The device takes its old format again after a later song. The next time it is left changed it is asked like any other.
#[test]
fn a_device_that_was_stuck_and_got_its_old_format_back_is_asked_again() {
    let scratch = Scratch::new();
    let notes = scratch.notes();
    let fake = Fake::new(&scratch);
    crash(&fake);
    fake.change(|device| device.refuses = vec![physical(48_000, 32, 24, false)]);
    let mut stuck = Vec::new();
    put_back(&*fake, Notes(&notes), &mut stuck);
    assert_eq!(stuck, [NAME]);

    fake.change(|device| device.refuses.clear());
    let (_playing, _, held) = fake.play(44_100, 16, |_| true).unwrap();
    drop(held);
    assert!(!notes.exists());
    put_back(&*fake, Notes(&notes), &mut stuck);
    assert_eq!(stuck, [""; 0]);

    crash(&fake);
    put_back(&*fake, Notes(&notes), &mut stuck);
    assert_eq!(fake.done(), ["48000/24"]);
    assert!(!notes.exists());
}

type Change = fn(&mut FakeState);

#[test]
fn a_note_waits_for_its_device_and_ends_when_someone_else_changed_it() {
    let changes: [(&str, Change, bool); 4] = [
        ("unplugged", |state| state.devices.clear(), true),
        (
            "held by an app",
            |state| state.devices.get_mut(&DEVICE).unwrap().holder = ANOTHER_APP,
            true,
        ),
        (
            "refuses its old format",
            |state| {
                state.devices.get_mut(&DEVICE).unwrap().refuses =
                    vec![physical(48_000, 32, 24, false)];
            },
            true,
        ),
        (
            "changed since",
            |state| {
                state.devices.get_mut(&DEVICE).unwrap().format = physical(96_000, 32, 24, false);
            },
            false,
        ),
    ];
    for (what, change, stays) in changes {
        let scratch = Scratch::new();
        let notes = scratch.notes();
        let fake = Fake::new(&scratch);
        crash(&fake);
        change(&mut fake.state.lock().unwrap());
        let before = fake.format(DEVICE);
        put_back(&*fake, Notes(&notes), &mut Vec::new());
        assert_eq!(notes.exists(), stays, "{what}");
        assert_eq!(fake.format(DEVICE), before, "{what}");
    }
}

/// The format could not be put back, and the next song plays: what counts is still the format from before Banana.
#[test]
fn a_second_song_does_not_take_bananas_own_format_for_the_devices() {
    let scratch = Scratch::new();
    let fake = Fake::new(&scratch);
    crash(&fake);
    let (_playing, _, held) = fake.play(96_000, 24, |_| true).unwrap();
    drop(held);
    assert_eq!(fake.now().0, physical(48_000, 32, 24, false));
    assert!(!scratch.notes().exists());

    // The same when the next song has the format that was left.
    crash(&fake);
    let (_playing, _, held) = fake.play(44_100, 16, |_| true).unwrap();
    drop(held);
    assert_eq!(fake.now().0, physical(48_000, 32, 24, false));
    assert!(!scratch.notes().exists());
}

#[test]
fn a_device_pulled_out_while_it_plays_keeps_its_note() {
    let scratch = Scratch::new();
    let fake = Fake::new(&scratch);
    let (_playing, _, held) = fake.play(44_100, 16, |_| true).unwrap();
    let gone = std::mem::take(&mut fake.state.lock().unwrap().devices);
    drop(held);
    assert!(scratch.notes().exists());
    // It is plugged in again and nobody holds it any more.
    fake.state.lock().unwrap().devices = gone;
    fake.change(|device| device.holder = NOBODY);
    put_back(&*fake, Notes(&scratch.notes()), &mut Vec::new());
    assert_eq!(fake.now().0, physical(48_000, 32, 24, false));
    assert!(!scratch.notes().exists());
}

/// macOS names another default output while an app holds this one. A song that opens on the default right after must not
/// go there.
#[test]
fn letting_go_of_the_default_output_waits_until_it_is_the_default_again() {
    let scratch = Scratch::new();
    let fake = Fake::new(&scratch);
    fake.state.lock().unwrap().default = DEVICE;
    let (_playing, _, held) = fake.play(44_100, 16, |_| true).unwrap();
    fake.state.lock().unwrap().default_late = 3;
    drop(held);
    let still_away = fake.state.lock().unwrap().default_late;
    assert_eq!(still_away, 0);
    assert!(fake.is_default(DEVICE));

    // A device that was not the default has nothing to wait for.
    {
        let mut state = fake.state.lock().unwrap();
        state.default = DEVICE + 1;
        state.default_late = 3;
    }
    let (_playing, _, held) = fake.play(44_100, 16, |_| true).unwrap();
    let since = Instant::now();
    drop(held);
    assert!(since.elapsed() < DEFAULT_RETURNS);
}

#[test]
fn notes_are_read_as_they_were_written() {
    let scratch = Scratch::new();
    let path = scratch.notes();
    let notes = Notes(&path);
    let note = |device: &str, rate: f64| Note {
        device: device.into(),
        original: Physical {
            rate,
            ..physical(0, 32, 32, true)
        },
        given: vec![
            physical(44_100, 16, 16, false),
            physical(44_100, 32, 24, false),
        ],
    };
    let (one, two) = (note(NAME, 47_999.99), note("coreaudio:b", 96_000.0));
    assert!(notes.put(NAME, Some(one.clone())));
    assert!(notes.put("coreaudio:b", Some(two.clone())));
    assert_eq!(notes.read(), [one, two.clone()]);
    // A new note takes the place of the old one of that device.
    let newer = note(NAME, 192_000.0);
    assert!(notes.put(NAME, Some(newer.clone())));
    assert_eq!(notes.read(), [two.clone(), newer]);
    assert!(notes.put(NAME, None));
    assert_eq!(notes.read(), [two]);
    assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 1);
    assert!(notes.put("coreaudio:b", None));
    assert!(!path.exists());
    assert!(notes.put(NAME, None), "there is nothing to remove");

    // A damaged line is left out.
    fs::write(
        &path,
        "\nhello\n48000 1 2 3\n1 48000 1 2 3\n99999999999999999999 1\n18446744073709551615 1\n",
    )
    .unwrap();
    assert!(notes.read().is_empty());
}

/// The note is of a device that no Mac has, so nothing is done to a real one.
#[test]
fn the_start_drops_a_file_that_a_crash_left_unfinished_and_keeps_the_notes() {
    let _alone = lock(&ENGINE);
    struct Nothing;
    impl crate::PathResolver for Nothing {
        fn resolve(&self, _: &banana_core::ids::LocalId) -> Option<PathBuf> {
            None
        }
    }
    let scratch = Scratch::new();
    let (path, unfinished) = (scratch.notes(), scratch.0.join("output-format.new"));
    let note = Note {
        device: "banana-test:no such device".into(),
        original: physical(48_000, 32, 24, false),
        given: vec![physical(44_100, 16, 16, false)],
    };
    assert!(Notes(&path).put(&note.device, Some(note.clone())));
    let kept = fs::read(&path).unwrap();
    // The second start finds nothing left over.
    for left_over in [true, false] {
        if left_over {
            fs::write(&unfinished, note.line()).unwrap();
        }
        let engine = crate::NativeEngine::with_notes(
            Arc::new(Nothing),
            crate::SinkFactory::Cpal,
            path.clone(),
        );
        let since = Instant::now();
        while unfinished.exists() && since.elapsed() < Duration::from_secs(10) {
            thread::sleep(Duration::from_millis(5));
        }
        // It waits for the engine's thread, which is done with the notes then.
        engine.controls.mac.took.store(true, Ordering::Release);
        drop(engine);
        assert!(!unfinished.exists());
        assert_eq!(fs::read(&path).unwrap(), kept);
    }
}

#[test]
fn only_a_format_of_the_same_layout_and_channels_is_taken() {
    let wanted = |container_bits, valid_bits, float| Candidate {
        rate: 44_100,
        container_bits,
        valid_bits,
        float,
    };
    let deep = physical(44_100, 32, 24, false);
    assert!(deep.holds(&wanted(32, 24, false), 2));
    for other in [
        wanted(24, 24, false),
        wanted(32, 32, false),
        wanted(32, 24, true),
        wanted(16, 16, false),
    ] {
        assert!(!deep.holds(&other, 2), "{other:?}");
    }
    assert!(!deep.holds(&wanted(32, 24, false), 8));
    assert!(physical(44_100, 32, 32, true).holds(&wanted(32, 32, true), 2));
    // Encoded sound (AC-3), the hardware's own bytes and one buffer for each channel.
    let with = |flag: LinearPcmFlags| Physical {
        flags: deep.flags | flag.bits(),
        ..deep
    };
    for other in [
        Physical {
            id: u32::from_be_bytes(*b"cac3"),
            ..deep
        },
        with(LinearPcmFlags::IS_NON_MIXABLE),
        with(LinearPcmFlags::IS_NON_INTERLEAVED),
    ] {
        assert!(!other.holds(&wanted(32, 24, false), 2), "{other:?}");
    }
    assert_eq!(physical(44_100, 16, 16, false).kind(), PcmKind::I16);
    assert_eq!(deep.kind(), PcmKind::F32);
}

/// Each format is asked for at the rate of the file, also when the device lists one rate for each format.
#[test]
fn a_format_is_asked_for_at_the_wanted_rate() {
    let fixed = |rate: u32| Offer {
        format: physical(rate, 16, 16, false),
        low: f64::from(rate),
        high: f64::from(rate),
    };
    let wanted =
        crate::output::exclusive_candidates(96_000, 48_000, Some(16), BitDepthChoice::Source);
    let rates = |offers: &[Offer]| -> Vec<u32> {
        tries(&wanted, offers, 2)
            .iter()
            .map(Physical::rate)
            .collect()
    };
    assert_eq!(
        rates(&[fixed(44_100), fixed(48_000), fixed(96_000)]),
        [96_000, 48_000]
    );
    assert_eq!(rates(&[fixed(44_100), fixed(48_000)]), [48_000]);
    assert_eq!(rates(&[fixed(44_100)]), [0; 0]);
}

#[test]
fn a_device_is_found_by_the_place_of_its_name() {
    let names = [Some("a".to_owned()), None, Some("b".to_owned())];
    let found = |id, default| pick(&[7, 8, 9], &names, id, default);
    assert_eq!(found(Some("b"), Some(7)), Some(("b".into(), 9)));
    assert_eq!(found(None, Some(7)), Some(("a".into(), 7)));
    assert_eq!(found(None, Some(8)), None, "it has no name");
    assert_eq!(found(None, None), None);
    assert_eq!(found(Some("c"), Some(7)), None);
    assert_eq!(pick(&[7, 8], &names, Some("a"), None), None);
}

/// Asks this Mac for its devices and nothing more: `coreaudio-rs` and cpal must mean the same device by a number and a name.
#[test]
fn the_devices_of_this_mac_are_found_under_their_own_numbers() {
    use coreaudio::audio_unit::macos_helpers::get_device_name;
    for device in cpal::default_host().output_devices().unwrap() {
        let (Ok(id), Ok(about)) = (device.id(), device.description()) else {
            continue;
        };
        let (name, number) = System.find(Some(&id.to_string())).unwrap();
        assert_eq!(name, id.to_string());
        assert_eq!(get_device_name(number).unwrap(), about.name());
    }
}

/// A driver that answers too late: shared mode plays by then, so what it opened is given back at once.
#[test]
fn a_device_that_opens_too_late_is_dropped() {
    let _alone = lock(&ENGINE);
    struct Opened(std::sync::mpsc::Sender<()>);
    impl Drop for Opened {
        fn drop(&mut self) {
            let _ = self.0.send(());
        }
    }
    let (send, dropped) = std::sync::mpsc::channel();
    let (go, wait) = std::sync::mpsc::channel::<()>();
    let late = in_time(Duration::from_millis(20), move || {
        let _ = wait.recv();
        Ok(Opened(send))
    });
    assert_eq!(late.err(), Some(ExclusiveRefusal::Failed));
    assert!(dropped.try_recv().is_err());
    go.send(()).unwrap();
    assert!(dropped.recv_timeout(Duration::from_secs(5)).is_ok());

    assert_eq!(in_time(Duration::from_secs(5), || Ok(5)), Ok(5));

    // One that still waits behind another when its time is up does not open at all.
    let ran = Arc::new(AtomicBool::new(false));
    let runs = ran.clone();
    let opening = lock(&OPENING);
    let late = in_time(Duration::from_millis(20), move || {
        runs.store(true, Ordering::Release);
        Ok(())
    });
    assert_eq!(late, Err(ExclusiveRefusal::Failed));
    drop(opening);
    // The thread ends and lets go of its copy.
    let since = Instant::now();
    while Arc::strong_count(&ran) > 1 && since.elapsed() < Duration::from_secs(5) {
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(Arc::strong_count(&ran), 1);
    assert!(!ran.load(Ordering::Acquire));
}

/// The way the worker opens a song: what a crash left is repaired first, quitting waits from then on, and the device stays
/// Banana's until the stream is dropped.
#[test]
fn a_song_in_exclusive_mode_repairs_first_and_holds_the_device_until_its_stream_ends() {
    let _alone = lock(&ENGINE);
    let scratch = Scratch::new();
    let fake = Fake::new(&scratch);
    crash(&fake);
    let mut controls = Controls::default();
    controls.mac.hal = fake.clone();
    controls.mac.notes.set(scratch.notes()).unwrap();
    let controls = Arc::new(controls);
    assert!(!controls.mac.took.load(Ordering::Acquire));
    // No device of this Mac has this name, so a refusal would not open a real one in shared mode either.
    let request = crate::output::OutputRequest::new(
        Some(NAME.into()),
        96_000,
        Some(24),
        crate::output::StreamChoice {
            exclusive: true,
            ..Default::default()
        },
    );
    let (stream, _pipe) = crate::output::open_output(&request, false, false, &controls).unwrap();
    assert!(stream.is_exclusive());
    assert!(controls.mac.took.load(Ordering::Acquire));
    let done = ["48000/24", "take", "96000/24 noted", "play"];
    assert_eq!(fake.done(), done, "nothing is given back yet");
    assert_eq!(fake.now(), (physical(96_000, 32, 24, false), own()));
    assert!(!stream.failed());

    drop(stream);
    assert_eq!(fake.done(), ["48000/24", "free"]);
    assert_eq!(fake.now(), (physical(48_000, 32, 24, false), NOBODY));
    assert!(!scratch.notes().exists());
    // The thread that opened it lets go of this last.
    drop(lock(&OPENING));
}

/// Banana ends right after it drops the engine, so the output has to be closed by then.
#[test]
fn an_engine_that_took_a_device_ends_only_after_its_output() {
    /// Belongs to the engine's thread, which takes a while to let go of it.
    struct SlowToEnd(Arc<AtomicBool>);
    impl Drop for SlowToEnd {
        fn drop(&mut self) {
            thread::sleep(Duration::from_millis(200));
            self.0.store(true, Ordering::Release);
        }
    }
    impl crate::PathResolver for SlowToEnd {
        fn resolve(&self, _: &banana_core::ids::LocalId) -> Option<PathBuf> {
            None
        }
    }
    let ended = Arc::new(AtomicBool::new(false));
    let sink = crate::SinkFactory::Null {
        rate: 48_000,
        channels: 2,
        clock: crate::ManualClock::default(),
    };
    let engine = crate::NativeEngine::new(Arc::new(SlowToEnd(ended.clone())), sink);
    engine.controls.mac.took.store(true, Ordering::Release);
    drop(engine);
    assert!(ended.load(Ordering::Acquire));
}
