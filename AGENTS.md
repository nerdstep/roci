# AGENTS.md

ROCI is a Windows tray app that helps find out why a PC feels slow: a Rust library that reads from Windows (`core/`), a Tauri 2 app (`src-tauri/`) and a React UI (`ui/`). `README.md` says what it does and how to build it. `PLAN.md` has the design, the measurements behind it, the terms and what's next: read the section about a feature before changing it.

## Done

- A change is done when the checks in `.github/workflows/ci.yml` pass locally: `bun run check`, `bun run test`, `cargo fmt --check`, `cargo clippy --all-targets --locked -- -D warnings` and `cargo test --locked`, all from the project root.
- A change people will notice also gets a line under `## Unreleased` in `CHANGELOG.md`. That section becomes the release text, so write it for someone who uses ROCI, not for someone who works on it.
- A change to how something works, or to a limit in a rule, also updates its section in `PLAN.md`.
- Commit messages and PR titles follow Conventional Commits (`feat:`, `fix:`, `refactor:`, `docs:`, `chore:` …). PRs squash-merge, so the title becomes the commit on `main`.

## What ROCI must stay

- **Lean.** It mustn't become the kind of app it's meant to find. Before adding something, ask whether Windows already does it, whether it has to run in the background, and what it adds to the program's size and memory. Measure the last two.
- **Hands off.** It never closes an app or changes a Windows setting by itself.
- **Without admin rights,** for everything.
- **Private.** Only the update check goes online by itself. Command lines can hold secrets, so they're read only to name something, then dropped. Reports have no user name, paths, network names or serial numbers.
- **Quiet.** An alert comes once, and only for something worth acting on. A wrong cause is worse than none.

## Gotchas

- A running ROCI locks `target/release/roci.exe`. Stop it before a release build, or rename the file.
- To try a build next to a real copy, set `ROCI_DATA_DIR` to an empty folder first. **Start at login** is still the real setting.
- Closing the window destroys it, so WebView2's memory is freed. State that has to last lives in Rust.
- Build windows on their own thread. Creating one inside a Windows event handler deadlocks. `desktop::show_main` does that for the main window, through Medina.
- A process is its ID **and** its start time, since Windows reuses IDs.
- `core/` doesn't know about Tauri. Windows calls go in `core/src/samplers/`, and rules are plain code over what those return, so their tests need no real hardware.
- The structs that commands return are mirrored by hand in `ui/src/api.ts`.
- The theme and its Theme setting, the `button`, `dropdown-menu`, `tooltip`, `alert-dialog`, `empty` and `spinner` components, the update bar, the **Start at login**, **Update automatically** and **Check for updates** items in Settings, `store`, the shared half of the window, tray and start-at-login code (`medina::desktop` and `medina::login`, which `src-tauri/src/desktop.rs` calls), the CI checks, the release workflow and script, and the TypeScript, oxlint, oxfmt and Vite config come from [Medina](https://github.com/nerdstep/medina), at the tag named in `package.json`, `src-tauri/Cargo.toml` and the two files in `.github/workflows/`. Change them there, then move all four to the new tag. ROCI's own config files hold only what's ROCI's: the port, the paths and the lint ignores.
- The version lives only in `src-tauri/Cargo.toml`. Releases go through `bun run release` (see "Release it" in `README.md`), which is Medina's script.

## Public repo

Everything committed is public. Recordings, reports and screenshots from real PCs stay out of it, and test data is made up. Machine-specific notes go in gitignored `*.local.md` files. Secrets, such as the updater's signing key, go in GitHub repository secrets.
