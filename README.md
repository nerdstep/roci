# ROCI

ROCI (Resource Observation & Cause Investigator) is a small Windows tray app that helps you find out why your PC feels slow.

Windows can tell you what's busy right now. ROCI also notices the things that are easy to miss: a monitor that dropped to 60 Hz, an app that's been using a CPU core for hours, or a driver that was updated just before the trouble started.

It's young, and has only been used on a few PCs so far.

<img src="docs/screenshot.png" width="760" alt="ROCI's Monitor page: gauges for the CPU, GPU, memory, disk and network, and a table of the busiest apps">

## Install

You need Windows 10 or 11 (64-bit). Download the installer from the [latest release](https://github.com/nerdstep/roci/releases/latest) and run it. It doesn't need admin rights.

Windows may say that it protected your PC, because ROCI isn't signed with a paid certificate. If you trust it, choose **More info**, then **Run anyway**.

Closing the window leaves ROCI in the tray. Settings, at the bottom left of the window, has **Start at login**, **Theme** and **Quit ROCI**.

## What it does

- **Monitor** shows how busy the CPU, GPU, memory, disk and network are, and the apps that use them most.
- **It's lagging now** records your PC for a minute and names the likely cause, or says that nothing stood out. For lag that comes and goes, start a longer recording first and press it when it happens.
- **What changed** lists the last 30 days of Windows updates, drivers, programs, crashes and ROCI's own alerts. If something got slower, look at what came just before it.
- **Startup** shows what starts when you sign in, with the CPU time and memory each app has used since. It opens Windows' own settings to turn one off.
- **Services** lists running dev servers and tools, such as Vite, an MCP server or a Rust server you built. You can stop one, along with everything it started.
- **Watchdog** tells you once, with the window closed too, when:
  - a display's refresh rate drops, Wi-Fi falls back to 2.4 GHz, a network cable slows down or Windows starts saving power
  - the Windows drive is nearly full, or an app uses up the network ports
  - a drive reports a problem (NVMe drives only)
  - an app you aren't using keeps a CPU core busy for 10 minutes
- **Desktop widget** shows the load of the CPU, GPU and memory in a corner of your desktop, behind your windows. It's off until you turn on **Desktop overlay** in Settings. If [Tightbeam](https://github.com/nerdstep/tightbeam)'s or [Tycho](https://github.com/nerdstep/tycho)'s widget is on the desktop too, they line up in the same corner.
- **Get help** makes a report to send to someone who helps with your PC, or to their AI assistant. It's one HTML file on your desktop, which you can read first.

<img src="docs/widget.png" width="420" alt="ROCI's desktop widget: a small see-through card with the load of the CPU, GPU, memory and video memory">

ROCI never closes an app or changes a Windows setting by itself.

## Privacy

There's no account, and nothing about you or your PC is collected. ROCI only goes online for two things:

- **Updates.** It checks GitHub a minute after it starts and then every 6 hours, which tells GitHub your IP address and that you use ROCI. You can turn it off in Settings.
- **Search on the Startup page,** when you click it. That opens a Google search with the app's name and maker in your browser.

On your PC, in `%APPDATA%\dev.nerdstep.roci`, it keeps:

- the normal value of each watched setting, the apps you ignore, and problems that you've been told about
- its alerts of the last 30 days
- recordings, only when you start one and until you delete them. They hold measurements and the names of the busiest apps and the one in front. Never what you type, where the mouse was or what's in a window.

Command lines can contain secrets, so ROCI reads them only to name a service or script, then drops them.

## Updates

ROCI downloads a new version in the background and checks its signature. With the window closed, it installs it and comes back in the tray. With the window open, it asks first. It never updates during a recording.

## Build it yourself

You need [Rust](https://rustup.rs) and [Bun](https://bun.sh).

```powershell
bun install
bun run tauri dev               # the app, reloading as you edit
bun run tauri build --no-bundle # target/release/roci.exe
bun run tauri build             # also an installer, in target/release/bundle/nsis
```

A copy that wasn't installed never updates itself. To run a test copy next to your own, set `ROCI_DATA_DIR` to an empty folder first.

- `core/`: reads from Windows and works out what it means, without the app. Its `probe` program prints live readings: `cargo run --bin probe` lists them.
- `src-tauri/`: the app: the tray, the window and the commands the UI calls.
- `ui/`: the React UI.
- [PLAN.md](PLAN.md): what's next, and the reasons and measurements behind what's there.

CI runs these on every push to main and every pull request:

```powershell
bun run check; bun run test
cargo fmt --check; cargo clippy --all-targets -- -D warnings; cargo test
```

oxlint runs its type-aware rules through tsrs, so update the two together.

## Release it

Add what changed under **Unreleased** in [CHANGELOG.md](CHANGELOG.md), push, and let CI pass. Then:

```powershell
bun run release 0.3.0
```

It sets the version and pushes a tag, and GitHub builds the installer into a draft release. Installed copies update once you publish it.

Both halves can be tried without releasing anything. `bun run release 0.3.0 -DryRun` shows the commit it would make and puts the files back. `gh workflow run release.yml` builds the installer on GitHub and keeps it with the run.

The script and the workflow's steps come from [Medina](https://github.com/nerdstep/medina), which ROCI shares with its sibling apps.

The update is signed with a private key, which the build reads from the repository secret `TAURI_SIGNING_PRIVATE_KEY`. Keep a backup of it. Without it, installed copies can't update any more.

## License

[MIT](LICENSE)
