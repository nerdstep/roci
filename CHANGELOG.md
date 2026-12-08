# Changelog

Changes that people using ROCI will notice. Add a line under **Unreleased** as they land. `bun run release` renames that section to the new version, and it becomes the text of the GitHub release.

## Unreleased

## 0.3.0 (2026-12-07)

- **Theme:** ROCI is light or dark as Windows is, or always one of them. Choose it in Settings. The desktop widget stays dark.
- **Desktop overlay** in Settings is now called **Desktop widget**. It does the same thing.
- When an update is ready, the bar at the top of the window has a **Restart to update** button, which says what it does. It used to say **Update now**.
- **Check for updates** in Settings now answers. It stayed on "Checking…" until the menu was closed. ROCI's own checks, every 6 hours, were never affected.

## 0.2.1 (2026-12-04)

- Windows no longer shows ROCI as using your location. ROCI never looked up where you are, but Windows counted the way it checked your Wi-Fi band.

## 0.2.0 (2026-12-03)

- **Desktop overlay:** a small panel on your desktop, behind your windows, with the load of the CPU, GPU and memory. Turn it on in Settings, and choose its corner. It only measures while you can see it.
- Pointing at something in the sidebar now says what it's for. That helps most when the window is narrow and only shows icons.

## 0.1.0 (2026-12-03)

The first release.

- **Monitor:** how busy the CPU, GPU, memory, disk and network are, and the apps that use them most.
- **It's lagging now:** records the PC for a minute while it's slow, and names the likely cause.
- **What changed:** the last 30 days of Windows updates, drivers, programs and crashes.
- **Startup:** what starts when you sign in, and what each app has cost since.
- **Services:** running dev servers and tools, with a button to stop them.
- **Watchdog:** tells you when a setting gets worse, a drive has a problem, space or network ports run out, or an app seems stuck.
- **Get help:** makes a report to send to someone who helps with your PC, or to their AI assistant.
- **Updates:** ROCI keeps itself up to date. You can turn that off in Settings.
