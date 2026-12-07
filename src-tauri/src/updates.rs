//! Automatic updates from GitHub Releases.
//!
//! The Release workflow publishes a signed installer and a `latest.json`. Their address and
//! the public key are in tauri.conf.json (`plugins.updater`). An update is downloaded in the
//! background and checked against that key.
//!
//! Most of the time ROCI is only in the tray, where nobody would see an offer to restart. So
//! with the window closed, an update installs by itself and ROCI comes back in the tray. With
//! the window open, it waits for the person to choose.
//!
//! This is the only connection that ROCI makes by itself, so it can be turned off.

use std::{
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Result, bail};
use medina::store;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{AppHandle, Manager, State, async_runtime};
use tauri_plugin_updater::UpdaterExt;
use tauri_plugin_window_state::AppHandleExt;

use crate::{
    WINDOW_STATE,
    desktop::{self, MINIMIZED_ARG, SHOW_ARG, starts_open},
    recordings::Recordings,
};

const FILE: &str = "updates.json";
const RELEASES: &str = "https://github.com/nerdstep/roci/releases/tag/v";
/// Leave signing in alone: the PC is busy enough then.
const FIRST_CHECK_AFTER: Duration = Duration::from_secs(60);
const CHECK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);
/// How often to see whether a downloaded update can be installed unnoticed.
const TRY_EVERY: Duration = Duration::from_secs(60);
/// If one didn't work, trying it again at once would only restart ROCI over and over.
const RETRY_AFTER_MS: u64 = 24 * 3_600_000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    auto: bool,
    /// The last version that was installed without asking, and when that began.
    tried: Option<(String, u64)>,
}

impl Default for Saved {
    fn default() -> Self {
        Self { auto: true, tried: None }
    }
}

impl Saved {
    fn may_try(&self, version: &str, now: u64) -> bool {
        self.tried
            .as_ref()
            .is_none_or(|(tried, at)| tried != version || now.saturating_sub(*at) >= RETRY_AFTER_MS)
    }
}

/// Downloaded, and checked against the public key.
struct Pending {
    version: String,
    /// What the release says about it, to install it from.
    release: Value,
    installer: Vec<u8>,
}

pub struct Updates {
    saved: Mutex<Saved>,
    file: PathBuf,
    pending: Mutex<Option<Pending>>,
    /// So the timer and "Check for updates" never download at the same time.
    checking: async_runtime::Mutex<()>,
    installing: AtomicBool,
}

/// Mirrored in `ui/src/api.ts`.
#[derive(Serialize)]
pub struct UpdateInfo {
    /// Null if this copy can't update itself.
    auto: Option<bool>,
    /// The version that's ready to install.
    ready: Option<String>,
}

