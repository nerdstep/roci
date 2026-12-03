//! The tray icon, and the window it opens.

use tauri::{
    AppHandle, Manager, WebviewUrl, WebviewWindowBuilder,
    menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};
use tauri_plugin_autostart::ManagerExt;

const MAIN_WINDOW: &str = "main";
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
    let mut tray = TrayIconBuilder::new()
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
