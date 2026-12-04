//! The apps that start when someone signs in, and what each has cost since. Reads only: it
//! changes nothing.
//!
//! What an app is comes from its own file, and what it costs is measured. There's no list of
//! known apps on purpose: it would never be complete, and would need looking after.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE, Type};

use crate::{
    process,
    samplers::processes::{self, Sample},
};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_32_BIT: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
/// Where Task Manager keeps what's been turned off.
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";
const FOLDER: &str = r"Microsoft\Windows\Start Menu\Programs\Startup";
const STORE_TASKS: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData";
const STORE_APPS: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages";
/// Programs that run something else, so their cost says nothing about one entry.
const HOSTS: &[&str] = &[
    "cmd.exe",
    "conhost.exe",
    "explorer.exe",
    "mshta.exe",
    "powershell.exe",
    "pwsh.exe",
    "rundll32.exe",
    "wscript.exe",
];

#[derive(Debug, Clone, PartialEq)]
pub struct StartupApp {
    /// The same each time.
    pub key: String,
    pub title: String,
    /// The company that made it, if its file says.
    pub maker: Option<String>,
    pub on: bool,
    /// What its running processes have used. `None` if that can't be told apart from others.
    pub cost: Option<Cost>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Cost {
    pub processes: usize,
    /// CPU time so far.
    pub cpu_ms: u64,
    pub private_bytes: u64,
    /// How long the oldest of them has run.
    pub running_ms: u64,
}

/// Which files belong to an app. Lowercase paths without the drive, such as
/// `\program files\app`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Files {
    /// Everything under it.
    Folder(String),
    One(String),
    Unknown,
}

impl Files {
    fn of(program: &Path) -> Self {
        let path = driveless(&program.to_string_lossy());
        let Some((folder, name)) = path.rsplit_once('\\') else { return Self::Unknown };
        if HOSTS.contains(&name) {
            return Self::Unknown;
        }
        // Folders that many programs share.
        let shared = folder.starts_with(r"\windows")
            || folder.matches('\\').count() < 2
            || folder.ends_with(r"\downloads")
            || folder.ends_with(r"\desktop");
        if shared { Self::One(path) } else { Self::Folder(folder.into()) }
    }

