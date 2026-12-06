//! Runs the settings watchdog in the background, window or not, and tells the person when
//! a setting gets worse.

use std::{
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::Instant,
};

use medina::store;
use roci_core::{
    recording::Worse,
    samplers::{
        display::{self, Display},
        memory::{self, Module},
        power::{self, PowerMode},
        system::{self, Wired},
        wifi::{self, Band, Connection},
    },
    watchdog::{self, Alert, Status, Value, Watchdog},
};
use serde::Serialize;
use tauri::{AppHandle, State};

use crate::{
    desktop::{self, Attention},
    notify,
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
    pub key: String,
    pub kind: &'static str,
    pub label: String,
    /// What it's about, and why it matters.
    pub detail: String,
    pub current: String,
    pub normal: String,
    pub worse: bool,
    /// A better value that it could have.
    pub possible: Option<String>,
    /// Wi-Fi's signal strength, in percent.
    pub signal: Option<u32>,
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
    fn look(&self, app: &AppHandle) -> Seen {
        // Any can fail for a while, such as when signed out. Then there's nothing to say.
        let seen = Seen {
            displays: display::sample().unwrap_or_default(),
            wifi: wifi::sample().ok().flatten(),
            wired: system::wired().unwrap_or_default(),
        };
        let Seen { displays, wifi, wired } = &seen;
        let readings = watchdog::readings(displays, wifi.as_ref(), wired, power::sample());
        let alerts =
            self.change(app, |dog| dog.check(self.started.elapsed().as_millis() as u64, readings));
        for alert in alerts {
            notify(app, &alert);
        }
        seen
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
                "It usually runs at {normal}. Change it back in Settings > System > Display > \
                 Advanced display."
            ),
        ),
        Value::WifiBand(_) => (
            format!("{label} moved to {current}"),
            format!(
                "It’s slower than your usual {normal}, and can make a wireless mouse choppy. Try \
                 reconnecting."
            ),
        ),
        Value::LinkSpeed(_) => (
            format!("Your network cable slowed to {current}"),
            format!(
                "It usually runs at {normal}. Try another cable, or another port on the router."
            ),
        ),
        Value::Power(_) => (
            "Windows is slowing your PC to save power".into(),
            format!("It’s usually set to {normal}. Change it back in Settings > System > Power."),
        ),
    };
    notify::alert(app, title, body);
}

/// The watched settings as they are right now.
#[tauri::command(async)]
pub fn list_settings(app: AppHandle, watch: State<Watch>) -> Vec<SettingInfo> {
    let seen = watch.look(&app);
    let status = watch.dog.lock().unwrap().status();
    status.into_iter().map(|s| seen.describe(s)).chain(memory_speed()).collect()
}

/// What the settings were read from. It has more to say about each.
struct Seen {
    displays: Vec<Display>,
    wifi: Option<Connection>,
    wired: Vec<Wired>,
}

impl Seen {
    fn describe(&self, s: Status) -> SettingInfo {
        let mut possible = None;
        let mut signal = None;
        let (kind, label, detail) = match s.reading.value {
            Value::RefreshRate(_) => {
                let display =
                    self.displays.iter().find(|d| watchdog::display_key(d) == s.reading.key);
                // Windows calls 143.99 both 143 and 144.
                let most = display.and_then(display::fastest);
                possible = most
                    .filter(|&most| display.is_some_and(|d| most > d.hz + 1))
                    .map(|most| Value::RefreshRate(most).to_string());
                let what = display.map_or(s.reading.label.clone(), |d| {
                    format!("{} at {} × {}", s.reading.label, d.width, d.height)
                });
                let detail = match &possible {
                    Some(most) => format!(
                        "{what}. It can run at {most}, which makes the mouse and moving windows look \
                         smoother."
                    ),
                    None => format!("{what}. This is as fast as it goes."),
                };
                ("display", "Refresh rate", detail)
            }
            Value::WifiBand(band) => {
                signal = self.wifi.as_ref().map(|w| w.signal);
                let now = self.wifi.as_ref().map_or(String::new(), |w| match w.receive_mbps {
                    Some(mbps) => format!("Signal {}%, up to {mbps} Mbps.", w.signal),
                    None => format!("Signal {}%.", w.signal),
                });
                let detail = match band {
                    Band::Ghz2_4 => format!(
                        "{now} 2.4 GHz is slower than 5 GHz, and can make a wireless mouse choppy."
                    ),
                    Band::Ghz5 | Band::Ghz6 => now,
                };
                ("wifi", "Wi-Fi band", detail)
            }
            Value::LinkSpeed(_) => {
                let cable = self.wired.iter().find(|w| s.reading.key.ends_with(&w.id));
                let adapter = cable.map_or(String::new(), |w| format!("{}. ", w.adapter));
                let means = "If this drops, suspect the cable or the port it’s plugged into.";
                ("wired", "Network cable", format!("{adapter}{means}"))
            }
            Value::Power(PowerMode::Saving) => {
                possible = Some(Value::Power(PowerMode::Balanced).to_string());
                let means = "Windows is holding your CPU back to save power.";
                ("power", "Power mode", means.into())
            }
            Value::Power(_) => ("power", "Power mode", "Your CPU can run at full speed.".into()),
        };
        SettingInfo {
            key: s.reading.key,
            kind,
            label: label.into(),
            detail,
            current: s.reading.value.to_string(),
            normal: s.normal.to_string(),
            worse: s.worse,
            possible,
            signal,
        }
    }
}

/// Memory often runs slower than it was made for, until someone turns that on in the BIOS.
/// Shown along with the settings, but never an alert: it can't change by itself.
fn memory_speed() -> Option<SettingInfo> {
    static MODULES: OnceLock<Vec<Module>> = OnceLock::new();
    let modules = MODULES.get_or_init(memory::sample);
    let (now, could) = memory::speeds(modules)?;
    let part = &modules[0].part;
    let current = format!("{now} MT/s");
    Some(SettingInfo {
        key: "memory".into(),
        kind: "memory",
        label: "Memory speed".into(),
        detail: match could {
            Some(could) => format!(
                "Its part number, {part}, suggests {could} MT/s. To get it, update the BIOS, then turn \
                 on EXPO or XMP there. The gain is often small, and some PCs become unstable."
            ),
            None => format!("{part}. ROCI found no faster speed that it was made for."),
        },
        normal: current.clone(),
        current,
        worse: false,
        possible: could.map(|could| format!("{could} MT/s")),
        signal: None,
    })
}

/// Opens the page of Windows' Settings where one of them can be changed.
#[tauri::command(async)]
pub fn open_setting(kind: String) -> Result<(), String> {
    let page = match kind.as_str() {
        "display" => "ms-settings:display-advanced",
        "wifi" => "ms-settings:network-wifi",
        "wired" => "ms-settings:network-ethernet",
        "power" => "ms-settings:powersleep",
        "space" => "ms-settings:storagesense",
        _ => return Err("There's no page for that.".into()),
    };
    desktop::open_link(page).map_err(|e| format!("{e:#}"))
}

/// Makes a setting's current value its normal one.
#[tauri::command(async)]
pub fn accept_setting(app: AppHandle, watch: State<Watch>, key: String) -> Result<(), String> {
    let found = watch.change(&app, |dog| dog.accept(&key));
    found.then_some(()).ok_or_else(|| "That setting isn't there any more.".into())
}
