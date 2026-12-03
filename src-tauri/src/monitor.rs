//! What the PC is doing right now, for the Monitor page. Only measured while it's asked for.

use std::{collections::HashMap, sync::Mutex, time::Duration};

use anyhow::Result;
use roci_core::{
    meter::{Meter, Reading},
    samplers::system,
};
use serde::Serialize;
use tauri::State;

/// After a longer break, such as a minimized window, an average over all of it says nothing
/// about now.
const MAX_BREAK_MS: u64 = 5_000;
/// Long enough for a first reading.
const FIRST: Duration = Duration::from_millis(400);
/// How many apps to show for each thing to sort by.
const TOP: usize = 8;

#[derive(Default)]
pub struct Monitor(Mutex<Option<Meter>>);

/// Mirrored in `ui/src/api.ts`. Amounts are per second, and shares go from 0 to 1.
#[derive(Serialize)]
pub struct MonitorInfo {
    cpu: f32,
    busiest_core: f32,
    interrupts: f32,
    gpu: Option<GpuInfo>,
    memory_used: u64,
    memory_total: u64,
    disk: f32,
    disk_ms: f32,
    disk_kb: u32,
    drive: Option<DriveInfo>,
    received_kb: u32,
    sent_kb: u32,
    /// The top ones by each column, in no order.
    apps: Vec<AppInfo>,
}

#[derive(Serialize)]
struct GpuInfo {
    load: f32,
    memory_used: u64,
    memory_total: u64,
}

/// The drive Windows is on.
#[derive(Serialize)]
struct DriveInfo {
    name: String,
    used: u64,
    total: u64,
}

#[derive(Clone, Serialize)]
struct AppInfo {
    key: String,
    title: String,
    /// The share of all cores.
    cpu: f32,
    gpu: f32,
    memory: u64,
    io_kb: u32,
}

impl Monitor {
    /// Frees what measuring takes, when the window closes.
    pub fn stop(&self) {
        *self.0.lock().unwrap() = None;
    }

    fn read(&self) -> Result<MonitorInfo> {
        let mut meter = self.0.lock().unwrap();
        let recent = |m: &Meter| system::awake_ms().saturating_sub(m.at()) <= MAX_BREAK_MS;
        let meter = match meter.take().filter(recent) {
            Some(going) => meter.insert(going),
            None => {
                let new = meter.insert(Meter::start()?);
                std::thread::sleep(FIRST);
                new
            }
        };
        let now = meter.read()?;
        Ok(MonitorInfo {
            cpu: now.cpu.load,
            busiest_core: now.cpu.busiest_core,
            interrupts: now.cpu.interrupts,
            gpu: now.gpu.as_ref().map(|g| GpuInfo {
                load: g.load,
                memory_used: g.memory_used,
                memory_total: g.memory_total,
            }),
            memory_used: now.memory.total - now.memory.free,
            memory_total: now.memory.total,
            disk: now.disk.active,
            disk_ms: now.disk.ms,
            disk_kb: now.disk.kb,
            drive: system::drive().ok().map(|d| DriveInfo {
                name: d.name,
                used: d.total - d.free,
                total: d.total,
            }),
            received_kb: now.received_kb,
            sent_kb: now.sent_kb,
            apps: top(apps(meter, &now)),
        })
    }
}

/// Every app, with its processes added up.
fn apps(meter: &mut Meter, now: &Reading) -> Vec<AppInfo> {
    let cores = meter.cores().max(1) as f32;
    let mut apps: HashMap<String, AppInfo> = HashMap::new();
    for p in &now.processes {
        let app = meter.app(&p.sample);
        let total = apps.entry(app.key).or_insert_with_key(|key| AppInfo {
            key: key.clone(),
            title: app.title,
            cpu: 0.0,
            gpu: 0.0,
            memory: 0,
            io_kb: 0,
        });
        total.cpu += p.cores / cores;
        total.gpu = (total.gpu + p.gpu).min(1.0);
        total.memory += p.sample.private_bytes;
        total.io_kb = total.io_kb.saturating_add(p.io_kb);
    }
    apps.into_values().collect()
}

/// The ones that can be among the first, whatever they're sorted by.
fn top(mut apps: Vec<AppInfo>) -> Vec<AppInfo> {
    let mut top: HashMap<String, AppInfo> = HashMap::new();
    let mut take = |apps: &[AppInfo]| {
        top.extend(apps.iter().take(TOP).map(|a| (a.key.clone(), a.clone())));
    };
    apps.sort_by(|a, b| b.cpu.total_cmp(&a.cpu));
    take(&apps);
    apps.sort_by(|a, b| b.gpu.total_cmp(&a.gpu));
    take(&apps);
    apps.sort_by_key(|a| std::cmp::Reverse(a.memory));
    take(&apps);
    apps.sort_by_key(|a| std::cmp::Reverse(a.io_kb));
    take(&apps);
    top.into_values().collect()
}

#[tauri::command(async)]
pub fn read_monitor(monitor: State<Monitor>) -> Result<MonitorInfo, String> {
    monitor.read().map_err(|e| format!("{e:#}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_first_by_every_column() {
        let app = |n: usize, cpu, gpu, memory, io_kb| {
            let name = n.to_string();
            AppInfo { key: name.clone(), title: name, cpu, gpu, memory, io_kb }
        };
        let mut apps: Vec<AppInfo> = (0..50).map(|n| app(n, 0.1, 0.1, 100, 100)).collect();
        apps.push(app(100, 0.9, 0.0, 0, 0));
        apps.push(app(101, 0.0, 0.9, 0, 0));
        apps.push(app(102, 0.0, 0.0, 900, 0));
        apps.push(app(103, 0.0, 0.0, 0, 900));
        let top = top(apps);
        assert!(top.len() <= 4 * TOP);
        for key in ["100", "101", "102", "103"] {
            assert!(top.iter().any(|a| a.key == key), "{key}");
        }
    }
}
