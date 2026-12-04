//! What the PC's own drives say about their health. NVMe drives keep a report that anyone
//! may read. Others have one too, but it takes admin rights.

use std::{mem::size_of_val, ptr::null_mut};

use windows_sys::Win32::System::{IO::DeviceIoControl, Ioctl::IOCTL_STORAGE_QUERY_PROPERTY};

use super::system::{Disk, Disks};

#[derive(Debug, Clone, PartialEq)]
pub struct Drive {
    /// Tells drives apart, without being their serial number.
    pub id: String,
    /// Such as `WD_BLACK SN850X 2000GB`.
    pub name: String,
    /// It's a hard disk, not an SSD. `None` if the drive doesn't say.
    pub spins: Option<bool>,
    /// `None` for a drive that doesn't have one to read.
    pub report: Option<Report>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Report {
    /// A bit for each problem the drive knows of. 0 is fine.
    pub warnings: u8,
    pub celsius: i32,
    /// What's left to replace worn parts with, in percent...
    pub spare: u8,
    /// ...and what the drive calls too little.
    pub least_spare: u8,
    /// How much of its rated life is used, in percent. Can go over 100.
    pub worn: u8,
    pub bytes_written: u128,
    /// Times that data couldn't be read or written correctly.
    pub errors: u64,
}

/// The drives built into the PC. Not USB drives, which come and go.
pub fn sample() -> Vec<Drive> {
    Disks::open().0.iter().filter_map(drive).collect()
}

fn drive(disk: &Disk) -> Option<Drive> {
    const STORAGE_DEVICE_PROPERTY: u32 = 0;
    const ATA: u32 = 3;
    const RAID: u32 = 8;
    const SATA: u32 = 11;
    const NVME: u32 = 17;

    let about = query(disk, &[STORAGE_DEVICE_PROPERTY, 0, 0])?;
    if !matches!(u32_at(&about, 28)?, ATA | RAID | SATA | NVME) {
        return None;
    }
    let text = |at: usize| {
        let start = u32_at(&about, at).filter(|&start| start > 0)? as usize;
        let text = about.get(start..)?.split(|&b| b == 0).next()?;
        Some(String::from_utf8_lossy(text).trim().to_string()).filter(|t| !t.is_empty())
    };
    let name = text(16).unwrap_or_else(|| "Drive".into());
    let id = format!("{name} {:016x}", fingerprint(&text(24).unwrap_or_default()));
    Some(Drive { id, name, spins: spins(disk), report: report(disk) })
}

/// Moving a head to the data takes time, and only hard disks have one.
fn spins(disk: &Disk) -> Option<bool> {
    const SEEK_PENALTY_PROPERTY: u32 = 7;
    // The version and the size, then the answer.
    query(disk, &[SEEK_PENALTY_PROPERTY, 0, 0])?.get(8).map(|&penalty| penalty != 0)
}

/// The NVMe health log.
fn report(disk: &Disk) -> Option<Report> {
    const PROTOCOL_PROPERTY: u32 = 50;
    const NVME: u32 = 3;
    const LOG_PAGE: u32 = 2;
    const HEALTH: u32 = 2;
    const REQUEST: usize = 40;
    const LOG: usize = 512;
    // The property and the kind of query, then STORAGE_PROTOCOL_SPECIFIC_DATA: what to ask
    // for, and where in the answer to put it.
    let mut request = [0u32; (8 + REQUEST + LOG) / 4];
    request[0] = PROTOCOL_PROPERTY;
    request[2..6].copy_from_slice(&[NVME, LOG_PAGE, HEALTH, 0]);
    request[6..8].copy_from_slice(&[REQUEST as u32, LOG as u32]);
    let answer = query(disk, &request)?;
    parse(answer.get(8 + u32_at(&answer, 8 + 16)? as usize..)?)
}

fn parse(log: &[u8]) -> Option<Report> {
    let number = |at: usize| Some(u128::from_le_bytes(log.get(at..at + 16)?.try_into().ok()?));
    let kelvin = i32::from(u16::from_le_bytes([*log.get(1)?, *log.get(2)?]));
    Some(Report {
        warnings: log[0],
        celsius: kelvin - 273,
        spare: *log.get(3)?,
        least_spare: *log.get(4)?,
        worn: *log.get(5)?,
        // Counted in thousands of 512 bytes.
        bytes_written: number(48)?.saturating_mul(512_000),
        errors: number(160)?.try_into().unwrap_or(u64::MAX),
    })
}

/// Asks Windows about a drive. The request starts with which property it's about.
fn query(disk: &Disk, request: &[u32]) -> Option<Vec<u8>> {
    let mut answer = vec![0u8; 4096];
    let mut written = 0;
    // SAFETY: an open handle, and both buffers are valid for the sizes given.
    let ok = unsafe {
        DeviceIoControl(
            disk.0,
            IOCTL_STORAGE_QUERY_PROPERTY,
            request.as_ptr().cast(),
            size_of_val(request) as u32,
            answer.as_mut_ptr().cast(),
            answer.len() as u32,
            &mut written,
            null_mut(),
        )
    };
    answer.truncate(written as usize);
    (ok != 0).then_some(answer)
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// FNV-1a. The same in every version of ROCI, since it's saved.
fn fingerprint(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_health_log() {
        let mut log = [0u8; 512];
        log[0] = 4;
        log[1..3].copy_from_slice(&317u16.to_le_bytes());
        log[3..6].copy_from_slice(&[98, 10, 7]);
        log[48..64].copy_from_slice(&2_000_000u128.to_le_bytes());
        log[160..176].copy_from_slice(&3u128.to_le_bytes());
        let report = Report {
            warnings: 4,
            celsius: 44,
            spare: 98,
            least_spare: 10,
            worn: 7,
            bytes_written: 1_024_000_000_000,
            errors: 3,
        };
        assert_eq!(parse(&log), Some(report));
        assert_eq!(parse(&log[..100]), None);
    }

    #[test]
    fn this_pc_can_be_asked() {
        // A virtual machine can have none.
        for drive in sample() {
            assert!(!drive.name.is_empty() && drive.id.starts_with(&drive.name));
        }
        assert_eq!(fingerprint("a"), 0xaf63_dc4c_8601_ec8c);
    }
}
