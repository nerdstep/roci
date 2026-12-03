//! Follows the apps that keep a CPU core busy, and tells the ones that are probably stuck
//! from the ones the person is using.
//!
//! An app that got busy while it was in front, such as a game or a video export, was given
//! that work. One that got busy by itself in the background probably wasn't.

use std::collections::{BTreeMap, HashMap};

use crate::{
    process,
    samplers::{
        attention::Attention,
        processes::{Id, Sample},
    },
    services,
};

/// The cores' worth of CPU time that counts as a full core. A stuck thread uses all of one.
const FULL: f64 = 0.8;
/// A busy stretch ends when the app stays below this for `QUIET_MS`. Lower than `FULL`, so a
/// game that slows down in the background is still in the stretch it was played in.
const QUIET: f64 = 0.4;
const QUIET_MS: u64 = 60_000;
/// How long an app has to be busy before it's worth listing.
const LIST_MS: u64 = 60_000;
/// How long it has to use a full core, without a break, before it's probably stuck.
const STUCK_MS: u64 = 10 * 60_000;
/// Being in front this long before getting busy counts too, for work that was started just
/// before switching away.
const FRONT_BEFORE_MS: u64 = 60_000;
/// After an alert, the app has to be out of trouble this long before another.
const REARM_MS: u64 = 60 * 60_000;
/// Someone who used the mouse or keyboard this recently is there to see an alert.
const PRESENT_MS: u64 = 30_000;
/// A longer break between checks means the PC slept. That time counts for nothing.
const MAX_BREAK_MS: u64 = 90_000;

#[derive(Debug, Clone, PartialEq)]
pub struct App {
    /// What "ignore" goes by, the same each time the app runs.
    pub key: String,
    /// What to call it.
    pub title: String,
}

/// What a process is. A script's name is part of it, since ignoring one script shouldn't
/// ignore everything that runs on Node.
pub fn identify(sample: &Sample) -> App {
    let name = &sample.name;
    if services::is_tool(name) {
        let label = process::command_line(sample.id).and_then(|c| services::label(&c));
        if let Some(label) = label {
            return App { key: format!("{name} {label}"), title: format!("{label} ({name})") };
        }
    }
    let title = process::description(sample.id).unwrap_or_else(|| name.clone());
    App { key: name.clone(), title }
}

/// The ignored apps' titles, by key.
pub type Ignored = BTreeMap<String, String>;

#[derive(Debug, Clone, PartialEq)]
pub struct Alert {
    pub app: App,
    pub cores: f64,
    /// How long it has used a full core.
    pub ms: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    pub id: Id,
    pub app: App,
    /// The cores' worth of CPU time it used between the last two checks.
    pub cores: f64,
    /// How long it has been busy.
    pub ms: u64,
    pub stuck: bool,
}

struct Stretch {
    since: u64,
    /// Since when it has used a full core without a break.
    full_since: Option<u64>,
    quiet_since: Option<u64>,
    /// It was in front during the stretch, or just before.
    used: bool,
    /// The person knows.
    told: bool,
    cores: f64,
    /// Only looked up once it's worth listing, since most stretches are short.
    app: Option<App>,
}

impl Stretch {
    fn full_ms(&self, now: u64) -> u64 {
        self.full_since.map_or(0, |since| now - since)
    }

    fn stuck(&self, now: u64) -> bool {
        !self.used && self.full_ms(now) >= STUCK_MS
    }
}

#[derive(Default)]
pub struct Busy {
    ignored: Ignored,
    /// Time spent watching (ms), without sleep. Everything below is measured in it.
    now: u64,
    last_check: Option<u64>,
    /// CPU time per process at the last check.
    cpu: HashMap<Id, i64>,
    stretches: HashMap<Id, Stretch>,
    /// When an app was last in front, by process name: a browser's tabs and its window are
    /// different processes.
    front: HashMap<String, u64>,
    /// When an app the person was told about was last in trouble, by key.
    told: HashMap<String, u64>,
}

