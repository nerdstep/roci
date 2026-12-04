//! What changed on the PC lately, and what went wrong, from what Windows keeps anyway. Read
//! only when it's asked for.
//!
//! Windows logs hundreds of these a month. Nearly all are Store apps and virus definitions
//! updating themselves, which are left out: a list that nobody reads answers nothing.

use std::{
    collections::HashMap,
    path::Path,
    ptr::{null, null_mut},
};

use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE};
use windows_sys::Win32::{Foundation::FILETIME, System::Registry::RegQueryInfoKeyW};

use crate::{
    process,
    samplers::{
        events::{self, Event},
        processes::Id,
    },
};

/// Updates that come every few days or say nothing: virus definitions, the parts of the
/// antivirus, and the monthly malware scan.
const ROUTINE: &[&str] = &["KB2267602", "KB4052623", "KB5007651", "KB890830"];
/// So many programs in the same minute weren't installed. Something went over the whole list,
/// such as a new version of Windows.
const TOO_MANY: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    WindowsUpdate,
    Driver,
    Program,
    Crash,
    Freeze,
    /// Windows itself, or the whole PC.
    Failure,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    /// Milliseconds since 1970.
    pub at: i64,
    pub kind: Kind,
    pub title: String,
    /// Who made the program or driver.
    pub maker: Option<String>,
}

/// The newest first.
pub fn since(days: u32) -> Vec<Change> {
    // A log that can't be read shouldn't hide the others.
    let read = |log, source, id| {
        events::read(log, source, id, days).inspect_err(|e| eprintln!("{e:#}")).unwrap_or_default()
    };
    let mut changes = programs(days);
    let updates = read("System", "Microsoft-Windows-WindowsUpdateClient", 19);
    changes.extend(updates.iter().filter_map(update));
    let crashes = read("Application", "Application Error", 1000);
    changes.extend(crashes.iter().filter_map(|e| app(e, Kind::Crash, "AppPath", 10)));
    let freezes = read("Application", "Application Hang", 1002);
    changes.extend(freezes.iter().filter_map(|e| app(e, Kind::Freeze, "ExeFileName", 5)));
    let restarts = read("System", "Microsoft-Windows-Kernel-Power", 41);
    changes.extend(restarts.iter().map(|e| {
        let crashed = e.get("BugcheckCode", 0).is_some_and(|code| code != "0");
        failure(e, if crashed { "Windows crashed" } else { "The PC froze or lost power" })
    }));
    let graphics = read("System", "Display", 4101);
    changes
        .extend(graphics.iter().map(|e| failure(e, "The graphics driver crashed and recovered")));
    changes.sort_by_key(|c| std::cmp::Reverse(c.at));
    changes
}

fn failure(event: &Event, title: &str) -> Change {
    Change { at: event.at, kind: Kind::Failure, title: title.into(), maker: None }
}

/// What Windows Update installed, unless it's routine.
fn update(event: &Event) -> Option<Change> {
    let title = event.get("updateTitle", 0)?;
    if ROUTINE.iter().any(|kb| title.contains(kb)) {
        return None;
    }
    // Drivers have the maker, the kind and the version: `Realtek - Net - 11.17.420.2024`.
    let parts: Vec<&str> = title.split(" - ").map(str::trim).collect();
    let (kind, title, maker) = match parts[..] {
        [maker, what, version] if !title.contains("(KB") => {
            (Kind::Driver, format!("{maker} {what} driver {version}"), Some(maker.to_string()))
        }
        // Store apps have no KB number. Neither do programs, and those are found elsewhere.
        _ if !title.contains("(KB") => return None,
        // Without the build number at the end, such as `(26200.9974)`.
        _ => {
            let end = title.rfind(" (").filter(|&at| !title[at..].contains("KB"));
            (Kind::WindowsUpdate, title[..end.unwrap_or(title.len())].to_string(), None)
        }
    };
    Some(Change { at: event.at, kind, title, maker })
}

fn app(event: &Event, kind: Kind, path: &str, path_place: usize) -> Option<Change> {
    let name = event.get("AppName", 0)?;
    // One program runs many of Windows' services, and the name says which one it was.
    let title = if let Some(service) = name.strip_prefix("svchost.exe_") {
        format!("Windows service {service}")
    } else {
        let path = event.get(path, path_place);
        let description = path.and_then(|path| process::details(Path::new(path)).description);
        description.unwrap_or_else(|| name.trim_end_matches(".exe").into())
    };
    Some(Change { at: event.at, kind, title, maker: None })
}

/// The programs that were installed or updated. Windows only keeps the last time for each.
fn programs(days: u32) -> Vec<Change> {
    const INSTALLED: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
    const INSTALLED_32_BIT: &str =
        r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall";
    let places =
        [(LOCAL_MACHINE, INSTALLED), (LOCAL_MACHINE, INSTALLED_32_BIT), (CURRENT_USER, INSTALLED)];
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let since = now.map_or(0, |now| now.as_millis() as i64) - i64::from(days) * 24 * 3_600_000;
    let mut found = Vec::new();
    for (root, path) in places {
        let Ok(list) = root.open(path) else { continue };
        let Ok(names) = list.keys() else { continue };
        found.extend(names.filter_map(|name| program(&list.open(name).ok()?)));
    }
    without_sweeps(found).into_iter().filter(|c| c.at >= since).collect()
}

