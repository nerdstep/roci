//! Makes a recording: takes a sample every second, until it's stopped or long enough.

use std::{
    collections::HashMap,
    sync::mpsc::{Receiver, RecvTimeoutError},
    time::{Duration, Instant},
};

use anyhow::Result;

use crate::{
    busy::{self, App},
    findings::AFTER_MS,
    recording::{AppUse, Biggest, Header, Tick, Worse, Writer},
    samplers::{
        attention,
        mouse::{self, Mouse},
        processes::{self, Id, Sample},
        system::{self, Core, DiskUse, Disks, Network},
        wifi::{self, Band},
    },
    services,
    skips::Skips,
};

/// The Wi-Fi band hardly changes, and reading it takes longer than the rest.
const WIFI_EVERY_MS: u64 = 15_000;
/// Less isn't worth saving.
const MIN_CORES: f32 = 0.05;
const MIN_IO_KB: u32 = 1024;
/// How many apps to save: the busiest, then those that read and write the most.
const BY_CPU: usize = 5;
const BY_IO: usize = 2;
/// A disk with fewer operations in a second says little about how slow it is.
const MIN_OPERATIONS: u32 = 10;

const EVERY: Duration = Duration::from_secs(1);

pub enum Command {
    /// "It's lagging now".
    Mark,
    Stop,
}

pub enum Event {
    Progress {
        ms: u64,
    },
    /// "It's lagging now" was pressed, and there's enough after it to say something.
    Marked {
        ms: u64,
    },
}

/// Records until it's told to stop or has lasted `limit_ms`. `worse` says which settings are
/// worse than usual.
pub fn run(
    mut recorder: Recorder,
    writer: &mut Writer,
    commands: &Receiver<Command>,
    limit_ms: u64,
    worse: impl Fn() -> Vec<Worse>,
    mut event: impl FnMut(Event),
) -> Result<()> {
    let mut mark = None;
    let mut next = Instant::now();
    loop {
        next = (next + EVERY).max(Instant::now());
        let (late_ms, stop) = loop {
            let (before, awake, wait) = (Instant::now(), system::awake_ms(), next);
            let wait = wait.saturating_duration_since(before);
            match commands.recv_timeout(wait) {
                // One is enough for the next minute.
                Ok(Command::Mark) if mark.is_none() => {
                    let ms = recorder.ms();
                    writer.mark(ms)?;
                    mark = Some(ms);
                }
                Ok(Command::Mark) => {}
                Ok(Command::Stop) | Err(RecvTimeoutError::Disconnected) => break (0, true),
                Err(RecvTimeoutError::Timeout) => {
                    let awake = system::awake_ms().saturating_sub(awake);
                    // Waking up from sleep is slow too, but that's no freeze.
                    let slept = before.elapsed().as_millis() as u64 > awake + 1000;
                    let late = awake.saturating_sub(wait.as_millis() as u64);
                    break (if slept { 0 } else { late as u32 }, false);
                }
            }
        };
        let tick = recorder.tick(late_ms, worse())?;
        let ms = tick.ms;
        writer.tick(tick)?;
        event(Event::Progress { ms });
        let stop = stop || ms >= limit_ms;
        if let Some(at) = mark.take_if(|at| stop || ms >= *at + AFTER_MS) {
            event(Event::Marked { ms: at });
        }
        if stop {
            return Ok(());
        }
    }
}

/// Everything that only goes up.
struct Counters {
    at: u64,
    cores: Vec<Core>,
    disks: Vec<DiskUse>,
    network: Network,
    processes: HashMap<Id, Sample>,
}

pub struct Recorder {
    started: u64,
    memory_total: u64,
    disks: Disks,
    /// `None` if Windows wouldn't say. The rest is still worth recording.
    mouse: Option<Mouse>,
    mouse_since: Instant,
    skips: HashMap<usize, Skips>,
    last: Counters,
    band: Option<Band>,
    band_at: Option<u64>,
    front: Option<String>,
    apps: HashMap<Id, App>,
}

impl Recorder {
    pub fn start() -> Result<Self> {
        let disks = Disks::open();
        let mouse = mouse::watch().inspect_err(|e| eprintln!("no mouse timing: {e:#}")).ok();
        let last = Counters::read(&disks)?;
        Ok(Self {
            started: last.at,
            memory_total: system::memory()?.total,
            disks,
            mouse,
            mouse_since: Instant::now(),
            skips: HashMap::new(),
            last,
            band: None,
            band_at: None,
            front: None,
            apps: HashMap::new(),
        })
    }

    pub fn header(&self) -> Header {
        Header {
            version: 1,
            cores: self.last.cores.len() as u32,
            memory_mb: (self.memory_total >> 20) as u32,
        }
    }

