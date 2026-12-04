//! Notifications, and the ones from the last month, for the What changed page.

use std::{
    path::{Path, PathBuf},
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};
use tauri_plugin_notification::NotificationExt;

use crate::store;

const FILE: &str = "alerts.json";
const KEEP_DAYS: i64 = 30;
/// In case something alerts far too often.
const MOST: usize = 200;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sent {
    /// Milliseconds since 1970.
    pub at: i64,
    pub title: String,
    pub body: String,
}

pub struct Alerts {
    sent: Mutex<Vec<Sent>>,
    file: PathBuf,
}

impl Alerts {
    /// With the earlier ones saved in `folder`.
    pub fn new(folder: &Path) -> Self {
        let file = folder.join(FILE);
        Self { sent: Mutex::new(store::load(&file)), file }
    }

    pub fn sent(&self) -> Vec<Sent> {
        self.sent.lock().unwrap().clone()
    }

    fn add(&self, new: Sent) {
        let mut sent = self.sent.lock().unwrap();
        keep(&mut sent, new);
        if let Err(e) = store::save(&self.file, &*sent) {
            eprintln!("saving the alerts failed: {e:#}");
        }
    }
}

/// Adds one, and drops what's too old or too much.
fn keep(sent: &mut Vec<Sent>, new: Sent) {
    let oldest = new.at - KEEP_DAYS * 24 * 3_600_000;
    sent.push(new);
    sent.retain(|s| s.at >= oldest);
    sent.drain(..sent.len().saturating_sub(MOST));
}

/// Tells the person, and remembers it.
pub fn alert(app: &AppHandle, title: String, body: String) {
    show(app, &title, &body);
    let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    app.state::<Alerts>().add(Sent { at, title, body });
}

/// Tells the person something that isn't worth remembering.
pub fn show(app: &AppHandle, title: &str, body: &str) {
    if let Err(e) = app.notification().builder().title(title).body(body).show() {
        eprintln!("notification failed: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_a_month_of_them() {
        const DAY: i64 = 24 * 3_600_000;
        let at = |at| Sent { at, title: "T".into(), body: "B".into() };
        let mut sent = vec![at(0), at(DAY)];
        keep(&mut sent, at(KEEP_DAYS * DAY + 1));
        assert_eq!(sent, [at(DAY), at(KEEP_DAYS * DAY + 1)]);
        for n in 0..500 {
            keep(&mut sent, at(KEEP_DAYS * DAY + n));
        }
        assert_eq!(sent.len(), MOST);
    }
}
