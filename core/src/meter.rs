//! Turns the counters that only go up into what happened since the last reading: for the
//! whole PC, and for each process.

use std::collections::HashMap;

use anyhow::Result;

use crate::{
    busy::{self, App},
    samplers::{
        gpu::{Gpu, GpuUse},
        processes::{self, Id, Sample},
        system::{self, Core, DiskUse, Disks, Memory, Network},
    },
};

/// A disk with fewer operations since the last reading says little about how slow it is.
const MIN_OPERATIONS: u32 = 10;

/// Amounts are per second, and shares go from 0 to 1.
#[derive(Debug, Clone)]
pub struct Reading {
    /// From `system::awake_ms`.
    pub at: u64,
    pub cpu: Cpu,
    pub memory: Memory,
    /// Times a program had to wait for its memory to be read from disk.
    pub page_reads: u32,
    pub disk: Disk,
    pub received_kb: u32,
    pub sent_kb: u32,
    /// `None` if Windows wouldn't say, such as without a graphics card.
    pub gpu: Option<GpuUse>,
    pub processes: Vec<ProcessUse>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Cpu {
    /// The share of all cores in use.
    pub load: f32,
    pub busiest_core: f32,
    /// The share of its time that one core spent on drivers' interrupts. The highest of all.
    pub interrupts: f32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Disk {
    /// The share of the time that the busiest disk had something to do.
    pub active: f32,
    /// How long a read or write took on average, on the slowest disk.
    pub ms: f32,
    pub kb: u32,
}

#[derive(Debug, Clone)]
pub struct ProcessUse {
    pub sample: Sample,
    /// Cores' worth of CPU time.
    pub cores: f32,
    /// What it read and wrote, from disk or elsewhere.
    pub io_kb: u32,
    pub gpu: f32,
}

struct Counters {
    at: u64,
    cores: Vec<Core>,
    disks: Vec<DiskUse>,
    network: Network,
    processes: HashMap<Id, Sample>,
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

pub struct Meter {
    disks: Disks,
    gpu: Option<Gpu>,
    last: Counters,
    /// Looked up once for each process, since it means opening it.
    apps: HashMap<Id, App>,
}

impl Meter {
    /// The first reading covers the time from here.
    pub fn start() -> Result<Self> {
        let disks = Disks::open();
        let gpu = Gpu::open().inspect_err(|e| eprintln!("no graphics load: {e:#}")).ok();
        let last = Counters::read(&disks)?;
        Ok(Self { disks, gpu, last, apps: HashMap::new() })
    }

    /// When the last reading was, from `system::awake_ms`.
    pub fn at(&self) -> u64 {
        self.last.at
    }

    /// The processes as of the last reading.
    pub fn running(&self) -> impl Iterator<Item = Id> {
        self.last.processes.keys().copied()
    }

    pub fn cores(&self) -> usize {
        self.last.cores.len()
    }

    pub fn app(&mut self, sample: &Sample) -> App {
        self.apps.entry(sample.id).or_insert_with(|| busy::identify(sample)).clone()
    }

    pub fn read(&mut self) -> Result<Reading> {
        let now = Counters::read(&self.disks)?;
        let gpu = self.gpu.as_mut().and_then(|gpu| gpu.sample().ok());
        let last = std::mem::replace(&mut self.last, now);
        let now = &self.last;
        self.apps.retain(|id, _| now.processes.contains_key(id));

        let seconds = now.at.saturating_sub(last.at).max(1) as f64 / 1000.0;
        let kb = |bytes: u64| (bytes as f64 / seconds / 1024.0) as u32;
        let (disk, disk_bytes) = disk(&last.disks, &now.disks);
        let gpu_share = |pid| gpu.as_ref().and_then(|g| g.processes.get(&pid).copied());
        let mut page_reads = 0u32;
        let mut processes = Vec::with_capacity(now.processes.len());
        for sample in now.processes.values() {
            // Process 0 is the time nothing ran.
            let Some(before) = last.processes.get(&sample.id).filter(|s| s.id.pid != 0) else {
                continue;
            };
            page_reads = page_reads.wrapping_add(sample.page_reads.wrapping_sub(before.page_reads));
            processes.push(ProcessUse {
                cores: ((sample.cpu - before.cpu) as f64 / 1e7 / seconds) as f32,
                io_kb: kb(sample.io_bytes.saturating_sub(before.io_bytes)),
                gpu: gpu_share(sample.id.pid).unwrap_or(0.0),
                sample: sample.clone(),
            });
        }
        Ok(Reading {
            at: now.at,
            cpu: cpu(&last.cores, &now.cores),
            memory: system::memory()?,
            page_reads: (f64::from(page_reads) / seconds) as u32,
            disk: Disk { kb: kb(disk_bytes as u64), ..disk },
            // An adapter that was unplugged takes its count along.
            received_kb: kb(now.network.received.saturating_sub(last.network.received)),
            sent_kb: kb(now.network.sent.saturating_sub(last.network.sent)),
            gpu,
            processes,
        })
    }
}

pub fn cpu(last: &[Core], now: &[Core]) -> Cpu {
    let (mut busy, mut total) = (0, 0);
    let mut cpu = Cpu::default();
    for (last, now) in last.iter().zip(now) {
        let time = (now.kernel + now.user) - (last.kernel + last.user);
        if time <= 0 {
            continue;
        }
        let here = time - (now.idle - last.idle);
        total += time;
        busy += here;
        let interrupts = (now.deferred + now.interrupt) - (last.deferred + last.interrupt);
        cpu.busiest_core = cpu.busiest_core.max(here as f32 / time as f32);
        cpu.interrupts = cpu.interrupts.max(interrupts as f32 / time as f32);
    }
    cpu.load = busy as f32 / total.max(1) as f32;
    cpu
}

/// The disks together, and their bytes in total.
fn disk(last: &[DiskUse], now: &[DiskUse]) -> (Disk, i64) {
    let (mut disk, mut bytes) = (Disk::default(), 0);
    for (last, now) in last.iter().zip(now) {
        let operations = now.operations.wrapping_sub(last.operations);
        let time = now.at - last.at;
        // Less than before: it was unplugged.
        if now.time < last.time || now.bytes < last.bytes || time <= 0 {
            continue;
        }
        bytes += now.bytes - last.bytes;
        let active = 1.0 - (now.idle - last.idle) as f32 / time as f32;
        disk.active = disk.active.max(active.clamp(0.0, 1.0));
        if operations >= MIN_OPERATIONS {
            disk.ms = disk.ms.max((now.time - last.time) as f32 / 10_000.0 / operations as f32);
        }
    }
    (disk, bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_use() {
        let core =
            |idle, kernel, user, deferred| Core { idle, kernel, user, deferred, ..Core::default() };
        let last = [core(0, 0, 0, 0), core(100, 100, 0, 0)];
        // The first core was busy all the time, half of it with interrupts. The other idled.
        let now = [core(0, 60, 40, 50), core(200, 200, 0, 0)];
        assert_eq!(cpu(&last, &now), Cpu { load: 0.5, busiest_core: 1.0, interrupts: 0.5 });
        assert_eq!(cpu(&now, &now), Cpu::default());
    }

    #[test]
    fn the_slowest_disk_counts_unless_it_was_unplugged() {
        let disk =
            |operations, time, bytes, idle, at| DiskUse { operations, time, bytes, idle, at };
        let last = [disk(0, 0, 0, 0, 0), disk(5, 0, 0, 0, 0), disk(9, 9, 9, 9, 9)];
        let now =
            [disk(10, 2_000_000, 100, 75, 100), disk(6, 9_000_000, 5, 50, 100), DiskUse::default()];
        assert_eq!(super::disk(&last, &now), (Disk { active: 0.5, ms: 20.0, kb: 0 }, 105));
    }

    #[test]
    fn this_pc_makes_sense() {
        let mut meter = Meter::start().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        let reading = meter.read().unwrap();
        assert!((0.0..=1.0).contains(&reading.cpu.load), "{:?}", reading.cpu);
        assert!(reading.processes.len() > 10 && meter.cores() > 0);
        let me = reading.processes.iter().find(|p| p.sample.id.pid == std::process::id());
        assert!(!meter.app(&me.unwrap().sample).title.is_empty());
    }
}