    /// Time since the start, without sleep.
    pub fn ms(&self) -> u64 {
        system::awake_ms().saturating_sub(self.started)
    }

    /// What happened since the last one. The caller knows how late it is, and which settings
    /// are worse than usual.
    pub fn tick(&mut self, late_ms: u32, worse: Vec<Worse>) -> Result<Tick> {
        let now = Counters::read(&self.disks)?;
        let last = std::mem::replace(&mut self.last, now);
        let now = &self.last;
        let seconds = (now.at.saturating_sub(last.at).max(1)) as f64 / 1000.0;
        let per_second = |n: f64| n / seconds;

        let (cpu, interrupts) = cpu(&last.cores, &now.cores);
        let (disk_ms, disk_bytes) = disk(&last.disks, &now.disks);
        let network = |now: u64, last: u64| {
            // An adapter that was unplugged takes its count along.
            (per_second(now.saturating_sub(last) as f64) / 1024.0) as u32
        };
        let memory = system::memory()?;
        let page_reads: u32 = now
            .processes
            .iter()
            .filter_map(|(id, s)| {
                Some(s.page_reads.wrapping_sub(last.processes.get(id)?.page_reads))
            })
            .sum();

        let mut tick = Tick {
            ms: now.at.saturating_sub(self.started),
            late_ms,
            cpu,
            interrupts,
            free_mb: (memory.free >> 20) as u32,
            page_reads: per_second(page_reads.into()) as u32,
            disk_ms,
            disk_kb: (per_second(disk_bytes as f64) / 1024.0) as u32,
            received_kb: network(now.network.received, last.network.received),
            sent_kb: network(now.network.sent, last.network.sent),
            worse,
            ..Tick::default()
        };

        self.apps.retain(|id, _| now.processes.contains_key(id));
        let identify = |apps: &mut HashMap<Id, App>, s: &Sample| {
            apps.entry(s.id).or_insert_with(|| busy::identify(s)).clone()
        };
        tick.apps = top(now.processes.values().filter_map(|s| {
            let before = last.processes.get(&s.id)?;
            let cores = per_second((s.cpu - before.cpu) as f64 / 1e7) as f32;
            let io = s.io_bytes.saturating_sub(before.io_bytes);
            let io_kb = (per_second(io as f64) / 1024.0) as u32;
            // Process 0 is the time nothing ran.
            let worth_it = s.id.pid != 0 && (cores >= MIN_CORES || io_kb >= MIN_IO_KB);
            worth_it.then(|| (identify(&mut self.apps, s), cores, io_kb))
        }));
        if memory.free < memory.total / 8 {
            tick.biggest = biggest(now.processes.values()).map(|(s, bytes)| {
                let title = if services::is_tool(&s.name) {
                    s.name.clone() // many scripts, so not the name of one
                } else {
                    identify(&mut self.apps, s).title
                };
                Biggest { title, mb: (bytes >> 20) as u32 }
            });
        }

        let attention = attention::sample();
        // Windows puts a stand-in over a window that doesn't respond. Then it's still the
        // app that was in front before.
        if !attention.hung || attention.front.is_some() {
            let front = now.processes.values().find(|s| Some(s.id.pid) == attention.front);
            self.front = front.map(|s| identify(&mut self.apps, s).title);
        }
        tick.front = self.front.clone();
        tick.hung = attention.hung;

        if let Some(mouse) = &self.mouse {
            for motion in mouse.motions.try_iter() {
                let us = motion.at.saturating_duration_since(self.mouse_since).as_micros() as u64;
                let skips = self.skips.entry(motion.device).or_default();
                let fast = skips.fast;
                let skipped = skips.push(us, motion.dx, motion.dy);
                tick.fast += (skips.fast - fast) as u32;
                tick.skipped += u32::from(skipped);
            }
        }
        if self.band_at.is_none_or(|at| tick.ms - at >= WIFI_EVERY_MS) {
            self.band_at = Some(tick.ms);
            self.band = wifi::sample().ok().flatten().and_then(|w| w.band);
        }
        tick.band = self.band;
        Ok(tick)
    }
}

impl Counters {
    fn read(disks: &Disks) -> Result<Self> {
        Ok(Self {
            at: system::awake_ms(),
            cores: system::cores()?,
            disks: disks.sample(),
            network: system::network().unwrap_or_default(),
            processes: processes::sample()?.into_iter().map(|s| (s.id, s)).collect(),
        })
    }
}

/// The share of all cores in use, and the highest share of one core spent on interrupts.
fn cpu(last: &[Core], now: &[Core]) -> (f32, f32) {
    let (mut busy, mut total, mut interrupts) = (0, 0, 0f32);
    for (last, now) in last.iter().zip(now) {
        let time = (now.kernel + now.user) - (last.kernel + last.user);
        if time <= 0 {
            continue;
        }
        total += time;
        busy += time - (now.idle - last.idle);
        let here = (now.deferred + now.interrupt) - (last.deferred + last.interrupt);
        interrupts = interrupts.max(here as f32 / time as f32);
    }
    (busy as f32 / total.max(1) as f32, interrupts)
}

