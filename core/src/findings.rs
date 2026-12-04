//! Says what probably made the PC feel slow, from a recording.
//!
//! The rules are simple on purpose, and each says what it saw. When none of them fits, that's
//! the answer: a wrong cause is worse than none.

use std::collections::HashMap;

use crate::{
    recording::{AppUse, Header, Recording, Tick},
    samplers::wifi::Band,
    watchdog::Value,
};

/// What to look at around "It's lagging now".
const BEFORE_MS: u64 = 30_000;
pub const AFTER_MS: u64 = 60_000;
/// Lag lasts a few seconds, so this many are enough when the person says it was lagging.
const SECONDS: usize = 3;
/// Without that, a recording is searched a minute at a time, and it takes more than a hiccup.
const SEARCH: usize = 60;
const SEARCH_SECONDS: usize = 6;
/// The longest ones, of what the search turns up.
const MOST: usize = 5;

const CPU_FULL: f32 = 0.9;
const GRAPHICS_FULL: f32 = 0.95;
/// With less than this share of memory left, Windows has to make room all the time.
const LITTLE_MEMORY: f32 = 0.08;
const MANY_PAGE_READS: u32 = 200;
/// An SSD takes well under 1 ms, and a hard disk 10 to 20.
const SLOW_DISK_MS: f32 = 40.0;
const MANY_INTERRUPTS: f32 = 0.4;
/// Windows normally lets ROCI continue within 20 ms.
const FROZEN_MS: u32 = 500;
const FULL_CORE: f32 = 0.8;
/// See `skips`.
const ENOUGH_FAST: u32 = 300;
const WEAK_LINK: f32 = 0.01;
const VERY_WEAK_LINK: f32 = 0.02;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    NotResponding,
    CpuFull,
    GraphicsFull,
    LowMemory,
    SlowDisk,
    Driver,
    MouseLink,
    Setting,
    Freeze,
    BusyApp,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
    pub cause: Cause,
    /// Rather than just possible.
    pub likely: bool,
    pub title: String,
    pub evidence: String,
    pub next: String,
}

/// A stretch of time when the PC was slow: someone said so, or it looks like it.
#[derive(Debug, Clone, PartialEq)]
pub struct Zone {
    pub from_ms: u64,
    pub to_ms: u64,
    /// When "It's lagging now" was pressed.
    pub mark_ms: Option<u64>,
    /// The most likely first. Empty when nothing stood out.
    pub findings: Vec<Finding>,
    /// How the PC was doing in general.
    pub summary: String,
}

/// The slow zones in a recording, in order. Where nobody said that it was lagging, only
/// likely causes count.
pub fn zones(recording: &Recording) -> Vec<Zone> {
    let Recording { header, ticks, marks } = recording;
    let mut zones: Vec<Zone> = marks
        .iter()
        .filter_map(|&mark| {
            let (from, to) = (mark.saturating_sub(BEFORE_MS), mark + AFTER_MS);
            // Ticks come a little late. One belongs where most of its second is.
            let start = ticks.partition_point(|t| t.ms <= from + 500);
            let end = ticks.partition_point(|t| t.ms <= to + 500);
            zone(header, &ticks[start..end], Some(mark), SECONDS)
        })
        .collect();

    // Minutes in a row with the same cause are one zone.
    let mut found: Vec<(Cause, usize, usize)> = Vec::new();
    for start in (0..ticks.len()).step_by(SEARCH) {
        let end = (start + SEARCH).min(ticks.len());
        let minute = &ticks[start..end];
        let marked =
            zones.iter().any(|z| minute[0].ms <= z.to_ms && z.from_ms <= ticks[end - 1].ms);
        let findings = find(header, minute, SEARCH_SECONDS);
        let Some(cause) = findings.iter().find(|f| f.likely && !marked).map(|f| f.cause) else {
            continue;
        };
        match found.last_mut() {
            Some((last, _, last_end)) if *last == cause && *last_end == start => *last_end = end,
            _ => found.push((cause, start, end)),
        }
    }
    found.sort_by_key(|(_, start, end)| std::cmp::Reverse(end - start));
    found.truncate(MOST);
    zones.extend(
        found
            .into_iter()
            .filter_map(|(_, start, end)| zone(header, &ticks[start..end], None, SEARCH_SECONDS)),
    );
    zones.sort_by_key(|z| z.from_ms);
    zones
}

