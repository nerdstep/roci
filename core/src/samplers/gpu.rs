//! How busy the graphics card is, in total and per process. From the same performance
//! counters as Task Manager.

use std::{
    collections::HashMap,
    ffi::c_void,
    mem::size_of,
    ptr::{null, null_mut},
};

use anyhow::{Result, bail};
use windows_sys::{
    Wdk::Graphics::Direct3D::{
        D3DKMT_CLOSEADAPTER, D3DKMT_OPENADAPTERFROMLUID, D3DKMT_QUERYADAPTERINFO,
        D3DKMT_SEGMENTSIZEINFO, D3DKMTCloseAdapter, D3DKMTOpenAdapterFromLuid,
        D3DKMTQueryAdapterInfo, KMTQAITYPE_GETSEGMENTSIZE,
    },
    Win32::{
        Foundation::LUID,
        System::Performance::{
            PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA,
            PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData,
            PdhGetFormattedCounterArrayW, PdhOpenQueryW,
        },
    },
    core::{PCWSTR, w},
};

#[derive(Debug, Clone, Default)]
pub struct GpuUse {
    /// The busiest part of the main graphics card, from 0 to 1.
    pub load: f32,
    /// Its own memory, in bytes.
    pub memory_used: u64,
    pub memory_total: u64,
    /// Each process's share of the part it uses most, by process ID.
    pub processes: HashMap<u32, f32>,
}

/// A graphics card, until the PC restarts.
type Adapter = (u32, u32);

pub struct Gpu {
    query: PDH_HQUERY,
    engines: PDH_HCOUNTER,
    memory: PDH_HCOUNTER,
    /// Each card's own memory. It doesn't change, so it's only asked for once.
    sizes: HashMap<Adapter, u64>,
    buffer: Vec<u64>,
}

// SAFETY: the performance counter API works from any thread, and `&mut` keeps it to one at
// a time.
unsafe impl Send for Gpu {}

impl Drop for Gpu {
    fn drop(&mut self) {
        // SAFETY: the query is open. Its counters close along with it.
        unsafe { PdhCloseQuery(self.query) };
    }
}

impl Gpu {
    /// Starts measuring. The first sample covers the time from here.
    pub fn open() -> Result<Self> {
        let mut query = null_mut();
        // SAFETY: a valid out-pointer.
        let status = unsafe { PdhOpenQueryW(null(), 0, &mut query) };
        if status != 0 {
            bail!("opening the performance counters failed: {status:#x}");
        }
        let mut gpu = Self {
            query,
            engines: null_mut(),
            memory: null_mut(),
            sizes: HashMap::new(),
            buffer: Vec::new(),
        };
        gpu.engines = gpu.add(w!(r"\GPU Engine(*)\Utilization Percentage"))?;
        gpu.memory = gpu.add(w!(r"\GPU Adapter Memory(*)\Dedicated Usage"))?;
        // SAFETY: the query is open. Fails when there's no card, and then so do samples.
        unsafe { PdhCollectQueryData(gpu.query) };
        Ok(gpu)
    }

    fn add(&self, path: PCWSTR) -> Result<PDH_HCOUNTER> {
        let mut counter = null_mut();
        // SAFETY: an open query, a path that ends with a 0 and a valid out-pointer.
        let status = unsafe { PdhAddEnglishCounterW(self.query, path, 0, &mut counter) };
        if status != 0 {
            bail!("adding a graphics counter failed: {status:#x}");
        }
        Ok(counter)
    }

    /// What happened since the last one.
    pub fn sample(&mut self) -> Result<GpuUse> {
        // SAFETY: the query is open.
        let status = unsafe { PdhCollectQueryData(self.query) };
        if status != 0 {
            bail!("reading the graphics counters failed: {status:#x}");
        }
        let memory: HashMap<Adapter, f64> = self
            .values(self.memory)?
            .into_iter()
            .filter_map(|(name, bytes)| Some((adapter(&name)?, bytes)))
            .collect();
        for &card in memory.keys() {
            self.sizes.entry(card).or_insert_with(|| memory_size(card).unwrap_or(0));
        }
        // With graphics built into the CPU too, the card that has its own memory.
        let main = memory.keys().copied().max_by_key(|card| self.sizes[card]);
        let mut result = usage(main, &self.values(self.engines)?);
        if let Some(main) = main {
            result.memory_used = memory[&main] as u64;
            result.memory_total = self.sizes[&main];
        }
        Ok(result)
    }

    /// A counter's values, with what each is about.
    fn values(&mut self, counter: PDH_HCOUNTER) -> Result<Vec<(String, f64)>> {
        loop {
            let (mut bytes, mut count) = (size_of_val(&self.buffer[..]) as u32, 0);
            let items = self.buffer.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            // SAFETY: the buffer is writable for `bytes` bytes.
            let status = unsafe {
                PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, items)
            };
            match status {
                0 => {}
                PDH_MORE_DATA => {
                    // Some room for what starts in between.
                    self.buffer.resize(bytes as usize / 8 + 4096, 0);
                    continue;
                }
                status => bail!("reading a graphics counter failed: {status:#x}"),
            }
            // SAFETY: Windows wrote `count` items.
            let items = unsafe { std::slice::from_raw_parts(items, count as usize) };
            // 0 and 1 are valid data. A process that just ended has none.
            let valid = items.iter().filter(|i| i.FmtValue.CStatus <= 1);
            // SAFETY: the names end with a 0, and the values were asked for as doubles.
            let read = |i: &PDH_FMT_COUNTERVALUE_ITEM_W| unsafe {
                (text(i.szName), i.FmtValue.Anonymous.doubleValue)
            };
            return Ok(valid.map(read).collect());
        }
    }
}

/// # Safety
/// `text` must end with a 0.
unsafe fn text(text: PCWSTR) -> String {
    // SAFETY: as the caller promises.
    unsafe {
        let len = (0..).take_while(|&i| *text.add(i) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(text, len))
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
fn memory_size((high, low): Adapter) -> Option<u64> {
    let luid = LUID { LowPart: low, HighPart: high as i32 };
    let mut open = D3DKMT_OPENADAPTERFROMLUID { AdapterLuid: luid, hAdapter: 0 };
    // SAFETY: a valid request, which Windows fills in.
    if unsafe { D3DKMTOpenAdapterFromLuid(&mut open) } < 0 {
        return None;
    }
    let mut sizes = D3DKMT_SEGMENTSIZEINFO::default();
    let mut query = D3DKMT_QUERYADAPTERINFO {
        hAdapter: open.hAdapter,
        Type: KMTQAITYPE_GETSEGMENTSIZE,
        pPrivateDriverData: (&raw mut sizes).cast::<c_void>(),
        PrivateDriverDataSize: size_of::<D3DKMT_SEGMENTSIZEINFO>() as u32,
    };
    // SAFETY: an open card, `sizes` is writable for its size, and it's closed once.
    let status = unsafe {
        let status = D3DKMTQueryAdapterInfo(&mut query);
        D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: open.hAdapter });
        status
    };
    (status >= 0).then_some(sizes.DedicatedVideoMemorySize)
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
