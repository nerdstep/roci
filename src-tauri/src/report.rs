//! The Get help page: makes a report to send to someone who helps with the PC.
//!
//! Someone may have installed ROCI a minute ago, just for this. So it measures for a moment,
//! and uses what Windows has counted since each app started, rather than only what ROCI saw.

use std::{
    collections::HashMap,
    fs,
    os::windows::process::CommandExt,
    path::PathBuf,
    process::Command,
    sync::Mutex,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result};
use roci_core::{
    busy,
    limits::low_space,
    meter::Meter,
    report::{self, Report, Section, duration, local_time, size},
    samplers::{
        health,
        pc::{self, Pc},
        processes::{self, Sample},
        system::{self, Drive},
    },
    startup,
};
use serde::Serialize;
use tauri::{AppHandle, Manager, State};

use crate::{
    busy::BusyApps,
    changes::{self, ChangeInfo},
    disks::{self, DriveInfo, Drives},
    limits::{self, LimitInfo, RunningLow},
    monitor::{self, AppInfo},
    notify::Alerts,
    recordings::{RecordingInfo, Recordings},
    watchdog::{self, SettingInfo, Watch},
};

const MEASURE_SECONDS: u32 = 10;
const TOP_APPS: usize = 12;
const DAY_MS: i64 = 24 * 3_600_000;
/// Changes this recent are more likely to matter.
const RECENT_DAYS: i64 = 14;
/// Cores' worth of CPU time, on average since it started, that stands out...
const HEAVY: f64 = 0.1;
/// ...once it adds up to this much.
const HEAVY_MS: u64 = 10 * 60_000;

/// The latest report's file.
#[derive(Default)]
pub struct Latest(Mutex<Option<PathBuf>>);

/// Mirrored in `ui/src/api.ts`.
#[derive(Serialize)]
pub struct ReportInfo {
    name: String,
    /// Where it was saved, such as `Desktop`.
    folder: String,
}

/// What the PC did while it was measured.
struct Measured {
    cpu: f32,
    cpu_most: f32,
    gpu: Option<f32>,
    memory: system::Memory,
    disk: f32,
    disk_ms: f32,
    received_kb: u32,
    sent_kb: u32,
    apps: Vec<AppInfo>,
}

/// What an app has used since it started.
struct Used {
    title: String,
    cpu_ms: u64,
    running_ms: u64,
    memory: u64,
}

impl Used {
    fn cores(&self) -> f64 {
        self.cpu_ms as f64 / self.running_ms.max(1) as f64
    }

    fn heavy(&self) -> bool {
        self.cpu_ms >= HEAVY_MS && self.cores() >= HEAVY
    }
}

/// Everything that the report says.
struct Facts {
    now: i64,
    pc: Pc,
    measured: Measured,
    used: Vec<Used>,
    stuck: Vec<String>,
    settings: Vec<SettingInfo>,
    limits: Vec<LimitInfo>,
    drives: Vec<DriveInfo>,
    built_in: Vec<health::Drive>,
    space: Vec<Drive>,
    startup: Vec<startup::StartupApp>,
    changes: Vec<ChangeInfo>,
    recordings: Vec<RecordingInfo>,
}

fn measure() -> Result<Measured> {
    let mut meter = Meter::start()?;
    let mut sum: Option<Measured> = None;
    for _ in 0..MEASURE_SECONDS {
        std::thread::sleep(Duration::from_secs(1));
        let now = meter.read()?;
        let apps = monitor::apps(&mut meter, &now, &HashMap::new());
        let one = Measured {
            cpu: now.cpu.load,
            cpu_most: now.cpu.load,
            gpu: now.gpu.as_ref().map(|g| g.load),
            memory: now.memory,
            disk: now.disk.active,
            disk_ms: now.disk.ms,
            received_kb: now.received_kb,
            sent_kb: now.sent_kb,
            apps,
        };
        match &mut sum {
            Some(sum) => sum.add(one),
            None => sum = Some(one),
        }
    }
    let mut sum = sum.context("nothing was measured")?;
    sum.average(MEASURE_SECONDS);
    Ok(sum)
}

