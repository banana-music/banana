//! The menu of Banana's icon in the Dock, asked for as macOS does it, from the delegate that tao gives the app. No window opens
//! and nothing shows in the Dock.
//!
//! AppKit and tao want the main thread, and Rust's test harness keeps that one for itself. So this file has a `main` of its own
//! (`harness = false`) that takes the harness's arguments and writes its lines.

#![allow(clippy::print_stdout)]

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    mac::main()
}

#[cfg(target_os = "macos")]
mod mac {
    use banana_core::{queue::RepeatMode, session::QueueSnapshot};
    use banana_desktop::{mac_dock_menu::DockMenu, tray};
    use banana_os::TrayAction;
    use objc2::{MainThreadMarker, runtime::AnyObject, sel};
    use objc2_app_kit::{NSApplication, NSApplicationDelegate, NSControlStateValueOn};
    use std::{
        panic,
        process::ExitCode,
        sync::{Arc, Mutex},
    };
    use tao::event_loop::EventLoopBuilder;
    use tray_icon::menu::MenuEvent;

    const NAME: &str = "the_dock_gets_the_five_lines_from_tao_s_delegate";

    pub(super) fn main() -> ExitCode {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let has = |flag: &str| args.iter().any(|arg| arg == flag);
        if has("--list") {
            if !has("--ignored") {
                println!("{NAME}: test");
            }
            return ExitCode::SUCCESS;
        }
        let mut filters = args.iter().filter(|arg| !arg.starts_with('-')).peekable();
        let left_out = has("--ignored")
            || (filters.peek().is_some() && !filters.any(|filter| NAME.contains(filter.as_str())));
        let ran = u8::from(!left_out);
        println!("\nrunning {ran} test{}", if left_out { "s" } else { "" });
        let failed = !left_out && panic::catch_unwind(the_dock_gets_the_five_lines).is_err();
        if failed {
            println!("test {NAME} ... FAILED\n\nfailures:\n\nfailures:\n    {NAME}\n");
        } else if !left_out {
            println!("test {NAME} ... ok\n");
        }
        println!(
            "test result: {}. {} passed; {} failed; 0 ignored; 0 measured; {} filtered out",
            if failed { "FAILED" } else { "ok" },
            ran - u8::from(failed),
            u8::from(failed),
            1 - ran,
        );
        ExitCode::from(if failed { 101 } else { 0 })
    }

    fn playing(shuffle: bool, repeat: RepeatMode) -> QueueSnapshot {
        QueueSnapshot::Open {
            rev: 1,
            current: None,
            playing: false,
            play_pending: false,
            held: false,
            position_ms: 0,
            crossfade_ms: None,
            picks: Vec::new(),
            lane: Vec::new(),
            tail: Vec::new(),
            lane_source: None,
            upcoming_count: 0,
            next_two_confirmed: false,
            shuffle,
            repeat,
            undo: None,
            can_next: false,
            can_edit: false,
            has_history: false,
            ever_advanced: false,
        }
    }

    fn the_dock_gets_the_five_lines() {
        let main_thread = MainThreadMarker::new().expect("this is the main thread");
        // tao first: it has to be the one that makes the app object.
        let _event_loop = EventLoopBuilder::<()>::with_user_event().build();
        let app = NSApplication::sharedApplication(main_thread);
        let delegate = app.delegate().expect("tao sets a delegate");
        let object: &AnyObject = (*delegate).as_ref();
        let answers = || object.class().responds_to(sel!(applicationDockMenu:));
        assert!(
            !answers(),
            "tao gives the Dock a menu by itself now. Use that, and take dock_menu.rs out of banana-win32"
        );

        let clicks = Arc::new(Mutex::new(Vec::new()));
        let heard = Arc::clone(&clicks);
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            heard
                .lock()
                .unwrap()
                .push(tray::menu_action(event.id.as_ref()));
        })));

        let menu = DockMenu::new().expect("tao's delegate takes the menu");
        assert!(answers());
        let asked = || delegate.applicationDockMenu(&app);
        // Each line as the Dock would show it: its name, its mark, and whether it can be picked.
        let lines = || {
            let shown = asked().expect("there is a menu");
            (0..shown.numberOfItems())
                .map(|at| {
                    let line = shown.itemAtIndex(at).unwrap();
                    let marked = line.state() == NSControlStateValueOn;
                    (line.title().to_string(), marked, line.isEnabled())
                })
                .collect::<Vec<_>>()
        };
        let expected = |shuffle: bool, repeat: &str, repeats: bool, open: bool| {
            [
                ("Shuffle", shuffle, open),
                ("Previous", false, true),
                ("Play/Pause", false, true),
                ("Next", false, true),
                (repeat, repeats, open),
            ]
            .map(|(name, marked, enabled)| (name.to_owned(), marked, enabled))
        };
        assert_eq!(lines(), expected(false, "Repeat", false, true));

        for at in 0..5 {
            asked().unwrap().performActionForItemAtIndex(at);
        }
        assert_eq!(
            *clicks.lock().unwrap(),
            [
                Some(TrayAction::ToggleShuffle),
                Some(TrayAction::Previous),
                Some(TrayAction::PlayPause),
                Some(TrayAction::Next),
                Some(TrayAction::CycleRepeat),
            ]
        );

        // Those clicks turned both marks. What the core says counts, also when it says the same as before.
        menu.on_snapshot(&playing(false, RepeatMode::Off));
        assert_eq!(lines(), expected(false, "Repeat", false, true));
        menu.on_snapshot(&playing(true, RepeatMode::All));
        assert_eq!(lines(), expected(true, "Repeat: all", true, true));
        menu.on_snapshot(&playing(true, RepeatMode::One));
        assert_eq!(lines(), expected(true, "Repeat: one song", true, true));
        menu.on_snapshot(&QueueSnapshot::Locked { rev: 2 });
        assert_eq!(lines(), expected(false, "Repeat", false, false));

        // At the end of Banana the Dock is told that there is no menu. One that is there already is never replaced.
        drop(menu);
        assert!(asked().is_none());
        assert!(DockMenu::new().is_err());
        assert!(asked().is_none());
    }
}
