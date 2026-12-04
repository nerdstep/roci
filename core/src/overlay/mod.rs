//! A small panel on the desktop, behind all windows, with what the PC is doing.
//!
//! It's always there, so it has to cost next to nothing: Windows draws it directly instead of
//! a web page, and while something covers it, nothing is measured or drawn.

mod paint;

use std::{
    ptr::{null, null_mut},
    sync::mpsc::channel,
    thread::JoinHandle,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
        UI::{
            Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
            HiDpi::{
                DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow,
                SetThreadDpiAwarenessContext,
            },
            WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
                EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZESTART,
                FindWindowExW, GA_ROOT, GW_HWNDPREV, GetAncestor, GetClassNameW, GetMessageW,
                GetWindow, MSG, PostThreadMessageW, RegisterClassW, SPI_GETWORKAREA,
                SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetTimer, SetWindowPos,
                ShowWindow, SystemParametersInfoW, WINEVENT_OUTOFCONTEXT, WM_APP, WM_DISPLAYCHANGE,
                WM_DPICHANGED, WM_QUIT, WM_SETTINGCHANGE, WM_TIMER, WNDCLASSW, WS_EX_LAYERED,
                WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_POPUP, WindowFromPoint,
            },
        },
    },
    w,
};

use crate::{
    meter,
    samplers::{
        clock::Clock,
        gpu::Gpu,
        system::{self, Core},
    },
};
use paint::{Panel, Row};

/// Often enough for a glance.
const EVERY_MS: u32 = 2000;
/// After being covered, the first numbers would be about all that time. So it measures this
/// long first.
const FIRST_MS: u32 = 500;
/// After a longer break, such as that, what was measured before says nothing about now.
const MAX_BREAK: Duration = Duration::from_secs(5);
/// Something happened to the windows, so it may be covered or not any more.
const WINDOWS_CHANGED: u32 = WM_APP;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// Shows the panel until it's dropped.
pub struct Overlay {
    thread: Option<JoinHandle<()>>,
    thread_id: u32,
}