impl Measured {
    fn add(&mut self, one: Self) {
        self.cpu += one.cpu;
        self.cpu_most = self.cpu_most.max(one.cpu_most);
        self.gpu = self.gpu.zip(one.gpu).map(|(a, b)| a + b);
        self.memory = one.memory;
        self.disk += one.disk;
        self.disk_ms = self.disk_ms.max(one.disk_ms);
        self.received_kb += one.received_kb;
        self.sent_kb += one.sent_kb;
        for app in one.apps {
            match self.apps.iter_mut().find(|a| a.key == app.key) {
                Some(sum) => {
                    sum.cpu += app.cpu;
                    sum.gpu += app.gpu;
                    sum.memory = app.memory;
                    sum.io_kb = sum.io_kb.saturating_add(app.io_kb);
                }
                None => self.apps.push(app),
            }
        }
    }

    fn average(&mut self, seconds: u32) {
        let n = seconds as f32;
        self.cpu /= n;
        self.gpu = self.gpu.map(|gpu| gpu / n);
        self.disk /= n;
        self.received_kb /= seconds;
        self.sent_kb /= seconds;
        for app in &mut self.apps {
            app.cpu /= n;
            app.gpu /= n;
            app.io_kb /= seconds;
        }
        self.apps.sort_by(|a, b| b.cpu.total_cmp(&a.cpu).then(b.memory.cmp(&a.memory)));
    }
}

fn used(running: &[Sample], now: i64) -> Vec<Used> {
    let mut apps: HashMap<String, Used> = HashMap::new();
    // Process 0 is the time nothing ran.
    for s in running.iter().filter(|s| s.id.pid != 0) {
        let app = busy::identify(s);
        let total = apps.entry(app.key).or_insert(Used {
            title: if s.name == "system" { "Windows itself".into() } else { app.title },
            cpu_ms: 0,
            running_ms: 0,
            memory: 0,
        });
        // In 100 ns units.
        total.cpu_ms += (s.cpu / 10_000) as u64;
        total.running_ms = total.running_ms.max((now - s.id.started_ms()).max(0) as u64);
        total.memory += s.private_bytes;
    }
    let mut apps: Vec<Used> = apps.into_values().collect();
    apps.sort_by_key(|a| std::cmp::Reverse((a.cpu_ms, a.memory)));
    apps
}

fn collect(app: &AppHandle) -> Result<Facts> {
    let measured = measure()?;
    let running = processes::sample()?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as i64;
    Ok(Facts {
        now,
        pc: pc::sample(),
        measured,
        used: used(&running, now),
        stuck: app.state::<BusyApps>().stuck(),
        settings: watchdog::list_settings(app.clone(), app.state::<Watch>()),
        limits: limits::list_limits(app.state::<RunningLow>()),
        drives: disks::list_drives(app.state::<Drives>()),
        built_in: health::sample(),
        space: system::drives(),
        startup: startup::find(&running),
        changes: changes::list_changes(app.state::<Alerts>()),
        recordings: app.state::<Recordings>().list()?.recordings,
    })
}

/// The share of memory that's in use.
fn memory_used(m: &system::Memory) -> f64 {
    1.0 - m.free as f64 / m.total.max(1) as f64
}

fn percent(share: f32) -> String {
    format!("{:.0}%", share * 100.0)
}

