//! The whole PC's counters: CPU, memory, disks and network. Most only ever go up, so it
//! takes two samples to say anything.

use std::{
    ffi::c_void,
    mem::size_of,
    ptr::{null, null_mut},
};

use anyhow::{Result, bail};
use windows_sys::{
    Wdk::System::SystemInformation::{
        NtQuerySystemInformation, SystemProcessorPerformanceInformation,
    },
    Win32::{
        Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE},
        NetworkManagement::{
            IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_ROW2, MIB_IF_TABLE2},
            Ndis::IfOperStatusUp,
        },
        Storage::FileSystem::{
            CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, GetDiskFreeSpaceExW, GetDriveTypeW,
            OPEN_EXISTING,
        },
        System::{
            IO::DeviceIoControl,
            Ioctl::{DISK_PERFORMANCE, IOCTL_DISK_PERFORMANCE},
            SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
            WindowsProgramming::QueryUnbiasedInterruptTime,
        },
    },
};

/// Time since Windows started (ms), without the time asleep.
pub fn awake_ms() -> u64 {
    let mut time = 0;
    // SAFETY: a valid out-pointer. In 100 ns units.
    unsafe { QueryUnbiasedInterruptTime(&mut time) };
    time / 10_000
}

/// One logical core's time so far, in 100 ns units.
#[derive(Debug, Clone, Copy, Default)]
#[repr(C)]
pub struct Core {
    pub idle: i64,
    /// Includes the idle time, and the interrupts.
    pub kernel: i64,
    pub user: i64,
    /// Work that drivers put off until just after an interrupt.
    pub deferred: i64,
    pub interrupt: i64,
    /// How many. Wraps around.
    pub interrupts: u32,
}

const _: () = assert!(size_of::<Core>() == 48);

pub fn cores() -> Result<Vec<Core>> {
    // Windows reports on at most 64 at a time.
    let mut cores = vec![Core::default(); 64];
    let mut written = 0;
    // SAFETY: the buffer is writable for the size given.
    let status = unsafe {
        NtQuerySystemInformation(
            SystemProcessorPerformanceInformation,
            cores.as_mut_ptr().cast(),
            size_of_val(&cores[..]) as u32,
            &mut written,
        )
    };
    if status < 0 {
        bail!("reading CPU times failed: status {status:#x}");
    }
    cores.truncate(written as usize / size_of::<Core>());
    Ok(cores)
}

#[derive(Debug, Clone, Copy)]
pub struct Memory {
    pub total: u64,
    pub free: u64,
}

pub fn memory() -> Result<Memory> {
    let mut status =
        MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: `status` is writable, and says how big it is.
    if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 {
        bail!("reading memory use failed: {}", std::io::Error::last_os_error());
    }
    Ok(Memory { total: status.ullTotalPhys, free: status.ullAvailPhys })
}

#[derive(Debug, Clone)]
pub struct Drive {
    /// Such as `C:`.
    pub name: String,
    pub total: u64,
    pub free: u64,
}

/// The drive Windows is on.
pub fn drive() -> Result<Drive> {
    drive_at(std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()))
}

/// All drives in the PC, without USB sticks, discs and network drives.
pub fn drives() -> Vec<Drive> {
    const FIXED: u32 = 3;
    let names = ('A'..='Z').map(|letter| format!("{letter}:"));
    let fixed = names.filter(|name| {
        let path: Vec<u16> = format!("{name}\\").encode_utf16().chain([0]).collect();
        // SAFETY: the path ends with a 0.
        unsafe { GetDriveTypeW(path.as_ptr()) == FIXED }
    });
    fixed.filter_map(|name| drive_at(name).ok()).collect()
}

fn drive_at(name: String) -> Result<Drive> {
    let path: Vec<u16> = format!("{name}\\").encode_utf16().chain([0]).collect();
    let (mut total, mut free) = (0, 0);
    // SAFETY: the path ends with a 0, and the out-pointers are valid or optional.
    if unsafe { GetDiskFreeSpaceExW(path.as_ptr(), null_mut(), &mut total, &mut free) } == 0 {
        bail!("reading the free space failed: {}", std::io::Error::last_os_error());
    }
    Ok(Drive { name, total, free })
}

/// A disk's counters so far.
#[derive(Debug, Clone, Copy, Default)]
pub struct DiskUse {
    /// Reads and writes. Wraps around.
    pub operations: u32,
    /// Time spent on them together, in 100 ns units.
    pub time: i64,
    pub bytes: i64,
    /// Time with nothing to do, and when this was read, in 100 ns units.
    pub idle: i64,
    pub at: i64,
}

/// The PC's disks, kept open between samples.
pub struct Disks(pub(super) Vec<Disk>);

pub(super) struct Disk(pub(super) HANDLE);

// SAFETY: a file handle works on any thread.
unsafe impl Send for Disk {}

impl Drop for Disk {
    fn drop(&mut self) {
        // SAFETY: the handle is open.
        unsafe { CloseHandle(self.0) };
    }
}

