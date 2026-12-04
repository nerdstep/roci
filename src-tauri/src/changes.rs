//! The What changed page's command.

use roci_core::changes::{self, Kind};
use serde::Serialize;
use tauri::State;

use crate::notify::Alerts;

const DAYS: u32 = 30;

/// Mirrored in `ui/src/api.ts`.
#[derive(Serialize)]
pub struct ChangeInfo {
    /// Milliseconds since 1970.
    pub at: i64,
    pub kind: &'static str,
    pub title: String,
    /// Who made the program or driver.
    pub maker: Option<String>,
    /// What ROCI said, for its own alerts.
    pub detail: Option<String>,
}

/// What changed or went wrong in the last 30 days, the newest first. ROCI's own alerts too.
#[tauri::command(async)]
pub fn list_changes(alerts: State<Alerts>) -> Vec<ChangeInfo> {
    let changes = changes::since(DAYS).into_iter().map(|c| ChangeInfo {
        at: c.at,
        kind: match c.kind {
            Kind::WindowsUpdate => "windows",
            Kind::Driver => "driver",
            Kind::Program => "program",
            Kind::Crash => "crash",
            Kind::Freeze => "freeze",
            Kind::Failure => "failure",
        },
        title: c.title,
        maker: c.maker,
        detail: None,
    });
    let alerts = alerts.sent().into_iter().map(|a| ChangeInfo {
        at: a.at,
        kind: "alert",
        title: a.title,
        maker: None,
        detail: Some(a.body),
    });
    let mut all: Vec<ChangeInfo> = changes.chain(alerts).collect();
    all.sort_by_key(|c| std::cmp::Reverse(c.at));
    all
}
