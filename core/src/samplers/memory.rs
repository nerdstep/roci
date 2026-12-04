//! How fast the memory runs, and how fast it was made to run. From the tables that the PC's
//! firmware leaves for Windows (SMBIOS).

use windows_sys::Win32::System::SystemInformation::GetSystemFirmwareTable;

/// A memory module. Speeds are in MT/s, which shops call MHz.
#[derive(Debug, Clone, PartialEq)]
pub struct Module {
    pub part: String,
    pub runs_at: u32,
    /// What its part number says, or the firmware if that's more.
    pub made_for: u32,
}

/// The modules in the PC. Doesn't change while it runs.
pub fn sample() -> Vec<Module> {
    const SMBIOS: u32 = u32::from_be_bytes(*b"RSMB");
    /// Before the tables: the version and their length.
    const HEADER: usize = 8;
    // SAFETY: asks for the size, then fills a buffer of that size.
    let tables = unsafe {
        let size = GetSystemFirmwareTable(SMBIOS, 0, std::ptr::null_mut(), 0);
        let mut tables = vec![0u8; size as usize];
        let written = GetSystemFirmwareTable(SMBIOS, 0, tables.as_mut_ptr(), size);
        tables.truncate(written as usize);
        tables
    };
    modules(tables.get(HEADER..).unwrap_or_default())
}

/// The speed they run at, and the one they could all run at if that's more.
pub fn speeds(modules: &[Module]) -> Option<(u32, Option<u32>)> {
    let now = modules.iter().map(|m| m.runs_at).min()?;
    // Modules run together, at the speed of the slowest.
    let could = modules.iter().map(|m| m.made_for).min()?;
    Some((now, Some(could).filter(|&could| could > now)))
}

fn modules(mut tables: &[u8]) -> Vec<Module> {
    const MEMORY_DEVICE: u8 = 17;
    let mut modules = Vec::new();
    // Each has a type and a length, its fields, then its texts, with an empty one at the end.
    while let Some(&[kind, len]) = tables.first_chunk::<2>() {
        let Some((fields, rest)) = tables.split_at_checked(len.max(4).into()) else { break };
        let end = rest.windows(2).position(|pair| pair == [0, 0]).unwrap_or(rest.len());
        if kind == MEMORY_DEVICE {
            let texts: Vec<&[u8]> = rest[..end].split(|&b| b == 0).collect();
            modules.extend(module(fields, &texts));
        }
        tables = rest.get(end + 2..).unwrap_or_default();
    }
    modules
}

fn module(fields: &[u8], texts: &[&[u8]]) -> Option<Module> {
    let short = |at: usize| Some(u16::from_le_bytes(*fields.get(at..)?.first_chunk()?));
    let long = |at: usize| Some(u32::from_le_bytes(*fields.get(at..)?.first_chunk()?));
    // From 65,535 on, the speed is in a longer field.
    let speed = |at, long_at| match short(at)? {
        0xFFFF => long(long_at),
        speed => Some(speed.into()),
    };
    // An empty slot.
    if short(0x0C)? == 0 {
        return None;
    }
    let runs_at = speed(0x20, 0x58).filter(|&speed| speed > 0)?;
    // Texts are numbered from 1.
    let part = usize::from(*fields.get(0x1A)?).checked_sub(1).and_then(|n| texts.get(n));
    let part = String::from_utf8_lossy(part.unwrap_or(&&b""[..])).trim().to_string();
    let firmware = speed(0x15, 0x54).unwrap_or(0);
    let made_for = part_speed(&part).unwrap_or(0).max(firmware).max(runs_at);
    Some(Module { part, runs_at, made_for })
}

/// The speed in a part number, such as `CMT32GX5M2B5600C36`. Many makers put it in, but not
/// all, and then there's nothing to say.
fn part_speed(part: &str) -> Option<u32> {
    let speed = |n: &u32| (2133..=9600).contains(n);
    // Kingston Fury: the kind of memory, then the speed without its zeros. KF560 is 6000.
    if let Some(digits) = part.strip_prefix("KF").and_then(|rest| rest.get(1..3)) {
        return digits.parse::<u32>().ok().map(|n| n * 100).filter(speed);
    }
    part.split(|c: char| !c.is_ascii_digit())
        .filter(|digits| digits.len() == 4)
        .filter_map(|digits| digits.parse().ok())
        // The odd ones come from thirds of 400.
        .find(|n| speed(n) && (n % 100 == 0 || matches!(n % 400, 133 | 266 | 333 | 66)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speeds_in_part_numbers() {
        assert_eq!(part_speed("CMT32GX5M2B5600C36"), Some(5600));
        assert_eq!(part_speed("F5-6000J3038F16G"), Some(6000));
        assert_eq!(part_speed("F4-2666C18-8GRS"), Some(2666));
        assert_eq!(part_speed("KF560C36-16"), Some(6000));
        assert_eq!(part_speed("KF432C16BB/8"), Some(3200));
        for silent in ["HMCG78AGBSA092N", "M425R2GA3BB0-CQKOL", "MTC8C1084S1SC48BA1", "KF", ""] {
            assert_eq!(part_speed(silent), None, "{silent}");
        }
    }

    #[test]
    fn modules_in_the_tables() {
        let device = |size: u16, part: &str| {
            let mut fields = [0u8; 0x22];
            (fields[0], fields[1], fields[0x1A]) = (17, 0x22, 2);
            fields[0x0C..0x0E].copy_from_slice(&size.to_le_bytes());
            fields[0x15..0x17].copy_from_slice(&4800u16.to_le_bytes());
            fields[0x20..0x22].copy_from_slice(&4800u16.to_le_bytes());
            [&fields[..], b"Maker\0", part.as_bytes(), b" \0\0"].concat()
        };
        let other = [&[1u8, 4, 0, 0][..], b"\0\0"].concat();
        let tables = [other, device(16384, "X5600C36"), device(0, ""), device(16384, "X")].concat();
        let found = modules(&tables);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0], Module { part: "X5600C36".into(), runs_at: 4800, made_for: 5600 });
        assert_eq!(speeds(&found), Some((4800, None)), "the other one wasn't made for more");
        assert_eq!(speeds(&found[..1]), Some((4800, Some(5600))));
        assert_eq!(speeds(&[]), None);
        // Cut off anywhere, it's fewer modules, never a crash.
        (0..tables.len()).for_each(|end| drop(modules(&tables[..end])));
    }
}
