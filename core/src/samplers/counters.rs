//! Windows' performance counters, for what has no better source.

use std::{
    mem::size_of,
    ptr::{null, null_mut},
};

use anyhow::{Result, bail};
use windows_sys::{
    Win32::System::Performance::{
        PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA,
        PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
        PdhOpenQueryW,
    },
    core::PCWSTR,
};

/// Counters that are read together.
pub struct Counters {
    query: PDH_HQUERY,
    buffer: Vec<u64>,
}

#[derive(Clone, Copy)]
pub struct Counter(PDH_HCOUNTER);

// SAFETY: the performance counter API works from any thread, and `&mut` keeps it to one at
// a time.
unsafe impl Send for Counters {}
// SAFETY: only an ID for use with its `Counters`.
unsafe impl Send for Counter {}

impl Drop for Counters {
    fn drop(&mut self) {
        // SAFETY: the query is open. Its counters close along with it.
        unsafe { PdhCloseQuery(self.query) };
    }
}

impl Counters {
    pub fn open() -> Result<Self> {
        let mut query = null_mut();
        // SAFETY: a valid out-pointer.
        let status = unsafe { PdhOpenQueryW(null(), 0, &mut query) };
        if status != 0 {
            bail!("opening the performance counters failed: {status:#x}");
        }
        Ok(Self { query, buffer: Vec::new() })
    }

    /// `path` is the counter's English name, which works in every language.
    pub fn add(&mut self, path: &'static str) -> Result<Counter> {
        let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
        let mut counter = null_mut();
        // SAFETY: an open query, a path that ends with a 0 and a valid out-pointer.
        let status = unsafe { PdhAddEnglishCounterW(self.query, wide.as_ptr(), 0, &mut counter) };
        if status != 0 {
            bail!("adding the counter {path} failed: {status:#x}");
        }
        Ok(Counter(counter))
    }

    /// Reads all of them. Most say what happened since the last time, so it takes two.
    pub fn collect(&mut self) -> Result<()> {
        // SAFETY: the query is open.
        let status = unsafe { PdhCollectQueryData(self.query) };
        if status != 0 {
            bail!("reading the performance counters failed: {status:#x}");
        }
        Ok(())
    }

    /// A counter's values, with what each is about.
    pub fn values(&mut self, counter: Counter) -> Result<Vec<(String, f64)>> {
        loop {
            let (mut bytes, mut count) = (size_of_val(&self.buffer[..]) as u32, 0);
            let items = self.buffer.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            // SAFETY: the buffer is writable for `bytes` bytes.
            let status = unsafe {
                PdhGetFormattedCounterArrayW(
                    counter.0,
                    PDH_FMT_DOUBLE,
                    &mut bytes,
                    &mut count,
                    items,
                )
            };
            match status {
                0 => {}
                PDH_MORE_DATA => {
                    // Some room for what starts in between.
                    self.buffer.resize(bytes as usize / size_of::<u64>() + 4096, 0);
                    continue;
                }
                status => bail!("reading a performance counter failed: {status:#x}"),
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
