//! Native taskbar thumbnail toolbar. All handles belong to the window thread.
use std::{cell::Cell, rc::Rc};

use tao::{platform::windows::WindowExtWindows, window::Window};
use windows::{
    Win32::{
        Foundation::{E_INVALIDARG, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM},
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                CoUninitialize,
            },
            LibraryLoader::GetModuleHandleW,
            Threading::GetCurrentThreadId,
        },
        UI::{
            HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi},
            Shell::{
                DefSubclassProc, ITaskbarList3, RemoveWindowSubclass, SetWindowSubclass, THB_FLAGS,
                THB_ICON, THB_TOOLTIP, THBF_ENABLED, THBN_CLICKED, THUMBBUTTON, TaskbarList,
            },
            WindowsAndMessaging::{
                ChangeWindowMessageFilterEx, DestroyIcon, GetWindowThreadProcessId, HICON,
                IMAGE_FLAGS, IMAGE_ICON, LoadImageW, MSGFLT_ALLOW, RegisterWindowMessageW,
                SM_CXSMICON, SM_CYSMICON, WM_COMMAND, WM_NCDESTROY,
            },
        },
    },
    core::{PCWSTR, w},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThumbnailEvent {
    Created,
    Click(u16),
}

#[derive(Clone, Copy, Debug)]
pub struct ThumbnailButton {
    pub id: u16,
    pub icon: u16,
    pub tooltip: &'static str,
}

struct Hook {
    window: Cell<HWND>,
    created: u32,
    dispatch: Box<dyn Fn(ThumbnailEvent) -> bool>,
    message_filter_failed: Cell<bool>,
}

impl Hook {
    #[allow(unsafe_code)]
    fn install(
        window: HWND,
        dispatch: impl Fn(ThumbnailEvent) -> bool + 'static,
    ) -> Result<Rc<Self>, &'static str> {
        // SAFETY: the shell copies the static, terminated name.
        let created = unsafe { RegisterWindowMessageW(w!("TaskbarButtonCreated")) };
        if created == 0 {
            return Err("RegisterWindowMessageW");
        }
        let hook = Rc::new(Self {
            window: Cell::new(window),
            created,
            dispatch: Box::new(dispatch),
            message_filter_failed: Cell::new(false),
        });
        let id = Rc::into_raw(Rc::clone(&hook)) as usize;
        // SAFETY: the HWND belongs to this thread. The extra Rc lives until the subclass is removed.
        if !unsafe { SetWindowSubclass(window, Some(window_proc), id, id) }.as_bool() {
            // SAFETY: installation failed, so Windows does not own this reference.
            unsafe { drop(Rc::from_raw(id as *const Self)) };
            return Err("SetWindowSubclass");
        }
        for message in [created, WM_COMMAND] {
            // SAFETY: the HWND is ours and on this thread. Explorer needs these two messages
            // across integrity levels. The subclass only dispatches known thumbnail commands.
            if unsafe { ChangeWindowMessageFilterEx(window, message, MSGFLT_ALLOW, None) }.is_err()
            {
                hook.message_filter_failed.set(true);
            }
        }
        Ok(hook)
    }

    #[allow(unsafe_code)]
    fn remove(&self) {
        let window = self.window.get();
        if window.0.is_null() {
            return;
        }
        let id = std::ptr::from_ref(self) as usize;
        // SAFETY: same thread and identity as installation. If removal fails, the callback
        // retains its owning reference until WM_NCDESTROY.
        if unsafe { RemoveWindowSubclass(window, Some(window_proc), id) }.as_bool() {
            self.window.set(HWND::default());
            // SAFETY: removal succeeded, so Windows can no longer call with this reference.
            unsafe { drop(Rc::from_raw(id as *const Self)) };
        }
    }
}

fn thumbnail_click(message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<u16> {
    (message == WM_COMMAND && lparam.0 == 0 && ((wparam.0 >> 16) & 0xffff) as u32 == THBN_CLICKED)
        .then_some(wparam.0 as u16)
}

#[allow(unsafe_code)]
unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    // SAFETY: the installed subclass owns one reference. Hold another throughout this call
    // because dispatch or the original window procedure can reenter and destroy the window.
    let hook = unsafe {
        Rc::increment_strong_count(data as *const Hook);
        Rc::from_raw(data as *const Hook)
    };
    if message == WM_NCDESTROY {
        hook.remove();
    } else {
        let event = if message == hook.created {
            Some(ThumbnailEvent::Created)
        } else {
            thumbnail_click(message, wparam, lparam).map(ThumbnailEvent::Click)
        };
        let handled = event.is_some_and(|event| {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (hook.dispatch)(event)))
                .unwrap_or(false)
        });
        if handled && matches!(event, Some(ThumbnailEvent::Click(_))) {
            return LRESULT(0);
        }
    }
    // SAFETY: forward the original message in the active subclass chain.
    unsafe { DefSubclassProc(window, message, wparam, lparam) }
}

struct Apartment;

impl Drop for Apartment {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        // SAFETY: this balances successful initialization on the same window thread.
        unsafe { CoUninitialize() };
    }
}

struct OwnedIcon(HICON);

impl Drop for OwnedIcon {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        // SAFETY: LoadImageW without LR_SHARED transferred this icon to us.
        let _ = unsafe { DestroyIcon(self.0) };
    }
}

/// Owns the shell interface, icons and subclass for one Tao window.
pub struct ThumbnailToolbar {
    hook: Rc<Hook>,
    taskbar: ITaskbarList3,
    icons: Vec<(u16, OwnedIcon)>,
    _apartment: Apartment,
}

impl std::fmt::Debug for ThumbnailToolbar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ThumbnailToolbar").finish_non_exhaustive()
    }
}

