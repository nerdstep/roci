//! Notices when a good setting gets worse, such as a display's refresh rate or the Wi-Fi band.
//!
//! The normal value is the best one seen, until the person says otherwise. Only those
//! normal values are worth saving. The rest is for telling a lasting change from a blip.

use std::{
    collections::{BTreeMap, HashMap},
    fmt,
};

use serde::{Deserialize, Serialize};

use crate::samplers::{
    display::Display,
    power::PowerMode,
    system::Wired,
    wifi::{Band, Connection},
};

/// A worse value has to last this long before it's worth mentioning.
const WAIT_MS: u64 = 60_000;
/// After an alert, the setting has to be back to normal this long before another.
const REARM_MS: u64 = 10 * 60_000;
/// A longer break between checks means the PC slept, so the waiting starts over.
const MAX_BREAK_MS: u64 = 90_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Value {
    RefreshRate(u32),
    WifiBand(Band),
    /// Of a network cable, in Mbps.
    LinkSpeed(u32),
    Power(PowerMode),
}

impl Value {
    /// Higher is better. Only compared between values of the same setting.
    fn rank(self) -> u32 {
        match self {
            Self::RefreshRate(hz) => hz,
            Self::LinkSpeed(mbps) => mbps,
            Self::Power(PowerMode::Saving) => 0,
            // Going from one to the other is a choice.
            Self::Power(PowerMode::Balanced | PowerMode::Performance) => 1,
            Self::WifiBand(Band::Ghz2_4) => 0,
            // 6 GHz can be faster, but moving between these two is nothing to fix.
            Self::WifiBand(Band::Ghz5 | Band::Ghz6) => 1,
        }
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::RefreshRate(hz) => write!(f, "{hz} Hz"),
            Self::WifiBand(Band::Ghz2_4) => f.write_str("2.4 GHz"),
            Self::WifiBand(Band::Ghz5) => f.write_str("5 GHz"),
            Self::WifiBand(Band::Ghz6) => f.write_str("6 GHz"),
            Self::LinkSpeed(mbps @ ..1000) => write!(f, "{mbps} Mbps"),
            Self::LinkSpeed(mbps) => write!(f, "{} Gbps", f64::from(*mbps) / 1000.0),
            Self::Power(PowerMode::Saving) => f.write_str("Power saving"),
            Self::Power(PowerMode::Balanced) => f.write_str("Balanced"),
            Self::Power(PowerMode::Performance) => f.write_str("Performance"),
        }
    }
}

/// A setting as it is now.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    /// Which setting this is, the same from one check to the next.
    pub key: String,
    /// What to call it.
    pub label: String,
    pub value: Value,
}

/// A display's key. Each resolution has its own normal: a game that switches both isn't a
/// problem.
pub fn display_key(d: &Display) -> String {
    format!("display {} {}x{}", d.id, d.width, d.height)
}