fn zone(header: &Header, ticks: &[Tick], mark_ms: Option<u64>, needed: usize) -> Option<Zone> {
    Some(Zone {
        // A tick says when its second ended.
        from_ms: ticks.first()?.ms.saturating_sub(1000),
        to_ms: ticks.last()?.ms,
        mark_ms,
        findings: find(header, ticks, needed),
        summary: summary(header, ticks),
    })
}

/// What stands out, if it lasted for at least `needed` seconds.
fn find(header: &Header, ticks: &[Tick], needed: usize) -> Vec<Finding> {
    let mut findings = Vec::new();
    let total = ticks.len();
    let when = |test: &dyn Fn(&Tick) -> bool| -> Option<Vec<&Tick>> {
        let found: Vec<&Tick> = ticks.iter().filter(|&t| test(t)).collect();
        (found.len() >= needed).then_some(found)
    };

    // Windows waits 5 seconds before it says so, so any of it counts.
    let hung: Vec<&Tick> = ticks.iter().filter(|t| t.hung).collect();
    if let Some(last) = hung.last() {
        let app = last.front.as_deref().unwrap_or("The app in front");
        findings.push(Finding {
            cause: Cause::NotResponding,
            likely: true,
            title: format!("{app} stopped responding"),
            evidence: format!("It was in front, and stood still for {} s or more.", hung.len() + 5),
            next: "Give it a minute. If it stays like that, close it and open it again.".into(),
        });
    }

    let full = when(&|t| t.cpu >= CPU_FULL);
    if let Some(full) = &full {
        let top = top_app(full, |a| a.cores);
        let most = top.as_ref().map_or(String::new(), |(app, cores)| {
            format!(" {app} used the most: {cores:.1} of {} cores.", header.cores)
        });
        findings.push(Finding {
            cause: Cause::CpuFull,
            likely: true,
            title: "The CPU was full".into(),
            evidence: format!("It was over 90% for {} of {total} s.{most}", full.len()),
            next: match top {
                Some((app, _)) => format!("Close {app}, or wait until it's done."),
                None => "Close what you don't need.".into(),
            },
        });
    }

    if let Some(full) = when(&|t| t.gpu.is_some_and(|g| g >= GRAPHICS_FULL)) {
        let top = top_app(&full, |a| a.gpu).filter(|(_, share)| *share >= 0.05);
        let most = top.as_ref().map_or(String::new(), |(app, share)| {
            format!(" {app} used the most: {:.0}%.", share * 100.0)
        });
        // A game uses all it can get, and is supposed to.
        let in_front = |app: &str| full.iter().any(|t| t.front.as_deref() == Some(app));
        let expected = top.as_ref().is_some_and(|(app, _)| in_front(app));
        findings.push(Finding {
            cause: Cause::GraphicsFull,
            likely: !expected,
            title: "The GPU was full".into(),
            evidence: format!("It was over 95% for {} of {total} s.{most}", full.len()),
            next: match top {
                Some((app, _)) if expected => {
                    format!("If {app} isn't smooth, lower its graphics settings.")
                }
                Some((app, _)) => format!("Close {app}, or wait until it's done."),
                None => "Close what you don't need.".into(),
            },
        });
    }

    let little = header.memory_mb as f32 * LITTLE_MEMORY;
    if let Some(low) = when(&|t| (t.free_mb as f32) < little && t.page_reads >= MANY_PAGE_READS) {
        let least = low.iter().map(|t| t.free_mb).min().unwrap_or(0);
        let biggest = low.iter().filter_map(|t| t.biggest.as_ref()).max_by_key(|b| b.mb);
        let most = biggest
            .map_or(String::new(), |b| format!(" {} used the most: {}.", b.title, size(b.mb)));
        findings.push(Finding {
            cause: Cause::LowMemory,
            likely: true,
            title: "Memory ran out".into(),
            evidence: format!(
                "Only {} of {} was free, and programs had to wait for the disk to get their own \
                 memory back.{most}",
                size(least),
                size(header.memory_mb),
            ),
            next: match biggest {
                Some(b) => format!("Close some of it, starting with {}.", b.title),
                None => "Close what you don't need.".into(),
            },
        });
    }

    if let Some(slow) = when(&|t| t.disk_ms >= SLOW_DISK_MS) {
        let worst = slow.iter().map(|t| t.disk_ms).fold(0.0, f32::max);
        let top = top_app(&slow, |a| a.io_kb as f32 / 1024.0).filter(|(_, mb)| *mb >= 1.0);
        let most = top.as_ref().map_or(String::new(), |(app, mb)| {
            format!(" {app} was moving the most data: {mb:.0} MB/s.")
        });
        findings.push(Finding {
            cause: Cause::SlowDisk,
            likely: true,
            title: "A disk couldn't keep up".into(),
            evidence: format!(
                "For {} of {total} s, each read or write took {SLOW_DISK_MS:.0} ms or more, and \
                 up to {worst:.0} ms.{most}",
                slow.len(),
            ),
            next: match top {
                Some((app, _)) => format!("Pause {app}, or wait until it's done."),
                None => "If it happens often, check the disk's health.".into(),
            },
        });
    }

    if let Some(interrupted) = when(&|t| t.interrupts >= MANY_INTERRUPTS) {
        let share =
            interrupted.iter().map(|t| t.interrupts).sum::<f32>() / interrupted.len() as f32;
        findings.push(Finding {
            cause: Cause::Driver,
            likely: share >= 0.6,
            title: "A driver kept a CPU core busy".into(),
            evidence: format!(
                "For {} of {total} s, one core spent {:.0}% of its time on interrupts, which go \
                 before everything else.",
                interrupted.len(),
                share * 100.0,
            ),
            next: "Update the graphics, network and audio drivers. Unplugging USB devices one by \
                   one can show which it is."
                .into(),
        });
    }

    let (fast, skipped) = mouse(ticks);
    let rate = skipped as f32 / fast.max(1) as f32;
    if fast >= ENOUGH_FAST && rate >= WEAK_LINK {
        let band = ticks.iter().rev().find_map(|t| t.band);
        let on_2_4 = band == Some(Band::Ghz2_4);
        let also =
            if on_2_4 { " Wi-Fi was on 2.4 GHz, which most wireless mice use too." } else { "" };
        findings.push(Finding {
            cause: Cause::MouseLink,
            // With a full CPU, the reports may just have been handled late.
            likely: rate >= VERY_WEAK_LINK && full.is_none(),
            title: "The mouse's connection".into(),
            evidence: format!(
                "Reports went missing after {:.1}% of fast movements, when 0.1% is usual.{also}",
                rate * 100.0,
            ),
            next: if on_2_4 {
                "Move Wi-Fi to 5 GHz, or put the mouse's receiver closer to it.".into()
            } else {
                "Put the mouse's receiver closer to it, away from other USB devices. A wired \
                 mouse would rule this out."
                    .into()
            },
        });
    }

    for worse in &ticks.last().map(|t| t.worse.clone()).unwrap_or_default() {
        let (likely, next) = match worse.current {
            Value::RefreshRate(_) => {
                (true, "Change it back in Settings > System > Display > Advanced display.")
            }
            Value::WifiBand(_) => (false, "Reconnect to Wi-Fi, or make 5 GHz the preferred band."),
            Value::LinkSpeed(_) => (false, "Try another cable, or another port on the router."),
            Value::Power(_) => {
                (true, "Change it back in Settings > System > Power. It makes the CPU slower.")
            }
        };
        findings.push(Finding {
            cause: Cause::Setting,
            likely,
            title: format!("{} was at {}", worse.label, worse.current),
            evidence: format!("It's usually {}.", worse.normal),
            next: next.into(),
        });
    }

    let frozen = ticks.iter().map(|t| t.late_ms).max().unwrap_or(0);
    if frozen >= FROZEN_MS {
        findings.push(Finding {
            cause: Cause::Freeze,
            // A freeze is what it felt like. One of the others can be the reason for it.
            likely: !findings.iter().any(|f| f.likely),
            title: "Everything stood still for a moment".into(),
            evidence: format!(
                "Windows let ROCI continue {:.1} s late, so other programs probably waited too.",
                frozen as f32 / 1000.0,
            ),
            next: "If it happens often, update the graphics and storage drivers.".into(),
        });
    }

    if full.is_none() {
        findings.extend(busy_app(ticks));
    }
    findings.sort_by_key(|f| !f.likely);
    findings
}