/// What a helper should look at first, as whole sentences.
fn stands_out(f: &Facts) -> Vec<String> {
    let mut out = Vec::new();
    for d in f.drives.iter().filter(|d| d.healthy == Some(false)) {
        out.push(format!("The drive {} may be failing. {}", d.name, d.detail));
    }
    let days = |days: i64| f.now - days * DAY_MS;
    let failures: Vec<&ChangeInfo> = f.changes.iter().filter(|c| c.kind == "failure").collect();
    if let Some(last) = failures.first() {
        out.push(format!(
            "Serious failures in the last 30 days: {}. The latest: {}, on {}.",
            failures.len(),
            last.title,
            local_time(last.at),
        ));
    }
    if !f.built_in.is_empty() && f.built_in.iter().all(|d| d.spins == Some(true)) {
        out.push(
            "Windows runs from a hard disk, not an SSD. That alone makes a PC feel slow, and \
             replacing it helps more than anything else."
                .into(),
        );
    }
    let memory = &f.measured.memory;
    if memory_used(memory) >= 0.85 {
        out.push(format!(
            "Memory is nearly full: {} of {} is in use.",
            size(memory.total - memory.free),
            size(memory.total),
        ));
    }
    for d in f.space.iter().filter(|d| d.free < low_space(d.total)) {
        out.push(format!("The {} drive is almost full: {} is left.", d.name, size(d.free)));
    }
    for l in f.limits.iter().filter(|l| l.low && l.key != "space") {
        out.push(format!("{}: {} {}.", l.label, l.status, l.note));
    }
    if f.measured.cpu >= 0.75 {
        out.push(format!("The CPU was busy while measuring: {}.", percent(f.measured.cpu)));
    }
    out.extend(f.stuck.iter().map(|app| format!("{app} may be stuck: it keeps a CPU core busy.")));
    for u in f.used.iter().filter(|u| u.heavy()).take(4) {
        out.push(format!(
            "{} has used {} of CPU time in the {} since it started.",
            u.title,
            duration(u.cpu_ms),
            duration(u.running_ms),
        ));
    }
    for s in &f.settings {
        if s.worse {
            out.push(format!("{} is at {}, and usually {}.", s.label, s.current, s.normal));
        } else if let Some(possible) = &s.possible {
            out.push(format!("{} is at {}, but could be {possible}.", s.label, s.current));
        }
    }
    if f.pc.restart_waiting {
        out.push("Windows is waiting for a restart to finish an update.".into());
    }
    if f.pc.up_ms as i64 >= 14 * DAY_MS {
        out.push(format!("It hasn’t been restarted for {}.", duration(f.pc.up_ms)));
    }
    let mut crashes: HashMap<&str, usize> = HashMap::new();
    for c in f.changes.iter().filter(|c| matches!(c.kind, "crash" | "freeze")) {
        *crashes.entry(&c.title).or_default() += 1;
    }
    let mut crashes: Vec<_> = crashes.into_iter().filter(|&(_, times)| times >= 3).collect();
    crashes.sort_by_key(|&(app, times)| (std::cmp::Reverse(times), app));
    for (app, times) in crashes {
        out.push(format!("{app} crashed or stopped responding {times} times in the last 30 days."));
    }
    for r in &f.recordings {
        for finding in r.zones.iter().flat_map(|z| &z.findings).filter(|f| f.likely).take(2) {
            let when = local_time(r.id as i64);
            out.push(format!("While it was slow on {when}: {}.", finding.title));
        }
    }
    let recent = f.changes.iter().filter(|c| c.at >= days(RECENT_DAYS));
    for c in recent.filter(|c| matches!(c.kind, "driver" | "windows")) {
        out.push(format!("Installed on {}: {}.", local_time(c.at), c.title));
    }
    out
}

fn sections(f: &Facts) -> Vec<Section> {
    vec![
        this_pc(f),
        right_now(f),
        top_apps(f),
        since_start(f),
        health_section(f),
        space(f),
        startup_section(f),
        changes_section(f),
        recordings(f),
    ]
}

fn this_pc(f: &Facts) -> Section {
    let mut s = Section::new("This PC", "", &[]);
    let Pc { model, board, bios, cpu, gpus, windows, up_ms, restart_waiting } = &f.pc;
    let mut add = |name: &str, value: &str| s.row(false, [name.into(), value.into()]);
    add("Model", model);
    add("Mainboard", board);
    add("BIOS", bios);
    add("CPU", cpu);
    for g in gpus {
        add("Graphics", &format!("{}, driver {} of {}", g.name, g.driver, g.driver_date));
    }
    add("Memory", &size(f.measured.memory.total));
    for d in &f.built_in {
        let kind = match d.spins {
            Some(true) => ", a hard disk",
            Some(false) => ", an SSD",
            None => "",
        };
        add("Drive", &format!("{}{kind}", d.name));
    }
    add("Windows", windows);
    add("Last restart", &format!("{} ago", duration(*up_ms)));
    add("Restart needed for updates", if *restart_waiting { "Yes" } else { "No" });
    s
}