impl Busy {
    pub fn new(ignored: Ignored) -> Self {
        Self { ignored, ..Self::default() }
    }

    pub fn ignored(&self) -> &Ignored {
        &self.ignored
    }

    /// Takes what's running now, and returns what's worth telling the person. `clock_ms`
    /// counts from any fixed point. `identify` is the function above, except in tests.
    pub fn check(
        &mut self,
        clock_ms: u64,
        running: &[Sample],
        attention: &Attention,
        identify: impl Fn(&Sample) -> App,
    ) -> Vec<Alert> {
        let elapsed = clock_ms.saturating_sub(self.last_check.replace(clock_ms).unwrap_or(0));
        let before = std::mem::replace(
            &mut self.cpu,
            // Process 0 is the time nothing ran.
            running.iter().filter(|s| s.id.pid != 0).map(|s| (s.id, s.cpu)).collect(),
        );
        self.stretches.retain(|id, _| self.cpu.contains_key(id));
        if elapsed == 0 || elapsed > MAX_BREAK_MS {
            return Vec::new();
        }
        let start = self.now;
        self.now += elapsed;
        let now = self.now;

        if let Some(front) = running.iter().find(|s| Some(s.id.pid) == attention.front) {
            self.front.insert(front.name.clone(), now);
        }
        self.told.retain(|_, &mut at| now - at < REARM_MS);

        let mut alerts = Vec::new();
        for sample in running {
            let Some(before) = before.get(&sample.id) else { continue };
            // CPU time is in 100 ns units.
            let cores = (sample.cpu - before) as f64 / (elapsed * 10_000) as f64;
            if cores >= FULL {
                self.stretches.entry(sample.id).or_insert(Stretch {
                    since: start,
                    full_since: None,
                    quiet_since: None,
                    used: false,
                    told: false,
                    cores,
                    app: None,
                });
            }
            let Some(stretch) = self.stretches.get_mut(&sample.id) else { continue };
            stretch.cores = cores;
            if cores >= FULL {
                stretch.full_since.get_or_insert(start);
            } else {
                stretch.full_since = None;
            }
            if cores >= QUIET {
                stretch.quiet_since = None;
            } else if now - *stretch.quiet_since.get_or_insert(start) >= QUIET_MS {
                self.stretches.remove(&sample.id);
                continue;
            }
            stretch.used |= self
                .front
                .get(&sample.name)
                .is_some_and(|&at| at + FRONT_BEFORE_MS >= stretch.since);
            if now - stretch.since < LIST_MS {
                continue;
            }

            let (stuck, ms) = (stretch.stuck(now), stretch.full_ms(now));
            let app = stretch.app.get_or_insert_with(|| identify(sample));
            if self.ignored.contains_key(&app.key) {
                continue;
            }
            // An alert nobody's there to see can wait, and may not be needed by then.
            if stuck && !stretch.told && attention.idle_ms < PRESENT_MS {
                stretch.told = true;
                if !self.told.contains_key(&app.key) {
                    alerts.push(Alert { app: app.clone(), cores, ms });
                }
            }
            if stretch.told {
                self.told.insert(app.key.clone(), now);
            }
        }
        alerts
    }

    /// The apps that have been busy for a while as of the last check, longest first.
    pub fn status(&self) -> Vec<Status> {
        let mut status: Vec<Status> = self
            .stretches
            .iter()
            .filter_map(|(&id, s)| {
                let app = s.app.clone()?;
                let stuck = s.stuck(self.now) && !self.ignored.contains_key(&app.key);
                Some(Status { id, app, cores: s.cores, ms: self.now - s.since, stuck })
            })
            .collect();
        status.sort_by_key(|s| (std::cmp::Reverse(s.ms), s.id.created, s.id.pid));
        status
    }

