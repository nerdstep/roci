//! Recordings: starting and stopping one, "It's lagging now", and what each one shows.

use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        mpsc::{Receiver, Sender, channel},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail};
use roci_core::{
    findings::{self, AFTER_MS, Finding, Zone},
    recorder::{self, Command, Event, Recorder},
    recording::{self, Writer},
};
use serde::Serialize;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_notification::NotificationExt;

use crate::{desktop, watchdog::Watch};

/// How long a recording started from the tray lasts.
pub const USUAL_MINUTES: u64 = 60;
const MAX_MINUTES: u64 = 8 * 60;
const EXTENSION: &str = "jsonl";

pub struct Recordings {
    folder: PathBuf,
    state: Mutex<Recorded>,
}

#[derive(Default)]
struct Recorded {
    running: Option<Running>,
    /// What's in the files, by ID. Reading one takes a moment.
    known: HashMap<u64, RecordingInfo>,
}

struct Running {
    id: u64,
    commands: Sender<Command>,
    ms: u64,
    limit_ms: u64,
    looking: bool,
}

/// Mirrored in `ui/src/api.ts`.
#[derive(Serialize)]
pub struct RecordingList {
    running: Option<RunningInfo>,
    /// The newest first. The running one is there once it has something to show.
    recordings: Vec<RecordingInfo>,
}

#[derive(Serialize)]
struct RunningInfo {
    id: u64,
    ms: u64,
    limit_ms: u64,
    /// "It's lagging now" was pressed in the last minute.
    looking: bool,
}

#[derive(Clone, Serialize)]
struct RecordingInfo {
    /// When it started, in milliseconds since 1970. Also the file's name.
    id: u64,
    ms: u64,
    zones: Vec<ZoneInfo>,
    /// Why it can't be read.
    error: Option<String>,
}

#[derive(Clone, Serialize)]
struct ZoneInfo {
    from_ms: u64,
    to_ms: u64,
    mark_ms: Option<u64>,
    findings: Vec<FindingInfo>,
    summary: String,
}

#[derive(Clone, Serialize)]
struct FindingInfo {
    likely: bool,
    title: String,
    evidence: String,
    next: String,
}

impl From<Zone> for ZoneInfo {
    fn from(z: Zone) -> Self {
        let findings = z.findings.into_iter().map(|f| FindingInfo {
            likely: f.likely,
            title: f.title,
            evidence: f.evidence,
            next: f.next,
        });
        Self {
            from_ms: z.from_ms,
            to_ms: z.to_ms,
            mark_ms: z.mark_ms,
            findings: findings.collect(),
            summary: z.summary,
        }
    }
}

impl Recordings {
    /// With a folder for them in `folder`.
    pub fn new(folder: &Path) -> Result<Self> {
        let folder = folder.join("recordings");
        fs::create_dir_all(&folder)?;
        Ok(Self { folder, state: Mutex::default() })
    }

    pub fn is_running(&self) -> bool {
        self.state.lock().unwrap().running.is_some()
    }

    fn file(&self, id: u64) -> PathBuf {
        self.folder.join(id.to_string()).with_extension(EXTENSION)
    }

    pub fn start(&self, app: &AppHandle, limit_ms: u64, lagging: bool) -> Result<()> {
        let mut state = self.state.lock().unwrap();
        if state.running.is_some() {
            bail!("ROCI is already recording.");
        }
        let id = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as u64;
        let recorder = Recorder::start()?;
        let writer = Writer::create(&self.file(id), recorder.header())?;
        let (commands, receiver) = channel();
        if lagging {
            commands.send(Command::Mark)?;
        }
        let thread_app = app.clone();
        std::thread::Builder::new()
            .name("recording".into())
            .spawn(move || record(&thread_app, id, recorder, writer, receiver, limit_ms))?;
        state.running = Some(Running { id, commands, ms: 0, limit_ms, looking: lagging });
        drop(state);
        desktop::show_recording(app, true);
        Ok(())
    }

    /// Marks the moment in the running recording, or starts a short one.
    pub fn lagging_now(&self, app: &AppHandle) -> Result<()> {
        if let Some(running) = &mut self.state.lock().unwrap().running {
            running.looking = true;
            return running.commands.send(Command::Mark).context("The recording just ended.");
        }
        self.start(app, AFTER_MS, true)
    }

    /// Asks the recording to stop, which takes a moment.
    pub fn stop(&self) {
        if let Some(running) = &self.state.lock().unwrap().running {
            let _ = running.commands.send(Command::Stop); // it may have just ended
        }
    }

    /// Reads a recording's file, and keeps what it shows.
    fn look(&self, id: u64) -> Vec<Zone> {
        let read = recording::read(&self.file(id));
        let (ms, zones, error) = match read {
            Ok(recording) => (recording.ms(), findings::zones(&recording), None),
            Err(e) => (0, Vec::new(), Some(format!("{e:#}"))),
        };
        let info = zones.iter().cloned().map(ZoneInfo::from).collect();
        let info = RecordingInfo { id, ms, zones: info, error };
        self.state.lock().unwrap().known.insert(id, info);
        zones
    }