fn right_now(f: &Facts) -> Section {
    let m = &f.measured;
    let about = format!("Averages over {MEASURE_SECONDS} seconds, while this report was made.");
    let mut s = Section::new("Right now", &about, &[]);
    s.row(
        m.cpu >= 0.75,
        ["CPU".into(), format!("{}, at most {}", percent(m.cpu), percent(m.cpu_most))],
    );
    s.row(false, ["GPU".into(), m.gpu.map_or("Unknown".into(), percent)]);
    s.row(
        memory_used(&m.memory) >= 0.85,
        [
            "Memory in use".into(),
            format!("{} of {}", size(m.memory.total - m.memory.free), size(m.memory.total)),
        ],
    );
    s.row(
        m.disk >= 0.8 || m.disk_ms >= 40.0,
        [
            "Disk".into(),
            format!("Active {} of the time, slowest response {:.1} ms", percent(m.disk), m.disk_ms),
        ],
    );
    s.row(
        false,
        ["Network".into(), format!("{} KB/s received, {} KB/s sent", m.received_kb, m.sent_kb)],
    );
    s
}

fn top_apps(f: &Facts) -> Section {
    let mut s = Section::new(
        "Busiest apps right now",
        "The same 10 seconds. CPU is the share of the whole CPU.",
        &["App", "CPU", "GPU", "Memory", "Reads and writes"],
    );
    for a in f.measured.apps.iter().take(TOP_APPS) {
        s.row(
            a.cpu >= 0.25,
            [
                a.title.clone(),
                format!("{:.1}%", a.cpu * 100.0),
                percent(a.gpu.min(1.0)),
                size(a.memory),
                format!("{} KB/s", a.io_kb),
            ],
        );
    }
    s
}

fn since_start(f: &Facts) -> Section {
    let mut s = Section::new(
        "Apps that have used the most CPU time",
        "Counted by Windows since each app started. 100% would be one CPU core, all the time.",
        &["App", "CPU time", "Since it started", "On average", "Memory now"],
    );
    for u in f.used.iter().take(TOP_APPS) {
        s.row(
            u.heavy(),
            [
                u.title.clone(),
                duration(u.cpu_ms),
                duration(u.running_ms),
                format!("{:.0}%", u.cores() * 100.0),
                size(u.memory),
            ],
        );
    }
    s
}

fn health_section(f: &Facts) -> Section {
    let mut s = Section::new("Settings and health", "", &["What", "Now", "Details"]);
    for set in &f.settings {
        let now = match &set.possible {
            _ if set.worse => format!("{} (usually {})", set.current, set.normal),
            Some(possible) => format!("{} (could be {possible})", set.current),
            None => set.current.clone(),
        };
        let check = set.worse || set.possible.is_some();
        s.row(check, [set.label.clone(), now, set.detail.clone()]);
    }
    for l in &f.limits {
        let now = format!("{} {}", l.status, l.note);
        s.row(l.low, [l.label.clone(), now, l.detail.clone()]);
    }
    for d in &f.drives {
        let now = match d.healthy {
            Some(true) => "Healthy",
            Some(false) => "Needs attention",
            None => "Unknown",
        };
        let detail = format!("{}. {}", d.name, d.detail);
        s.row(d.healthy == Some(false), ["Drive health".into(), now.into(), detail]);
    }
    s
}

fn space(f: &Facts) -> Section {
    let mut s = Section::new("Free space", "", &["Drive", "Free", "Total"]);
    for d in &f.space {
        s.row(d.free < low_space(d.total), [d.name.clone(), size(d.free), size(d.total)]);
    }
    s
}

fn startup_section(f: &Facts) -> Section {
    let off = f.startup.iter().filter(|a| !a.on).count();
    let about = format!(
        "Only those that are turned on. {off} more are turned off. CPU time counts from when each \
         one started."
    );
    let mut s =
        Section::new("Starts with Windows", &about, &["App", "Made by", "CPU time", "Memory now"]);
    s.empty = "Nothing that ROCI can see.".into();
    for a in f.startup.iter().filter(|a| a.on) {
        let (cpu, memory, check) = match a.cost {
            Some(c) if c.processes > 0 => {
                let share = c.cpu_ms as f64 / c.running_ms.max(1) as f64;
                let check = (share >= HEAVY && c.cpu_ms >= HEAVY_MS) || c.private_bytes >= 1 << 29;
                (duration(c.cpu_ms), size(c.private_bytes), check)
            }
            Some(_) => ("Not running".into(), String::new(), false),
            None => ("Unknown".into(), String::new(), false),
        };
        s.row(check, [a.title.clone(), a.maker.clone().unwrap_or_default(), cpu, memory]);
    }
    s
}