    /// Whether something the person was told about is still going on.
    pub fn alerting(&self) -> bool {
        let ignored = |app: &App| self.ignored.contains_key(&app.key);
        self.stretches.values().any(|s| s.told && s.app.as_ref().is_some_and(|a| !ignored(a)))
    }

    /// Stops alerts about an app that's busy now. False if it isn't any more.
    pub fn ignore(&mut self, key: &str) -> bool {
        let app = self.stretches.values().filter_map(|s| s.app.as_ref()).find(|a| a.key == key);
        let Some(app) = app else { return false };
        self.ignored.insert(app.key.clone(), app.title.clone());
        true
    }

    pub fn stop_ignoring(&mut self, key: &str) {
        self.ignored.remove(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP_MS: u64 = 15_000;
    const MINUTE: u64 = 60_000;
    const APP: u32 = 10;
    const OTHER: u32 = 20;

    /// A PC with one app that can get busy, and another that the person uses.
    #[derive(Default)]
    struct Pc {
        busy: Busy,
        clock: u64,
        cpu: i64,
        /// Changes when the app is restarted.
        created: i64,
        idle_ms: u64,
    }

    impl Pc {
        /// Lets time pass with the app using `cores` and process `front` in front. Returns
        /// the number of alerts.
        fn run(&mut self, ms: u64, cores: f64, front: u32) -> usize {
            let mut alerts = 0;
            for _ in 0..ms / STEP_MS {
                self.clock += STEP_MS;
                self.cpu += (cores * (STEP_MS * 10_000) as f64) as i64;
                alerts += self.check(front);
            }
            alerts
        }

        fn check(&mut self, front: u32) -> usize {
            let sample = |pid, created, name: &str, cpu| {
                let id = Id { pid, created };
                Sample {
                    id,
                    parent_pid: 1,
                    name: name.into(),
                    cpu,
                    private_bytes: 0,
                    io_bytes: 0,
                    page_reads: 0,
                }
            };
            let running = [
                // The idle process, which is always "busy".
                sample(0, 0, "", self.clock as i64 * 100_000),
                sample(APP, self.created, "app", self.cpu),
                sample(OTHER, 0, "other", 0),
            ];
            let attention = Attention { front: Some(front), hung: false, idle_ms: self.idle_ms };
            let identify = |s: &Sample| App { key: s.name.clone(), title: s.name.to_uppercase() };
            self.busy.check(self.clock, &running, &attention, identify).len()
        }
    }

    #[test]
    fn an_app_stuck_in_the_background_alerts_once() {
        let mut pc = Pc::default();
        assert_eq!(pc.run(5 * MINUTE, 0.1, OTHER), 0);
        assert_eq!(pc.busy.status(), []);
        assert_eq!(pc.run(9 * MINUTE, 1.0, OTHER), 0);
        assert!(!pc.busy.alerting());
        assert_eq!(pc.run(180 * MINUTE, 1.0, OTHER), 1);
        assert!(pc.busy.alerting());
        let status = &pc.busy.status()[0];
        assert_eq!(
            (status.app.title.as_str(), status.ms, status.stuck),
            ("APP", 189 * MINUTE, true)
        );
        assert!((status.cores - 1.0).abs() < 0.01);
        pc.run(2 * MINUTE, 0.0, OTHER);
        assert!(!pc.busy.alerting());
        assert_eq!(pc.busy.status(), []);
    }

    #[test]
    fn a_game_left_running_is_only_listed() {
        let mut pc = Pc::default();
        pc.run(30 * MINUTE, 3.0, APP);
        // Left in front, then in the background, where it slows down for a while.
        pc.idle_ms = MINUTE;
        assert_eq!(pc.run(60 * MINUTE, 3.0, APP), 0);
        pc.idle_ms = 0;
        assert_eq!(pc.run(60 * MINUTE, 1.0, OTHER), 0);
        assert_eq!(pc.run(20 * MINUTE, 0.5, OTHER), 0);
        assert_eq!(pc.run(60 * MINUTE, 1.0, OTHER), 0);
        assert!(!pc.busy.alerting());
        assert!(!pc.busy.status()[0].stuck);
    }

    #[test]
    fn work_started_just_before_switching_away_is_expected() {
        let mut pc = Pc::default();
        pc.run(5 * MINUTE, 0.1, APP);
        pc.run(30_000, 0.1, OTHER);
        assert_eq!(pc.run(60 * MINUTE, 4.0, OTHER), 0);
    }

    #[test]
    fn an_app_used_earlier_can_still_get_stuck() {
        let mut pc = Pc::default();
        pc.run(5 * MINUTE, 1.0, APP);
        pc.run(5 * MINUTE, 0.0, OTHER);
        assert_eq!(pc.run(11 * MINUTE, 1.0, OTHER), 1);
    }

    #[test]
    fn bursts_are_not_stuck() {
        let mut pc = Pc::default();
        for _ in 0..20 {
            assert_eq!(pc.run(8 * MINUTE, 1.0, OTHER), 0);
            assert_eq!(pc.run(STEP_MS, 0.5, OTHER), 0);
        }
    }

    #[test]
    fn an_alert_waits_until_someone_is_there() {
        let mut pc = Pc { idle_ms: 5 * MINUTE, ..Pc::default() };
        assert_eq!(pc.run(60 * MINUTE, 1.0, OTHER), 0);
        assert!(!pc.busy.alerting());
        pc.idle_ms = 0;
        assert_eq!(pc.run(STEP_MS, 1.0, OTHER), 1);
    }

    #[test]
    fn restarting_a_stuck_app_is_not_news_for_an_hour() {
        let mut pc = Pc::default();
        pc.run(MINUTE, 0.0, OTHER);
        assert_eq!(pc.run(11 * MINUTE, 1.0, OTHER), 1);
        (pc.created, pc.cpu) = (1, 0);
        assert_eq!(pc.run(11 * MINUTE, 1.0, OTHER), 0);
        assert!(pc.busy.alerting(), "the dot comes back without a second notification");
        pc.run(70 * MINUTE, 0.0, OTHER);
        assert_eq!(pc.run(11 * MINUTE, 1.0, OTHER), 1);
    }

    #[test]
    fn sleep_counts_for_nothing() {
        let mut pc = Pc::default();
        pc.run(MINUTE, 0.0, OTHER);
        pc.run(5 * MINUTE, 1.0, OTHER);
        pc.clock += 8 * 60 * MINUTE;
        assert_eq!(pc.check(OTHER), 0);
        assert_eq!(pc.run(4 * MINUTE, 1.0, OTHER), 0);
        assert_eq!(pc.run(2 * MINUTE, 1.0, OTHER), 1);

        // A game is still the one that was being played before.
        let mut pc = Pc::default();
        pc.run(5 * MINUTE, 1.0, APP);
        pc.clock += 8 * 60 * MINUTE;
        pc.check(OTHER);
        assert_eq!(pc.run(60 * MINUTE, 1.0, OTHER), 0);
    }

    #[test]
    fn an_ignored_app_stays_quiet() {
        let mut pc = Pc::default();
        assert!(!pc.busy.ignore("app"));
        assert_eq!(pc.run(12 * MINUTE, 1.0, OTHER), 1);
        assert!(pc.busy.ignore("app"));
        assert!(!pc.busy.alerting());
        assert!(!pc.busy.status()[0].stuck);

        let mut pc = Pc { busy: Busy::new(pc.busy.ignored().clone()), ..Pc::default() };
        assert_eq!(pc.run(60 * MINUTE, 1.0, OTHER), 0);
        pc.busy.stop_ignoring("app");
        assert_eq!(pc.run(STEP_MS, 1.0, OTHER), 1);
    }
}