/// Only for a copy that was installed: the installer leaves its uninstaller next to it. A
/// build in a project folder would otherwise replace itself with a release.
fn available() -> bool {
    let exe = std::env::current_exe();
    exe.is_ok_and(|exe| exe.with_file_name("uninstall.exe").exists())
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

impl Updates {
    /// With the settings saved in `folder`.
    pub fn new(folder: &Path) -> Self {
        let file = folder.join(FILE);
        Self {
            saved: Mutex::new(store::load(&file)),
            file,
            pending: Mutex::new(None),
            checking: async_runtime::Mutex::new(()),
            installing: AtomicBool::new(false),
        }
    }

    fn auto(&self) -> bool {
        self.saved.lock().unwrap().auto
    }

    fn ready(&self) -> Option<String> {
        self.pending.lock().unwrap().as_ref().map(|p| p.version.clone())
    }

    fn save(&self, change: impl FnOnce(&mut Saved)) -> Result<()> {
        let mut saved = self.saved.lock().unwrap();
        change(&mut saved);
        store::save(&self.file, &*saved)
    }
}

/// Starts the checks, if this copy can update itself.
pub fn start(app: &AppHandle) -> std::io::Result<()> {
    if !available() {
        return Ok(());
    }
    let app = app.clone();
    std::thread::Builder::new().name("updates".into()).spawn(move || {
        std::thread::sleep(FIRST_CHECK_AFTER);
        loop {
            let updates = app.state::<Updates>();
            // Being offline is normal. The next check tries again.
            if updates.auto()
                && let Err(e) = async_runtime::block_on(check(&app))
            {
                eprintln!("checking for updates failed: {e:#}");
            }
            let mut left = CHECK_EVERY;
            while !left.is_zero() {
                if updates.auto()
                    && let Err(e) = install_unnoticed(&app)
                {
                    eprintln!("updating failed: {e:#}");
                }
                let wait = if updates.ready().is_some() { TRY_EVERY.min(left) } else { left };
                std::thread::sleep(wait);
                left -= wait;
            }
        }
    })?;
    Ok(())
}

/// Checks for an update and downloads it. Returns the version that's ready to install.
async fn check(app: &AppHandle) -> Result<Option<String>> {
    if !available() {
        bail!("This copy of ROCI wasn’t installed, so it can’t update itself.");
    }
    let updates = app.state::<Updates>();
    let _checking = updates.checking.lock().await;
    let Some(update) = app.updater()?.check().await? else {
        return Ok(updates.ready());
    };
    // Another one may have come out since.
    if updates.ready().as_ref() != Some(&update.version) {
        // Checked against the public key as part of the download.
        let installer = update.download(|_, _| {}, || {}).await?;
        let pending =
            Pending { version: update.version.clone(), release: update.raw_json, installer };
        *updates.pending.lock().unwrap() = Some(pending);
    }
    Ok(updates.ready())
}

/// Installs a downloaded update if nobody would notice.
fn install_unnoticed(app: &AppHandle) -> Result<()> {
    let updates = app.state::<Updates>();
    let Some(version) = updates.ready() else { return Ok(()) };
    let busy = desktop::is_open(app) || app.state::<Recordings>().is_running();
    if busy || !updates.saved.lock().unwrap().may_try(&version, now_ms()) {
        return Ok(());
    }
    // Before it, since this process ends in the middle.
    updates.save(|saved| saved.tried = Some((version, now_ms())))?;
    install(app, false)
}

/// Installs the downloaded update. The installer ends this process and starts the new
/// version with the same arguments, and one more if that's needed to open the window or not.
fn install(app: &AppHandle, open: bool) -> Result<()> {
    let updates = app.state::<Updates>();
    if updates.installing.swap(true, Ordering::Relaxed) {
        bail!("ROCI is already updating.");
    }
    let result = (|| {
        let pending = updates.pending.lock().unwrap();
        let Some(Pending { release, installer, .. }) = &*pending else {
            bail!("There’s no update to install.");
        };
        let opens = starts_open(std::env::args().collect::<Vec<_>>().into_iter());
        let extra = (opens != open).then_some(if open { SHOW_ARG } else { MINIMIZED_ARG });
        let handle = app.clone();
        let updater = app
            .updater_builder()
            .installer_args(extra)
            .on_before_exit(move || {
                let _ = handle.save_window_state(WINDOW_STATE);
                handle.cleanup_before_exit(); // takes the tray icon away
            })
            .build()?;
        match updater.restore_update(release.clone())? {
            Some(update) => Ok(update.install(installer)?),
            None => bail!("ROCI is already up to date."),
        }
    })();
    updates.installing.store(false, Ordering::Relaxed);
    result
}

#[tauri::command(async)]
pub fn get_updates(updates: State<Updates>) -> UpdateInfo {
    UpdateInfo { auto: available().then(|| updates.auto()), ready: updates.ready() }
}

#[tauri::command(async)]
pub fn set_auto_updates(updates: State<Updates>, on: bool) -> Result<(), String> {
    updates.save(|saved| saved.auto = on).map_err(|e| format!("{e:#}"))
}

/// Checks now. Returns the version that's ready to install.
///
/// An `async fn`, which waits for the check. A plain one would have to block on it, and that
/// panics on the thread a command runs on, so the window would wait forever for an answer.
#[tauri::command]
pub async fn check_for_updates(app: AppHandle) -> Result<Option<String>, String> {
    check(&app).await.map_err(|e| format!("{e:#}"))
}

/// Installs the downloaded update and comes back with the window open.
#[tauri::command(async)]
pub fn install_update(app: AppHandle) -> Result<(), String> {
    install(&app, true).map_err(|e| format!("{e:#}"))
}

/// Opens what's new in the version that's ready, in the browser.
#[tauri::command(async)]
pub fn open_release(updates: State<Updates>) -> Result<(), String> {
    let version = updates.ready().ok_or("There’s no update.")?;
    desktop::open_link(&format!("{RELEASES}{version}")).map_err(|e| format!("{e:#}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_that_failed_waits_a_day() {
        let mut saved: Saved = serde_json::from_str("{}").unwrap();
        assert!(saved.auto && saved.may_try("1.0.0", 0));
        saved.tried = Some(("1.0.0".into(), 1000));
        assert!(!saved.may_try("1.0.0", 2000));
        assert!(saved.may_try("1.0.0", 1000 + RETRY_AFTER_MS));
        assert!(saved.may_try("1.0.1", 2000), "a newer one may be the fix");
    }

    #[test]
    fn a_build_in_a_project_folder_stays_as_it_is() {
        assert!(!available());
    }
}