fn program(entry: &Key) -> Option<Change> {
    let text = |name| entry.get_string(name).ok().filter(|text| !text.trim().is_empty());
    // Parts of other programs, and what Windows hides from its own list.
    if entry.get_u32("SystemComponent").is_ok_and(|hidden| hidden == 1)
        || text("ParentKeyName").is_some()
    {
        return None;
    }
    let name = text("DisplayName")?;
    let title = with_version(&name, text("DisplayVersion").as_deref());
    let lower = name.to_lowercase();
    let is_driver =
        lower.contains("driver") || lower.contains("chipset") || lower.starts_with("amd software");
    let kind = if is_driver { Kind::Driver } else { Kind::Program };
    Some(Change { at: changed(entry)?, kind, title, maker: text("Publisher") })
}

/// When a key was last written to.
fn changed(key: &Key) -> Option<i64> {
    let mut time = FILETIME::default();
    // SAFETY: an open key, a valid out-pointer, and the others are optional.
    let error = unsafe {
        RegQueryInfoKeyW(
            key.as_raw(),
            null_mut(),
            null_mut(),
            null(),
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
            &mut time,
        )
    };
    let created = (i64::from(time.dwHighDateTime) << 32) | i64::from(time.dwLowDateTime);
    (error == 0).then(|| Id { pid: 0, created }.started_ms())
}

/// The name with a short version, unless it has one already.
fn with_version(name: &str, version: Option<&str>) -> String {
    let name = name.trim().trim_end_matches(" (User)");
    let Some(version) = version else { return name.into() };
    let short: Vec<&str> = version.trim().split('.').take(3).collect();
    let short = short.join(".");
    if name.contains(&short) { name.into() } else { format!("{name} {short}") }
}

/// Leaves out the programs that only look changed. See `TOO_MANY`.
fn without_sweeps(changes: Vec<Change>) -> Vec<Change> {
    let minute = |c: &Change| c.at / 60_000;
    let mut counts: HashMap<i64, usize> = HashMap::new();
    for change in &changes {
        *counts.entry(minute(change)).or_default() += 1;
    }
    changes.into_iter().filter(|c| counts[&minute(c)] < TOO_MANY).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn installed(title: &str) -> Option<(Kind, String)> {
        let event = Event::with(0, &[("updateTitle", title)]);
        update(&event).map(|c| (c.kind, c.title))
    }

    #[test]
    fn updates() {
        assert_eq!(
            installed("2026-11 Security Update (KB5132061) (26200.9974)"),
            Some((Kind::WindowsUpdate, "2026-11 Security Update (KB5132061)".into()))
        );
        assert_eq!(
            installed("Realtek - Net - 11.17.420.2024"),
            Some((Kind::Driver, "Realtek Net driver 11.17.420.2024".into()))
        );
        for routine in [
            "9WZDNCRFJBH4-Microsoft.Windows.Photos",
            "PowerShell LTS v7.6.10 (x64)",
            "Windows Malicious Software Removal Tool x64 - v5.147 (KB890830)",
            "Security Intelligence Update for Microsoft Defender - KB2267602 (Version 1.4) - Current",
        ] {
            assert_eq!(installed(routine), None, "{routine}");
        }
    }

    #[test]
    fn crashes() {
        let crash = |name| app(&Event::with(5, &[("AppName", name)]), Kind::Crash, "AppPath", 10);
        assert_eq!(crash("tool.exe").unwrap().title, "tool");
        assert_eq!(crash("svchost.exe_camsvc").unwrap().title, "Windows service camsvc");
    }

    #[test]
    fn versions() {
        let title = |name, version| with_version(name, Some(version));
        assert_eq!(title("Google Chrome", "158.0.8127.89"), "Google Chrome 158.0.8127");
        assert_eq!(
            title("NVIDIA Graphics Driver 621.40", "621.40"),
            "NVIDIA Graphics Driver 621.40"
        );
        assert_eq!(title("Editor (User)", "1.149.0"), "Editor 1.149.0");
        assert_eq!(with_version("Bun", None), "Bun");
    }

    #[test]
    fn a_sweep_is_not_an_install() {
        let change = |at| Change { at, kind: Kind::Program, title: "A".into(), maker: None };
        let mut changes: Vec<Change> = (0..TOO_MANY as i64).map(change).collect();
        changes.push(change(120_000));
        assert_eq!(without_sweeps(changes), [change(120_000)]);
    }

    #[test]
    fn this_pc_can_be_read() {
        let changes = since(365);
        assert!(changes.is_sorted_by(|a, b| a.at >= b.at));
        assert!(changes.iter().all(|c| !c.title.is_empty()));
    }
}
