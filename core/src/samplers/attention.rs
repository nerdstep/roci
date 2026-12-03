//! Which app is in front, and whether anyone's using the PC.

use std::{
    mem::size_of,
    ptr::{null, null_mut},
};

use windows_sys::{
    Win32::{
        System::SystemInformation::GetTickCount,
        UI::{
            Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO},
            WindowsAndMessaging::{
                FindWindowExW, GetClassNameW, GetForegroundWindow, GetWindowThreadProcessId,
                IsHungAppWindow,
            },
        },
    },
    w,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Attention {
    /// The process whose window is in front. `None` on the lock screen, for example.
    pub front: Option<u32>,
    /// The window in front isn't responding. Windows can put a stand-in over it, and then
    /// `front` is `None`.
    pub hung: bool,
    /// Time since the mouse or keyboard was last used.
    pub idle_ms: u64,
}

pub fn sample() -> Attention {
    let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    // SAFETY: `last` is writable, and says how big it is.
    let idle_ms = match unsafe { GetLastInputInfo(&mut last) } {
        0 => 0,
        // Both wrap around after 49 days.
        // SAFETY: no arguments.
        _ => unsafe { GetTickCount() }.wrapping_sub(last.dwTime).into(),
    };
    let (front, hung) = front();
    Attention { front, hung, idle_ms }
}

fn front() -> (Option<u32>, bool) {
    let mut class = [0u16; 8];
    // SAFETY: a window can close at any time, and then these return null or 0. `class` is
    // writable for its length.
    unsafe {
        let window = GetForegroundWindow();
        if window.is_null() {
            return (None, false);
        }
        let len = GetClassNameW(window, class.as_mut_ptr(), class.len() as i32);
        if String::from_utf16_lossy(&class[..len as usize]) == "Ghost" {
            return (None, true);
        }
        // Windows draws the frame of some Store apps, with the app's own window inside.
        let inside = FindWindowExW(window, null_mut(), w!("Windows.UI.Core.CoreWindow"), null());
        let window = if inside.is_null() { window } else { inside };
        let mut pid = 0;
        GetWindowThreadProcessId(window, &mut pid);
        ((pid != 0).then_some(pid), IsHungAppWindow(window) != 0)
    }
}