fn changes_section(f: &Facts) -> Section {
    let mut s = Section::new(
        "What changed in the last 30 days",
        "The newest first. Windows only keeps the latest update of each program. Store apps and \
         virus definitions are left out.",
        &["When", "What", "Details"],
    );
    s.empty = "Nothing.".into();
    for c in &f.changes {
        let (what, check) = match c.kind {
            "windows" => ("Windows update", true),
            "driver" => ("Driver installed or updated", true),
            "program" => ("Program installed or updated", false),
            "crash" => ("App crashed", false),
            "freeze" => ("App stopped responding", false),
            "failure" => ("Serious failure", true),
            _ => ("Warning from ROCI", false),
        };
        let detail = match &c.detail {
            Some(detail) => format!("{}. {detail}", c.title),
            None => c.title.clone(),
        };
        s.row(check, [local_time(c.at), what.into(), detail]);
    }
    s
}

fn recordings(f: &Facts) -> Section {
    let mut s = Section::new(
        "Recordings of when it was slow",
        "Made with “It’s lagging now” in ROCI.",
        &["When", "Likely or possible cause", "Evidence"],
    );
    s.empty = "None yet. To make one, press “It’s lagging now” in ROCI while the PC is slow, then \
               make a new report."
        .into();
    for r in &f.recordings {
        for z in &r.zones {
            let when = local_time(r.id as i64 + z.from_ms as i64);
            if z.findings.is_empty() {
                s.row(false, [when, "Nothing stood out".into(), z.summary.clone()]);
                continue;
            }
            for finding in &z.findings {
                let sure = if finding.likely { "Likely" } else { "Possibly" };
                let cause = format!("{sure}: {}", finding.title);
                let evidence = format!("{} {}", finding.evidence, z.summary);
                s.row(finding.likely, [when.clone(), cause, evidence]);
            }
        }
    }
    s
}

fn notes() -> Vec<String> {
    [
        "Whoever reads this, person or AI: rows marked with ⚠ crossed a limit that ROCI checks for. \
         That makes them worth a look, not the cause.",
        "Times are the PC’s local time.",
        "ROCI ran without admin rights, so system services can show less detail than other apps.",
        "It doesn’t cover temperatures, fans, viruses, browser extensions or the internet \
         connection’s speed.",
        "It has no user name, file names or paths, network names, addresses or serial numbers. It \
         does name the programs that run, start or were installed.",
    ]
    .map(String::from)
    .into()
}

fn create(app: &AppHandle, problem: String) -> Result<PathBuf> {
    let facts = collect(app)?;
    let created = local_time(facts.now);
    let page = report::html(&Report {
        created: created.clone(),
        version: app.package_info().version.to_string(),
        problem,
        stands_out: stands_out(&facts),
        sections: sections(&facts),
        notes: notes(),
    });
    // The desktop, because it's easy to find over the phone.
    let folder = app.path().desktop_dir().or_else(|_| app.path().home_dir())?;
    let file = folder.join(format!("PC report {}.html", created.replace(':', ".")));
    fs::write(&file, page).context("saving the report")?;
    Ok(file)
}

/// Makes a report and opens it. Takes about 10 seconds, since it measures.
#[tauri::command(async)]
pub fn create_report(
    app: AppHandle,
    latest: State<Latest>,
    problem: String,
) -> Result<ReportInfo, String> {
    let file = create(&app, problem).map_err(|e| format!("{e:#}"))?;
    let text = |name: Option<&std::ffi::OsStr>| name.unwrap_or_default().to_string_lossy().into();
    let info = ReportInfo {
        name: text(file.file_name()),
        folder: text(file.parent().and_then(|folder| folder.file_name())),
    };
    *latest.0.lock().unwrap() = Some(file);
    open_report(latest)?;
    Ok(info)
}

