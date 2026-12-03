//! Runs the settings watchdog in the background, window or not, and tells the person when
//! a setting gets worse.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use roci_core::{
    samplers::{display, wifi},
    watchdog::{self, Alert, Value, Watchdog},
};
use serde::Serialize;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_notification::NotificationExt;

use crate::desktop;

const CHECK_EVERY: Duration = Duration::from_secs(15);
const FILE: &str = "normal-settings.json";

pub struct Watch {
    dog: Mutex<Watchdog>,
    file: PathBuf,
    started: Instant,
}

/// Mirrored in `ui/src/api.ts`.
#[derive(Serialize)]
pub struct SettingInfo {
    key: String,
    label: String,
    current: String,
    normal: String,
    worse: bool,
}

/// Starts checking, with the normal values saved in `folder`.
pub fn start(app: &AppHandle, folder: &Path) -> Result<()> {
    fs::create_dir_all(folder)?;
    let file = folder.join(FILE);
    let normals = match fs::read(&file) {
        Ok(saved) => serde_json::from_slice(&saved).unwrap_or_else(|e| {
            eprintln!("{FILE} can't be read, so ROCI learns the normal settings again: {e}");
            Default::default()
        }),
        Err(_) => Default::default(), // the first run
    };
    let dog = Mutex::new(Watchdog::new(normals));
    app.manage(Watch { dog, file, started: Instant::now() });
    let app = app.clone();
    std::thread::Builder::new().name("watchdog".into()).spawn(move || {
        loop {
            app.state::<Watch>().check(&app);
            std::thread::sleep(CHECK_EVERY);
        }
    })?;
    Ok(())
}

impl Watch {
    fn check(&self, app: &AppHandle) {
        // Either can fail for a while, such as when signed out. Then there's nothing to say.
        let displays = display::sample().unwrap_or_default();
        let wifi = wifi::sample().ok().flatten();
        let readings = watchdog::readings(&displays, wifi.as_ref());
        let alerts =
            self.change(app, |dog| dog.check(self.started.elapsed().as_millis() as u64, readings));
        for alert in alerts {
            notify(app, &alert);
        }
    }

    /// Changes the watchdog, then saves the normal values if they're different and updates
    /// the tray icon.
    fn change<T>(&self, app: &AppHandle, change: impl FnOnce(&mut Watchdog) -> T) -> T {
        let mut dog = self.dog.lock().unwrap();
        let before = dog.normals().clone();
        let result = change(&mut dog);
        if *dog.normals() != before
            && let Err(e) = self.save(&dog)
        {
            eprintln!("saving the normal settings failed: {e:#}");
        }
        let alerting = dog.alerting();
        drop(dog);
        desktop::show_alerting(app, alerting);
        result
    }

    fn save(&self, dog: &Watchdog) -> Result<()> {
        // Through a second file, so a crash can't leave half of one.
        let new = self.file.with_extension("new");
        fs::write(&new, serde_json::to_vec_pretty(dog.normals())?)?;
        fs::rename(&new, &self.file).context("replacing the old file")
    }
}

fn notify(app: &AppHandle, alert: &Alert) {
    let Alert { label, normal, current } = alert;
    let (title, body) = match current {
        Value::RefreshRate(_) => (
            format!("{label} dropped to {current}"),
            format!(
                "It's usually {normal}. To change it back: Settings > System > Display > Advanced display."
            ),
        ),
        Value::WifiBand(_) => (
            format!("{label} moved to {current}"),
            format!(
                "It's usually on {normal}. {current} is slower, and can make a wireless mouse choppy."
            ),
        ),
    };
    if let Err(e) = app.notification().builder().title(title).body(body).show() {
        eprintln!("notification failed: {e}");
    }
}

/// The watched settings as they are right now.
#[tauri::command(async)]
pub fn list_settings(app: AppHandle, watch: State<Watch>) -> Vec<SettingInfo> {
    watch.check(&app);
    let status = watch.dog.lock().unwrap().status();
    let info = status.into_iter().map(|s| SettingInfo {
        key: s.reading.key,
        label: s.reading.label,
        current: s.reading.value.to_string(),
        normal: s.normal.to_string(),
        worse: s.worse,
    });
    info.collect()
}

/// Makes a setting's current value its normal one.
#[tauri::command(async)]
pub fn accept_setting(app: AppHandle, watch: State<Watch>, key: String) -> Result<(), String> {
    let found = watch.change(&app, |dog| dog.accept(&key));
    found.then_some(()).ok_or_else(|| "That setting isn't there any more.".into())
}
