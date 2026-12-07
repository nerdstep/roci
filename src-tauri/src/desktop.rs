//! The tray icon, and the window it opens.

use std::{
    process::Command,
    sync::atomic::{AtomicU8, Ordering},
};

use anyhow::{Context, Result};
pub use medina::{desktop::is_open, login::MINIMIZED_ARG};
use medina::{
    desktop::{self, ALERT, Corner, MAIN_WINDOW, in_background, with_dot},
    login,
};
use tauri::{
    AppHandle, Manager, WebviewUrl, WebviewWindowBuilder,
    menu::{CheckMenuItem, MenuItem, PredefinedMenuItem},
};

use crate::recordings::{Recordings, USUAL_MINUTES};

/// Passed after an update that was installed from the window.
pub const SHOW_ARG: &str = "--show";

/// Whether to open the window right away. The last argument counts: an update adds one to
/// those that were there.
pub fn starts_open(args: impl DoubleEndedIterator<Item = String>) -> bool {
    args.rev().find(|a| a == MINIMIZED_ARG || a == SHOW_ARG).is_none_or(|a| a == SHOW_ARG)
}

/// Opens the window, or brings it to the front.
pub fn show_main(app: &AppHandle) {
    desktop::show_main(app, |app| {
        /// Enough for the Monitor page without scrolling.
        const WANTED: (f64, f64) = (1040.0, 880.0);
        let (width, height) = desktop::fit_screen(app, WANTED);
        WebviewWindowBuilder::new(app, MAIN_WINDOW, WebviewUrl::default())
            .title("ROCI")
            .inner_size(width, height)
            .min_inner_size(720.0, 480.0)
            .build()
    });
}

/// Opens a web address or a page of Windows' Settings.
pub fn open_link(link: &str) -> Result<()> {
    let mut command = Command::new("rundll32.exe");
    command.args(["url.dll,FileProtocolHandler", link]).spawn().context("opening it failed")?;
    Ok(())
}

pub fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let starts_at_login = login::is_on(app).unwrap_or(false);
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
    // Between "Open ROCI" and "Quit ROCI", which every app's tray menu has.
    let between: [&dyn tauri::menu::IsMenuItem<tauri::Wry>; 5] =
        [&separators[0], &lagging, &record, &separators[1], &login];
    let login = login.clone();
    desktop::setup_tray(app, "ROCI", &between, show_main, move |app, item| match item {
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
        _ => {}
    })?;
    Ok(())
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
    let result = login::set(app, on);
    // If it failed, the check mark still has to show what's set.
    let now = match &result {
        Ok(now) => *now,
        Err(_) => login::is_on(app).unwrap_or(false),
    };
    let _ = app.state::<LoginItem>().0.set_checked(now);
    result
}

#[tauri::command(async)]
pub fn starts_at_login(app: AppHandle) -> Result<bool, String> {
    login::is_on(&app).map_err(|e| format!("{e:#}"))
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

const RECORDING: [u8; 3] = [0x4f, 0xd6, 0xa0];

/// Puts a dot on the tray icon while something needs attention, for anyone who missed the
/// notification, and another while recording.
pub fn show_alerting(app: &AppHandle, about: Attention, alerting: bool) {
    static SHOWN: AtomicU8 = AtomicU8::new(0);
    let (Some(tray), Some(icon)) = (desktop::tray(app), app.default_window_icon()) else {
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
        shown = with_dot(&shown, ALERT, Corner::TopRight);
    }
    if has(Attention::Recording) {
        shown = with_dot(&shown, RECORDING, Corner::BottomRight);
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
