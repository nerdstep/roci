//! Notices when a drive's own report gets worrying. Drives don't get better, so each problem
//! is worth telling about once, for good.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::samplers::health::{Drive, Report};

/// Percent of its rated life. Drives often last longer, but it's time to think of a new one.
const WORN: u8 = 90;
/// Percent above what the drive itself calls too little.
const LOW_SPARE: u8 = 5;
/// The warning about being too hot. It goes away again, and isn't damage.
const HOT: u8 = 2;
const READ_ONLY: u8 = 8;

/// What's wrong with a drive.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Problems {
    warnings: u8,
    errors: u64,
    worn: bool,
    low_spare: bool,
}

impl Problems {
    fn of(report: &Report) -> Self {
        Self {
            warnings: report.warnings & !HOT,
            errors: report.errors,
            worn: report.worn >= WORN,
            low_spare: report.spare <= report.least_spare.saturating_add(LOW_SPARE),
        }
    }

    fn any(self) -> bool {
        self != Self::default()
    }

    /// Whether there's something in it that `known` doesn't have.
    fn beyond(self, known: Self) -> bool {
        self.warnings & !known.warnings != 0
            || self.errors > known.errors
            || (self.worn && !known.worn)
            || (self.low_spare && !known.low_spare)
    }

    fn and(self, other: Self) -> Self {
        Self {
            warnings: self.warnings | other.warnings,
            errors: self.errors.max(other.errors),
            worn: self.worn || other.worn,
            low_spare: self.low_spare || other.low_spare,
        }
    }

    /// What's wrong, then what to do. Empty when nothing is.
    fn describe(self, report: &Report) -> Vec<String> {
        if !self.any() {
            return Vec::new();
        }
        let mut text = Vec::new();
        if self.warnings & READ_ONLY != 0 {
            text.push("It can no longer save files.".into());
        } else if self.warnings != 0 {
            text.push("It reports that it’s failing.".into());
        }
        if self.errors > 0 {
            let times = if self.errors == 1 { "once" } else { &format!("{} times", self.errors) };
            text.push(format!("It has lost or damaged data {times}."));
        }
        if self.worn {
            text.push(format!("It’s {}% worn.", report.worn));
        }
        if self.low_spare {
            text.push(format!("Only {}% of its spare capacity is left.", report.spare));
        }
        let failing = self.warnings != 0 || self.errors > 0;
        text.push(if failing {
            "Back up your files now.".into()
        } else {
            "Keep your files backed up, and plan to replace it.".into()
        });
        text
    }
}

/// What the person has been told about a drive, and what they've said they know.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Known {
    told: Problems,
    accepted: Problems,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Alert {
    pub name: String,
    pub problems: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    pub drive: Drive,
    /// Empty when it's healthy, or doesn't say.
    pub problems: Vec<String>,
    /// There's one the person hasn't said they know.
    pub alerting: bool,
}

#[derive(Default)]
pub struct DiskWatch {
    /// By the drive's ID.
    known: BTreeMap<String, Known>,
    drives: Vec<Drive>,
}

impl DiskWatch {
    pub fn new(known: BTreeMap<String, Known>) -> Self {
        Self { known, drives: Vec::new() }
    }

    /// Worth saving.
    pub fn known(&self) -> &BTreeMap<String, Known> {
        &self.known
    }

    /// Takes the drives as they are now, and returns what's worth telling the person.
    pub fn check(&mut self, drives: Vec<Drive>) -> Vec<Alert> {
        let mut alerts = Vec::new();
        for drive in &drives {
            let Some(report) = &drive.report else { continue };
            let now = Problems::of(report);
            let told = self.known.get(&drive.id).map(|k| k.told).unwrap_or_default();
            if now.beyond(told) {
                self.known.entry(drive.id.clone()).or_default().told = told.and(now);
                alerts.push(Alert { name: drive.name.clone(), problems: now.describe(report) });
            }
        }
        self.drives = drives;
        alerts
    }

