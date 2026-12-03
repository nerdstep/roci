//! The tray icon, and the window it opens.

use std::sync::atomic::{AtomicU8, Ordering};

use tauri::{
    AppHandle, Manager, WebviewUrl, WebviewWindowBuilder,
    image::Image,
    menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};
use tauri_plugin_autostart::ManagerExt;

const MAIN_WINDOW: &str = "main";
const TRAY: &str = "main";
/// Passed by "start at login", so the app starts in the tray.
pub const MINIMIZED_ARG: &str = "--minimized";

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
        let window = WebviewWindowBuilder::new(&app, MAIN_WINDOW, WebviewUrl::default())
            .title("ROCI")
            .inner_size(760.0, 560.0)
            .min_inner_size(480.0, 320.0)
            .build();
        if let Err(e) = window {
            eprintln!("opening the window failed: {e}");
        }
    });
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
    let separator = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, "quit", "Quit ROCI", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &login, &separator, &quit])?;
    let mut tray = TrayIconBuilder::with_id(TRAY)
        .tooltip("ROCI")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(move |app, event| match event.id().as_ref() {
            "open" => show_main(app),
            "login" => toggle_login(app, &login),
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

/// The click has already changed the check mark. Afterwards it shows what's really set.
fn toggle_login(app: &AppHandle, item: &CheckMenuItem<tauri::Wry>) {
    let autolaunch = app.autolaunch();
    let result = match item.is_checked() {
        Ok(true) => autolaunch.enable(),
        _ => autolaunch.disable(),
    };
    if let Err(e) = result {
        eprintln!("changing start at login failed: {e}");
    }
    let _ = item.set_checked(autolaunch.is_enabled().unwrap_or(false));
}

/// What the dot on the tray icon can be about.
#[derive(Clone, Copy)]
pub enum Attention {
    Setting = 1,
    App = 2,
}

/// Puts a dot on the tray icon while something needs attention, for anyone who missed the
/// notification.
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
    let _ = tray.set_icon(Some(if now == 0 { icon.clone() } else { with_dot(icon) }));
    let tooltip = match now {
        0 => "ROCI",
        1 => "ROCI: a setting has changed",
        2 => "ROCI: an app may be stuck",
        _ => "ROCI: a setting has changed, and an app may be stuck",
    };
    let _ = tray.set_tooltip(Some(tooltip));
}

/// The icon with a soft-edged dot in the top-right corner, ringed so it stands out.
fn with_dot(icon: &Image<'_>) -> Image<'static> {
    const DOT: [u8; 3] = [0xe5, 0x48, 0x4d];
    const RING: [u8; 3] = [0x0b, 0x0d, 0x1a];
    let (width, height) = (icon.width(), icon.height());
    let mut rgba = icon.rgba().to_vec();
    let radius = width as f32 * 0.24;
    let ring = (width as f32 * 0.07).max(1.0);
    let (center_x, center_y) = (width as f32 - radius - ring, radius + ring);
    for y in 0..height {
        for x in 0..width {
            let distance = (x as f32 - center_x).hypot(y as f32 - center_y);
            let pixel = &mut rgba[((y * width + x) * 4) as usize..][..4];
            for (color, radius) in [(RING, radius + ring), (DOT, radius)] {
                let alpha = (radius - distance + 0.5).clamp(0.0, 1.0);
                for c in 0..3 {
                    let (new, old) = (f32::from(color[c]), f32::from(pixel[c]));
                    pixel[c] = (new * alpha + old * (1.0 - alpha)) as u8;
                }
                pixel[3] = pixel[3].max((255.0 * alpha) as u8);
            }
        }
    }
    Image::new_owned(rgba, width, height)
}