/// Opens the latest report in the browser.
#[tauri::command(async)]
pub fn open_report(latest: State<Latest>) -> Result<(), String> {
    explorer(&latest, "")
}

/// Shows the latest report's file in its folder.
#[tauri::command(async)]
pub fn show_report(latest: State<Latest>) -> Result<(), String> {
    explorer(&latest, "/select,")
}

fn explorer(latest: &Latest, how: &str) -> Result<(), String> {
    let file = latest.0.lock().unwrap().clone().ok_or("There’s no report yet.")?;
    // Explorer reads its own command line, with quotes only around the path.
    let what = format!("{how}\"{}\"", file.display());
    let started = Command::new("explorer.exe").raw_arg(what).spawn();
    started.map(drop).map_err(|e| format!("Opening it failed: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1 << 30;

    fn facts() -> Facts {
        Facts {
            now: 100 * DAY_MS,
            pc: Pc::default(),
            measured: Measured {
                cpu: 0.1,
                cpu_most: 0.2,
                gpu: None,
                memory: system::Memory { total: 16 * GB, free: 8 * GB },
                disk: 0.0,
                disk_ms: 0.0,
                received_kb: 0,
                sent_kb: 0,
                apps: Vec::new(),
            },
            used: Vec::new(),
            stuck: Vec::new(),
            settings: Vec::new(),
            limits: Vec::new(),
            drives: Vec::new(),
            built_in: Vec::new(),
            space: vec![Drive { name: "C:".into(), total: 500 * GB, free: 200 * GB }],
            startup: Vec::new(),
            changes: Vec::new(),
            recordings: Vec::new(),
        }
    }

    fn change(days_ago: i64, kind: &'static str, title: &str) -> ChangeInfo {
        let at = (100 - days_ago) * DAY_MS;
        ChangeInfo { at, kind, title: title.into(), maker: None, detail: None }
    }

    #[test]
    fn a_healthy_pc_has_nothing_that_stands_out() {
        let mut facts = facts();
        facts.changes = vec![
            change(1, "program", "Browser"),
            change(2, "crash", "Game"),
            change(20, "driver", "Old driver"),
        ];
        let used = |cpu_ms, running_ms| Used { title: "A".into(), cpu_ms, running_ms, memory: 0 };
        // Busy for a moment, and a little for long.
        facts.used = vec![used(60_000, 60_000), used(HEAVY_MS, 100 * HEAVY_MS)];
        assert_eq!(stands_out(&facts), [] as [&str; 0]);
        assert_eq!(sections(&facts).len(), 9);
    }

    #[test]
    fn an_old_pc_has_plenty() {
        let mut facts = facts();
        let disk = |spins| health::Drive {
            id: "d".into(),
            name: "D".into(),
            spins: Some(spins),
            report: None,
        };
        // With an SSD next to it, Windows is probably on that.
        facts.built_in = vec![disk(true), disk(false)];
        assert_eq!(stands_out(&facts), [] as [&str; 0]);
        facts.built_in.pop();
        facts.measured.memory.free = GB;
        facts.space[0].free = 10 * GB;
        facts.pc.up_ms = 20 * DAY_MS as u64;
        facts.pc.restart_waiting = true;
        let hour = 3_600_000;
        facts.used =
            vec![Used { title: "Sync".into(), cpu_ms: 5 * hour, running_ms: 20 * hour, memory: 0 }];
        facts.changes = vec![change(3, "driver", "Graphics 1"), change(4, "failure", "Crash")];
        facts.changes.extend((5..8).map(|day| change(day, "freeze", "Mail")));
        let found = stands_out(&facts);
        for expected in [
            "Serious failures in the last 30 days: 1. The latest: Crash",
            "hard disk",
            "Memory is nearly full: 15.0 GB of 16.0 GB",
            "C: drive is almost full: 10.0 GB",
            "Sync has used 5 h 0 min of CPU time in the 20 h 0 min",
            "waiting for a restart",
            "restarted for 20 days",
            "Mail crashed or stopped responding 3 times",
            "Graphics 1",
        ] {
            assert!(found.iter().any(|line| line.contains(expected)), "{expected}: {found:#?}");
        }
        assert_eq!(found.len(), 9);
    }
}