    /// The drives as of the last check.
    pub fn status(&self) -> Vec<Status> {
        let status = self.drives.iter().map(|drive| {
            let (problems, alerting) = match &drive.report {
                Some(report) => {
                    let now = Problems::of(report);
                    let known = self.known.get(&drive.id).map(|k| k.accepted).unwrap_or_default();
                    (now.describe(report), now.beyond(known))
                }
                None => (Vec::new(), false),
            };
            Status { drive: drive.clone(), problems, alerting }
        });
        status.collect()
    }

    pub fn alerting(&self) -> bool {
        self.status().iter().any(|s| s.alerting)
    }

    /// The person knows about a drive's problems. False if it isn't there now.
    pub fn accept(&mut self, id: &str) -> bool {
        let drive = self.drives.iter().find(|d| d.id == id);
        let Some(report) = drive.and_then(|d| d.report) else { return false };
        let known = self.known.entry(id.into()).or_default();
        known.accepted = known.accepted.and(Problems::of(&report));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEALTHY: Report = Report {
        warnings: 0,
        celsius: 44,
        spare: 100,
        least_spare: 10,
        worn: 1,
        bytes_written: 0,
        errors: 0,
    };

    fn drive(report: Report) -> Vec<Drive> {
        vec![Drive { id: "a".into(), name: "A".into(), spins: None, report: Some(report) }]
    }

    #[test]
    fn each_problem_is_told_once() {
        let mut watch = DiskWatch::default();
        assert_eq!(watch.check(drive(HEALTHY)), []);
        assert_eq!(watch.status()[0].problems, [] as [&str; 0]);

        let errors = Report { errors: 2, ..HEALTHY };
        let alerts = watch.check(drive(errors));
        assert_eq!(
            alerts[0].problems,
            ["It has lost or damaged data 2 times.", "Back up your files now."]
        );
        assert_eq!(watch.check(drive(errors)), []);
        // Also after a restart.
        let saved = serde_json::to_string(watch.known()).unwrap();
        let mut watch = DiskWatch::new(serde_json::from_str(&saved).unwrap());
        assert_eq!(watch.check(drive(errors)), []);
        assert!(watch.alerting());
        assert_eq!(watch.check(drive(Report { errors: 3, ..HEALTHY })).len(), 1);
        assert_eq!(watch.check(drive(Report { errors: 3, worn: 90, ..HEALTHY })).len(), 1);
    }

    #[test]
    fn what_the_person_knows_stays_quiet() {
        let mut watch = DiskWatch::default();
        assert!(!watch.accept("a"));
        let worn = Report { worn: 95, ..HEALTHY };
        watch.check(drive(worn));
        assert!(watch.alerting() && watch.accept("a"));
        assert!(!watch.alerting());
        assert_eq!(watch.status()[0].problems[0], "It’s 95% worn.");
        watch.check(drive(Report { warnings: 4, ..worn }));
        assert!(watch.alerting());
    }

    #[test]
    fn limits() {
        let problems = |report| Problems::of(&report).describe(&report);
        assert_eq!(problems(Report { warnings: HOT, worn: 89, spare: 16, ..HEALTHY }).len(), 0);
        assert_eq!(
            problems(Report { spare: 15, ..HEALTHY }),
            [
                "Only 15% of its spare capacity is left.",
                "Keep your files backed up, and plan to replace it."
            ]
        );
        assert_eq!(
            problems(Report { warnings: READ_ONLY | 4, errors: 1, ..HEALTHY }),
            [
                "It can no longer save files.",
                "It has lost or damaged data once.",
                "Back up your files now."
            ]
        );
    }

    #[test]
    fn a_drive_without_a_report_says_nothing() {
        let mut watch = DiskWatch::default();
        let drives = vec![Drive { id: "b".into(), name: "B".into(), spins: None, report: None }];
        assert_eq!(watch.check(drives), []);
        assert!(!watch.alerting() && !watch.accept("b"));
    }
}