impl Disks {
    pub fn open() -> Self {
        let disks = (0..16).filter_map(|n| {
            let path: Vec<u16> =
                format!(r"\\.\PhysicalDrive{n}").encode_utf16().chain([0]).collect();
            let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
            // SAFETY: the path ends with a 0. No access rights are asked for, which is
            // enough for the counters and needs no admin.
            let handle = unsafe {
                CreateFileW(path.as_ptr(), 0, share, null(), OPEN_EXISTING, 0, null_mut())
            };
            (handle != INVALID_HANDLE_VALUE).then_some(Disk(handle))
        });
        Self(disks.collect())
    }

    /// In the same order each time. Zeros for a disk that was unplugged.
    pub fn sample(&self) -> Vec<DiskUse> {
        self.0.iter().map(|disk| disk.sample().unwrap_or_default()).collect()
    }
}

impl Disk {
    fn sample(&self) -> Option<DiskUse> {
        let mut now = DISK_PERFORMANCE::default();
        let mut written = 0;
        // SAFETY: an open handle, and `now` is writable for its size.
        let ok = unsafe {
            DeviceIoControl(
                self.0,
                IOCTL_DISK_PERFORMANCE,
                null(),
                0,
                (&raw mut now).cast(),
                size_of::<DISK_PERFORMANCE>() as u32,
                &mut written,
                null_mut(),
            )
        };
        (ok != 0).then(|| DiskUse {
            operations: now.ReadCount.wrapping_add(now.WriteCount),
            time: now.ReadTime + now.WriteTime,
            bytes: now.BytesRead + now.BytesWritten,
            idle: now.IdleTime,
            at: now.QueryTime,
        })
    }
}

/// Bytes so far, over all network adapters.
#[derive(Debug, Clone, Copy, Default)]
pub struct Network {
    pub received: u64,
    pub sent: u64,
}

pub fn network() -> Result<Network> {
    let mut table: *mut MIB_IF_TABLE2 = null_mut();
    // SAFETY: a valid out-pointer.
    let error = unsafe { GetIfTable2(&mut table) };
    if error != 0 {
        bail!("reading network use failed: error {error}");
    }
    let mut total = Network::default();
    // SAFETY: the table holds `NumEntries` rows, and is freed once, after the last use.
    unsafe {
        let first = (&raw const (*table).Table).cast::<MIB_IF_ROW2>();
        for row in std::slice::from_raw_parts(first, (*table).NumEntries as usize) {
            // Only real adapters. Windows also lists every filter on top of one, with the
            // same traffic.
            let hardware = row.InterfaceAndOperStatusFlags._bitfield & 1 != 0;
            if hardware && row.OperStatus == IfOperStatusUp {
                total.received += row.InOctets;
                total.sent += row.OutOctets;
            }
        }
        FreeMibTable(table.cast::<c_void>());
    }
    Ok(total)
}

/// A network cable's connection.
#[derive(Debug, Clone, PartialEq)]
pub struct Wired {
    /// Stays the same for an adapter.
    pub id: String,
    /// The adapter, such as `Realtek Gaming 2.5GbE Family Controller`.
    pub adapter: String,
    pub mbps: u32,
}

/// The network cables in use.
pub fn wired() -> Result<Vec<Wired>> {
    const ETHERNET: u32 = 6;
    const CABLE: i32 = 14; // NdisPhysicalMedium802_3. Bluetooth and others look like Ethernet too.
    let mut table: *mut MIB_IF_TABLE2 = null_mut();
    // SAFETY: a valid out-pointer.
    let error = unsafe { GetIfTable2(&mut table) };
    if error != 0 {
        bail!("reading the network adapters failed: error {error}");
    }
    let mut found = Vec::new();
    // SAFETY: the table holds `NumEntries` rows, and is freed once, after the last use.
    unsafe {
        let first = (&raw const (*table).Table).cast::<MIB_IF_ROW2>();
        for row in std::slice::from_raw_parts(first, (*table).NumEntries as usize) {
            let hardware = row.InterfaceAndOperStatusFlags._bitfield & 1 != 0;
            let up = row.OperStatus == IfOperStatusUp;
            let mbps = (row.TransmitLinkSpeed / 1_000_000) as u32;
            if hardware && up && mbps > 0 && row.Type == ETHERNET && row.PhysicalMediumType == CABLE
            {
                let name = &row.Description;
                let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
                let guid = row.InterfaceGuid;
                found.push(Wired {
                    id: format!("{:08x}{:04x}{:04x}", guid.data1, guid.data2, guid.data3)
                        + &guid.data4.iter().map(|b| format!("{b:02x}")).collect::<String>(),
                    adapter: String::from_utf16_lossy(&name[..end]),
                    mbps,
                });
            }
        }
        FreeMibTable(table.cast::<c_void>());
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_pc_makes_sense() {
        let cores = cores().unwrap();
        assert!(!cores.is_empty());
        assert!(cores.iter().all(|c| c.idle <= c.kernel && c.user > 0));
        let memory = memory().unwrap();
        assert!(memory.free > 0 && memory.free < memory.total);
        let drive = drive().unwrap();
        assert!(drive.free < drive.total);
        assert!(awake_ms() > 0);
        network().unwrap();
        wired().unwrap();
    }
}
