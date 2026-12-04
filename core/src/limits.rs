//! Notices when something is about to run out: space on the Windows drive, or the temporary
//! ports that connections need.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

const GB: u64 = 1 << 30;

/// Where something is between plenty and none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Fine,
    /// Neither. An alert stays, but none begins, so it doesn't come and go.
    Between,
    Low,
}

/// From how little free space on a drive is low: 10%, or 50 GB if that's less. A tenth of a
/// large drive is still plenty.
pub fn low_space(total: u64) -> u64 {
    (total / 10).min(50 * GB)
}

pub fn space(free: u64, total: u64) -> Level {
    let low = low_space(total);
    match free {
        _ if free < low => Level::Low,
        _ if free < low / 10 * 12 => Level::Between,
        _ => Level::Fine,
    }
}

/// Low is when over 80% are in use.
pub fn ports(used: usize, total: usize) -> Level {
    match used * 100 / total.max(1) {
        80.. => Level::Low,
        60.. => Level::Between,
        _ => Level::Fine,
    }
}

/// Something that's low, which the person has been told about.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Told {
    /// They've said they know.
    accepted: bool,
}

#[derive(Default)]
pub struct Limits {
    low: BTreeMap<String, Told>,
}

impl Limits {
    pub fn new(low: BTreeMap<String, Told>) -> Self {
        Self { low }
    }

    /// Worth saving, so a restart doesn't repeat an alert.
    pub fn low(&self) -> &BTreeMap<String, Told> {
        &self.low
    }

    /// True if the person should be told now.
    pub fn check(&mut self, key: &str, level: Level) -> bool {
        match level {
            Level::Fine => {
                self.low.remove(key);
                false
            }
            Level::Between => false,
            Level::Low => {
                let new = !self.low.contains_key(key);
                self.low.entry(key.into()).or_default();
                new
            }
        }
    }

    pub fn is_low(&self, key: &str) -> bool {
        self.low.contains_key(key)
    }

    /// Whether it's low and the person hasn't said they know.
    pub fn is_alerting(&self, key: &str) -> bool {
        self.low.get(key).is_some_and(|told| !told.accepted)
    }

    pub fn alerting(&self) -> bool {
        self.low.keys().any(|key| self.is_alerting(key))
    }

    /// False if it isn't low any more.
    pub fn accept(&mut self, key: &str) -> bool {
        self.low.get_mut(key).is_some_and(|told| {
            told.accepted = true;
            true
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels() {
        assert_eq!(space(20 * GB, 250 * GB), Level::Low);
        assert_eq!(space(28 * GB, 250 * GB), Level::Between);
        assert_eq!(space(40 * GB, 250 * GB), Level::Fine);
        // 5% of a large drive.
        assert_eq!(space(100 * GB, 2000 * GB), Level::Fine);
        assert_eq!(space(40 * GB, 2000 * GB), Level::Low);
        assert_eq!(ports(85, 16_384), Level::Fine);
        assert_eq!(ports(10_000, 16_384), Level::Between);
        assert_eq!(ports(13_200, 16_384), Level::Low);
    }

    #[test]
    fn tells_once_until_it_is_fine_again() {
        let mut limits = Limits::default();
        assert!(!limits.check("a", Level::Between));
        assert!(limits.check("a", Level::Low));
        assert!(limits.alerting());
        for level in [Level::Between, Level::Low] {
            assert!(!limits.check("a", level));
        }
        // Also after a restart.
        let saved = serde_json::to_string(limits.low()).unwrap();
        let mut limits = Limits::new(serde_json::from_str(&saved).unwrap());
        assert!(!limits.check("a", Level::Low));
        assert!(limits.accept("a") && !limits.alerting() && limits.is_low("a"));
        limits.check("a", Level::Fine);
        assert!(!limits.is_low("a") && !limits.accept("a"));
        assert!(limits.check("a", Level::Low));
    }
}
