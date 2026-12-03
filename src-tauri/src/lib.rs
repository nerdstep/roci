mod desktop;
mod services;

use desktop::MINIMIZED_ARG;
use tauri::RunEvent;
use tauri_plugin_autostart::MacosLauncher;
use tauri_plugin_window_state::StateFlags;

/// What window-state remembers. Not visibility: the window only exists while it's open.
const WINDOW_STATE: StateFlags = StateFlags::all().difference(StateFlags::VISIBLE);

pub fn run() {
    tauri::Builder::default()
        // Must be first: a second launch just opens the running app's window.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| desktop::show_main(app)))
        .plugin(
            tauri_plugin_window_state::Builder::default().with_state_flags(WINDOW_STATE).build(),
        )
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, Some(vec![MINIMIZED_ARG])))
        .invoke_handler(tauri::generate_handler![services::list_services, services::stop_service])
        .setup(|app| {
            desktop::setup_tray(app.handle())?;
            // Started at login, it stays in the tray.
            if !std::env::args().any(|a| a == MINIMIZED_ARG) {
                desktop::show_main(app.handle());
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while starting ROCI")
        .run(|_app, event| {
            // Closing the window destroys it, which frees WebView2's memory. The app stays
            // in the tray. Quitting from there comes with an exit code.
            if let RunEvent::ExitRequested { code: None, api, .. } = event {
                api.prevent_exit();
            }
        });
}