/// How long an operation took on the slowest disk, and the bytes over all of them.
fn disk(last: &[DiskUse], now: &[DiskUse]) -> (f32, i64) {
    let (mut slowest, mut bytes) = (0f32, 0);
    for (last, now) in last.iter().zip(now) {
        let operations = now.operations.wrapping_sub(last.operations);
        // Less than before: it was unplugged.
        if now.time < last.time || now.bytes < last.bytes {
            continue;
        }
        bytes += now.bytes - last.bytes;
        if operations >= MIN_OPERATIONS {
            slowest = slowest.max((now.time - last.time) as f32 / 10_000.0 / operations as f32);
        }
    }
    (slowest, bytes)
}

/// Adds up each app's processes, and keeps the apps that matter most.
fn top(processes: impl Iterator<Item = (App, f32, u32)>) -> Vec<AppUse> {
    let mut apps: HashMap<String, AppUse> = HashMap::new();
    for (app, cores, io_kb) in processes {
        let total =
            apps.entry(app.key).or_insert(AppUse { title: app.title, cores: 0.0, io_kb: 0 });
        total.cores += cores;
        total.io_kb = total.io_kb.saturating_add(io_kb);
    }
    let mut apps: Vec<AppUse> = apps.into_values().collect();
    apps.sort_by(|a, b| b.cores.total_cmp(&a.cores));
    let mut rest = apps.split_off(apps.len().min(BY_CPU));
    rest.retain(|a| a.io_kb >= MIN_IO_KB);
    rest.sort_by_key(|a| std::cmp::Reverse(a.io_kb));
    rest.truncate(BY_IO);
    apps.extend(rest);
    apps
}

/// The program using the most memory over all its processes, as its largest process.
fn biggest<'a>(processes: impl Iterator<Item = &'a Sample>) -> Option<(&'a Sample, u64)> {
    let mut programs: HashMap<&str, (&Sample, u64)> = HashMap::new();
    for s in processes {
        let (largest, total) = programs.entry(&s.name).or_insert((s, 0));
        *total += s.private_bytes;
        if s.private_bytes > largest.private_bytes {
            *largest = s;
        }
    }
    programs.into_values().max_by_key(|&(_, total)| total)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(title: &str) -> App {
        App { key: title.into(), title: title.into() }
    }

    #[test]
    fn apps_are_added_up_and_cut_down() {
        let processes = [
            (app("browser"), 0.5, 10),
            (app("browser"), 0.75, 20),
            (app("a"), 1.0, 0),
            (app("b"), 0.4, 0),
            (app("c"), 0.3, 0),
            (app("d"), 0.2, 0),
            (app("small"), 0.1, 0),
            (app("copy"), 0.0, 90_000),
        ];
        let top = top(processes.into_iter());
        let titles: Vec<&str> = top.iter().map(|a| a.title.as_str()).collect();
        assert_eq!(titles, ["browser", "a", "b", "c", "d", "copy"]);
        assert_eq!((top[0].cores, top[0].io_kb), (1.25, 30));
    }

    #[test]
    fn cpu_use() {
        let core =
            |idle, kernel, user, deferred| Core { idle, kernel, user, deferred, ..Core::default() };
        let last = [core(0, 0, 0, 0), core(100, 100, 0, 0)];
        // The first core was busy all the time, half of it with interrupts. The other idled.
        let now = [core(0, 60, 40, 50), core(200, 200, 0, 0)];
        assert_eq!(cpu(&last, &now), (0.5, 0.5));
        assert_eq!(cpu(&now, &now), (0.0, 0.0));
    }

    #[test]
    fn the_slowest_disk_counts_unless_it_was_unplugged() {
        let disk = |operations, time, bytes| DiskUse { operations, time, bytes };
        let last = [disk(0, 0, 0), disk(5, 0, 0), disk(9, 9, 9)];
        let now = [disk(10, 2_000_000, 100), disk(6, 9_000_000, 5), disk(0, 0, 0)];
        assert_eq!(super::disk(&last, &now), (20.0, 105));
    }

    #[test]
    fn this_pc_can_be_recorded() {
        let mut recorder = Recorder::start().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        let tick = recorder.tick(0, Vec::new()).unwrap();
        assert!(tick.ms >= 250 && tick.free_mb > 0, "{tick:?}");
        assert!((0.0..=1.0).contains(&tick.cpu), "{tick:?}");
        assert!(recorder.header().cores > 0);
    }
}
