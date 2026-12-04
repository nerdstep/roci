# ROCI

ROCI (Resource Observation & Cause Investigator) is a small Windows tray app for finding out why your PC feels slow. It's at an early stage.

**What works now:**

The Monitor page shows how busy the CPU, GPU, memory, disk and network are, and the apps that use them most.

The Services screen lists running dev servers and tools, such as Vite, an MCP server or a Rust server you built, with their port, folder, age and memory. You can stop one, along with everything it started.

The watchdog notices when a display's refresh rate drops, Wi-Fi falls back to 2.4 GHz, a network cable slows down or Windows starts saving power, and tells you once. It does the same when the Windows drive is nearly full or an app uses up the network ports. It also says when a display or the memory could run faster than it does, and warns you when a drive reports a problem (NVMe drives only). The stuck app detector does the same when an app you aren't using keeps a CPU core busy for 10 minutes, and you can tell it to ignore one. Both work with the window closed.

The What changed page lists the last 30 days: Windows updates, drivers, programs, crashes and ROCI's own alerts. If something got slower, look at what came just before it.

The Startup page shows what starts when you sign in, with the CPU time and memory each app has used since. It can search the web for one, and opens Windows' own settings to turn it off.

"It's lagging now", in the window and the tray menu, records your PC for a minute and names the likely cause, or says that nothing stood out. For lag that comes and goes, start a longer recording first and press it when it happens.

The Get help page makes a report to send to someone who helps with the PC, or to their AI assistant. It's one HTML file on the desktop, with what ROCI measured and noticed, and what the person says is wrong.

**What's next** is in [PLAN.md](PLAN.md), with the reasons and measurements behind it.

## Run it

You need Windows 10 or 11, [Rust](https://rustup.rs) and [Bun](https://bun.sh).

```powershell
bun install
bun run tauri dev               # the app, reloading as you edit
bun run tauri build --no-bundle # target/release/roci.exe
bun run tauri build             # also an installer, in target/release/bundle/nsis
```

Closing the window leaves ROCI in the tray. Quit from Settings in the window, or the tray icon's menu. Both can also make it start at login.

To run a test copy next to your own, set `ROCI_DATA_DIR` to an empty folder first.

## Layout

- `core/`: reads from Windows and works out what it means, without the app. Its `probe` program prints live readings: `cargo run --bin probe` lists them.
- `src-tauri/`: the app: the tray, the window and the commands the UI calls.
- `ui/`: the React UI.

## Checks

```powershell
bun run check; bun run test
cargo fmt --check; cargo clippy --all-targets -- -D warnings; cargo test
```

## Privacy

Nothing leaves your PC, unless you click Search on the Startup page. That opens a Google search with the app's name and maker in your browser. ROCI saves the normal value of each watched setting, the names of the apps you ignore, any problems with your drives, and its alerts of the last 30 days, in `%APPDATA%\dev.nerdstep.roci`. Reports are saved on the desktop, and ROCI never sends them anywhere. Recordings go in that folder too, only when you start one, and stay until you delete them. They hold measurements and the names of the busiest apps and the one in front. Never what you type, where the mouse was or what's in a window. Command lines can contain secrets, so it reads them only to name a service or script, then drops them.
