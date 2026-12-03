//! Mouse motion as it arrives, from Raw Input: before pointer speed and acceleration, and
//! whichever app has focus. Only motion is kept. Never clicks, and never the keyboard.

use std::{
    mem::{MaybeUninit, size_of},
    ptr::{null, null_mut},
    sync::mpsc::{Receiver, Sender, channel},
    thread::JoinHandle,
    time::Instant,
};

use anyhow::{Context, Result, bail};
use windows_sys::{
    Win32::{
        Foundation::HANDLE,
        System::Threading::{
            GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
        },
        UI::{
            Input::{
                GetRawInputData, GetRawInputDeviceInfoW, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER,
                RID_INPUT, RIDEV_INPUTSINK, RIDEV_REMOVE, RIDI_DEVICENAME, RIM_TYPEMOUSE,
                RegisterRawInputDevices,
            },
            WindowsAndMessaging::{
                CreateWindowExW, DispatchMessageW, GetMessageW, HWND_MESSAGE, PostThreadMessageW,
                WM_INPUT, WM_QUIT,
            },
        },
    },
    w,
};

/// Generic desktop page, mouse. INPUTSINK: also while other apps have focus.
const MOUSE: RAWINPUTDEVICE =
    RAWINPUTDEVICE { usUsagePage: 1, usUsage: 2, dwFlags: RIDEV_INPUTSINK, hwndTarget: null_mut() };

#[derive(Debug, Clone, Copy)]
pub struct Motion {
    pub at: Instant,
    /// Tells mice apart while they stay connected.
    pub device: usize,
    pub dx: i32,
    pub dy: i32,
}

/// Listens on a thread of its own until it's dropped. Only one at a time gets any motion:
/// Windows has one place per program to send it.
pub struct Mouse {
    pub motions: Receiver<Motion>,
    thread: Option<JoinHandle<()>>,
    thread_id: u32,
}

impl Drop for Mouse {
    fn drop(&mut self) {
        // SAFETY: plain values. The thread has a message queue, since it made a window.
        unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0) };
        // Until it's gone, so it can't undo what a next one asks for.
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

pub fn watch() -> Result<Mouse> {
    let (motions, receiver) = channel();
    let (ready, started) = channel();
    let thread = std::thread::Builder::new().name("mouse".into()).spawn(move || {
        let registered = register();
        let ok = registered.is_ok();
        // SAFETY: no arguments, then this thread's own pseudo-handle. Other programs keeping
        // the CPU busy shouldn't look like late reports.
        let id = unsafe {
            SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
            GetCurrentThreadId()
        };
        let _ = ready.send(registered.map(|()| id));
        if ok {
            listen(&motions);
            let stop = RAWINPUTDEVICE { dwFlags: RIDEV_REMOVE, hwndTarget: null_mut(), ..MOUSE };
            // SAFETY: one valid device and its size.
            unsafe { RegisterRawInputDevices(&stop, 1, size_of::<RAWINPUTDEVICE>() as u32) };
        }
    })?;
    let thread_id = started.recv().context("the mouse thread stopped")??;
    Ok(Mouse { motions: receiver, thread: Some(thread), thread_id })
}

/// Asks for mouse input, delivered to a hidden window on this thread.
fn register() -> Result<()> {
    let (none, no_menu, no_app) = (null(), null_mut(), null_mut());
    // SAFETY: a message-only window of a built-in class.
    let window = unsafe {
        CreateWindowExW(0, w!("STATIC"), none, 0, 0, 0, 0, 0, HWND_MESSAGE, no_menu, no_app, null())
    };
    if window.is_null() {
        bail!("creating the input window failed: {}", std::io::Error::last_os_error());
    }
    let mouse = RAWINPUTDEVICE { hwndTarget: window, ..MOUSE };
    // SAFETY: one valid device and its size.
    if unsafe { RegisterRawInputDevices(&mouse, 1, size_of::<RAWINPUTDEVICE>() as u32) } == 0 {
        bail!("registering for mouse input failed: {}", std::io::Error::last_os_error());
    }
    Ok(())
}

fn listen(motions: &Sender<Motion>) {
    let mut message = MaybeUninit::uninit();
    // SAFETY: a valid out-pointer.
    while unsafe { GetMessageW(message.as_mut_ptr(), null_mut(), 0, 0) } > 0 {
        let at = Instant::now();
        // SAFETY: GetMessageW filled it in.
        let message = unsafe { message.assume_init_ref() };
        if message.message == WM_INPUT
            && let Some((device, dx, dy)) = read(message.lParam)
            && (dx, dy) != (0, 0)
            && motions.send(Motion { at, device, dx, dy }).is_err()
        {
            return;
        }
        // SAFETY: a message from GetMessageW. Windows frees its input data here.
        unsafe { DispatchMessageW(message) };
    }
}

/// The mouse and its motion, from a WM_INPUT message.
fn read(input: isize) -> Option<(usize, i32, i32)> {
    let mut raw = MaybeUninit::<RAWINPUT>::zeroed();
    let mut size = size_of::<RAWINPUT>() as u32;
    // SAFETY: `raw` is writable for `size` bytes.
    let read = unsafe {
        GetRawInputData(
            input as _,
            RID_INPUT,
            raw.as_mut_ptr().cast(),
            &mut size,
            size_of::<RAWINPUTHEADER>() as u32,
        )
    };
    if read == 0 || read == u32::MAX {
        return None;
    }
    // SAFETY: zeroed, then filled in; every field is a plain number or pointer.
    let raw = unsafe { raw.assume_init() };
    if raw.header.dwType != RIM_TYPEMOUSE {
        return None;
    }
    // SAFETY: the type says it's the mouse variant.
    let mouse = unsafe { raw.data.mouse };
    // Bit 0 means absolute positions (remote desktop, tablets) rather than motion.
    let relative = mouse.usFlags & 1 == 0;
    relative.then_some((raw.header.hDevice as usize, mouse.lLastX, mouse.lLastY))
}

/// A mouse's USB vendor and product, such as `046D:C548`. Not its serial number.
pub fn model(device: usize) -> Option<String> {
    let mut name = [0u16; 512];
    let mut len = name.len() as u32;
    // SAFETY: `name` is writable for `len` characters.
    let read = unsafe {
        let name = name.as_mut_ptr().cast();
        GetRawInputDeviceInfoW(device as HANDLE, RIDI_DEVICENAME, name, &mut len)
    };
    if read == 0 || read == u32::MAX {
        return None;
    }
    let name = String::from_utf16_lossy(&name[..read as usize]).to_uppercase();
    let part = |key: &str| Some(name.split_once(key)?.1.get(..4)?.to_string());
    Some(format!("{}:{}", part("VID_")?, part("PID_")?))
}
