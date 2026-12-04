//! What kind of PC it is. Nothing that says whose: no names, serial numbers or licenses.

use windows_registry::{Key, LOCAL_MACHINE};
use windows_sys::Win32::System::SystemInformation::GetTickCount64;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pc {
    /// Such as `Dell Inc. Inspiron 15 3520`. PCs that were built by hand often say nothing
    /// useful.
    pub model: String,
    pub board: String,
    /// The date of the BIOS, which says roughly how old the PC is.
    pub bios: String,
    pub cpu: String,
    pub gpus: Vec<Gpu>,
    /// Such as `Windows 11 Pro 25H2 (26200.9974)`.
    pub windows: String,
    /// How long ago it started (ms). "Shut down" doesn't always count as one: with fast
    /// startup, only "Restart" does.
    pub up_ms: u64,
    /// Windows wants to restart, to finish an update.
    pub restart_waiting: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Gpu {
    pub name: String,
    pub driver: String,
    pub driver_date: String,
}

pub fn sample() -> Pc {
    let bios = LOCAL_MACHINE.open(r"HARDWARE\DESCRIPTION\System\BIOS").ok();
    let cpu = LOCAL_MACHINE.open(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0").ok();
    let join = |names: [&str; 2]| names.map(|name| text(&bios, name)).join(" ").trim().to_string();
    let exists = |path: &str| LOCAL_MACHINE.open(path).is_ok();
    Pc {
        model: join(["SystemManufacturer", "SystemProductName"]),
        board: join(["BaseBoardManufacturer", "BaseBoardProduct"]),
        bios: join(["BIOSVersion", "BIOSReleaseDate"]),
        cpu: text(&cpu, "ProcessorNameString"),
        gpus: gpus(),
        windows: windows(),
        // SAFETY: no arguments.
        up_ms: unsafe { GetTickCount64() },
        restart_waiting: exists(
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired",
        ) || exists(
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending",
        ),
    }
}

fn text(key: &Option<Key>, name: &str) -> String {
    let text = key.as_ref().and_then(|key| key.get_string(name).ok());
    text.unwrap_or_default().trim_matches(|c: char| c == '\0' || c.is_whitespace()).into()
}

fn windows() -> String {
    let key = LOCAL_MACHINE.open(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion").ok();
    let update = key.as_ref().and_then(|key| key.get_u32("UBR").ok()).unwrap_or(0);
    describe_windows(
        &text(&key, "ProductName"),
        &text(&key, "DisplayVersion"),
        &text(&key, "CurrentBuild"),
        update,
    )
}

fn describe_windows(product: &str, version: &str, build: &str, update: u32) -> String {
    // Windows 11 still calls itself 10 there.
    let is_11 = build.parse().is_ok_and(|build: u32| build >= 22_000);
    let product =
        if is_11 { product.replace("Windows 10", "Windows 11") } else { product.to_string() };
    format!("{product} {version} ({build}.{update})")
}

fn gpus() -> Vec<Gpu> {
    const DISPLAY_ADAPTERS: &str =
        r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
    let Ok(adapters) = LOCAL_MACHINE.open(DISPLAY_ADAPTERS) else { return Vec::new() };
    let Ok(names) = adapters.keys() else { return Vec::new() };
    let gpus = names.filter_map(|name| {
        let key = Some(adapters.open(name).ok()?);
        let name = text(&key, "DriverDesc");
        let driver = text(&key, "DriverVersion");
        (!name.is_empty()).then(|| Gpu { name, driver, driver_date: text(&key, "DriverDate") })
    });
    gpus.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_versions() {
        assert_eq!(
            describe_windows("Windows 10 Pro", "25H2", "26200", 9974),
            "Windows 11 Pro 25H2 (26200.9974)"
        );
        assert_eq!(
            describe_windows("Windows 10 Home", "22H2", "19045", 1),
            "Windows 10 Home 22H2 (19045.1)"
        );
    }

    #[test]
    fn this_pc_can_be_described() {
        let pc = sample();
        assert!(!pc.cpu.is_empty() && pc.windows.contains("Windows") && pc.up_ms > 0);
    }
}
