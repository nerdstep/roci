//! Looks for busy apps in the background, window or not, and tells the person when one is
//! probably stuck.

use std::{
    path::{Path, PathBuf},
    sync::Mutex,
    time::Instant,
};

use medina::store;
use roci_core::{
    busy::{self, Alert, Busy},
    samplers::{attention, processes},
};
use serde::Serialize;
use tauri::{AppHandle, State};

use crate::{
    desktop::{self, Attention},
    notify, services,
};

const FILE: &str = "ignored-apps.json";

pub struct BusyApps {
    busy: Mutex<Busy>,
    file: PathBuf,
    started: Instant,
}

/// Mirrored in `ui/src/api.ts`.
#[derive(Serialize)]
pub struct BusyInfo {
    apps: Vec<BusyApp>,
    ignored: Vec<IgnoredApp>,
}

#[derive(Serialize)]
struct BusyApp {
    /// The process, as in the list of services.
    id: String,
    /// What "ignore" goes by.
    key: String,
    title: String,
    cores: f64,
    ms: u64,
    stuck: bool,
}

#[derive(Serialize)]
struct IgnoredApp {
    key: String,
    title: String,
}

impl BusyApps {
    /// With the ignored apps saved in `folder`.
    pub fn new(folder: &Path) -> Self {
        let file = folder.join(FILE);
        let busy = Mutex::new(Busy::new(store::load(&file)));
        Self { busy, file, started: Instant::now() }
    }

    pub fn check(&self, app: &AppHandle) {
        let running = match processes::sample() {
            Ok(running) => running,
            Err(e) => return eprintln!("{e:#}"),
        };
        let now = self.started.elapsed().as_millis() as u64;
        let attention = attention::sample();
        let alerts = self.change(app, |busy| busy.check(now, &running, &attention, busy::identify));
        for alert in alerts {
            notify(app, &alert);
        }
    }

    /// The names of the apps that are probably stuck, as of the last check.
    pub fn stuck(&self) -> Vec<String> {
        let status = self.busy.lock().unwrap().status();
        status.into_iter().filter(|s| s.stuck).map(|s| s.app.title).collect()
    }

    /// Changes what's known, then saves the ignored apps if they're different and updates
    /// the tray icon.
    fn change<T>(&self, app: &AppHandle, change: impl FnOnce(&mut Busy) -> T) -> T {
        let mut busy = self.busy.lock().unwrap();
        let before = busy.ignored().clone();
        let result = change(&mut busy);
        if *busy.ignored() != before
            && let Err(e) = store::save(&self.file, busy.ignored())
        {
            eprintln!("saving the ignored apps failed: {e:#}");
        }
        let alerting = busy.alerting();
        drop(busy);
        desktop::show_alerting(app, Attention::App, alerting);
        result
    }
}

fn cores(cores: f64) -> String {
    match cores.round() {
        n if n <= 1.0 => "a full CPU core".into(),
        n => format!("about {n} CPU cores"),
    }
}

fn notify(app: &AppHandle, alert: &Alert) {
    let title = format!("{} may be stuck", alert.app.title);
    let body = format!(
        "It has used {} in the background for {} minutes. If that's expected, choose Ignore in ROCI.",
        cores(alert.cores),
        alert.ms / 60_000,
    );
    notify::alert(app, title, body);
}

/// The apps that have been busy for a while, as of the last check.
#[tauri::command(async)]
pub fn list_busy(state: State<BusyApps>) -> BusyInfo {
    let busy = state.busy.lock().unwrap();
    let apps = busy.status().into_iter().map(|s| BusyApp {
        id: services::key(s.id),
        key: s.app.key,
        title: s.app.title,
        cores: s.cores,
        ms: s.ms,
        stuck: s.stuck,
    });
    let ignored = busy.ignored().iter();
    BusyInfo {
        apps: apps.collect(),
        ignored: ignored
            .map(|(key, title)| IgnoredApp { key: key.clone(), title: title.clone() })
            .collect(),
    }
}

#[tauri::command(async)]
pub fn ignore_app(app: AppHandle, state: State<BusyApps>, key: String) -> Result<(), String> {
    let found = state.change(&app, |busy| busy.ignore(&key));
    found.then_some(()).ok_or_else(|| "That app isn't busy any more.".into())
}

#[tauri::command(async)]
pub fn stop_ignoring_app(app: AppHandle, state: State<BusyApps>, key: String) {
    state.change(&app, |busy| busy.stop_ignoring(&key));
}

#[cfg(test)]
mod tests {
    #[test]
    fn cores() {
        assert_eq!(super::cores(0.96), "a full CPU core");
        assert_eq!(super::cores(2.7), "about 3 CPU cores");
    }
}
