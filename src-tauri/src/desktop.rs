//! The tray icon, and the window it opens.

use std::{
    process::Command,
    sync::atomic::{AtomicU8, Ordering},
};

use anyhow::{Context, Result};
use tauri::{
    AppHandle, Manager, WebviewUrl, WebviewWindowBuilder,
    image::Image,
    menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};
use tauri_plugin_autostart::ManagerExt;

use crate::recordings::{Recordings, USUAL_MINUTES};

const MAIN_WINDOW: &str = "main";
const TRAY: &str = "main";
/// Passed by "start at login", so the app starts in the tray.
pub const MINIMIZED_ARG: &str = "--minimized";
/// Passed after an update that was installed from the window.
pub const SHOW_ARG: &str = "--show";

/// Whether to open the window right away. The last argument counts: an update adds one to
/// those that were there.
pub fn starts_open(args: impl DoubleEndedIterator<Item = String>) -> bool {
    args.rev().find(|a| a == MINIMIZED_ARG || a == SHOW_ARG).is_none_or(|a| a == SHOW_ARG)
}

pub fn is_open(app: &AppHandle) -> bool {
    app.get_webview_window(MAIN_WINDOW).is_some()
}

/// Opens the window, or brings it to the front.
pub fn show_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        return;
    }
    let app = app.clone();
    // On its own thread: on Windows, creating a window inside an event handler deadlocks.
    std::thread::spawn(move || {
        let (width, height) = size(&app);
        let window = WebviewWindowBuilder::new(&app, MAIN_WINDOW, WebviewUrl::default())
            .title("ROCI")
            .inner_size(width, height)
            .min_inner_size(720.0, 480.0)
            .build();
        if let Err(e) = window {
            eprintln!("opening the window failed: {e}");
        }
    });
}

/// Enough for the Monitor page without scrolling, or what the screen has room for.
fn size(app: &AppHandle) -> (f64, f64) {
    const WANTED: (f64, f64) = (1040.0, 880.0);
    /// The title bar, and a little space.
    const AROUND: f64 = 48.0;
    let Ok(Some(screen)) = app.primary_monitor() else { return WANTED };
    let room = screen.work_area().size.to_logical::<f64>(screen.scale_factor());
    (WANTED.0.min(room.width - AROUND), WANTED.1.min(room.height - AROUND))
}

/// Opens a web address or a page of Windows' Settings.
pub fn open_link(link: &str) -> Result<()> {
    let mut command = Command::new("rundll32.exe");
    command.args(["url.dll,FileProtocolHandler", link]).spawn().context("opening it failed")?;
    Ok(())
}