/// An app in the background that kept a core busy nearly all the time.
fn busy_app(ticks: &[Tick]) -> Option<Finding> {
    let front = |title: &str| ticks.iter().any(|t| t.front.as_deref() == Some(title));
    let mut seconds: HashMap<&str, usize> = HashMap::new();
    for app in ticks.iter().flat_map(|t| &t.apps).filter(|a| a.cores >= FULL_CORE) {
        *seconds.entry(&app.title).or_default() += 1;
    }
    let long = |n: usize| n >= SECONDS && n * 10 >= ticks.len() * 8;
    let (app, _) =
        seconds.into_iter().filter(|&(t, n)| long(n) && !front(t)).max_by_key(|&(_, n)| n)?;
    Some(Finding {
        cause: Cause::BusyApp,
        likely: false,
        title: format!("{app} kept a CPU core busy"),
        evidence: "It did so nearly all the time, without being in front. The CPU as a whole had \
                   room left."
            .into(),
        next: format!("If you don't expect {app} to be busy, close it and open it again."),
    })
}

/// The app with the most of something over these seconds, and its average.
fn top_app(ticks: &[&Tick], amount: impl Fn(&AppUse) -> f32) -> Option<(String, f32)> {
    let mut totals: HashMap<&str, f32> = HashMap::new();
    for app in ticks.iter().flat_map(|t| &t.apps) {
        *totals.entry(&app.title).or_default() += amount(app);
    }
    let (app, total) = totals.into_iter().max_by(|a, b| a.1.total_cmp(&b.1))?;
    Some((app.into(), total / ticks.len() as f32))
}