/// What there is to watch, from the samplers.
pub fn readings(
    displays: &[Display],
    wifi: Option<&Connection>,
    wired: &[Wired],
    power: Option<PowerMode>,
) -> Vec<Reading> {
    let displays = displays.iter().map(|d| Reading {
        key: display_key(d),
        label: if d.name.is_empty() { "Display".into() } else { d.name.clone() },
        value: Value::RefreshRate(d.hz),
    });
    let wifi = wifi.and_then(|w| w.band).map(|band| Reading {
        key: "wifi".into(),
        label: "Wi-Fi".into(),
        value: Value::WifiBand(band),
    });
    let wired = wired.iter().map(|w| Reading {
        key: format!("wired {}", w.id),
        label: "Network cable".into(),
        value: Value::LinkSpeed(w.mbps),
    });
    let power = power.map(|mode| Reading {
        key: "power".into(),
        label: "Power mode".into(),
        value: Value::Power(mode),
    });
    displays.chain(wifi).chain(wired).chain(power).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Normal {
    value: Value,
    /// The person chose it, so a better value doesn't replace it.
    chosen: bool,
}

/// The normal value of every setting seen so far.
pub type Normals = BTreeMap<String, Normal>;

#[derive(Debug, Clone, PartialEq)]
pub struct Alert {
    pub label: String,
    pub normal: Value,
    pub current: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    pub reading: Reading,
    pub normal: Value,
    pub worse: bool,
}

#[derive(Default)]
struct Episode {
    worse_since: Option<u64>,
    fine_since: Option<u64>,
    alerted: bool,
}

#[derive(Default)]
pub struct Watchdog {
    normals: Normals,
    episodes: HashMap<String, Episode>,
    current: Vec<Reading>,
    last_check: Option<u64>,
}

impl Watchdog {
    pub fn new(normals: Normals) -> Self {
        Self { normals, ..Self::default() }
    }

    pub fn normals(&self) -> &Normals {
        &self.normals
    }

    /// Takes the settings as they are now, and returns what's worth telling the person.
    /// `now_ms` counts from any fixed point.
    pub fn check(&mut self, now_ms: u64, readings: Vec<Reading>) -> Vec<Alert> {
        let slept = self.last_check.is_some_and(|last| now_ms.saturating_sub(last) > MAX_BREAK_MS);
        self.last_check = Some(now_ms);
        for (key, episode) in &mut self.episodes {
            // Nothing can be said about a display that's off, or Wi-Fi that's disconnected.
            if slept || !readings.iter().any(|r| r.key == *key) {
                episode.worse_since = None;
                episode.fine_since = None;
            }
        }
        let mut alerts = Vec::new();
        for reading in &readings {
            let new = Normal { value: reading.value, chosen: false };
            let normal = self.normals.entry(reading.key.clone()).or_insert(new);
            if reading.value.rank() > normal.value.rank() && !normal.chosen {
                *normal = new;
            }
            let episode = self.episodes.entry(reading.key.clone()).or_default();
            if reading.value.rank() < normal.value.rank() {
                episode.fine_since = None;
                let since = *episode.worse_since.get_or_insert(now_ms);
                if !episode.alerted && now_ms.saturating_sub(since) >= WAIT_MS {
                    episode.alerted = true;
                    alerts.push(Alert {
                        label: reading.label.clone(),
                        normal: normal.value,
                        current: reading.value,
                    });
                }
            } else {
                episode.worse_since = None;
                let since = *episode.fine_since.get_or_insert(now_ms);
                if now_ms.saturating_sub(since) >= REARM_MS {
                    episode.alerted = false;
                }
            }
        }
        self.current = readings;
        alerts
    }

    /// The settings as of the last check.
    pub fn status(&self) -> Vec<Status> {
        let status = self.current.iter().filter_map(|reading| {
            let normal = self.normals.get(&reading.key)?.value;
            let worse = reading.value.rank() < normal.rank();
            Some(Status { reading: reading.clone(), normal, worse })
        });
        status.collect()
    }

    /// Whether something the person was told about is still worse.
    pub fn alerting(&self) -> bool {
        let alerted = |key| self.episodes.get(key).is_some_and(|e| e.alerted);
        self.status().iter().any(|s| s.worse && alerted(&s.reading.key))
    }

    /// Makes a setting's current value its normal one. False if it isn't there now.
    pub fn accept(&mut self, key: &str) -> bool {
        let Some(reading) = self.current.iter().find(|r| r.key == key) else { return false };
        self.normals.insert(key.into(), Normal { value: reading.value, chosen: true });
        self.episodes.remove(key);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP_MS: u64 = 15_000;

    /// Checks one display at `hz` every 15 seconds for `ms`, and counts the alerts.
    fn run(dog: &mut Watchdog, now: &mut u64, ms: u64, hz: u32) -> usize {
        let mut alerts = 0;
        for _ in 0..ms / STEP_MS {
            *now += STEP_MS;
            alerts += dog.check(*now, vec![display(hz)]).len();
        }
        alerts
    }

    fn display(hz: u32) -> Reading {
        Reading { key: "display".into(), label: "M1".into(), value: Value::RefreshRate(hz) }
    }

    fn wifi(band: Band) -> Reading {
        Reading { key: "wifi".into(), label: "Wi-Fi".into(), value: Value::WifiBand(band) }
    }

    #[test]
    fn a_lasting_drop_alerts_once() {
        let (mut dog, mut now) = (Watchdog::default(), 0);
        assert_eq!(run(&mut dog, &mut now, 60_000, 144), 0);
        assert_eq!(run(&mut dog, &mut now, 60_000, 60), 0);
        assert!(!dog.alerting());
        assert_eq!(run(&mut dog, &mut now, 3_600_000, 60), 1);
        assert!(dog.alerting());
        run(&mut dog, &mut now, STEP_MS, 144);
        assert!(!dog.alerting());
    }

    #[test]
    fn a_blip_is_ignored() {
        let (mut dog, mut now) = (Watchdog::default(), 0);
        run(&mut dog, &mut now, 60_000, 144);
        for _ in 0..10 {
            assert_eq!(run(&mut dog, &mut now, 45_000, 60), 0);
            assert_eq!(run(&mut dog, &mut now, 15_000, 144), 0);
        }
    }

    #[test]
    fn going_back_and_forth_alerts_once() {
        let (mut dog, mut now) = (Watchdog::default(), 0);
        run(&mut dog, &mut now, 60_000, 144);
        let mut alerts = 0;
        for _ in 0..5 {
            alerts += run(&mut dog, &mut now, 300_000, 60);
            alerts += run(&mut dog, &mut now, 300_000, 144);
        }
        assert_eq!(alerts, 1);
        // After a good while at normal, it's news again.
        run(&mut dog, &mut now, 900_000, 144);
        assert_eq!(run(&mut dog, &mut now, 300_000, 60), 1);
    }

    #[test]
    fn sleep_is_not_waiting() {
        let (mut dog, mut now) = (Watchdog::default(), 0);
        run(&mut dog, &mut now, 60_000, 144);
        run(&mut dog, &mut now, STEP_MS, 60);
        now += 8 * 3_600_000;
        assert_eq!(run(&mut dog, &mut now, STEP_MS, 60), 0);
        assert_eq!(run(&mut dog, &mut now, 60_000, 60), 1);
    }

    #[test]
    fn a_better_value_becomes_normal_unless_one_was_chosen() {
        let (mut dog, mut now) = (Watchdog::default(), 0);
        run(&mut dog, &mut now, 60_000, 60);
        run(&mut dog, &mut now, 60_000, 144);
        assert_eq!(dog.status()[0].normal, Value::RefreshRate(144));
        assert_eq!(run(&mut dog, &mut now, 300_000, 60), 1);
        assert!(dog.accept("display"));
        assert!(!dog.alerting());
        run(&mut dog, &mut now, 60_000, 144);
        assert_eq!(dog.status()[0].normal, Value::RefreshRate(60));
        assert_eq!(run(&mut dog, &mut now, 300_000, 60), 0);
        assert!(!dog.accept("unplugged"));
    }

    #[test]
    fn only_2_4_ghz_is_worse() {
        let mut dog = Watchdog::default();
        dog.check(0, vec![wifi(Band::Ghz6)]);
        dog.check(STEP_MS, vec![wifi(Band::Ghz5)]);
        assert!(!dog.status()[0].worse);
        dog.check(2 * STEP_MS, vec![wifi(Band::Ghz2_4)]);
        assert!(dog.status()[0].worse);
        // Disconnected: nothing to say.
        dog.check(3 * STEP_MS, vec![]);
        assert_eq!(dog.status(), []);
    }

    #[test]
    fn cables_and_power() {
        let cable = |mbps| Wired { id: "a".into(), adapter: "A".into(), mbps };
        let readings = |mbps, mode| readings(&[], None, &[cable(mbps)], Some(mode));
        let mut dog = Watchdog::default();
        let mut worse = |now, mbps, mode| {
            dog.check(now, readings(mbps, mode));
            let status = dog.status();
            (status[0].worse, status[1].worse)
        };
        assert_eq!(worse(0, 2500, PowerMode::Performance), (false, false));
        assert_eq!(worse(STEP_MS, 100, PowerMode::Balanced), (true, false));
        assert_eq!(worse(2 * STEP_MS, 2500, PowerMode::Saving), (false, true));
        assert_eq!(Value::LinkSpeed(100).to_string(), "100 Mbps");
        assert_eq!(Value::LinkSpeed(1000).to_string(), "1 Gbps");
        assert_eq!(Value::LinkSpeed(2500).to_string(), "2.5 Gbps");
    }

    #[test]
    fn normals_are_remembered() {
        let mut dog = Watchdog::default();
        dog.check(0, vec![display(144), wifi(Band::Ghz5)]);
        let saved = serde_json::to_string(dog.normals()).unwrap();
        let mut dog = Watchdog::new(serde_json::from_str(&saved).unwrap());
        dog.check(0, vec![display(60), wifi(Band::Ghz2_4)]);
        assert!(dog.status().iter().all(|s| s.worse));
    }
}