impl Overlay {
    pub fn start(corner: Corner) -> Result<Self> {
        let (ready, started) = channel();
        let thread = std::thread::Builder::new().name("overlay".into()).spawn(move || {
            let view = View::open(corner);
            // SAFETY: no arguments.
            let _ = ready.send(view.as_ref().map(|_| unsafe { GetCurrentThreadId() }).map_err(
                |e| anyhow::anyhow!("{e:#}"), // the error stays here, with the view
            ));
            if let Ok(view) = view {
                view.run();
            }
        })?;
        let thread_id = started.recv().context("the overlay's thread stopped")??;
        Ok(Self { thread: Some(thread), thread_id })
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        // SAFETY: plain values. The thread has a message queue, since it made a window.
        unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct View {
    window: HWND,
    hooks: [HWINEVENTHOOK; 2],
    corner: Corner,
    panel: Panel,
    measure: Measure,
}

impl Drop for View {
    fn drop(&mut self) {
        // SAFETY: all were made on this thread, and are freed once.
        unsafe {
            self.hooks.iter().for_each(|&hook| {
                UnhookWinEvent(hook);
            });
            DestroyWindow(self.window);
        }
    }
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if matches!(message, WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE) {
        tell_thread();
    }
    // SAFETY: passes on what Windows gave.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

unsafe extern "system" fn on_event(
    _: HWINEVENTHOOK,
    _: u32,
    _: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    tell_thread();
}

/// Both of the above run on the overlay's thread, in the middle of getting a message.
fn tell_thread() {
    // SAFETY: plain values.
    unsafe { PostThreadMessageW(GetCurrentThreadId(), WINDOWS_CHANGED, 0, 0) };
}

impl View {
    fn open(corner: Corner) -> Result<Self> {
        let class = w!("ROCI overlay");
        // SAFETY: valid pointers to texts that end with a 0. The class may exist already from
        // an earlier overlay, and then it's the same.
        let window = unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let app = GetModuleHandleW(null());
            let about = WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: app,
                lpszClassName: class,
                ..Default::default()
            };
            RegisterClassW(&about);
            // Not in the taskbar, never active, and clicks go through it.
            let style = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT;
            let (none, menu) = (null_mut(), null_mut());
            CreateWindowExW(style, class, class, WS_POPUP, 0, 0, 1, 1, none, menu, app, null())
        };
        if window.is_null() {
            bail!("creating the overlay failed: {}", std::io::Error::last_os_error());
        }
        let hook = |from, to| {
            // SAFETY: the function has the right signature and lives as long as the program.
            unsafe {
                SetWinEventHook(from, to, null_mut(), Some(on_event), 0, 0, WINEVENT_OUTOFCONTEXT)
            }
        };
        let hooks = [
            hook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            hook(EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
        ];
        Ok(Self { window, hooks, corner, panel: Panel::default(), measure: Measure::start() })
    }

    fn run(mut self) {
        // Something to see right away, even without numbers yet.
        self.draw(&[]);
        // SAFETY: an open window.
        unsafe { ShowWindow(self.window, SW_SHOWNOACTIVATE) };
        self.next(FIRST_MS);
        let mut message = MSG::default();
        // SAFETY: a valid out-pointer.
        while unsafe { GetMessageW(&mut message, null_mut(), 0, 0) } > 0 {
            match message.message {
                WM_TIMER | WINDOWS_CHANGED => self.update(),
                // SAFETY: a message from GetMessageW.
                _ => {
                    unsafe { DispatchMessageW(&message) };
                }
            }
        }
    }

    fn next(&self, ms: u32) {
        // SAFETY: an open window. The same number replaces the timer that's there.
        unsafe { SetTimer(self.window, 1, ms, None) };
    }

    fn update(&mut self) {
        stay_on_desktop(self.window);
        if !self.can_be_seen() {
            return self.next(EVERY_MS);
        }
        match self.measure.at.elapsed() {
            // Windows changed right after an update.
            elapsed if elapsed < Duration::from_millis(FIRST_MS.into()) / 2 => {}
            elapsed if elapsed > MAX_BREAK => {
                self.measure.read();
                self.next(FIRST_MS);
            }
            _ => {
                let rows = self.measure.read();
                self.draw(&rows);
                self.next(EVERY_MS);
            }
        }
    }

    /// Where it goes, in pixels, and how many of those one unit of the design is.
    fn place(&self) -> (RECT, f32) {
        let mut area = RECT::default();
        // SAFETY: valid pointers, and an open window.
        let scale = unsafe {
            // The main screen, without the taskbar.
            SystemParametersInfoW(SPI_GETWORKAREA, 0, (&raw mut area).cast(), 0);
            GetDpiForWindow(self.window).max(96) as f32 / 96.0
        };
        (in_corner(area, self.corner, scale), scale)
    }

    fn draw(&mut self, rows: &[Row]) {
        let (place, scale) = self.place();
        self.panel.draw(self.window, place, scale, rows);
    }

    /// Whether any part of it isn't covered. Looks at what's on top in a few places.
    fn can_be_seen(&self) -> bool {
        let (r, _) = self.place();
        let inside = (r.right - r.left) / 10;
        let (left, right) = (r.left + inside, r.right - inside);
        let (top, bottom) = (r.top + inside, r.bottom - inside);
        let middle = ((left + right) / 2, (top + bottom) / 2);
        let places = [(left, top), (right, top), (left, bottom), (right, bottom), middle];
        places.into_iter().any(|(x, y)| {
            // SAFETY: plain values. A window can close at any time, and then this finds none.
            let top = unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) };
            top == self.window || is_desktop(top)
        })
    }
}

fn in_corner(area: RECT, corner: Corner, scale: f32) -> RECT {
    let px = |units: f32| (units * scale).round() as i32;
    let (width, height, margin) = (px(paint::WIDTH), px(paint::HEIGHT), px(16.0));
    let left = match corner {
        Corner::TopLeft | Corner::BottomLeft => area.left + margin,
        Corner::TopRight | Corner::BottomRight => area.right - margin - width,
    };
    let top = match corner {
        Corner::TopLeft | Corner::TopRight => area.top + margin,
        Corner::BottomLeft | Corner::BottomRight => area.bottom - margin - height,
    };
    RECT { left, top, right: left + width, bottom: top + height }
}

fn is_desktop(window: HWND) -> bool {
    let mut class = [0u16; 16];
    // SAFETY: `class` is writable for its length. Finds nothing if the window is gone.
    let len = unsafe { GetClassNameW(window, class.as_mut_ptr(), class.len() as i32) };
    let class = String::from_utf16_lossy(&class[..len.max(0) as usize]);
    matches!(class.as_str(), "Progman" | "WorkerW")
}

