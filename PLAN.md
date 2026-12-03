# ROCI plan

ROCI (Resource Observation & Cause Investigator) is a small Windows tray app that answers "why does my PC feel slow right now?" It records a light history in the background, notices when good settings change or an app gets stuck, and explains a slowdown by comparing it with normal.

The name is also the Rocinante's nickname in *The Expanse*, which makes it a sibling to Tightbeam. It's "ROCI" in text and `roci` in code, and it's said "ROSS-ee".

Status: 3 December 2026. Milestone 0 is under way: `core/` has the first samplers and detectors, and a `probe` program to try them.

## Why build it

One investigation in early December turned up five separate problems. Each took manual digging, and Windows' own tools showed none of them clearly:

| What we found | Evidence | What would have caught it |
| --- | --- | --- |
| The monitor ran at 60 Hz instead of 144 Hz | Dragging windows felt much better after the change | Settings watchdog |
| Cursor choppy for seconds at a time | Noticed by eye while the CPU and display were fine. Not yet recorded with raw input | Mouse timing |
| Wi-Fi on 2.4 GHz, the same band as the mouse receiver | Small skips in mouse reports were 10 to 50 times rarer after moving to 5 GHz. Visible lag wasn't reproduced | Settings watchdog, snapshot |
| Apps stuck on a full core for hours | Logitech Options+, then iCloud Photos | Stuck app detector |
| Temporary network ports ran out every day or two | Windows logs that it happened, but not which app did it | Port counts per app |

A sixth need came from everyday work: coding agents start dev servers and tools, and it's hard to see what's still running or to stop it.

## Scope

**Version 1** has five features. It never closes anything or changes a setting by itself:

1. **Collector:** samples the system in the background and keeps a local history.
2. **Settings watchdog:** remembers good values (refresh rate, Wi-Fi band) and says when one changes.
3. **Stuck app detector:** flags an app that holds about a full core for several minutes.
4. **Services:** lists running dev servers and tools with their port, folder, age and memory, and stops the ones you pick.
5. **"It's lagging now":** a tray item that saves a detailed snapshot and ranks likely causes.

**Later:** a live monitor, a "what changed?" timeline, a button to stop a stuck app, the startup optimizer and a weekly summary.

**Not planned:**

- Registry cleaning, "RAM boosting" or disabling Windows services in bulk. They rarely help and can break things.
- Fan, lighting or temperature control. Polling hardware sensors can itself cause stutter.
- macOS. Nearly all the useful code is Windows-specific.
- Accounts, telemetry or any upload of what it records.

## Terms

These start the project's `GLOSSARY.md`.

- **Sample:** one reading from one sampler.
- **Finding:** a likely cause, with its confidence, evidence and suggested next step.
- **Slow zone:** a stretch of time when the PC was sluggish, either detected or reported with "It's lagging now". It can have several findings, or none.
- **Snapshot:** the detailed record saved for a slow zone.
- **Service:** a running dev server or tool, such as Vite or an MCP server, together with everything it started.
- **Skip:** a gap where mouse reports went missing during fast movement. The **skip rate** is the share of fast reports followed by one.
- **Doors and corners:** the diagnostics screen, where slow zones and their findings are shown.

## Design

### One process, with a window only when needed