pub fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let starts_at_login = app.autolaunch().is_enabled().unwrap_or(false);
    let open = MenuItem::with_id(app, "open", "Open ROCI", true, None::<&str>)?;
    let login = CheckMenuItem::with_id(
        app,
        "login",
        "Start at login",
        true,
        starts_at_login,
        None::<&str>,
    )?;
    app.manage(LoginItem(login.clone()));
    let lagging = MenuItem::with_id(app, "lagging", "It's lagging now", true, None::<&str>)?;
    let record = MenuItem::with_id(app, "record", START, true, None::<&str>)?;
    app.manage(RecordItem(record.clone()));
    let separators = [PredefinedMenuItem::separator(app)?, PredefinedMenuItem::separator(app)?];
    let quit = MenuItem::with_id(app, "quit", "Quit ROCI", true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[&open, &separators[0], &lagging, &record, &separators[1], &login, &quit],
    )?;
    let mut tray = TrayIconBuilder::with_id(TRAY)
        .tooltip("ROCI")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(move |app, event| match event.id().as_ref() {
            "open" => show_main(app),
            "lagging" => in_background(app, |app| app.state::<Recordings>().lagging_now(app)),
            "record" => in_background(app, |app| {
                let recordings = app.state::<Recordings>();
                if recordings.is_running() {
                    recordings.stop();
                    return Ok(());
                }
                recordings.start(app, USUAL_MINUTES * 60_000, false)
            }),
            // The click has already changed the check mark.
            "login" => {
                let on = login.is_checked().unwrap_or(false);
                in_background(app, move |app| set_login(app, on).map(drop));
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

/// Menu events arrive on the main thread. Other threads need that one to change the tray, so
/// it mustn't wait for them.
fn in_background(app: &AppHandle, act: impl FnOnce(&AppHandle) -> Result<()> + Send + 'static) {
    let app = app.clone();
    std::thread::spawn(move || {
        if let Err(e) = act(&app) {
            eprintln!("{e:#}");
        }
    });
}

/// The tray menu's item that starts or stops a recording.
struct RecordItem(MenuItem<tauri::Wry>);

const START: &str = "Start recording (1 hour)";

pub fn show_recording(app: &AppHandle, recording: bool) {
    let _ = app.state::<RecordItem>().0.set_text(if recording { "Stop recording" } else { START });
    show_alerting(app, Attention::Recording, recording);
}

/// The tray menu's "Start at login".
struct LoginItem(CheckMenuItem<tauri::Wry>);

/// Says what's really set afterwards, and so does the tray menu.
fn set_login(app: &AppHandle, on: bool) -> Result<bool> {
    let autolaunch = app.autolaunch();
    let result = if on { autolaunch.enable() } else { autolaunch.disable() };
    let now = autolaunch.is_enabled().unwrap_or(false);
    let _ = app.state::<LoginItem>().0.set_checked(now);
    result.context("changing start at login failed")?;
    Ok(now)
}

#[tauri::command(async)]
pub fn starts_at_login(app: AppHandle) -> Result<bool, String> {
    app.autolaunch().is_enabled().map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn set_starts_at_login(app: AppHandle, on: bool) -> Result<bool, String> {
    set_login(&app, on).map_err(|e| format!("{e:#}"))
}

#[tauri::command]
pub fn quit(app: AppHandle) {
    app.exit(0);
}

/// What the dot on the tray icon can be about.
#[derive(Clone, Copy)]
pub enum Attention {
    Setting = 1,
    App = 2,
    /// Not a problem, but nobody should be recorded without knowing.
    Recording = 4,
    Drive = 8,
    RunningLow = 16,
}

const ALERT: [u8; 3] = [0xe5, 0x48, 0x4d];
const RECORDING: [u8; 3] = [0x4f, 0xd6, 0xa0];

/// Puts a dot on the tray icon while something needs attention, for anyone who missed the
/// notification, and another while recording.
pub fn show_alerting(app: &AppHandle, about: Attention, alerting: bool) {
    static SHOWN: AtomicU8 = AtomicU8::new(0);
    let (Some(tray), Some(icon)) = (app.tray_by_id(TRAY), app.default_window_icon()) else {
        return;
    };
    let bit = about as u8;
    let before = match alerting {
        true => SHOWN.fetch_or(bit, Ordering::Relaxed),
        false => SHOWN.fetch_and(!bit, Ordering::Relaxed),
    };
    let now = if alerting { before | bit } else { before & !bit };
    if now == before {
        return;
    }
    let has = |about: Attention| now & about as u8 != 0;
    let mut shown = icon.clone().to_owned();
    if now & !(Attention::Recording as u8) != 0 {
        shown = with_dot(&shown, ALERT, false);
    }
    if has(Attention::Recording) {
        shown = with_dot(&shown, RECORDING, true);
    }
    let _ = tray.set_icon(Some(shown));
    let parts = [
        (Attention::Recording, "recording"),
        (Attention::Setting, "a setting got worse"),
        (Attention::App, "an app may be stuck"),
        (Attention::Drive, "a drive needs attention"),
        (Attention::RunningLow, "space or network ports are low"),
    ];
    let parts: Vec<&str> = parts.iter().filter(|(a, _)| has(*a)).map(|(_, text)| *text).collect();
    let tooltip =
        if parts.is_empty() { "ROCI".into() } else { format!("ROCI: {}", parts.join(", ")) };
    let _ = tray.set_tooltip(Some(tooltip));
}

/// The icon with a soft-edged dot in a corner on the right, ringed so it stands out.
fn with_dot(icon: &Image<'_>, color: [u8; 3], bottom: bool) -> Image<'static> {
    const RING: [u8; 3] = [0x0b, 0x0d, 0x1a];
    let (width, height) = (icon.width(), icon.height());
    let mut rgba = icon.rgba().to_vec();
    let radius = width as f32 * 0.24;
    let ring = (width as f32 * 0.07).max(1.0);
    let center_x = width as f32 - radius - ring;
    let center_y = if bottom { height as f32 - radius - ring } else { radius + ring };
    for y in 0..height {
        for x in 0..width {
            let distance = (x as f32 - center_x).hypot(y as f32 - center_y);
            let pixel = &mut rgba[((y * width + x) * 4) as usize..][..4];
            for (paint, radius) in [(RING, radius + ring), (color, radius)] {
                let alpha = (radius - distance + 0.5).clamp(0.0, 1.0);
                for c in 0..3 {
                    let (new, old) = (f32::from(paint[c]), f32::from(pixel[c]));
                    pixel[c] = (new * alpha + old * (1.0 - alpha)) as u8;
                }
                pixel[3] = pixel[3].max((255.0 * alpha) as u8);
            }
        }
    }
    Image::new_owned(rgba, width, height)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_last_argument_says_how_to_start() {
        let open = |args: &[&str]| super::starts_open(args.iter().map(|a| a.to_string()));
        assert!(open(&["roci.exe"]));
        assert!(!open(&["roci.exe", "--minimized"]));
        assert!(open(&["roci.exe", "--minimized", "--show"]));
        assert!(!open(&["roci.exe", "--minimized", "--show", "--minimized"]));
    }
}
