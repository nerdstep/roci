mod busy;
mod changes;
mod desktop;
mod disks;
mod limits;
mod monitor;
mod notify;
mod overlay;
mod recordings;
mod report;
mod services;
mod startup;
mod store;
mod updates;
mod watchdog;

use std::{fs, path::PathBuf, time::Duration};

use busy::BusyApps;
use desktop::{MINIMIZED_ARG, starts_open};
use disks::Drives;
use limits::RunningLow;
use monitor::Monitor;
use notify::Alerts;
use overlay::DesktopOverlay;
use recordings::Recordings;
use tauri::{Manager, RunEvent, WindowEvent};
use tauri_plugin_autostart::MacosLauncher;
use tauri_plugin_window_state::StateFlags;
use updates::Updates;
use watchdog::Watch;

/// How often to look at the settings and for busy apps.
const CHECK_EVERY: Duration = Duration::from_secs(15);
/// And how soon to look again at something that's running out fast.
const SOON: Duration = Duration::from_secs(1);

/// What window-state remembers. Not visibility: the window only exists while it's open.
const WINDOW_STATE: StateFlags = StateFlags::all().difference(StateFlags::VISIBLE);

pub fn run() {
    // A folder of its own for a test copy, which can then run next to the real one.
    let test_folder = std::env::var_os("ROCI_DATA_DIR").map(PathBuf::from);
    let mut builder = tauri::Builder::default();
    if test_folder.is_none() {
        builder = builder
            // Must be first: a second launch just opens the running app's window.
            .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| desktop::show_main(app)))
            .plugin(
                tauri_plugin_window_state::Builder::default()
                    .with_state_flags(WINDOW_STATE)
                    .build(),
            );
    }
    builder
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, Some(vec![MINIMIZED_ARG])))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            busy::list_busy,
            busy::ignore_app,
            busy::stop_ignoring_app,
            changes::list_changes,
            desktop::starts_at_login,
            desktop::set_starts_at_login,
            desktop::quit,
            monitor::read_monitor,
            overlay::get_overlay,
            overlay::set_overlay,
            recordings::list_recordings,
            recordings::start_recording,
            recordings::stop_recording,
            recordings::lagging_now,
            recordings::delete_recording,
            report::create_report,
            report::open_report,
            report::show_report,
            services::list_services,
            services::stop_service,
            startup::list_startup,
            startup::search_startup_app,
            startup::open_startup_settings,
            updates::get_updates,
            updates::set_auto_updates,
            updates::check_for_updates,
            updates::install_update,
            updates::open_release,
            watchdog::list_settings,
            watchdog::accept_setting,
            watchdog::open_setting,
            disks::list_drives,
            disks::accept_drive,
            limits::list_limits,
            limits::accept_limit,
        ])
        .setup(move |app| {
            let folder = match test_folder {
                Some(folder) => folder,
                None => app.path().app_data_dir()?,
            };
            fs::create_dir_all(&folder)?;
            app.manage(Alerts::new(&folder));
            app.manage(Watch::new(&folder));
            app.manage(BusyApps::new(&folder));
            app.manage(Drives::new(&folder));
            app.manage(RunningLow::new(&folder));
            app.manage(Recordings::new(&folder)?);
            app.manage(Monitor::default());
            app.manage(report::Latest::default());
            app.manage(Updates::new(&folder));
            app.manage(DesktopOverlay::new(&folder));
            desktop::setup_tray(app.handle())?;
            let handle = app.handle().clone();
            std::thread::Builder::new().name("watching".into()).spawn(move || {
                loop {
                    handle.state::<Watch>().check(&handle);
                    handle.state::<BusyApps>().check(&handle);
                    handle.state::<Drives>().check(&handle);
                    let mut left = CHECK_EVERY;
                    while !left.is_zero() {
                        let soon = handle.state::<RunningLow>().check(&handle);
                        let wait = if soon { SOON.min(left) } else { left };
                        std::thread::sleep(wait);
                        left -= wait;
                    }
                }
            })?;
            updates::start(app.handle())?;
            // Started at login, it stays in the tray.
            if starts_open(std::env::args().collect::<Vec<_>>().into_iter()) {
                desktop::show_main(app.handle());
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while starting ROCI")
        .run(|app, event| {
            // Closing the window destroys it, which frees WebView2's memory. The app stays
            // in the tray. Quitting from there comes with an exit code.
            match event {
                RunEvent::ExitRequested { code: None, api, .. } => api.prevent_exit(),
                RunEvent::WindowEvent { event: WindowEvent::Destroyed, .. } => {
                    // On its own thread, in case a reading is still going on.
                    let app = app.clone();
                    std::thread::spawn(move || app.state::<Monitor>().stop());
                }
                _ => {}
            }
        });
}