    fn contain(&self, path: &str) -> bool {
        match self {
            // Steam keeps its games in its own folder, and they aren't its cost.
            Self::Folder(folder) => path
                .strip_prefix(folder.as_str())
                .is_some_and(|rest| rest.starts_with('\\') && !rest.contains(r"\steamapps\")),
            Self::One(file) => path == file,
            Self::Unknown => false,
        }
    }
}

/// Without `C:`, `\\?\C:` or `\Device\HarddiskVolume3`, and lowercase.
fn driveless(path: &str) -> String {
    let path = path.to_lowercase();
    let path = path.strip_prefix(r"\\?\").unwrap_or(&path);
    if let Some(rest) = path.strip_prefix(r"\device\") {
        return rest.find('\\').map_or(String::new(), |at| rest[at..].into());
    }
    path.split_once(':').map_or(path, |(_, rest)| rest).into()
}

struct Entry {
    title: String,
    maker: Option<String>,
    on: bool,
    files: Files,
}

impl Entry {
    /// `name` is for when the program's file doesn't say what it is.
    fn new(name: &str, program: Option<PathBuf>, on: bool) -> Self {
        // Without short names such as PROGRA~1.
        let program = program.map(|p| p.canonicalize().unwrap_or(p));
        let files = program.as_deref().map_or(Files::Unknown, Files::of);
        // A host's own name would be misleading.
        let known = program.filter(|_| files != Files::Unknown);
        let details = known.map(|p| process::details(&p)).unwrap_or_default();
        Self {
            title: details.description.unwrap_or_else(|| name.into()),
            maker: details.maker,
            on,
            files,
        }
    }
}

/// Every app that's set to start, or was and is turned off. The costliest first.
pub fn find(running: &[Sample]) -> Vec<StartupApp> {
    let mut entries = run_entries();
    entries.extend(folder_entries());
    entries.extend(store_entries());
    let paths: Vec<(&Sample, String)> = running
        .iter()
        .filter_map(|s| Some((s, driveless(&processes::image_path(s.id.pid)?))))
        .collect();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    put_together(entries, &paths, now)
}

fn put_together(entries: Vec<Entry>, running: &[(&Sample, String)], now: i64) -> Vec<StartupApp> {
    let mut apps: HashMap<String, (StartupApp, Files)> = HashMap::new();
    for entry in entries {
        // Several entries in one folder are one app.
        let key = match &entry.files {
            Files::Folder(path) | Files::One(path) => path.clone(),
            Files::Unknown => entry.title.to_lowercase(),
        };
        let (app, _) = apps.entry(key.clone()).or_insert_with(|| {
            let Entry { title, maker, files, .. } = entry;
            (StartupApp { key, title, maker, on: false, cost: None }, files)
        });
        app.on |= entry.on;
    }
    let mut apps: Vec<StartupApp> = apps
        .into_values()
        .map(|(app, files)| {
            let known = files != Files::Unknown;
            StartupApp { cost: known.then(|| cost(&files, running, now)), ..app }
        })
        .collect();
    let used = |a: &StartupApp| a.cost.unwrap_or_default();
    apps.sort_by_key(|a| {
        (std::cmp::Reverse((used(a).cpu_ms, used(a).private_bytes)), a.title.to_lowercase())
    });
    apps
}

fn cost(files: &Files, running: &[(&Sample, String)], now: i64) -> Cost {
    let mut cost = Cost::default();
    for (s, _) in running.iter().filter(|(_, path)| files.contain(path)) {
        cost.processes += 1;
        // In 100 ns units.
        cost.cpu_ms += (s.cpu / 10_000) as u64;
        cost.private_bytes += s.private_bytes;
        cost.running_ms = cost.running_ms.max((now - s.id.started_ms()).max(0) as u64);
    }
    cost
}

fn run_entries() -> Vec<Entry> {
    let places = [
        (CURRENT_USER, RUN, "Run"),
        (LOCAL_MACHINE, RUN, "Run"),
        (LOCAL_MACHINE, RUN_32_BIT, "Run32"),
    ];
    let mut entries = Vec::new();
    for (root, path, approved) in places {
        let Ok(key) = root.open(path) else { continue };
        let Ok(values) = key.values() else { continue };
        let on = Approved::read(root, approved);
        for (name, value) in values {
            if !matches!(value.ty(), Type::String | Type::ExpandString) {
                continue;
            }
            if let Ok(command) = String::try_from(value) {
                entries.push(Entry::new(&name, program(&command), on.is_on(&name)));
            }
        }
    }
    entries
}

fn folder_entries() -> Vec<Entry> {
    let mut entries = Vec::new();
    for (root, base) in [(CURRENT_USER, "APPDATA"), (LOCAL_MACHINE, "ProgramData")] {
        let Some(base) = std::env::var_os(base) else { continue };
        let Ok(files) = fs::read_dir(Path::new(&base).join(FOLDER)) else { continue };
        let on = Approved::read(root, "StartupFolder");
        for path in files.filter_map(|f| Some(f.ok()?.path())) {
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let title = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let program = match path.extension().map(|e| e.to_ascii_lowercase()) {
                Some(e) if e == "ini" => continue,
                Some(e) if e == "lnk" => fs::read(&path).ok().and_then(|l| shortcut_target(&l)),
                Some(e) if e == "exe" => Some(path),
                _ => None,
            };
            entries.push(Entry::new(&title, program, on.is_on(&name)));
        }
    }
    entries
}

/// What's been turned off in Task Manager, from one place.
struct Approved(Option<Key>);

impl Approved {
    fn read(root: &Key, name: &str) -> Self {
        Self(root.open(format!(r"{APPROVED}\{name}")).ok())
    }

    fn is_on(&self, name: &str) -> bool {
        // Odd for off. Nothing there means it was never turned off.
        let state = self.0.as_ref().and_then(|key| key.get_value(name).ok());
        state.is_none_or(|state| state.first().is_none_or(|first| first % 2 == 0))
    }
}

fn store_entries() -> Vec<Entry> {
    let (Ok(tasks), Ok(apps)) = (CURRENT_USER.open(STORE_TASKS), CURRENT_USER.open(STORE_APPS))
    else {
        return Vec::new();
    };
    let (Ok(families), Ok(installed)) = (tasks.keys(), apps.keys()) else { return Vec::new() };
    let installed: Vec<String> = installed.collect();
    let mut entries = Vec::new();
    for family in families {
        let Some(on) = tasks.open(&family).ok().and_then(|family| store_state(&family)) else {
            continue;
        };
        // What's left of an app that was removed has no package.
        let Some(package) = installed.iter().find(|p| is_of_family(p, &family)) else { continue };
        let Ok(details) = apps.open(package) else { continue };
        let name = family.split('_').next().unwrap_or(&family);
        let title = details.get_string("DisplayName").ok().filter(|t| !t.is_empty());
        let title = title.and_then(|title| match title.strip_prefix("ms-resource:") {
            Some(resource) => process::resource_text(package, name, resource),
            None => Some(title),
        });
        let folder = details.get_string("PackageRootFolder").ok();
        entries.push(Entry {
            title: title.unwrap_or_else(|| name.rsplit('.').next().unwrap_or(name).into()),
            maker: None,
            on,
            files: folder.map_or(Files::Unknown, |f| Files::Folder(driveless(&f))),
        });
    }
    entries
}

/// Whether any of a Store app's startup tasks is on. `None` if it has none.
fn store_state(family: &Key) -> Option<bool> {
    let states = family.keys().ok()?.filter_map(|task| {
        let task = family.open(task).ok()?;
        // Other things are kept here too, but only startup tasks have both.
        task.get_u32("UserEnabledStartupOnce").ok()?;
        task.get_u32("State").ok()
    });
    // 2 is on, and 4 is on by an administrator's choice.
    states.map(|state| matches!(state, 2 | 4)).reduce(|a, b| a | b)
}

/// Whether a package such as `Maker.App_1.2.0.0_x64__8wekyb3d8bbwe` belongs to the family
/// `Maker.App_8wekyb3d8bbwe`. Packages with only languages or images don't count.
fn is_of_family(package: &str, family: &str) -> bool {
    let Some((name, maker)) = family.rsplit_once('_') else { return false };
    let rest = package.strip_prefix(name).and_then(|rest| rest.strip_prefix('_'));
    rest.is_some_and(|rest| rest.ends_with(&format!("__{maker}")))
}

/// The program a command runs. Paths with spaces don't always have quotes.
fn program(command: &str) -> Option<PathBuf> {
    let command = expand(command.trim());
    if let Some(quoted) = command.strip_prefix('"') {
        return quoted.split('"').next().map(PathBuf::from);
    }
    let end = command
        .to_ascii_lowercase()
        .match_indices(".exe")
        .map(|(at, exe)| at + exe.len())
        .find(|&end| command[end..].chars().next().is_none_or(char::is_whitespace));
    let path = end.map_or_else(|| command.split_whitespace().next(), |end| Some(&command[..end]));
    path.map(PathBuf::from)
}

/// Fills in names such as `%windir%`.
fn expand(text: &str) -> String {
    let parts: Vec<&str> = text.split('%').collect();
    // Every second part is between two signs.
    if parts.len().is_multiple_of(2) {
        return text.into();
    }
    let fill = |(i, part): (usize, &&str)| match i % 2 {
        0 => (*part).to_string(),
        _ => std::env::var(part).unwrap_or_else(|_| format!("%{part}%")),
    };
    parts.iter().enumerate().map(fill).collect()
}

/// The local file a shortcut (.lnk) points to. Microsoft documents the format as MS-SHLLINK.
fn shortcut_target(link: &[u8]) -> Option<PathBuf> {
    const HEADER: usize = 76;
    const HAS_ID_LIST: u32 = 1;
    const HAS_LINK_INFO: u32 = 2;
    let u32_at = |at: usize| Some(u32::from_le_bytes(link.get(at..at + 4)?.try_into().ok()?));
    let flags = u32_at(20)?;
    if flags & HAS_LINK_INFO == 0 {
        return None;
    }
    let mut info = HEADER;
    if flags & HAS_ID_LIST != 0 {
        info += 2 + usize::from(u16::from_le_bytes(link.get(info..info + 2)?.try_into().ok()?));
    }
    // With a longer header, there's a Unicode path too.
    if u32_at(info + 4)? >= 0x24 {
        let start = info + u32_at(info + 28)? as usize;
        let wide = link.get(start..)?.as_chunks().0.iter().map(|&c| u16::from_le_bytes(c));
        let path: Vec<u16> = wide.take_while(|&c| c != 0).collect();
        return Some(PathBuf::from(String::from_utf16_lossy(&path)));
    }
    let start = info + u32_at(info + 16)? as usize;
    let path: Vec<u8> = link.get(start..)?.iter().copied().take_while(|&c| c != 0).collect();
    Some(PathBuf::from(String::from_utf8_lossy(&path).into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::samplers::processes::Id;

    #[test]
    fn programs_in_commands() {
        let program = |command| program(command).unwrap().to_string_lossy().into_owned();
        assert_eq!(
            program(r#""C:\Program Files\A b\a.exe" -silent"#),
            r"C:\Program Files\A b\a.exe"
        );
        assert_eq!(program(r"C:\Program Files\A b\a.exe --startup"), r"C:\Program Files\A b\a.exe");
        assert_eq!(program(r"C:\my.exe.files\a.EXE"), r"C:\my.exe.files\a.EXE");
        assert_eq!(program("tool -x"), "tool");
        let windows = std::env::var("windir").unwrap();
        assert_eq!(program(r"%windir%\a.exe"), format!(r"{windows}\a.exe"));
        assert_eq!(expand("100% %no-such-name%"), "100% %no-such-name%");
    }

    #[test]
    fn files_of_an_app() {
        let of = |path| Files::of(Path::new(path));
        let app = of(r"C:\Program Files (x86)\Steam\steam.exe");
        assert!(
            app.contain(&driveless(
                r"\Device\HarddiskVolume3\Program Files (x86)\Steam\bin\web.exe"
            ))
        );
        assert!(!app.contain(r"\program files (x86)\steam\steamapps\common\game\game.exe"));
        assert!(!app.contain(r"\program files (x86)\steam tools\other.exe"));
        // These folders hold other programs too.
        for path in
            [r"C:\Windows\System32\tray.exe", r"C:\tools\a.exe", r"C:\Users\me\Downloads\a.exe"]
        {
            assert_eq!(of(path), Files::One(driveless(path)));
        }
        assert_eq!(of(r"C:\Windows\System32\rundll32.exe"), Files::Unknown);
    }

    #[test]
    fn store_packages() {
        let family = "Maker.App_abc";
        assert!(is_of_family("Maker.App_1.2.0.0_x64__abc", family));
        assert!(!is_of_family("Maker.AppRuntime_1.2.0.0_x64__abc", family));
        assert!(!is_of_family("Maker.App_1.2.0.0_neutral_split.scale-100_abc", family));
    }

    #[test]
    fn entries_of_one_app_are_put_together() {
        let entry = |title: &str, on, files| Entry { title: title.into(), maker: None, on, files };
        let folder = |path: &str| Files::Folder(path.into());
        let entries = vec![
            entry("Light", true, folder(r"\apps\light")),
            entry("Sync", false, folder(r"\apps\sync")),
            entry("Sync photos", true, folder(r"\apps\sync")),
            entry("Script", false, Files::Unknown),
        ];
        // Windows file times count 100 ns units from 1601.
        let id = |pid, ms: i64| Id { pid, created: (ms + 11_644_473_600_000) * 10_000 };
        let sample = |id, cpu| Sample {
            id,
            parent_pid: 1,
            name: String::new(),
            cpu,
            private_bytes: 100,
            io_bytes: 0,
            page_reads: 0,
        };
        let (a, b, c) =
            (sample(id(1, 1000), 50_000), sample(id(2, 4000), 70_000), sample(id(3, 0), 90_000));
        let running = [
            (&a, r"\apps\sync\a.exe".to_string()),
            (&b, r"\apps\sync\bin\b.exe".to_string()),
            (&c, r"\apps\other\c.exe".to_string()),
        ];
        let apps = put_together(entries, &running, 11_000);
        let titles: Vec<&str> = apps.iter().map(|a| a.title.as_str()).collect();
        assert_eq!(titles, ["Sync", "Light", "Script"]);
        assert!(apps[0].on);
        let cost = Cost { processes: 2, cpu_ms: 12, private_bytes: 200, running_ms: 10_000 };
        assert_eq!(apps[0].cost, Some(cost));
        assert_eq!((apps[1].cost, apps[2].cost), (Some(Cost::default()), None));
    }

    #[test]
    fn shortcuts() {
        let mut link = vec![0u8; 76];
        link[20] = 3; // with an ID list and link info
        link.extend([2, 0, 9, 9]); // the ID list, 2 bytes long
        let mut info = [0u32; 7];
        (info[1], info[4]) = (0x1c, 0x1c);
        link.extend(info.iter().flat_map(|n| n.to_le_bytes()));
        link.extend(b"C:\\a\\b.exe\0more");
        assert_eq!(shortcut_target(&link), Some(PathBuf::from(r"C:\a\b.exe")));
        // Cut off anywhere, it's an answer or nothing, never a crash.
        (0..link.len()).for_each(|end| drop(shortcut_target(&link[..end])));
    }
}
