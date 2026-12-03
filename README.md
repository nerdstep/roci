# ROCI

ROCI (Resource Observation & Cause Investigator) is a small Windows tray app for finding out why your PC feels slow. It's at an early stage.

**What works now:**

The Services screen lists running dev servers and tools, such as Vite or an MCP server, with their port, folder, age and memory. You can stop one, along with everything it started.

The settings watchdog notices when a display's refresh rate drops or Wi-Fi falls back to 2.4 GHz, and tells you once. The stuck app detector does the same when an app you aren't using keeps a CPU core busy for 10 minutes, and you can tell it to ignore one. Both work with the window closed.

**What's next** is in [PLAN.md](PLAN.md), with the reasons and measurements behind it.

## Run it

You need Windows 10 or 11, [Rust](https://rustup.rs) and [Bun](https://bun.sh).

```powershell
bun install
bun run tauri dev               # the app, reloading as you edit
bun run tauri build --no-bundle # target/release/roci.exe
```

Closing the window leaves ROCI in the tray. Quit from the tray icon's menu.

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

Nothing leaves your PC. ROCI saves only the normal value of each watched setting and the names of the apps you ignore, in `%APPDATA%\dev.nerdstep.roci`. Command lines can contain secrets, so it reads them only to name a service or script, then drops them.