/// The window with the desktop's icons.
fn desktop() -> Option<HWND> {
    let icons = w!("SHELLDLL_DefView");
    // SAFETY: the names end with a 0. A window can close at any time, and then these return
    // null.
    unsafe {
        let main = FindWindowExW(null_mut(), null_mut(), w!("Progman"), null());
        if !main.is_null() && !FindWindowExW(main, null_mut(), icons, null()).is_null() {
            return Some(main);
        }
        // Some wallpaper changes move the icons into one of these.
        let mut worker = null_mut();
        loop {
            worker = FindWindowExW(null_mut(), worker, w!("WorkerW"), null());
            if worker.is_null() {
                return (!main.is_null()).then_some(main);
            }
            if !FindWindowExW(worker, null_mut(), icons, null()).is_null() {
                return Some(worker);
            }
        }
    }
}

/// Puts it right above the desktop. "Show desktop" raises the desktop above all windows
/// rather than hiding them, so just staying at the back isn't enough.
fn stay_on_desktop(window: HWND) {
    let Some(desktop) = desktop() else { return };
    // SAFETY: open windows, or errors if one just closed.
    unsafe {
        let above = GetWindow(desktop, GW_HWNDPREV);
        if above != window {
            // Null means at the top.
            SetWindowPos(window, above, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }
}

/// What the panel shows, measured as cheaply as that can be.
struct Measure {
    cores: Vec<Core>,
    clock: Option<Clock>,
    gpu: Option<Gpu>,
    at: Instant,
}

impl Measure {
    fn start() -> Self {
        Self {
            cores: system::cores().unwrap_or_default(),
            clock: Clock::open().ok(),
            gpu: Gpu::open().ok(),
            at: Instant::now(),
        }
    }

    /// What happened since the last time.
    fn read(&mut self) -> Vec<Row> {
        self.at = Instant::now();
        let cores = system::cores().unwrap_or_default();
        let cpu = meter::cpu(&self.cores, &cores).load;
        self.cores = cores;
        let mhz = self.clock.as_mut().and_then(|clock| clock.sample().ok());
        let mut rows = vec![Row::new("CPU", cpu, (0.75, 0.9), mhz.map(speed))];
        let memory = system::memory().ok();
        let gpu = self.gpu.as_mut().and_then(|gpu| gpu.sample().ok());
        if let Some(gpu) = &gpu {
            let celsius = gpu.celsius.map(|c| format!("{c:.0} °C"));
            let details: Vec<String> = celsius.into_iter().chain(gpu.mhz.map(speed)).collect();
            let details = (!details.is_empty()).then(|| details.join("   "));
            rows.push(Row::new("GPU", gpu.load, (0.8, 0.95), details));
        }
        if let Some(m) = memory {
            rows.push(amount("RAM", m.total - m.free, m.total));
        }
        if let Some(gpu) = gpu.filter(|gpu| gpu.memory_total > 0) {
            rows.push(amount("VRAM", gpu.memory_used, gpu.memory_total));
        }
        rows
    }
}

fn speed(mhz: u32) -> String {
    if mhz < 1000 { format!("{mhz} MHz") } else { format!("{:.2} GHz", mhz as f32 / 1000.0) }
}

fn amount(label: &'static str, used: u64, total: u64) -> Row {
    let gb = |bytes: u64| bytes as f64 / f64::from(1 << 30);
    let share = used as f32 / total.max(1) as f32;
    let text = format!("{:.1} of {:.1} GB", gb(used), gb(total));
    Row::new(label, share, (0.85, 0.92), Some(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners() {
        let area = RECT { left: 0, top: 0, right: 1000, bottom: 800 };
        let at = |corner, scale| {
            let r = in_corner(area, corner, scale);
            (r.left, r.top, r.right, r.bottom)
        };
        let (w, h) = (paint::WIDTH as i32, paint::HEIGHT as i32);
        assert_eq!(at(Corner::TopLeft, 1.0), (16, 16, 16 + w, 16 + h));
        assert_eq!(at(Corner::BottomRight, 1.0), (984 - w, 784 - h, 984, 784));
        let (left, top, right, _) = at(Corner::TopRight, 2.0);
        assert_eq!((right - left, top, right), (2 * w, 32, 968));
    }

    #[test]
    fn this_pc_has_numbers() {
        let mut measure = Measure::start();
        std::thread::sleep(Duration::from_millis(100));
        let rows = measure.read();
        assert!(rows.len() >= 2 && rows.iter().all(|r| (0.0..=1.0).contains(&r.share)));
    }
}
