//! Every running process, from one system call. Opens none of them.

use std::mem::offset_of;

use anyhow::{Result, bail};
use windows_sys::{
    Wdk::System::SystemInformation::NtQuerySystemInformation,
    Win32::Foundation::{STATUS_INFO_LENGTH_MISMATCH, UNICODE_STRING},
};

const SYSTEM_PROCESS_INFORMATION: i32 = 5;

/// The start of SYSTEM_PROCESS_INFORMATION. windows-sys leaves out the times.
#[repr(C)]
struct Entry {
    next_entry_offset: u32,
    threads: u32,
    private_working_set: i64,
    hard_faults: u32,
    threads_high_watermark: u32,
    cycles: u64,
    created: i64,
    user_time: i64,
    kernel_time: i64,
    image_name: UNICODE_STRING,
    base_priority: i32,
    pid: usize,
    parent_pid: usize,
    handles: u32,
    session: u32,
    unique_key: usize,
    peak_virtual_size: usize,
    virtual_size: usize,
    page_faults: u32,
    peak_working_set: usize,
    working_set: usize,
    /// Peak and current paged pool, then peak and current nonpaged pool.
    pool_quotas: [usize; 4],
    pagefile: usize,
    peak_pagefile: usize,
    private_bytes: usize,
    /// Counts of reads, writes and others.
    io_operations: [i64; 3],
    read_bytes: i64,
    written_bytes: i64,
}

const _: () = assert!(offset_of!(Entry, created) == 32 && offset_of!(Entry, private_bytes) == 200);
const _: () = assert!(offset_of!(Entry, read_bytes) == 232);

/// A process. Windows reuses process IDs, so the start time is part of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Id {
    pub pid: u32,
    /// Windows file time (100 ns units since 1601).
    pub created: i64,
}

#[derive(Debug, Clone)]
pub struct Sample {
    pub id: Id,
    /// Windows keeps this after the parent exits, and can reuse the ID.
    pub parent_pid: u32,
    /// Lowercase, without `.exe`.
    pub name: String,
    /// User and kernel time so far, in 100 ns units.
    pub cpu: i64,
    /// Memory it has reserved for itself, in RAM or not.
    pub private_bytes: u64,
    /// Read and written so far, from disk or elsewhere.
    pub io_bytes: u64,
    /// Times so far it waited for its memory to be read from disk. Wraps around.
    pub page_reads: u32,
}

pub fn sample() -> Result<Vec<Sample>> {
    // u64s, so the entries are aligned.
    let mut buffer = vec![0u64; 128 * 1024];
    loop {
        let bytes = (buffer.len() * 8) as u32;
        let mut needed = 0;
        // SAFETY: the buffer is writable for `bytes` bytes.
        let status = unsafe {
            NtQuerySystemInformation(
                SYSTEM_PROCESS_INFORMATION,
                buffer.as_mut_ptr().cast(),
                bytes,
                &mut needed,
            )
        };
        if status == STATUS_INFO_LENGTH_MISMATCH {
            // Some room for processes that start in between.
            buffer.resize(needed.max(bytes) as usize / 8 + 8 * 1024, 0);
            continue;
        }
        if status < 0 {
            bail!("listing processes failed: status {status:#x}");
        }
        break;
    }

    let mut samples = Vec::with_capacity(512);
    let mut at = buffer.as_ptr().cast::<u8>();
    loop {
        // SAFETY: Windows filled the buffer with entries linked by offset, each aligned
        // to 8 bytes.
        let entry = unsafe { &*at.cast::<Entry>() };
        let name = if entry.image_name.Buffer.is_null() {
            String::new() // the idle process
        } else {
            let len = usize::from(entry.image_name.Length) / 2;
            // SAFETY: names point into the same buffer, with their length in bytes.
            let name = unsafe { std::slice::from_raw_parts(entry.image_name.Buffer, len) };
            String::from_utf16_lossy(name).to_lowercase()
        };
        samples.push(Sample {
            id: Id { pid: entry.pid as u32, created: entry.created },
            parent_pid: entry.parent_pid as u32,
            name: name.strip_suffix(".exe").unwrap_or(&name).to_string(),
            cpu: entry.user_time + entry.kernel_time,
            private_bytes: entry.private_bytes as u64,
            io_bytes: (entry.read_bytes + entry.written_bytes) as u64,
            page_reads: entry.hard_faults,
        });
        if entry.next_entry_offset == 0 {
            return Ok(samples);
        }
        // SAFETY: the offset leads to the next entry.
        at = unsafe { at.add(entry.next_entry_offset as usize) };
    }
}
