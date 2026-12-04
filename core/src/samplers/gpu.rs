//! How busy the graphics card is, in total and per process. From the same performance
//! counters as Task Manager.

use std::{collections::HashMap, ffi::c_void, mem::size_of};

use anyhow::Result;
use windows_sys::{
    Wdk::Graphics::Direct3D::{
        D3DKMT_ADAPTER_PERFDATA, D3DKMT_CLOSEADAPTER, D3DKMT_NODE_PERFDATA,
        D3DKMT_OPENADAPTERFROMLUID, D3DKMT_QUERYADAPTERINFO, D3DKMT_SEGMENTSIZEINFO,
        D3DKMTCloseAdapter, D3DKMTOpenAdapterFromLuid, D3DKMTQueryAdapterInfo,
        KMTQAITYPE_ADAPTERPERFDATA, KMTQAITYPE_GETSEGMENTSIZE, KMTQAITYPE_NODEPERFDATA,
        KMTQUERYADAPTERINFOTYPE,
    },
    Win32::Foundation::LUID,
};

use super::counters::{Counter, Counters};

#[derive(Debug, Clone, Default)]
pub struct GpuUse {
    /// The busiest part of the main graphics card, from 0 to 1.
    pub load: f32,
    /// Its own memory, in bytes.
    pub memory_used: u64,
    pub memory_total: u64,
    /// How fast it runs, in MHz, if its driver says.
    pub mhz: Option<u32>,
    /// If its driver says.
    pub celsius: Option<f32>,
    /// Each process's share of the part it uses most, by process ID.
    pub processes: HashMap<u32, f32>,
}

/// A graphics card, until the PC restarts.
type Adapter = (u32, u32);

pub struct Gpu {
    counters: Counters,
    engines: Counter,
    memory: Counter,
    /// Each card's own memory. It doesn't change, so it's only asked for once.
    sizes: HashMap<Adapter, u64>,
}

impl Gpu {
    /// Starts measuring. The first sample covers the time from here.
    pub fn open() -> Result<Self> {
        let mut counters = Counters::open()?;
        let engines = counters.add(r"\GPU Engine(*)\Utilization Percentage")?;
        let memory = counters.add(r"\GPU Adapter Memory(*)\Dedicated Usage")?;
        // Fails when there's no card, and then so do samples.
        let _ = counters.collect();
        Ok(Self { counters, engines, memory, sizes: HashMap::new() })
    }

    /// What happened since the last one.
    pub fn sample(&mut self) -> Result<GpuUse> {
        self.counters.collect()?;
        let memory: HashMap<Adapter, f64> = self
            .counters
            .values(self.memory)?
            .into_iter()
            .filter_map(|(name, bytes)| Some((adapter(&name)?, bytes)))
            .collect();
        for &card in memory.keys() {
            self.sizes.entry(card).or_insert_with(|| memory_size(card).unwrap_or(0));
        }
        // With graphics built into the CPU too, the card that has its own memory.
        let main = memory.keys().copied().max_by_key(|card| self.sizes[card]);
        let mut result = usage(main, &self.counters.values(self.engines)?);
        if let Some(main) = main {
            result.memory_used = memory[&main] as u64;
            result.memory_total = self.sizes[&main];
            result.mhz = clock(main);
            result.celsius = temperature(main);
        }
        Ok(result)
    }
}

/// The value after `key`, up to the next underscore.
fn part<'a>(name: &'a str, key: &str) -> Option<&'a str> {
    name.split_once(key)?.1.split('_').next()
}

/// The card in a name like `luid_0x00000000_0x00011049_phys_0`.
fn adapter(name: &str) -> Option<Adapter> {
    let (high, rest) = name.split_once("luid_0x")?.1.split_once("_0x")?;
    let low = rest.split('_').next()?;
    Some((u32::from_str_radix(high, 16).ok()?, u32::from_str_radix(low, 16).ok()?))
}