[Tightbeam](https://github.com/nerdstep/tightbeam) is an earlier Tauri app that this one borrows its setup from. Measured on a development PC, `tightbeam.exe` uses about 8 MB of private memory and its WebView2 processes use about 189 MB. Tightbeam keeps its webview alive while hidden, which is right for chat but not for this.

ROCI is a single Tauri app. The collector, tray and notifications run in Rust. The window is created when opened and **destroyed** when closed, so WebView2 can exit. That means:

- `tauri.conf.json` defines no window at startup. `show_main` builds it.
- Closing the window is allowed. The app handles `RunEvent::ExitRequested` so that losing its last window doesn't quit it.
- UI state worth keeping lives in Rust or SQLite, because the webview starts fresh each time.

### Parts

```text
samplers ──> engine ──> SQLite
               │
               ├──> detectors ──> tray, notifications
               └──> commands and events ──> React UI (while open)
```

- **Samplers** read one thing each and return plain data. All Windows calls live here.
- **The engine** owns the schedule, history and current state. It lives with the samplers and detectors in their own crate, `core/`, which doesn't depend on Tauri, so tests can drive it with a fake clock and made-up samples.
- **Detectors** are functions from recent samples to findings, so each rule can be tested against recorded data.

### What it samples

| Sampler | How often | Source | Notes |
| --- | --- | --- | --- |
| Processes | 5 s | One `NtQuerySystemInformation` snapshot | CPU, memory, I/O and handles for every process in one call, without opening each one. Takes about 3.5 ms |
| System | 5 s | Windows performance APIs | CPU, memory, disk and network totals |
| Mouse | On input | Raw Input on its own thread | Summarized each second, only while the mouse moves |
| Display | On change, and every 60 s | `WM_DISPLAYCHANGE`, `EnumDisplaySettings` | Resolution and refresh rate per monitor |
| Wi-Fi | 15 s | Native Wi-Fi API | Band, channel and signal |
| Ports | 60 s | TCP and UDP tables | Counts per app, and a full list when unusually high |

Sleep and wake are recorded too, so a gap in the data isn't mistaken for a freeze.

### Detecting a choppy mouse

This is the hardest part, because a hand that pauses also leaves a gap. But a hand slows down before it stops, so only what follows a **fast** report counts.

**Small skips are the signal.** Three 60-second recordings of the same wireless mouse, on the same PC, minutes apart. Each counts what followed a fast report (more than 10 counts), when a hand is unlikely to be pausing:

| Wi-Fi during the recording | Fast reports | One report late (12–20 ms) | Two or three late (20–30 ms) | 30 ms or more |
| --- | --- | --- | --- | --- |
| 2.4 GHz, downloading 4–8 MB/s | 2,689 | 6.7% | 0.52% | 1 |
| 2.4 GHz, uploading about 1 MB/s | 1,233 | 9.4% | 2.60% | 2 |
| 5 GHz, uploading about 2 MB/s | 3,729 | 1.2% | 0.05% | 1 |

- A healthy link sends a report every 8 ms, with almost no skips. The 5 GHz recording is the baseline.
- Skips were 10 to 50 times rarer on 5 GHz. That's good evidence that this PC's 2.4 GHz Wi-Fi disturbs the mouse. It's still one run of each, and hand movement differed.
- Nobody reported visible lag in these runs, so a raised skip rate is an early warning rather than a slow zone by itself.

`skips.rs` tracks the skip rate over the last 1,000 fast reports, and calls 1% or more a weak link. On these recordings it flags only the upload on 2.4 GHz. The threshold is fitted to just three recordings of one mouse, so it needs more, especially from mice that report faster than every 8 ms.

**No choppy recording yet.** The first choppy sample measured cursor position rather than raw input, and couldn't tell pauses from dropouts. These recordings show that pauses alone produce plenty of gaps over 100 ms, so that sample is weaker evidence than it seemed.

ROCI can show that mouse input arrived late while the PC was otherwise fine. It can't see radio interference itself, so it should say "likely the wireless link", not "interference detected".

### Services

A service is a known dev runtime or tool, such as Node, Bun or Python. Each one that listens on a port gets its own row. Background tools get one row per group.

- **What it is** comes from the command line, cut down to a package, module or file name, such as `vite` or `server.js`.
- **Where it belongs** is its working folder.
- **Who started it** isn't tracked. The process that launched a server is often gone within milliseconds, and knowing it wouldn't change what to do.

Stopping a service:

- Ends it and everything it started, the service first so it can't restart the others. The app asks for confirmation and shows what will stop.
- Is immediate, so the service can't clean up. Databases are left off the list for that reason.
- Checks the process's start time as well as its ID, because Windows reuses IDs.

**Not covered yet:** servers compiled to their own program, such as a Rust or Go binary. Listing any program that listens from inside a project folder would catch them.

**The port link is a theory.** An idle server holds only a port or two, and Windows has about 16,000 temporary ones. A service would have to leak connections to use them up. Port counts per process will show whether any do.

### Findings

A finding has a cause, a confidence level, the evidence and a suggested next step. For example:

> **Likely: mouse connection.** Reports went missing after 2.7% of fast movements, when 0.1% is usual. CPU at 19%, display at its usual refresh rate. Wi-Fi was on 2.4 GHz and busy. Try 5 GHz, or move the receiver.

Ranking starts as simple hand-written rules. When nothing stands out, it says so instead of guessing.

### Storage and privacy

- SQLite in the app's data folder, using Tightbeam's WAL and `user_version` migration pattern.
- Detailed samples are kept for 7 days and per-minute summaries for 90. Snapshots stay until deleted.
- Only the busiest processes are stored for each sample, not all 300 or so.
- **Mouse:** timing and distance only, never cursor positions or clicks. The keyboard is never read.
- **Wi-Fi:** no network names or access point addresses.
- **Processes:** names and paths, and for services the working folder. Command lines can contain secrets, so they're read only to name a service, then dropped.

### Footprint targets

These are goals to measure at each milestone, not results:

- Under 1% of one core on average with the window closed.
- Under 40 MB of private memory with the window closed, and no WebView2 processes of its own.
- Under 200 MB of history on disk.
- No admin rights for anything in version 1.

## What we take from Tightbeam

Copy the code rather than sharing a library. The overlap is mostly setup, and the two apps will diverge quickly. If a third app needs the same shell, extract it then.

| Tightbeam | Plan |
| --- | --- |
| `package.json` scripts, `vite.config.ts`, oxlint, oxfmt, rustfmt and markdownlint config | Copy, without the chat-only dependencies |
| `ui/src/components/ui/`, `styles.css` | Copy the components we use. Keep the token structure and change the palette |
| `SettingsMenu.tsx`, `Notice.tsx` | Adapt |
| `api.ts` and `store.ts` | Keep the pattern (typed commands, Rust events, one TanStack Store) and write new contents |
| `lib.rs`: `run()`, plugins, test mode | Adapt: new window lifecycle, and `ROCI_DATA_DIR` for test mode |
| `desktop.rs`: tray, notification throttle, icon dot | Adapt: the dot means "new finding" |
| `db.rs`: opening, migrations, settings table | Adapt the first part and leave the message log |
| `idle.rs`: `idle_for()` | Copy the Windows half, to tell "in use" from "left alone" |
| `.github/workflows/ci.yml` | Adapt: Windows only for Rust |
| `updates.rs`, `UpdateBar.tsx`, `release.yml`, `release.ps1` | Later, if it's shared with anyone. It needs its own signing key |
| `chat.rs`, `entry.rs`, `net.rs`, `files.rs`, iroh, the Mac scripts | Leave |

Three things must change from day one so both apps can run side by side: the app identifier, the dev server port (Tightbeam uses 1420 with `strictPort`) and the data folder variable.

## Milestones

### 0. Prove the risky parts

A console program, `probe`, that prints live readings. No UI and no database.

- [ ] Raw Input gives reliable per-device mouse timing while other apps have focus.
- [x] Record normal mouse use.
- [ ] Record a choppy mouse. Neither a download nor a 1 MB/s upload on 2.4 GHz Wi-Fi provoked it.
- [x] Repeat the upload recording on 5 GHz, to see whether the small skips go away. They nearly do.
- [x] Replace the gap rule with a skip rate, and check it against these recordings.
- [x] List dev services and stop one, without admin rights.
- [x] The Wi-Fi band can be read without admin rights.
- [ ] Check what happens to the Wi-Fi band when Windows location access is off.
- [ ] A bare Tauri app can destroy its window, stay in the tray and release its WebView2 processes.

**Done when** the mouse rule separates a healthy link from a disturbed one, which it does on the first three recordings, and the window check passes.

### 1. Collector

- [ ] Project set up from Tightbeam, with checks and CI passing.
- [ ] All six samplers, the schema, and cleanup of old data.
- [ ] Tray icon, start at login, and a pause option.

**Done when** it has run for three days within the footprint targets.

### 2. Watchdog, stuck apps, services and snapshots

- [ ] Settings watchdog, with "this is my new normal" when a change was deliberate.
- [ ] Stuck app detector, with a per-app "ignore".
- [ ] Services screen, with a stop button that asks first.
- [ ] "It's lagging now": saves the previous 5 minutes plus 15 seconds of closer sampling, then ranks causes.
- [ ] The "Doors and corners" screen: recent slow zones, their findings and snapshot details.

**Done when** it catches a refresh rate change, a Wi-Fi band change and a deliberately stuck test program, with no more than one false alarm in a week of normal use.

This is version 1.

### 3. Monitor and timeline

- [ ] Compact live view: CPU, memory, disk, GPU and network, with the top app for each.
- [ ] History charts, with findings marked on them.
- [ ] "What changed?": driver installs, Windows updates and app installs on the same timeline.
- [ ] Before and after comparison for a chosen moment.
- [ ] Stop a stuck app from its finding, after confirming.
- [ ] Commands that list services as JSON and stop one, so agents can clean up after themselves.

### 4. Optimizer

- [ ] List startup apps with the CPU and memory they were measured using.
- [ ] Turn one off or on, the way Task Manager does. Each change is confirmed, logged and can be undone.
- [ ] Weekly summary.

This comes last because it needs a few weeks of history, and it's the only part that changes system settings. Startup entries for all users need admin rights, so at first those are shown but can't be changed.

## Risks and open questions

| Question | How we settle it |
| --- | --- |
| Does the skip rate hold up with other mice and more recordings? | Record more during milestones 1 and 2 |
| Does Raw Input still arrive when an app running as admin has focus? | Milestone 0. If not, mark those periods as "not measured" |
| Does Windows 11 ask for location access before giving Wi-Fi details? | Milestone 0. If it does, explain why and make it optional |
| How do we count "Bound" sockets? `GetExtendedTcpTable` leaves them out: it listed 90 sockets when PowerShell listed 138, 50 of them Bound | Find the API PowerShell uses, in milestone 1. A port leak could hide there |
| Will alerts become annoying? | Notify once per problem, not per sample, and track false alarms in milestone 2 |

## Decisions

- **The repo starts private and is meant to go public.** Write docs and commits for strangers from the start. Recordings and snapshots from real PCs stay out of the repo, and test data is made up or scrubbed.
- **Nothing is closed automatically,** in any version. Version 1 only notifies about stuck apps, and stops services when asked.
- **Still open: the license.** Choose one before the repo goes public.