    fn list(&self) -> Result<RecordingList> {
        let mut ids = HashSet::new();
        for file in fs::read_dir(&self.folder)? {
            let path = file?.path();
            let id = path.file_stem().and_then(|n| n.to_str()?.parse::<u64>().ok());
            if let Some(id) = id.filter(|&id| self.file(id) == path) {
                ids.insert(id);
            }
        }
        let new: Vec<u64> = {
            let mut state = self.state.lock().unwrap();
            state.known.retain(|id, _| ids.contains(id));
            let running = state.running.as_ref().map(|r| r.id);
            let new = |id: &u64| Some(*id) != running && !state.known.contains_key(id);
            ids.iter().copied().filter(new).collect()
        };
        for id in new {
            self.look(id);
        }
        let state = self.state.lock().unwrap();
        let mut recordings: Vec<RecordingInfo> = state.known.values().cloned().collect();
        recordings.sort_by_key(|r| std::cmp::Reverse(r.id));
        let running = state.running.as_ref().map(|r| RunningInfo {
            id: r.id,
            ms: r.ms,
            limit_ms: r.limit_ms,
            looking: r.looking,
        });
        Ok(RecordingList { running, recordings })
    }

    fn delete(&self, id: u64) -> Result<()> {
        let mut state = self.state.lock().unwrap();
        if state.running.as_ref().is_some_and(|r| r.id == id) {
            bail!("It's still recording.");
        }
        fs::remove_file(self.file(id)).context("deleting the recording")?;
        state.known.remove(&id);
        Ok(())
    }
}

/// The recording's thread.
fn record(
    app: &AppHandle,
    id: u64,
    recorder: Recorder,
    mut writer: Writer,
    commands: Receiver<Command>,
    limit_ms: u64,
) {
    let recordings = app.state::<Recordings>();
    let watch = app.state::<Watch>();
    let worse = || watch.worse();
    let mut looks = Vec::new();
    let update = |change: &dyn Fn(&mut Running)| {
        if let Some(running) = &mut recordings.state.lock().unwrap().running {
            change(running);
        }
    };
    let result = recorder::run(recorder, &mut writer, &commands, limit_ms, worse, |event| {
        match event {
            Event::Progress { ms } => update(&|r| r.ms = ms),
            Event::Marked { ms: mark } => {
                update(&|r| r.looking = false);
                let app = app.clone();
                // On its own thread, so the recording goes on.
                looks.push(std::thread::spawn(move || {
                    let zones = app.state::<Recordings>().look(id);
                    if let Some(zone) = zones.iter().find(|z| z.mark_ms == Some(mark)) {
                        notify(&app, &zone.findings);
                    }
                }));
            }
        }
    });
    if let Err(e) = result {
        eprintln!("the recording stopped: {e:#}");
    }
    // From here on, "It's lagging now" fails instead of being forgotten.
    drop(commands);
    for look in looks {
        let _ = look.join();
    }
    recordings.look(id); // all of it
    desktop::show_recording(app, false);
    recordings.state.lock().unwrap().running = None;
}

fn notify(app: &AppHandle, findings: &[Finding]) {
    let (title, body) = match findings {
        [first, ..] => {
            let sure = if first.likely { "Likely" } else { "Possibly" };
            (format!("{sure}: {}", first.title), format!("{} {}", first.evidence, first.next))
        }
        [] => (
            "Nothing stood out".into(),
            "ROCI saw no reason for the lag. Its window shows what it measured.".into(),
        ),
    };
    if let Err(e) = app.notification().builder().title(title).body(body).show() {
        eprintln!("notification failed: {e}");
    }
}

fn text(e: anyhow::Error) -> String {
    format!("{e:#}")
}

#[tauri::command(async)]
pub fn list_recordings(recordings: State<Recordings>) -> Result<RecordingList, String> {
    recordings.list().map_err(text)
}

#[tauri::command(async)]
pub fn start_recording(
    app: AppHandle,
    recordings: State<Recordings>,
    minutes: u64,
) -> Result<(), String> {
    let minutes = minutes.clamp(1, MAX_MINUTES);
    recordings.start(&app, minutes * 60_000, false).map_err(text)
}

#[tauri::command(async)]
pub fn stop_recording(recordings: State<Recordings>) {
    recordings.stop();
}

#[tauri::command(async)]
pub fn lagging_now(app: AppHandle, recordings: State<Recordings>) -> Result<(), String> {
    recordings.lagging_now(&app).map_err(text)
}

#[tauri::command(async)]
pub fn delete_recording(recordings: State<Recordings>, id: u64) -> Result<(), String> {
    recordings.delete(id).map_err(text)
}
