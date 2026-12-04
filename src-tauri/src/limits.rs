//! Checks what can run out, and tells the person in time.

use std::{
    path::{Path, PathBuf},
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

use roci_core::{
    busy,
    limits::{self, Limits},
    samplers::{
        ports::{self, TEMPORARY, Temporary},
        processes,
        system::{self, Drive},
    },
};
use serde::Serialize;
use tauri::{AppHandle, State};
use tauri_plugin_notification::NotificationExt;

use crate::{
    desktop::{self, Attention},
    store,
};

const FILE: &str = "running-low.json";
const SPACE: &str = "space";
const PORTS: &str = "ports";
/// From this many ports on, something unusual is going on. It can be over in seconds.
const MANY_PORTS: usize = TEMPORARY / 4;

pub struct RunningLow {
    state: Mutex<Known>,
    file: PathBuf,
}

struct Known {
    limits: Limits,
    drive: Option<Drive>,
    ports: usize,
    peak: Option<Peak>,
}

/// The most ports in use since ROCI started.
#[derive(Clone, Serialize)]
pub struct Peak {
    used: usize,
    /// `TCP` or `UDP`, which each have their own.
    kind: &'static str,
    /// The app that had the most of them. `None` for connections that were closing.
    app: Option<String>,
    app_used: usize,
    /// Milliseconds since 1970.
    at: u64,
}

/// Mirrored in `ui/src/api.ts`.
#[derive(Serialize)]
pub struct LimitInfo {
    key: &'static str,
    label: String,
    detail: String,
    status: String,
    low: bool,
    /// It's low, and the person hasn't said they know.
    alerting: bool,
    peak: Option<Peak>,
}

impl RunningLow {
    /// With what the person already knows, saved in `folder`.
    pub fn new(folder: &Path) -> Self {
        let file = folder.join(FILE);
        let limits = Limits::new(store::load(&file));
        Self { state: Mutex::new(Known { limits, drive: None, ports: 0, peak: None }), file }
    }

    /// True if the next check should come soon.
    pub fn check(&self, app: &AppHandle) -> bool {
        let drive = system::drive().ok();
        let temporary = ports::temporary().unwrap_or_default();
        let (kind, now) = match &temporary {
            Temporary { tcp, udp } if udp.used > tcp.used => ("UDP", udp),
            Temporary { tcp, .. } => ("TCP", tcp),
        };
        let mut alerts = Vec::new();
        self.change(app, |known| {
            if let Some(d) = &drive
                && known.limits.check(SPACE, limits::space(d.free, d.total))
            {
                alerts.push((
                    format!("The {} drive is nearly full", d.name),
                    format!(
                        "{} is free. Windows gets slow when it runs out, and updates can fail. \
                         Settings > System > Storage shows what takes up space.",
                        gigabytes(d.free),
                    ),
                ));
            }
            if known.peak.as_ref().is_none_or(|peak| now.used > peak.used) {
                known.peak = Some(peak(kind, now));
            }
            if known.limits.check(PORTS, limits::ports(now.used, TEMPORARY)) {
                let who = peak(kind, now);
                let who_used = thousands(who.app_used);
                let why = match who.app {
                    Some(app) => {
                        format!("{who_used} of them by {app}. Restarting {app} frees them.")
                    }
                    None => format!("{who_used} of them for connections that are closing."),
                };
                alerts.push((
                    "Network connections are running out".into(),
                    format!(
                        "{} of {} temporary {kind} ports are in use, {why} When none are left, apps \
                         can't connect.",
                        thousands(now.used),
                        thousands(TEMPORARY),
                    ),
                ));
            }
            known.drive = drive;
            known.ports = now.used;
        });
        for (title, body) in alerts {
            if let Err(e) = app.notification().builder().title(title).body(body).show() {
                eprintln!("notification failed: {e}");
            }
        }
        now.used >= MANY_PORTS
    }

    /// Changes what's known, then saves it if it's different and updates the tray icon.
    fn change<T>(&self, app: &AppHandle, change: impl FnOnce(&mut Known) -> T) -> T {
        let mut known = self.state.lock().unwrap();
        let before = known.limits.low().clone();
        let result = change(&mut known);
        if *known.limits.low() != before
            && let Err(e) = store::save(&self.file, known.limits.low())
        {
            eprintln!("saving what's running low failed: {e:#}");
        }
        let alerting = known.limits.alerting();
        drop(known);
        desktop::show_alerting(app, Attention::RunningLow, alerting);
        result
    }
}

fn peak(kind: &'static str, now: &ports::Use) -> Peak {
    let (pid, app_used) = now.most.unwrap_or_default();
    let running = processes::sample().unwrap_or_default();
    let app = running.iter().find(|s| s.id.pid == pid && pid != 0).map(|s| busy::identify(s).title);
    let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    Peak { used: now.used, kind, app, app_used, at }
}

/// Such as `16,384`.
fn thousands(n: usize) -> String {
    if n < 1000 { n.to_string() } else { format!("{},{:03}", thousands(n / 1000), n % 1000) }
}

fn gigabytes(bytes: u64) -> String {
    format!("{} GB", thousands((bytes >> 30) as usize))
}

/// What can run out, as of the last check.
#[tauri::command(async)]
pub fn list_limits(state: State<RunningLow>) -> Vec<LimitInfo> {
    let known = state.state.lock().unwrap();
    let space = known.drive.as_ref().map(|d| LimitInfo {
        key: SPACE,
        label: format!("Space on the {} drive", d.name),
        detail: format!(
            "Of {} in total. When little is left, Windows gets slow and updates can fail.",
            gigabytes(d.total),
        ),
        status: format!("{} free", gigabytes(d.free)),
        low: known.limits.is_low(SPACE),
        alerting: known.limits.is_alerting(SPACE),
        peak: None,
    });
    let ports = LimitInfo {
        key: PORTS,
        label: "Temporary network ports".into(),
        detail: format!(
            "Of {}. Each connection needs one. When they run out, apps can't connect.",
            thousands(TEMPORARY),
        ),
        status: format!("{} in use", thousands(known.ports)),
        low: known.limits.is_low(PORTS),
        alerting: known.limits.is_alerting(PORTS),
        peak: known.peak.clone(),
    };
    space.into_iter().chain([ports]).collect()
}

/// The person knows that it's low.
#[tauri::command(async)]
pub fn accept_limit(app: AppHandle, state: State<RunningLow>, key: String) -> Result<(), String> {
    let found = state.change(&app, |known| known.limits.accept(&key));
    found.then_some(()).ok_or_else(|| "It isn't low any more.".into())
}

#[cfg(test)]
mod tests {
    #[test]
    fn thousands() {
        assert_eq!(super::thousands(999), "999");
        assert_eq!(super::thousands(16_004), "16,004");
        assert_eq!(super::thousands(1_000_000), "1,000,000");
    }
}
