//! The menu that macOS shows for Banana's icon in the Dock, above the lines of its own.
//!
//! macOS asks the delegate of the app for it (`applicationDockMenu:`). The delegate is tao's, and tao 0.38.0 has no answer and
//! no way to give it one. Putting another delegate in its place would take the app's events from tao. So the method is added
//! to tao's class while Banana runs. That needs the Objective-C runtime, which is `unsafe`, and all of it is in this file.
//!
//! Nothing is replaced. When the delegate is not the one that this file knows, or already has the method, nothing is touched
//! and Banana goes on without the menu. The test `mac_dock_menu` in banana-desktop fails once tao answers by itself. This file
//! can go then. Only a method of the class counts as an answer here: a tao that hands the question on to another object
//! (`forwardingTargetForSelector:`) would look as if it had none, so look at that when tao is updated.

use objc2::{
    MainThreadMarker, ffi,
    rc::Retained,
    runtime::{AnyClass, AnyObject, Imp, Sel},
    sel,
};
use objc2_app_kit::NSApplication;
use std::{cell::RefCell, ffi::CStr, marker::PhantomData, mem, ptr};
use tray_icon::menu::{ContextMenu, Menu};

/// The class of the delegate in tao 0.38.0 (`platform_impl/macos/app_delegate.rs`).
const TAO_DELEGATE: &CStr = c"TaoAppDelegateParent";

thread_local! {
    /// What the Dock gets on the main thread. Every other thread has nothing here, and so never touches a menu.
    static SHOWN: RefCell<Option<Menu>> = const { RefCell::new(None) };
}

/// Keeps a menu in the Dock until it is dropped. It stays on the main thread, as the menu does.
#[derive(Debug)]
pub struct DockMenu(PhantomData<*const ()>);

impl DockMenu {
    /// Puts `menu` in the Dock. tao's event loop must be there first, and this works once in a process. An error is a fixed
    /// text for the log, and nothing has changed then.
    pub fn new(menu: Menu) -> Result<Self, &'static str> {
        let main_thread = MainThreadMarker::new().ok_or("not on the main thread")?;
        let delegate = NSApplication::sharedApplication(main_thread)
            .delegate()
            .ok_or("the app has no delegate")?;
        let delegate: &AnyObject = (*delegate).as_ref();
        teach(delegate.class())?;
        SHOWN.set(Some(menu));
        Ok(Self(PhantomData))
    }
}

impl Drop for DockMenu {
    fn drop(&mut self) {
        // The method stays, since a class cannot lose one, and answers that there is no menu.
        let _ = SHOWN.try_with(RefCell::take);
    }
}

/// Adds the method to `class`, if that is tao's and has none.
#[allow(unsafe_code)]
fn teach(class: &'static AnyClass) -> Result<(), &'static str> {
    if class.name() != TAO_DELEGATE {
        return Err("the app has another delegate than tao's");
    }
    let asked = sel!(applicationDockMenu:);
    if class.responds_to(asked) {
        return Err("the app's delegate already has a menu for the Dock");
    }
    let answer: extern "C-unwind" fn(*const AnyObject, Sel, *const AnyObject) -> *mut AnyObject =
        application_dock_menu;
    // SAFETY: Both are pointers to a function, and `Imp` is only how the runtime stores any method. It calls this one with
    // the arguments that the types below name, and those are the ones of `answer`.
    let answer: Imp = unsafe { mem::transmute(answer) };
    // SAFETY: The class is registered and lives as long as the process. The runtime takes its own lock to add the method, and
    // adds none where the class has one. The types say what AppKit declares, `- (NSMenu *)applicationDockMenu:(NSApplication
    // *)sender`: an object, from self, the selector and an object. The runtime copies them.
    let added = unsafe {
        ffi::class_addMethod(
            ptr::from_ref(class).cast_mut(),
            asked,
            answer,
            c"@@:@".as_ptr(),
        )
    };
    if added.as_bool() {
        Ok(())
    } else {
        Err("the menu for the Dock was not taken")
    }
}

/// `applicationDockMenu:`. No menu is an answer that AppKit allows, and it is the one whenever something is not as expected.
#[allow(unsafe_code)]
extern "C-unwind" fn application_dock_menu(
    _delegate: *const AnyObject,
    _asked: Sel,
    _app: *const AnyObject,
) -> *mut AnyObject {
    let menu = SHOWN.try_with(|shown| {
        let shown = shown.try_borrow().ok()?;
        let menu = shown.as_ref()?.ns_menu().cast::<AnyObject>();
        // SAFETY: muda hands out the NSMenu that `shown` keeps alive during this borrow, or null, which `retain` allows. This
        // is the main thread, because `SHOWN` is empty on every other one.
        unsafe { Retained::retain(menu) }
    });
    // Autoreleased, as Cocoa expects of a method with this name.
    menu.ok()
        .flatten()
        .map_or(ptr::null_mut(), Retained::autorelease_return)
}