impl ThumbnailToolbar {
    #[allow(unsafe_code)]
    pub fn new(
        window: &Window,
        ordinals: &[u16],
        dispatch: impl Fn(ThumbnailEvent) -> bool + 'static,
    ) -> Result<Self, &'static str> {
        let hwnd = HWND(window.hwnd() as *mut _);
        // SAFETY: queries only. We must run all window and COM operations on the owner thread.
        if unsafe { GetWindowThreadProcessId(hwnd, None) != GetCurrentThreadId() } {
            return Err("GetWindowThreadProcessId");
        }
        // SAFETY: we balance each successful initialization on this thread via Apartment.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
            .ok()
            .map_err(|_| "CoInitializeEx")?;
        let apartment = Apartment;
        // SAFETY: COM is initialized and the class supports ITaskbarList3.
        let taskbar: ITaskbarList3 =
            unsafe { CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER) }
                .map_err(|_| "CoCreateInstance TaskbarList")?;
        // SAFETY: initialize the newly created taskbar instance before using its methods.
        unsafe { taskbar.HrInit() }.map_err(|_| "ITaskbarList3::HrInit")?;
        // SAFETY: the null module name selects the current executable. The HWND is live on this thread.
        let (module, width, height) = unsafe {
            let module = GetModuleHandleW(PCWSTR::null()).map_err(|_| "GetModuleHandleW")?;
            let dpi = GetDpiForWindow(hwnd).max(96);
            (
                module,
                GetSystemMetricsForDpi(SM_CXSMICON, dpi),
                GetSystemMetricsForDpi(SM_CYSMICON, dpi),
            )
        };
        let mut icons = Vec::with_capacity(ordinals.len());
        for &ordinal in ordinals {
            // SAFETY: the name is a MAKEINTRESOURCE ordinal into the executable; LoadImageW returns an owned icon.
            let handle = unsafe {
                LoadImageW(
                    Some(HINSTANCE(module.0)),
                    PCWSTR(usize::from(ordinal) as *const u16),
                    IMAGE_ICON,
                    width,
                    height,
                    IMAGE_FLAGS(0),
                )
            }
            .map_err(|_| "LoadImageW thumbnail icon")?;
            icons.push((ordinal, OwnedIcon(HICON(handle.0))));
        }
        let hook = Hook::install(hwnd, dispatch)?;
        Ok(Self {
            hook,
            taskbar,
            icons,
            _apartment: apartment,
        })
    }

    pub fn message_filter_failed(&self) -> bool {
        self.hook.message_filter_failed.get()
    }

    #[allow(unsafe_code)]
    pub fn add(&self, buttons: &[ThumbnailButton]) -> Result<(), &'static str> {
        let (window, buttons) = self.native_buttons(buttons)?;
        // SAFETY: the window still belongs to this thread and all icon handles remain owned.
        let result = unsafe { self.taskbar.ThumbBarAddButtons(window, &buttons) };
        if result
            .as_ref()
            .is_err_and(|error| error.code() == E_INVALIDARG)
        {
            // Explorer can notify again when a toolbar already exists for this HWND.
            // SAFETY: same live window and input handles as for the add call.
            return unsafe { self.taskbar.ThumbBarUpdateButtons(window, &buttons) }
                .map_err(|_| "ITaskbarList3::ThumbBarUpdateButtons");
        }
        result.map_err(|_| "ITaskbarList3::ThumbBarAddButtons")
    }

    #[allow(unsafe_code)]
    pub fn update(&self, buttons: &[ThumbnailButton]) -> Result<(), &'static str> {
        let (window, buttons) = self.native_buttons(buttons)?;
        // SAFETY: the window still belongs to this thread and all icon handles remain owned.
        unsafe { self.taskbar.ThumbBarUpdateButtons(window, &buttons) }
            .map_err(|_| "ITaskbarList3::ThumbBarUpdateButtons")
    }

    fn native_buttons(
        &self,
        buttons: &[ThumbnailButton],
    ) -> Result<(HWND, Vec<THUMBBUTTON>), &'static str> {
        let window = self.hook.window.get();
        if window.0.is_null() {
            return Err("taskbar window destroyed");
        }
        let buttons = buttons
            .iter()
            .map(|button| {
                let (_, icon) = self
                    .icons
                    .iter()
                    .find(|(ordinal, _)| *ordinal == button.icon)
                    .ok_or("thumbnail icon missing")?;
                let mut tip = [0; 260];
                for (slot, code) in tip[..259].iter_mut().zip(button.tooltip.encode_utf16()) {
                    *slot = code;
                }
                Ok(THUMBBUTTON {
                    dwMask: THB_ICON | THB_TOOLTIP | THB_FLAGS,
                    iId: u32::from(button.id),
                    hIcon: icon.0,
                    szTip: tip,
                    dwFlags: THBF_ENABLED,
                    ..Default::default()
                })
            })
            .collect::<Result<_, &'static str>>()?;
        Ok((window, buttons))
    }
}

impl Drop for ThumbnailToolbar {
    fn drop(&mut self) {
        self.hook.remove();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_only_thumbnail_click_notifications() {
        let packed = WPARAM(((THBN_CLICKED as usize) << 16) | 0x5101);
        assert_eq!(thumbnail_click(WM_COMMAND, packed, LPARAM(0)), Some(0x5101));
        assert_eq!(thumbnail_click(WM_COMMAND, packed, LPARAM(1)), None);
        assert_eq!(thumbnail_click(WM_COMMAND, WPARAM(0x5101), LPARAM(0)), None);
        assert_eq!(thumbnail_click(WM_NCDESTROY, packed, LPARAM(0)), None);
    }
}