/// Adds up percentages with names like
/// `pid_10068_luid_0x00000000_0x00011049_phys_0_eng_0_engtype_3D`. A card has parts, or
/// engines, for drawing, video and copying, and is as busy as the busiest one.
fn usage(main: Option<Adapter>, engines: &[(String, f64)]) -> GpuUse {
    let mut parts: HashMap<&str, f64> = HashMap::new();
    let mut processes: HashMap<u32, f32> = HashMap::new();
    for (name, percent) in engines.iter().filter(|(_, percent)| *percent > 0.0) {
        let pid = part(name, "pid_").and_then(|pid| pid.parse().ok());
        let (Some(pid), Some(engine)) = (pid, part(name, "_eng_")) else { continue };
        let most = processes.entry(pid).or_default();
        *most = most.max((percent / 100.0).min(1.0) as f32);
        if adapter(name) == main {
            *parts.entry(engine).or_default() += percent;
        }
    }
    let load = parts.into_values().fold(0.0, f64::max) / 100.0;
    GpuUse { load: load.min(1.0) as f32, processes, ..GpuUse::default() }
}

/// The card's own memory, in bytes.
fn memory_size(card: Adapter) -> Option<u64> {
    let mut sizes = D3DKMT_SEGMENTSIZEINFO::default();
    // SAFETY: this query fills in a D3DKMT_SEGMENTSIZEINFO.
    unsafe { ask(card, KMTQAITYPE_GETSEGMENTSIZE, &mut sizes) }?;
    Some(sizes.DedicatedVideoMemorySize)
}

/// How fast the card's main part runs, in MHz.
fn clock(card: Adapter) -> Option<u32> {
    // The first engine is the one that draws.
    let mut engine = D3DKMT_NODE_PERFDATA::default();
    // SAFETY: this query fills in a D3DKMT_NODE_PERFDATA.
    unsafe { ask(card, KMTQAITYPE_NODEPERFDATA, &mut engine) }?;
    // Older drivers say 0.
    Some((engine.Frequency / 1_000_000) as u32).filter(|&mhz| mhz > 0)
}

fn temperature(card: Adapter) -> Option<f32> {
    let mut state = D3DKMT_ADAPTER_PERFDATA::default();
    // SAFETY: this query fills in a D3DKMT_ADAPTER_PERFDATA.
    unsafe { ask(card, KMTQAITYPE_ADAPTERPERFDATA, &mut state) }?;
    // In tenths of a degree. Some drivers say 0.
    Some(state.Temperature as f32 / 10.0).filter(|&celsius| celsius > 0.0)
}

/// Asks the card's driver something.
///
/// # Safety
/// `what` must be a query about a `T`.
unsafe fn ask<T>((high, low): Adapter, what: KMTQUERYADAPTERINFOTYPE, about: &mut T) -> Option<()> {
    let luid = LUID { LowPart: low, HighPart: high as i32 };
    let mut open = D3DKMT_OPENADAPTERFROMLUID { AdapterLuid: luid, hAdapter: 0 };
    // SAFETY: a valid request, which Windows fills in.
    if unsafe { D3DKMTOpenAdapterFromLuid(&mut open) } < 0 {
        return None;
    }
    let mut query = D3DKMT_QUERYADAPTERINFO {
        hAdapter: open.hAdapter,
        Type: what,
        pPrivateDriverData: (&raw mut *about).cast::<c_void>(),
        PrivateDriverDataSize: size_of::<T>() as u32,
    };
    // SAFETY: an open card, which is closed once. `about` is writable for its size, and the
    // caller vouches for its type.
    let status = unsafe {
        let status = D3DKMTQueryAdapterInfo(&mut query);
        D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: open.hAdapter });
        status
    };
    (status >= 0).then_some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_is_as_busy_as_its_busiest_part() {
        let engine = |pid, card, engine, percent| {
            let card = format!("luid_0x00000000_0x{card:08X}_phys_0");
            (format!("pid_{pid}_{card}_eng_{engine}_engtype_3D"), percent)
        };
        let engines = [
            engine(10, 0x1049, 0, 50.0),
            engine(20, 0x1049, 0, 25.0),
            engine(10, 0x1049, 11, 62.5),
            // The other card.
            engine(30, 0x602b, 0, 87.5),
            ("something else".into(), 99.0),
        ];
        let usage = usage(Some((0, 0x1049)), &engines);
        assert_eq!(usage.load, 0.75);
        assert_eq!(usage.processes, HashMap::from([(10, 0.625), (20, 0.25), (30, 0.875)]));
    }
}