/// Fast mouse reports, and how many were followed by a skip.
fn mouse(ticks: &[Tick]) -> (u32, u32) {
    ticks.iter().fold((0, 0), |(fast, skipped), t| (fast + t.fast, skipped + t.skipped))
}

fn size(mb: u32) -> String {
    format!("{:.1} GB", mb as f32 / 1024.0)
}

fn summary(header: &Header, ticks: &[Tick]) -> String {
    let average = ticks.iter().map(|t| t.cpu).sum::<f32>() / ticks.len().max(1) as f32;
    let most = ticks.iter().map(|t| t.cpu).fold(0.0, f32::max);
    let free = ticks.iter().map(|t| t.free_mb).min().unwrap_or(0);
    let disk = ticks.iter().map(|t| t.disk_ms).fold(0.0, f32::max);
    let gpu: Vec<f32> = ticks.iter().filter_map(|t| t.gpu).collect();
    let gpu = if gpu.is_empty() {
        String::new()
    } else {
        let average = gpu.iter().sum::<f32>() / gpu.len() as f32;
        let most = gpu.iter().copied().fold(0.0, f32::max);
        format!(" GPU {:.0}%, {:.0}% at most.", average * 100.0, most * 100.0)
    };
    let mouse = match mouse(ticks) {
        (fast, _) if fast < ENOUGH_FAST => "The mouse moved too little to judge.".into(),
        (fast, skipped) => {
            format!("Mouse reports missing: {:.1}%.", skipped as f32 / fast as f32 * 100.0)
        }
    };
    format!(
        "CPU {:.0}% on average, {:.0}% at most.{gpu} {} of {} memory free. Slowest disk: {disk:.0} ms \
         at most. {mouse}",
        average * 100.0,
        most * 100.0,
        size(free),
        size(header.memory_mb),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recording::{Biggest, Worse};

    const HEADER: Header = Header { version: 1, cores: 16, memory_mb: 32_768 };

    fn fine() -> Tick {
        Tick { cpu: 0.1, free_mb: 16_000, disk_ms: 0.2, fast: 20, ..Tick::default() }
    }

    fn app(title: &str, cores: f32, io_kb: u32) -> AppUse {
        AppUse { title: title.into(), cores, io_kb, gpu: 0.0 }
    }

    /// Some seconds of each, with a mark if it was lagging.
    fn record(parts: &[(usize, Tick)], marks: &[u64]) -> Vec<Zone> {
        let mut ticks: Vec<Tick> = Vec::new();
        for (seconds, tick) in parts {
            for _ in 0..*seconds {
                ticks.push(Tick { ms: (ticks.len() as u64 + 1) * 1000, ..tick.clone() });
            }
        }
        zones(&Recording { header: HEADER, ticks, marks: marks.to_vec() })
    }

    fn causes(zone: &Zone) -> Vec<(Cause, bool)> {
        zone.findings.iter().map(|f| (f.cause, f.likely)).collect()
    }

    /// The findings when a few seconds of a minute were like this.
    fn lagged(tick: Tick) -> Vec<Finding> {
        let zones = record(&[(50, fine()), (5, tick), (5, fine())], &[0]);
        assert_eq!(zones.len(), 1);
        zones.into_iter().next().unwrap().findings
    }

    #[test]
    fn nothing_stands_out() {
        let zones = record(&[(60, fine())], &[0]);
        assert_eq!(zones[0].findings, []);
        assert_eq!((zones[0].from_ms, zones[0].to_ms), (0, 60_000));
        assert!(
            zones[0].summary.starts_with("CPU 10% on average, 10% at most. 15.6 GB of 32.0 GB")
        );
        assert_eq!(record(&[(600, fine())], &[]), []);
        assert_eq!(record(&[], &[0]), []);
    }

    #[test]
    fn a_full_cpu() {
        let apps = vec![app("Compiler", 14.0, 0), app("Music", 0.1, 0)];
        let found = lagged(Tick { cpu: 0.98, apps, ..fine() });
        assert_eq!(found.len(), 1);
        assert_eq!(
            found[0].evidence,
            "It was over 90% for 5 of 60 s. Compiler used the most: 14.0 of 16 cores."
        );
    }

    #[test]
    fn a_full_graphics_card_is_expected_of_a_game() {
        let apps = vec![AppUse { gpu: 0.9, ..app("Game", 1.0, 0) }];
        let tick = Tick { gpu: Some(0.99), apps, ..fine() };
        let found = lagged(tick.clone());
        assert_eq!((found[0].cause, found[0].likely), (Cause::GraphicsFull, true));
        assert_eq!(found[0].evidence, "It was over 95% for 5 of 60 s. Game used the most: 90%.");
        let found = lagged(Tick { front: Some("Game".into()), ..tick });
        assert_eq!((found[0].cause, found[0].likely), (Cause::GraphicsFull, false));
    }

    #[test]
    fn low_memory_needs_the_disk_to_be_involved() {
        let low = Tick { free_mb: 900, ..fine() };
        assert_eq!(lagged(low.clone()), []);
        let biggest = Some(Biggest { title: "Browser".into(), mb: 20_480 });
        let found = lagged(Tick { page_reads: 3000, biggest, ..low });
        assert_eq!(found[0].cause, Cause::LowMemory);
        assert!(found[0].evidence.contains("0.9 GB of 32.0 GB"), "{}", found[0].evidence);
        assert!(found[0].evidence.ends_with("Browser used the most: 20.0 GB."));
    }

    #[test]
    fn a_slow_disk() {
        let apps = vec![app("Idle", 0.2, 0), app("Backup", 0.1, 51_200)];
        let found = lagged(Tick { disk_ms: 120.0, apps, ..fine() });
        assert_eq!(found[0].cause, Cause::SlowDisk);
        assert!(found[0].evidence.ends_with("Backup was moving the most data: 50 MB/s."));
    }

    #[test]
    fn a_weak_mouse_link() {
        let seconds = |skipped, band| {
            let tick = Tick { fast: 50, skipped, band: Some(band), ..fine() };
            record(&[(54, Tick { fast: 50, ..fine() }), (6, tick)], &[0]).remove(0)
        };
        // 6 of 3,000, then 36, then 72.
        assert_eq!(causes(&seconds(1, Band::Ghz5)), []);
        assert_eq!(causes(&seconds(6, Band::Ghz5)), [(Cause::MouseLink, false)]);
        let weak = seconds(12, Band::Ghz2_4);
        assert_eq!(causes(&weak), [(Cause::MouseLink, true)]);
        assert!(weak.findings[0].evidence.contains("2.4% of fast movements"));
        assert!(weak.findings[0].next.starts_with("Move Wi-Fi to 5 GHz"));

        // A few reports say nothing.
        let still = Tick { fast: 2, skipped: 1, ..fine() };
        assert_eq!(causes(&record(&[(60, still)], &[0])[0]), []);
        // A full CPU explains it just as well.
        let full = Tick { fast: 50, skipped: 2, cpu: 1.0, ..fine() };
        let zone = record(&[(60, full)], &[0]).remove(0);
        assert_eq!(causes(&zone), [(Cause::CpuFull, true), (Cause::MouseLink, false)]);
    }

    #[test]
    fn a_freeze_is_a_cause_only_without_another() {
        let frozen = Tick { late_ms: 1400, ..fine() };
        assert_eq!(causes(&record(&[(60, frozen.clone())], &[0])[0]), [(Cause::Freeze, true)]);
        let full = Tick { cpu: 1.0, ..frozen };
        let zone = record(&[(60, full)], &[0]).remove(0);
        assert_eq!(causes(&zone), [(Cause::CpuFull, true), (Cause::Freeze, false)]);
    }

    #[test]
    fn the_app_in_front() {
        let front = Some("Editor".to_string());
        let found = lagged(Tick { hung: true, front: front.clone(), ..fine() });
        assert_eq!(found[0].title, "Editor stopped responding");
        assert_eq!(found[0].evidence, "It was in front, and stood still for 10 s or more.");

        // Being busy only counts against an app that isn't in front.
        let busy = |title| Tick { apps: vec![app(title, 1.0, 0)], front: front.clone(), ..fine() };
        assert_eq!(causes(&record(&[(60, busy("Editor"))], &[0])[0]), []);
        assert_eq!(causes(&record(&[(60, busy("Sync"))], &[0])[0]), [(Cause::BusyApp, false)]);
    }

    #[test]
    fn settings_and_drivers() {
        let worse = vec![Worse {
            label: "M1".into(),
            current: Value::RefreshRate(60),
            normal: Value::RefreshRate(144),
        }];
        let tick = Tick { worse, interrupts: 0.5, ..fine() };
        let zone = record(&[(60, tick)], &[0]).remove(0);
        assert_eq!(causes(&zone), [(Cause::Setting, true), (Cause::Driver, false)]);
        assert_eq!(zone.findings[0].title, "M1 was at 60 Hz");
    }

    #[test]
    fn slow_zones_are_found_without_a_mark() {
        let full = Tick { cpu: 1.0, ..fine() };
        let parts = [(120, fine()), (150, full.clone()), (330, fine()), (3, full), (57, fine())];
        let zones = record(&parts, &[]);
        assert_eq!(zones.len(), 1, "3 seconds are just a hiccup");
        assert_eq!((zones[0].from_ms, zones[0].to_ms), (120_000, 300_000));
        assert_eq!(causes(&zones[0]), [(Cause::CpuFull, true)]);

        // Where it was marked, that zone is the one.
        let zones = record(&parts, &[200_000]);
        assert_eq!(zones.iter().filter(|z| z.mark_ms.is_some()).count(), 1);
        assert!(zones.iter().all(|z| z.mark_ms.is_some() || z.to_ms <= 170_000), "{zones:?}");
    }
}
