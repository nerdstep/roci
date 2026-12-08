# ROCI plan

ROCI (Resource Observation & Cause Investigator) is a small Windows tray app that answers "why does my PC feel slow right now?" It shows what's running, notices when good settings change or an app gets stuck, and records in detail only when you're troubleshooting.

The name is also the Rocinante's nickname in *The Expanse*, which makes it a sibling to Tightbeam. It's "ROCI" in text and `roci` in code, and it's said "ROSS-ee".

Status: 3 December 2026. The app runs in the tray, lists dev services, watches the refresh rate and Wi-Fi band, notices stuck apps, and makes recordings that end in a likely cause. Everything planned for version 1 has a first version. Milestone 0 is done apart from a few open checks.

## Why build it

One investigation in early December turned up five separate problems. Each took manual digging, and Windows' own tools showed none of them clearly:

| What we found | Evidence | What would have caught it |
| --- | --- | --- |
| The monitor ran at 60 Hz instead of 144 Hz | Dragging windows felt much better after the change | Settings watchdog |
| Cursor choppy for seconds at a time | Noticed by eye while the CPU and display were fine. Not yet recorded with raw input | Mouse timing |
| Wi-Fi on 2.4 GHz, the same band as the mouse receiver | Small skips in mouse reports were 10 to 50 times rarer after moving to 5 GHz. Visible lag wasn't reproduced | Settings watchdog, recording |
| Apps stuck on a full core for hours | Logitech Options+, then iCloud Photos | Stuck app detector |
| Windows logged every day or two that its temporary network ports had run out | They hadn't. It's a bug in Windows, see [What can run out](#what-can-run-out) | Port counts, which stayed low |

A sixth need came from everyday work: coding agents start dev servers and tools, and it's hard to see what's still running or to stop it.

## Scope

**Version 1** has five features. It never closes anything or changes a setting by itself:

1. **Services:** lists running dev servers and tools with their port, folder, age and memory, and stops the ones you pick.
2. **Settings watchdog:** remembers good values (refresh rate, Wi-Fi band) and says when one changes.
3. **Stuck app detector:** flags an app that uses a full core for 10 minutes when you didn't give it that work.
4. **Recording, on demand:** start it to troubleshoot, and stop it when you're done. Nothing is recorded otherwise.
5. **"It's lagging now":** marks the moment in a recording, or starts a short one, then ranks likely causes.

**Later:** a button to stop a stuck app.

**Not planned:**

- Registry cleaning, "RAM boosting" or disabling Windows services in bulk. They rarely help and can break things.
- Fan, lighting or temperature control. Polling hardware sensors can itself cause stutter.
- macOS. Nearly all the useful code is Windows-specific.
- Accounts, telemetry or any upload of what it records.

## Terms

These start the project's `GLOSSARY.md`.

- **Sample:** one reading from one sampler.
- **Finding:** a likely cause, with its confidence, evidence and suggested next step.
- **Slow zone:** a stretch of time when the PC was sluggish, either detected in a recording or reported with "It's lagging now". It can have several findings, or none.
- **Recording:** detailed samples saved between starting and stopping it.
- **Busy stretch:** the time an app keeps about a full core busy, short dips included.
- **Service:** a running dev server or tool, such as Vite or an MCP server, together with everything it started.
- **Skip:** a gap where mouse reports went missing during fast movement. The **skip rate** is the share of fast reports followed by one.
- **Doors and corners:** the diagnostics screen, where slow zones and their findings are shown.

## Design

### One process, with a window only when needed

[Tightbeam](https://github.com/nerdstep/tightbeam) is an earlier Tauri app that this one borrows its setup from. Measured on a development PC, `tightbeam.exe` uses about 8 MB of private memory and its WebView2 processes use about 189 MB. Tightbeam keeps its webview alive while hidden, which is right for chat but not for this.

ROCI is a single Tauri app. The checks, tray and notifications run in Rust. The window is created when opened and **destroyed** when closed, so WebView2 exits. That means:

- `tauri.conf.json` defines no window at startup. `show_main` builds it.
- Closing the window is allowed. The app handles `RunEvent::ExitRequested` so that losing its last window doesn't quit it.
- UI state worth keeping lives in Rust or in files, because the webview starts fresh each time.

It works. Over three rounds of opening and closing a release build with the Services screen:

| | `roci.exe` | WebView2 |
| --- | --- | --- |
| Started in the tray | 2 MB | None |
| Window open | About 6 MB | 6 processes, about 165 MB |
| Window closed again | About 6 MB | None |

### Watching and recording

These are separate, and only watching is always on:

- **Watching** compares a few current values: the display's refresh rate, the Wi-Fi band, and which apps are using a full core. It keeps only what the next comparison needs, in memory.
- **Recording** samples everything below, mouse timing included, and saves it. It's off until started from the tray or the window, the tray icon shows that it's on, and it stops by itself after a chosen time.

**The cost of this choice:** "It's lagging now" can't show the minutes before it was pressed unless a recording was running. For a problem that comes and goes, start a recording and leave it on until it happens. Keeping the last few minutes in memory could be an option later, if that proves too limiting.

### Parts

```text
samplers ──> engine ──> files (recordings)
               │
               ├──> detectors ──> tray, notifications
               └──> commands and events ──> React UI (while open)
```

- **Samplers** read one thing each and return plain data. All Windows calls live here.
- **The engine** owns the schedule, recordings and current state. It lives with the samplers and detectors in their own crate, `core/`, which doesn't depend on Tauri, so tests can drive it with a fake clock and made-up samples.
- **Detectors** are functions from recent samples to findings, so each rule can be tested against recorded data.

### The window

A sidebar with seven pages. "It's lagging now" is at the bottom of it, so it's within reach of all of them. A dot marks a page with something to look at. Settings, above the button, is a small menu for ROCI itself: start at login, the overlay, the theme, updates and quit.

- **Monitor:** what the PC is doing now, with the last minute of it, and the top apps.
- **Doors and corners:** recordings and their findings.
- **What changed:** the last 30 days on this PC.
- **Startup:** the apps that start at sign-in, and their cost since.
- **Services:** dev servers and tools.
- **Get help:** makes a report for someone who helps with the PC.
- **Watchdog:** the settings of the PC, the health of its drives and what can run out, which ROCI keeps an eye on. It isn't called Settings, because that would sound like ROCI's own.

The Monitor page measures once a second, only while the window is open, with the same code as a recording (`meter.rs`). Cyan is for measurements, so the accent can keep meaning "press this". The accent was orange until it became the teal that all the apps share. Teal is close to cyan, and other measurement colors were tried in Medina, but cyan looked best here and stayed. A gauge changes color when something is high or full, and says so in words.

The window is light or dark as Windows is, unless **Theme** in Settings says always light or always dark. That setting is Medina's, and the title bar follows it.

**Network use per app** comes from the byte counts that Windows keeps to estimate energy use (`NtQueryInformationProcess`, class 76). They aren't documented, don't include traffic within the PC, and can only be read for programs running as the same user. When at least a fifth of the traffic is from programs that can't be read, such as backup services, the table shows it as "System programs" while sorted by network. Reading those too would take admin rights.

Temperatures and fans aren't shown. The CPU's temperature and the case fans take a driver with admin rights, and polling those sensors can itself cause stutter. The GPU's temperature and fan are easy to read (`D3DKMTQueryAdapterInfo`), if they're wanted later.

### The overlay

A small panel on the desktop, behind all windows, for people who like to see a few numbers at a glance. It's off until turned on in Settings. Settings and the README call it the desktop widget, the word people know. The code says overlay.

It's the only part that's always there, so it has its own limit: under 0.5% of one core while it can be seen. Measured by CPU cycles, it adds about 0.1% and 6 MB, at one update every 2 seconds, and nothing while it's covered.

- **Nothing is measured while it's covered.** It looks at what's on top in five places, after Windows says that another window came to the front and otherwise every 2 seconds.
- **Windows draws it directly,** with GDI for the shapes of the letters. A web page would cost well over 100 MB.
- **It stays right above the desktop.** "Show desktop" raises the desktop above all windows rather than hiding them, so staying at the back isn't enough.
- **Clicks go through it.**
- **It's always dark,** whatever **Theme** says. It sits on the wallpaper, not in the window, and its colors are its own, in `paint.rs`.

**What it shows:** the load and clock of the CPU and GPU, the GPU's temperature, memory and video memory. Not the CPU's temperature or power: those take a driver with admin rights.

**Tried and dropped:** Windows' totals per GPU engine (`D3DKMTQueryStatistics`), as a cheaper source than the per-process counters. They agreed, but took 4 to 14 ms instead of 1 to 2 ms, probably because the driver is asked about each engine.

### What changed

"It was fine last week" usually has an answer in what was installed since. The page reads it when it's opened, and nothing runs in the background.

| What | From |
| --- | --- |
| Windows updates, and drivers that came with them | System log, WindowsUpdateClient 19 |
| Programs and drivers installed or updated | When their entry in the list of installed programs was last written |
| App crashes and freezes | Application log, 1000 and 1002 |
| Windows crashes, power cuts and graphics driver crashes | System log, 41 and 4101 |
| ROCI's own alerts | `alerts.json`, kept for 30 days |

**Most of it is left out on purpose.** On one PC, Windows logged about 230 updates in 30 days, of which 171 were Store apps and 58 virus definitions. Device and service logs repeat the same entries. What's left is about 20 lines a month.

- What one maker installed on one day is one line, led by the driver if there's one.
- All crashes of an app are one line, at the first, to show what came before it.
- The date in a program's entry is often missing. The time the entry was written was the same day in every case that had both, and has the time too.
- If a dozen entries were written in the same minute, something went over the whole list, such as a new version of Windows, so they're left out.

**Known limits:** Windows only keeps the latest update of each program, and nothing about programs that were removed. Drivers installed without a program or Windows Update aren't seen.

### The report

Helping someone with their PC from far away starts with a lot of questions. The report answers most of them in one file.

- **It works right after installing.** It measures for 10 seconds, and uses the CPU time that Windows has counted since each app started, so it doesn't need any history of ROCI's own. If there is some, such as recordings and alerts, that's in it too.
- **The person's own words come first,** then what stands out, then everything else. Rows that crossed a limit have a ⚠, so they also stand out as plain text.
- **One HTML file without scripts.** Any browser opens it, and an AI assistant can read it as it is. It's in English, with dates as 2026-12-03, since the reader may be in another country.
- **It goes on the desktop** and opens, so it can be read before it's sent. ROCI never sends it.
- **Left out:** user name, file names and paths, network names, addresses and serial numbers. Program names are in it, since it's of little use without them.

### Updates

`updates.rs` checks GitHub Releases a minute after ROCI starts and then every 6 hours, downloads a new version and checks its signature against the key in `tauri.conf.json`.

- **With the window closed and nothing recording,** it installs and comes back in the tray.
- **With the window open,** a bar offers to update, and ROCI comes back with the window.
- **Only an installed copy updates,** which it knows by the uninstaller next to it. A build in a project folder stays as it is.
- **It can be turned off,** since it's the only connection that ROCI makes by itself.

It costs about 1 MB in the installer and 2 to 4 MB in the program on disk, nearly all for a secure connection, and nothing measurable while running.

### Startup apps

Many PCs are slow because of what starts with them, and people can't tell what an entry is, what it costs or whether they need it.

- **What it costs** is measured: the CPU time and memory of every running process whose program is in the app's folder, helpers and system services included. It stands out from 5% of a core on average, or 500 MB.
- **What it is** comes from the program's own file, or from its package for Store apps. Entries in the same folder are one app.
- **Whether to keep it** isn't ROCI's to say. A button searches the web for it.

**There's no list of known apps on purpose.** Microsoft's winget catalog has descriptions for about 12,850 and may be reused (MIT), but it would add size and upkeep, and says nothing about whether an app needs to start with Windows. BleepingComputer's list does, but it isn't offered for download.

**Known limits:** only running processes count, so a program that did its work and ended has no cost. An entry that runs a script, or goes through `rundll32`, can't be told apart from others.

### The settings watchdog

It checks every 15 seconds, at a cost of about 0.03% of one core.

- **Normal is the best value seen,** until you choose one with its "Keep" button, such as "Keep 60 Hz". A chosen value stays until you change it.
- **Each resolution has its own normal refresh rate,** so a game that switches both isn't a problem.
- **It waits a minute before alerting,** then alerts once. It won't alert about that setting again until it's been back to normal for 10 minutes.
- **The tray icon gets a dot** while something it alerted about is still worse, in case the notification was missed.

The Watchdog page also says when a display supports a faster refresh rate than it has, since a monitor that was always at 60 Hz never gets worse. That's shown, but never an alert: some people choose it.

**Wi-Fi is read without using the location.** Windows counts reading a network's name or an access point's address as using the location. Versions up to 0.2.0 did that every 15 seconds to look up the band, so Windows showed ROCI as using it. Now ROCI asks for `wlan_intf_opcode_realtime_connection_quality`, which has the band, signal and speed, and [doesn't need location access](https://learn.microsoft.com/en-us/windows/win32/api/wlanapi/ne-wlanapi-wlan_intf_opcode). Where Windows doesn't have it, ROCI uses the channel number and signal strength. Then there's no speed, and no band for channels that are more likely to be 6 GHz, which reuses the other bands' numbers.

**Known limit:** there's one normal Wi-Fi band for all networks, because network names aren't stored. A laptop that moves between networks could get an alert on one that only has 2.4 GHz.

### The stuck app detector

It checks along with the settings watchdog. Together they cost about 0.04% of one core and 5 MB with the window closed.

Being busy isn't a problem by itself: games, builds and video exports are supposed to be. So what counts is whether you gave the app that work.

- **An app is probably stuck** when one of its processes has used a full core (80% or more) for 10 minutes without a break, and the app hasn't been in front since it got busy, or in the minute before.
- **A busy stretch survives dips.** It ends when the app stays under 40% of a core for a minute. Otherwise a game that slows down in the background would look newly busy when it speeds up again.
- **Alerts wait until you're there,** meaning the mouse or keyboard was used in the last 30 seconds. If the app has calmed down by then, there's no alert.
- **One alert per app,** until it's been out of trouble for an hour. The tray icon has a dot in the meantime.
- **"Ignore" goes by program,** or by script for runtimes such as Node, so ignoring one script doesn't ignore them all.
- **Time asleep** doesn't count.

A list on the Monitor page shows everything that's been busy for a minute, including what the rule lets pass.

**Known limits:**

- An app that gets stuck while you're using it, such as a browser tab, is listed but never alerted about.
- A long script or scheduled job has no window, so it gets an alert the first time. That's what "ignore" is for.
- A game that goes quiet in the background for over a minute, then gets busy again by itself, gets an alert.
- ROCI only knows what was in front since it started.

It also follows a network cable's speed, which drops with a bad cable or port, and the power mode, but only while plugged in: saving power on battery is what a laptop should do.

**Memory speed** is shown with the rest, though it can't change by itself. Memory often runs slower than it was made for until someone turns on EXPO or XMP in the BIOS. The firmware only says the standard speed, so ROCI looks for a faster one in the part number, such as `CMT32GX5M2B5600C36`. Not every maker puts it there, and then it says nothing.

### What can run out

- **Space on the Windows drive:** alerts under 10% free, or 50 GB if that's less. A tenth of a large drive is still plenty. The page shows the amount for that drive.
- **Temporary network ports:** alerts when over 80% of the 16,384 for TCP or UDP are in use, and names the app with the most. Bursts can be short, so from a quarter on, it looks every second.

Each alert comes once, until there's plenty again. Dismissing it clears the tray icon's dot before that.

`GetExtendedTcpTable` leaves out sockets that have a port but no connection, which `Get-NetTCPConnection` calls Bound. ROCI adds them from `InternalGetBoundTcpEndpointTable`, which `netstat -q` uses. It isn't documented, so ROCI looks it up while running and does without if it's missing. With it, the counts are the same as PowerShell's.

**ROCI counts ports itself, and ignores Windows' events about them.** Windows logs 4231 (TCP) and 4266 (UDP) from `Tcpip` when it can't hand out a port, and says they're all in use. On PCs with WSL2 or Hyper-V that's often wrong: when it happens to pick port 65535, [a bug makes the request fail](https://github.com/microsoft/WSL/issues/42170). A test that opened and closed one socket at a time, asking for random ports, failed 15 times in 150,000 for UDP and 12 for TCP, and never got port 65535. About 9 are expected if one port in 16,384 is bad. Windows seems to log each kind about once a day at most, so the events don't say how often it happens either. An alert based on them would blame an app for nothing.

### Drive health

NVMe drives keep a health report that can be read without admin rights (`IOCTL_STORAGE_QUERY_PROPERTY`). ROCI reads it once an hour and alerts when:

- the drive reports a problem, other than being too hot
- it has had a data error, or more than before
- 90% of its rated life is used
- its spare space is within 5 points of what the drive calls too little

Drives don't recover, so each problem is told once, and that's saved. The tray icon keeps its dot until the person dismisses it.

**Known limit:** SATA drives and hard disks need admin rights for the same, so they show "Unknown". USB drives aren't listed.

### What a recording samples

Everything is sampled once a second, apart from the Wi-Fi band (every 15 seconds). Measured with the window closed, recording costs about 0.7% of one core, 11 MB of memory and 2 MB of disk an hour. Most of the CPU time goes to the graphics card's counters.

| What | Source |
| --- | --- |
| CPU and drivers' interrupts, per core | `NtQuerySystemInformation` |
| CPU and I/O of the busiest apps, and page reads | One `NtQuerySystemInformation` snapshot of all processes, without opening each one |
| Free memory, and the biggest app when there's little left | `GlobalMemoryStatusEx`, and the same snapshot |
| Time per read or write on the slowest disk | `IOCTL_DISK_PERFORMANCE`, which needs no admin rights |
| GPU, in total and for the apps that use it most | The `GPU Engine` performance counters, the same as Task Manager |
| Network traffic | `GetIfTable2`, real adapters only |
| Fast mouse reports and skips | Raw Input, on its own high-priority thread |
| The app in front, and whether it responds | `GetForegroundWindow`, `IsHungAppWindow` |
| Settings that are worse than usual | The settings watchdog |
| How late Windows let ROCI continue | Its own timer. Half a second or more means everything stood still |

Time asleep isn't counted, so it can't be mistaken for a freeze.

**Not sampled:** port counts per app. The watchdog follows those all the time.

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

**Servers compiled to their own program,** such as a Rust or Go binary, are listed when they listen on a port and their file is in a project folder: one with a `Cargo.toml`, `go.mod`, `.git` or the like above it. What `go run` builds counts too. The folder a program was started from isn't used, because `code .` starts an editor in a project. Their arguments are never shown, since they could be anything.

**Leftover services didn't use up the ports.** That was the first theory for Windows' events about them, but [those come from a bug](#what-can-run-out). An idle server holds only a port or two of about 16,000, so it would have to leak connections to use them up.

### Findings

A finding has a cause, how sure it is (likely or possible), the evidence and a suggested next step. For example:

> **Likely: The mouse's connection.** Reports went missing after 2.7% of fast movements, when 0.1% is usual. Wi-Fi was on 2.4 GHz, which most wireless mice use too. Move Wi-Fi to 5 GHz, or put the mouse's receiver closer to it.

**"It's lagging now"** covers the 30 seconds before it was pressed, if a recording was on, and the minute after. A cause has to show for 3 seconds. Pressing it again within that minute changes nothing.

**Without it,** a recording is searched a minute at a time for likely causes that show for at least 6 seconds. Minutes in a row with the same cause become one slow zone, and the five longest are shown.

The rules are in `findings.rs`:

| Cause | Rule |
| --- | --- |
| App stopped responding | Windows says so about the window in front |
| CPU full | 90% or more |
| GPU full | 95% or more. Only possible when the app in front uses it most, as a game does |
| Memory ran out | Under 8% free, and at least 200 page reads a second |
| Slow disk | 40 ms or more per read or write |
| Driver | 40% or more of one core spent on interrupts. Likely from 60% |
| Mouse's connection | Skip rate of 1% or more over at least 300 fast reports. Likely from 2%, unless the CPU was full |
| Setting | The watchdog says it's worse than usual. Only possible for Wi-Fi |
| Freeze | ROCI continued half a second late. Only possible when something else is likely |
| Busy app | A full core nearly all the time in the background, with room left on the CPU. Only possible |

When none fits, it says that nothing stood out, and shows what it measured. Apart from the mouse's, the thresholds are first guesses that haven't met real lag yet.

### Storage and privacy

- Normal settings, ignored apps and the alerts of the last 30 days are in small JSON files in the app's data folder. Each recording is a text file with a line of JSON per second, written as it happens, so a crash loses at most the last line.
- Nothing is saved unless a recording is on, apart from settings. Recordings stay until deleted.
- Only the busiest processes are stored for each sample, not all 300 or so.
- **Mouse:** timing and distance only, never cursor positions or clicks. The keyboard is never read.
- **Wi-Fi:** no network names or access point addresses.
- **Processes:** names and paths, and for services the working folder. Command lines can contain secrets, so they're read only to name a service or script, then dropped. The name of an ignored script is saved.

### Footprint targets

These are goals to measure at each milestone, not results:

- Under 1% of one core on average with the window closed.
- Under 20 MB of private memory with the window closed, and no WebView2 processes of its own.
- Under 10 MB of disk for an hour of recording.
- No admin rights for anything in version 1.

## What we take from Tightbeam

Copy the code rather than sharing a library. The overlap is mostly setup, and the two apps will diverge quickly. If a third app needs the same shell, extract it then.

A third app did: Tycho. So the shared parts are moving into [Medina](https://github.com/nerdstep/medina), which the apps use at a tag. So far ROCI takes its theme and its Theme setting, its UI components, the update bar, the start at login and update items in Settings, `store`, the shared half of its window, tray and start-at-login code, and its CI checks from there. The table says where the rest came from.

| Tightbeam | Plan |
| --- | --- |
| `package.json` scripts, `vite.config.ts`, oxlint, oxfmt, rustfmt and markdownlint config | Copy, without the chat-only dependencies |
| `ui/src/components/ui/`, `styles.css` | Copy the components we use. Keep the token structure and change the palette |
| `SettingsMenu.tsx`, `Notice.tsx` | Adapt |
| `api.ts` and `store.ts` | Keep the pattern (typed commands, Rust events, one TanStack Store) and write new contents |
| `lib.rs`: `run()`, plugins, test mode | Adapt: new window lifecycle, and `ROCI_DATA_DIR` for test mode |
| `desktop.rs`: tray, notification throttle, icon dot | Adapt: the dot means "new finding" |
| `db.rs`: opening, migrations, settings table | Leave. Files turned out to be enough |
| `idle.rs`: `idle_for()` | Done, in `samplers/attention.rs` |
| `.github/workflows/ci.yml` | Adapt: Windows only for Rust |
| `updates.rs`, `UpdateBar.tsx`, `release.yml`, `release.ps1` | Done, with its own signing key. It also updates by itself in the tray. The update bar, the release workflow and the script have since moved to Medina |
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
- [ ] Check that the Wi-Fi band can still be read when Windows location access is off. Microsoft says the query ROCI uses doesn't need it.
- [x] The app can destroy its window, stay in the tray and release its WebView2 processes.

**Done when** the mouse rule separates a healthy link from a disturbed one, which it does on the first three recordings, and the window check passes.

### 1. Services

- [x] Project set up from Tightbeam.
- [x] Tray icon and start at login.
- [x] Services screen, with a stop button that asks first.
- [x] Servers compiled to their own program.
- [x] CI passing, on pushes to main and pull requests.

**Done when** it has been used for a week of normal development and lists everything it should.

### 2. Watching and recording

- [x] Settings watchdog, with a button to keep a change that was deliberate.
- [x] Stuck app detector, with a per-app "ignore".
- [x] Recording: start, stop, a time limit, and the samplers it needs.
- [x] "It's lagging now": marks the moment in a recording, or records for 60 seconds, then ranks causes.
- [x] The "Doors and corners" screen: recordings, their slow zones and findings.

**Done when** it catches a refresh rate change, a Wi-Fi band change and a deliberately stuck test program, with no more than one false alarm in a week of normal use.

This is version 1.

### 3. Monitor and timeline

- [x] Live view: CPU, GPU, memory, disk and network, with the top apps.
- [ ] Charts of a recording, with findings marked on them.
- [x] What changed: Windows updates, drivers, programs and crashes, read from what Windows keeps anyway.
- [ ] Compare two recordings, to see whether a fix helped.
- [ ] Stop a stuck app from its finding, after confirming.

### 4. Startup apps

- [x] List startup apps with the CPU time and memory they've used, the costliest first.
- [x] Search the web for one, and open Windows' own settings to turn it off.
- [ ] Services and scheduled tasks that start with Windows, only to look at.

ROCI has no switches of its own for these. Windows already has them, with the same undo, and that keeps the rule that ROCI changes no settings.

### Tabled

- A way for coding agents to list services and stop the ones they started. Maybe as an MCP server, later.

## Risks and open questions

| Question | How we settle it |
| --- | --- |
| Does the skip rate hold up with other mice and more recordings? | Record more during milestones 1 and 2 |
| Does Raw Input still arrive when an app running as admin has focus? | Milestone 0. If not, mark those periods as "not measured" |
| Will alerts become annoying? | Notify once per problem, not per sample, and track false alarms in milestone 2 |

## Decisions

- **ROCI stays lean.** It mustn't become the kind of app it's meant to find. Before adding something, ask whether Windows already does it, whether it has to run in the background, and what it adds to the program's size and memory. Measure the last two.
- **The repo is public, under the MIT license.** Write docs and commits for strangers. Recordings from real PCs stay out of the repo, and test data is made up or scrubbed.
- **Recording is on demand.** It's for troubleshooting, so it's never on by default.
- **Recordings are files, not a database.** Each is written once, from start to end, and always read as a whole. Deleting one is deleting a file.
- **Nothing is closed automatically,** in any version. Version 1 only notifies about stuck apps, and stops services when asked.
- **Updates install by themselves while the window is closed.** ROCI mostly lives in the tray, where an offer to restart would never be seen. If an update fails, it isn't tried again by itself for a day, so a broken one can't keep restarting ROCI.
