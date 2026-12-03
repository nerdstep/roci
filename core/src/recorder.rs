//! Makes a recording: takes a sample every second, until it's stopped or long enough.

use std::{
    collections::HashMap,
    sync::mpsc::{Receiver, RecvTimeoutError},
    time::{Duration, Instant},
};

use anyhow::Result;

use crate::{
    busy::App,
    findings::AFTER_MS,
    meter::{Meter, ProcessUse},
    recording::{AppUse, Biggest, Header, Tick, Worse, Writer},
    samplers::{
        attention,
        mouse::{self, Mouse},
        processes::Sample,
        system,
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
const MIN_GPU: f32 = 0.05;
/// How many apps to save: the busiest, then those that read and write the most, then those
/// that use the graphics card the most.
const BY_CPU: usize = 5;
const BY_IO: usize = 2;
const BY_GPU: usize = 2;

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

pub struct Recorder {
    started: u64,
    memory_total: u64,
    meter: Meter,
    /// `None` if Windows wouldn't say. The rest is still worth recording.
    mouse: Option<Mouse>,
    mouse_since: Instant,
    skips: HashMap<usize, Skips>,
    band: Option<Band>,
    band_at: Option<u64>,
    front: Option<String>,
}

impl Recorder {
    pub fn start() -> Result<Self> {
        let mouse = mouse::watch().inspect_err(|e| eprintln!("no mouse timing: {e:#}")).ok();
        let meter = Meter::start()?;
        Ok(Self {
            started: meter.at(),
            memory_total: system::memory()?.total,
            meter,
            mouse,
            mouse_since: Instant::now(),
            skips: HashMap::new(),
            band: None,
            band_at: None,
            front: None,
        })
    }

    pub fn header(&self) -> Header {
        Header {
            version: 1,
            cores: self.meter.cores() as u32,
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
        let now = self.meter.read()?;
        let mut tick = Tick {
            ms: now.at.saturating_sub(self.started),
            late_ms,
            cpu: now.cpu.load,
            interrupts: now.cpu.interrupts,
            free_mb: (now.memory.free >> 20) as u32,
            page_reads: now.page_reads,
            disk_ms: now.disk.ms,
            disk_kb: now.disk.kb,
            received_kb: now.received_kb,
            sent_kb: now.sent_kb,
            gpu: now.gpu.as_ref().map(|g| g.load),
            worse,
            ..Tick::default()
        };

        let worth_it =
            |p: &&ProcessUse| p.cores >= MIN_CORES || p.io_kb >= MIN_IO_KB || p.gpu >= MIN_GPU;
        tick.apps =
            top(now.processes.iter().filter(worth_it).map(|p| (self.meter.app(&p.sample), p)));
        if now.memory.free < now.memory.total / 8 {
            tick.biggest = biggest(now.processes.iter().map(|p| &p.sample)).map(|(s, bytes)| {
                let title = if services::is_tool(&s.name) {
                    s.name.clone() // many scripts, so not the name of one
                } else {
                    self.meter.app(s).title
                };
                Biggest { title, mb: (bytes >> 20) as u32 }
            });
        }

        let attention = attention::sample();
        // Windows puts a stand-in over a window that doesn't respond. Then it's still the
        // app that was in front before.
        if !attention.hung || attention.front.is_some() {
            let front = now.processes.iter().find(|p| Some(p.sample.id.pid) == attention.front);
            self.front = front.map(|p| self.meter.app(&p.sample).title);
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

/// Adds up each app's processes, and keeps the apps that matter most.
fn top<'a>(processes: impl Iterator<Item = (App, &'a ProcessUse)>) -> Vec<AppUse> {
    let mut apps: HashMap<String, AppUse> = HashMap::new();
    for (app, p) in processes {
        let total = apps.entry(app.key).or_insert(AppUse { title: app.title, ..AppUse::default() });
        total.cores += p.cores;
        total.io_kb = total.io_kb.saturating_add(p.io_kb);
        total.gpu = (total.gpu + p.gpu).min(1.0);
    }
    let mut rest: Vec<AppUse> = apps.into_values().collect();
    rest.sort_by(|a, b| b.cores.total_cmp(&a.cores));
    let mut top: Vec<AppUse> = rest.drain(..rest.len().min(BY_CPU)).collect();
    rest.sort_by_key(|a| std::cmp::Reverse(a.io_kb));
    let by_io = rest.iter().take(BY_IO).take_while(|a| a.io_kb >= MIN_IO_KB).count();
    top.extend(rest.drain(..by_io));
    rest.sort_by(|a, b| b.gpu.total_cmp(&a.gpu));
    top.extend(rest.into_iter().take(BY_GPU).take_while(|a| a.gpu >= MIN_GPU));
    top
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
    use crate::samplers::processes::Id;

    #[test]
    fn apps_are_added_up_and_cut_down() {
        let process = |title: &str, cores, io_kb, gpu| {
            let sample = Sample {
                id: Id { pid: 1, created: 1 },
                parent_pid: 0,
                name: title.into(),
                cpu: 0,
                private_bytes: 0,
                io_bytes: 0,
                page_reads: 0,
            };
            ProcessUse { sample, cores, io_kb, gpu }
        };
        let processes = [
            process("browser", 0.5, 10, 0.25),
            process("browser", 0.75, 20, 0.5),
            process("a", 1.0, 0, 0.0),
            process("b", 0.4, 0, 0.0),
            process("c", 0.3, 0, 0.0),
            process("d", 0.2, 0, 0.0),
            process("small", 0.1, 0, 0.0),
            process("copy", 0.0, 90_000, 0.0),
            process("video", 0.0, 0, 0.5),
        ];
        let app = |p: &ProcessUse| App { key: p.sample.name.clone(), title: p.sample.name.clone() };
        let top = top(processes.iter().map(|p| (app(p), p)));
        let titles: Vec<&str> = top.iter().map(|a| a.title.as_str()).collect();
        assert_eq!(titles, ["browser", "a", "b", "c", "d", "copy", "video"]);
        assert_eq!((top[0].cores, top[0].io_kb, top[0].gpu), (1.25, 30, 0.75));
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
