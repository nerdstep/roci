//! Checks the drives' health now and then, and tells the person when one has a problem.

use std::{
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};

use roci_core::{
    disks::{Alert, DiskWatch},
    samplers::health::{self, Report},
};
use serde::Serialize;
use tauri::{AppHandle, State};
use tauri_plugin_notification::NotificationExt;

use crate::{
    desktop::{self, Attention},
    store,
};

const FILE: &str = "drive-problems.json";
/// Health changes over weeks.
const EVERY: Duration = Duration::from_secs(60 * 60);

pub struct Drives {
    watch: Mutex<DiskWatch>,
    file: PathBuf,
    checked: Mutex<Option<Instant>>,
}

/// Mirrored in `ui/src/api.ts`.
#[derive(Serialize)]
pub struct DriveInfo {
    key: String,
    name: String,
    /// Null if the drive has no report that ROCI can read.
    healthy: Option<bool>,
    /// What's wrong, or what the report says when nothing is.
    detail: String,
    /// There's something wrong that the person hasn't said they know.
    alerting: bool,
}

impl Drives {
    /// With what the person already knows, saved in `folder`.
    pub fn new(folder: &Path) -> Self {
        let file = folder.join(FILE);
        let watch = Mutex::new(DiskWatch::new(store::load(&file)));
        Self { watch, file, checked: Mutex::new(None) }
    }

    /// Called often, but only looks once an hour.
    pub fn check(&self, app: &AppHandle) {
        let mut checked = self.checked.lock().unwrap();
        if checked.is_some_and(|at| at.elapsed() < EVERY) {
            return;
        }
        let alerts = self.change(app, |watch| watch.check(health::sample()));
        *checked = Some(Instant::now());
        for alert in alerts {
            notify(app, &alert);
        }
    }

    /// Changes what's known, then saves it if it's different and updates the tray icon.
    fn change<T>(&self, app: &AppHandle, change: impl FnOnce(&mut DiskWatch) -> T) -> T {
        let mut watch = self.watch.lock().unwrap();
        let before = watch.known().clone();
        let result = change(&mut watch);
        if *watch.known() != before
            && let Err(e) = store::save(&self.file, watch.known())
        {
            eprintln!("saving the drives' problems failed: {e:#}");
        }
        let alerting = watch.alerting();
        drop(watch);
        desktop::show_alerting(app, Attention::Drive, alerting);
        result
    }
}

fn notify(app: &AppHandle, alert: &Alert) {
    let title = format!("{} needs attention", alert.name);
    let body = format!("{} Make sure your files are backed up.", alert.problems.join(" "));
    if let Err(e) = app.notification().builder().title(title).body(body).show() {
        eprintln!("notification failed: {e}");
    }
}

fn describe(report: &Report) -> String {
    format!(
        "{}% of its rated life used, {}% of its spare space left, no data errors. {:.1} TB written \
         so far, {} °C.",
        report.worn,
        report.spare,
        report.bytes_written as f64 / 1e12,
        report.celsius,
    )
}

/// The drives as of the last check.
#[tauri::command(async)]
pub fn list_drives(drives: State<Drives>) -> Vec<DriveInfo> {
    let status = drives.watch.lock().unwrap().status();
    let info = status.into_iter().map(|s| DriveInfo {
        key: s.drive.id,
        name: s.drive.name,
        healthy: s.drive.report.map(|_| s.problems.is_empty()),
        detail: match &s.drive.report {
            None => "This drive’s health report can’t be read without admin rights.".into(),
            Some(report) if s.problems.is_empty() => describe(report),
            Some(_) => format!("{} Make sure your files are backed up.", s.problems.join(" ")),
        },
        alerting: s.alerting,
    });
    info.collect()
}

/// The person knows about a drive's problems.
#[tauri::command(async)]
pub fn accept_drive(app: AppHandle, drives: State<Drives>, key: String) -> Result<(), String> {
    let found = drives.change(&app, |watch| watch.accept(&key));
    found.then_some(()).ok_or_else(|| "That drive isn't there any more.".into())
}
