//! Visual guidance only. The host still owns input focus, activation and
//! dispatch. Never activate a window, read another app's input or replay a click.
use super::{DRAFT_NODE, REFOCUS_NODE};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Prompt {
    Applied,
    Draft,
    Refocus,
}

impl Prompt {
    pub(super) fn choose(changed: bool, background: impl FnOnce() -> bool) -> Self {
        if !changed {
            Self::Applied
        } else if background() {
            Self::Refocus
        } else {
            Self::Draft
        }
    }

    pub(super) fn display(
        self,
        previous: Option<Self>,
        mut set: impl FnMut(&str, bool) -> bool,
    ) -> Option<Self> {
        let old = previous?;
        if (old == Self::Refocus) != (self == Self::Refocus)
            && !set(REFOCUS_NODE, self == Self::Refocus)
        {
            // The ordinary draft message remains usable on its own.
            if self != Self::Applied {
                return set(DRAFT_NODE, true).then_some(Self::Draft);
            }
        }
        if (old == Self::Applied) != (self == Self::Applied)
            && !set(DRAFT_NODE, self != Self::Applied)
        {
            return None;
        }
        Some(self)
    }
}

// The Stable SDK exposes delivered events, not whether Windows is about
// to use a click for activation. Only compare the foreground owner with
// this process. No window title, handle or process ID is retained.
#[cfg(windows)]
pub(super) fn background() -> bool {
    use std::ffi::c_void;
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetForegroundWindow() -> *mut c_void;
        fn GetWindowThreadProcessId(window: *mut c_void, pid: *mut u32) -> u32;
    }
    // SAFETY: The first call has no arguments. The returned HWND is an
    // opaque, borrowed value passed straight to user32 with a writable
    // local DWORD. If it goes away during the calls we get no owner.
    let window = unsafe { GetForegroundWindow() };
    if window.is_null() {
        return true;
    }
    let mut pid = 0;
    let thread = unsafe { GetWindowThreadProcessId(window, &mut pid) };
    thread != 0 && pid != 0 && pid != std::process::id()
}

#[cfg(not(windows))]
pub(super) fn background() -> bool {
    false
}
