//! Runs the settings watchdog in the background, window or not, and tells the person when
//! a setting gets worse.

use std::{
    path::{Path, PathBuf},
    sync::Mutex,
    time::Instant,
};

use roci_core::{
    recording::Worse,
    samplers::{
        display::{self, Display},
        wifi::{self, Connection},
    },
    watchdog::{self, Alert, Value, Watchdog},
};
use serde::Serialize;
use tauri::{AppHandle, State};
use tauri_plugin_notification::NotificationExt;

use crate::{
    desktop::{self, Attention},
    store,
};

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
    kind: &'static str,
    label: String,
    /// What it's about, and why it matters.
    detail: String,
    current: String,
    normal: String,
    worse: bool,
    /// A better value that it could have.
    possible: Option<String>,
    /// Wi-Fi's signal strength, in percent.
    signal: Option<u32>,
}

impl Watch {
    /// With the normal values saved in `folder`.
    pub fn new(folder: &Path) -> Self {
        let file = folder.join(FILE);
        let dog = Mutex::new(Watchdog::new(store::load(&file)));
        Self { dog, file, started: Instant::now() }
    }

    pub fn check(&self, app: &AppHandle) {
        self.look(app);
    }

    /// Checks, and returns what it was based on.
    fn look(&self, app: &AppHandle) -> (Vec<Display>, Option<Connection>) {
        // Either can fail for a while, such as when signed out. Then there's nothing to say.
        let displays = display::sample().unwrap_or_default();
        let wifi = wifi::sample().ok().flatten();
        let readings = watchdog::readings(&displays, wifi.as_ref());
        let alerts =
            self.change(app, |dog| dog.check(self.started.elapsed().as_millis() as u64, readings));
        for alert in alerts {
            notify(app, &alert);
        }
        (displays, wifi)
    }

    /// The settings that are worse than usual, as of the last check.
    pub fn worse(&self) -> Vec<Worse> {
        let status = self.dog.lock().unwrap().status();
        let worse = status.into_iter().filter(|s| s.worse).map(|s| Worse {
            label: s.reading.label,
            current: s.reading.value,
            normal: s.normal,
        });
        worse.collect()
    }

    /// Changes the watchdog, then saves the normal values if they're different and updates
    /// the tray icon.
    fn change<T>(&self, app: &AppHandle, change: impl FnOnce(&mut Watchdog) -> T) -> T {
        let mut dog = self.dog.lock().unwrap();
        let before = dog.normals().clone();
        let result = change(&mut dog);
        if *dog.normals() != before
            && let Err(e) = store::save(&self.file, dog.normals())
        {
            eprintln!("saving the normal settings failed: {e:#}");
        }
        let alerting = dog.alerting();
        drop(dog);
        desktop::show_alerting(app, Attention::Setting, alerting);
        result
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
    let (displays, wifi) = watch.look(&app);
    let status = watch.dog.lock().unwrap().status();
    let info = status.into_iter().map(|s| {
        let display = displays.iter().find(|d| watchdog::display_key(d) == s.reading.key);
        let (kind, detail, possible) = match display {
            Some(d) => about_display(d),
            None => ("wifi", about_wifi(wifi.as_ref()), None),
        };
        SettingInfo {
            key: s.reading.key,
            kind,
            label: s.reading.label,
            detail,
            current: s.reading.value.to_string(),
            normal: s.normal.to_string(),
            worse: s.worse,
            possible,
            signal: wifi.as_ref().filter(|_| display.is_none()).map(|w| w.signal),
        }
    });
    info.collect()
}

fn about_display(d: &Display) -> (&'static str, String, Option<String>) {
    let what = format!("Refresh rate at {} × {}. ", d.width, d.height);
    // Windows calls 143.99 both 143 and 144.
    let faster = display::fastest(d).filter(|&most| most > d.hz + 1);
    let detail = match faster {
        Some(most) => format!(
            "{what}It supports up to {most} Hz at this size, which makes the mouse and moving \
             windows look smoother."
        ),
        None => format!("{what}That's the fastest it supports at this size."),
    };
    ("display", detail, faster.map(|most| format!("{most} Hz")))
}

fn about_wifi(wifi: Option<&Connection>) -> String {
    let why = "2.4 GHz is slower than the other bands, and can make a wireless mouse choppy.";
    match wifi {
        Some(w) => {
            format!("Signal {}%, receiving at up to {} Mbps. {why}", w.signal, w.receive_mbps)
        }
        None => why.into(),
    }
}

/// Opens the page of Windows' Settings where one of them can be changed.
#[tauri::command(async)]
pub fn open_setting(key: String) -> Result<(), String> {
    let page = match key.as_str() {
        watchdog::WIFI_KEY => "ms-settings:network-wifi",
        _ => "ms-settings:display-advanced",
    };
    desktop::open_link(page).map_err(|e| format!("{e:#}"))
}

/// Makes a setting's current value its normal one.
#[tauri::command(async)]
pub fn accept_setting(app: AppHandle, watch: State<Watch>, key: String) -> Result<(), String> {
    let found = watch.change(&app, |dog| dog.accept(&key));
    found.then_some(()).ok_or_else(|| "That setting isn't there any more.".into())
}
