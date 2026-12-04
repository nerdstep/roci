// Typed wrappers around the Rust commands. The interfaces mirror the Serialize structs in
// src-tauri/src.

import { invoke } from '@tauri-apps/api/core'

/** A running dev server or tool, with everything it started. */
export interface Service {
  id: string
  pid: number
  /** Such as `node`, or the program if it runs by itself. */
  runtime: string
  /** What it runs, such as `vite`. */
  label: string | null
  /** TCP ports. Empty for background tools. */
  listening: number[]
  folder: string | null
  /** Milliseconds since 1970. */
  started: number
  private_bytes: number
  /** How many processes it started that are still running. */
  descendants: number
}

/** A setting the watchdog follows, such as a display's refresh rate. */
export interface Setting {
  key: string
  kind: 'display' | 'wifi' | 'wired' | 'power' | 'memory'
  label: string
  /** What it's about, and why it matters. */
  detail: string
  /** Such as `144 Hz`. */
  current: string
  normal: string
  worse: boolean
  /** A better value that it could have. */
  possible: string | null
  /** Wi-Fi's signal strength, in percent. */
  signal: number | null
}

/** Something that can run out. */
export interface Limit {
  key: 'space' | 'ports'
  label: string
  detail: string
  status: string
  /** What the status is out of, such as `of 1,862 GB`. */
  note: string
  low: boolean
  /** It's low, and the person hasn't said they know. */
  alerting: boolean
  /** The most ports in use since ROCI started, and the app that had most of them, if one did. */
  peak: { used: number; app: string | null; at: number } | null
}

/** A drive built into the PC. */
export interface Drive {
  key: string
  name: string
  /** Null if the drive has no report that ROCI can read. */
  healthy: boolean | null
  /** What's wrong, or what the report says when nothing is. */
  detail: string
  /** There's something wrong that the person hasn't said they know. */
  alerting: boolean
}

/** An app that has kept a CPU core busy for a while. */
export interface BusyApp {
  id: string
  /** What "ignore" goes by. */
  key: string
  title: string
  /** Cores' worth of CPU time, such as `1.02`. */
  cores: number
  /** How long it has been busy. */
  ms: number
  stuck: boolean
}

export interface Busy {
  apps: BusyApp[]
  ignored: { key: string; title: string }[]
}

/** A likely or possible cause. */
export interface Finding {
  likely: boolean
  title: string
  evidence: string
  next: string
}

/** A stretch of a recording when the PC was slow. Times count from its start. */
export interface Zone {
  from_ms: number
  to_ms: number
  /** When "It's lagging now" was pressed. */
  mark_ms: number | null
  /** The most likely first. Empty when nothing stood out. */
  findings: Finding[]
  summary: string
}

export interface Recording {
  /** When it started, in milliseconds since 1970. */
  id: number
  ms: number
  zones: Zone[]
  /** Why it can't be read. */
  error: string | null
}

export interface Recordings {
  running: {
    id: number
    ms: number
    limit_ms: number
    /** "It's lagging now" was pressed in the last minute. */
    looking: boolean
  } | null
  /** The newest first. */
  recordings: Recording[]
}

/** What the PC is doing. Amounts are per second, and shares go from 0 to 1. */
export interface Monitor {
  cpu: number
  busiest_core: number
  /** The share of its time that one core spent on drivers' interrupts. */
  interrupts: number
  cpu_mhz: number | null
  /** With its own memory. */
  gpu: { load: number; memory_used: number; memory_total: number; mhz: number | null } | null
  memory_used: number
  memory_total: number
  /** The share of the time that the busiest disk had something to do. */
  disk: number
  /** How long a read or write took on average. */
  disk_ms: number
  disk_kb: number
  /** The drive Windows is on. */
  drive: { name: string; used: number; total: number } | null
  received_kb: number
  sent_kb: number
  /** What's left after the apps that Windows gives the network use of. */
  other_network_kb: number
  /** The top ones by each column, in no order. */
  apps: MonitorApp[]
}

export interface MonitorApp {
  key: string
  title: string
  /** The share of all cores. */
  cpu: number
  gpu: number
  memory: number
  io_kb: number
  /** Sent and received. Null if Windows doesn't say, as for system services. */
  network_kb: number | null
}

/** An app that starts at sign-in, or would if it weren't turned off. */
export interface StartupApp {
  key: string
  title: string
  /** The company that made it, if its file says. */
  maker: string | null
  on: boolean
  /** What its running processes have used. Null if that can't be told apart from others. */
  cost: {
    processes: number
    cpu_ms: number
    private_bytes: number
    /** How long the oldest of them has run. */
    running_ms: number
  } | null
}

/** Something that changed on the PC, or went wrong. */
export interface Change {
  /** Milliseconds since 1970. */
  at: number
  /** `failure` is about Windows or the whole PC, and `alert` is one of ROCI's own. */
  kind: 'windows' | 'driver' | 'program' | 'crash' | 'freeze' | 'failure' | 'alert'
  title: string
  /** Who made the program or driver. */
  maker: string | null
  /** What ROCI said, for its own alerts. */
  detail: string | null
}

export interface Report {
  /** The file's name. */
  name: string
  /** Where it was saved, such as `Desktop`. */
  folder: string
}

export interface Updates {
  /** Whether ROCI updates itself. Null if this copy can't, since it wasn't installed. */
  auto: boolean | null
  /** The version that's ready to install. */
  ready: string | null
}

/** Where the panel on the desktop is. */
export type Corner = 'top_left' | 'top_right' | 'bottom_left' | 'bottom_right'

export const api = {
  /** Null while it's off. */
  getOverlay: () => invoke<Corner | null>('get_overlay'),
  setOverlay: (corner: Corner | null) => invoke<void>('set_overlay', { corner }),
  getUpdates: () => invoke<Updates>('get_updates'),
  setAutoUpdates: (on: boolean) => invoke<void>('set_auto_updates', { on }),
  /** Returns the version that's ready to install, if there's one. */
  checkForUpdates: () => invoke<string | null>('check_for_updates'),
  /** Closes ROCI, and opens the new version. */
  installUpdate: () => invoke<void>('install_update'),
  /** Opens what's new in the version that's ready. */
  openRelease: () => invoke<void>('open_release'),
  /** Makes a report and opens it. Takes about 15 seconds. */
  createReport: (problem: string) => invoke<Report>('create_report', { problem }),
  /** Opens the latest one in the browser. */
  openReport: () => invoke<void>('open_report'),
  /** Shows its file in its folder. */
  showReport: () => invoke<void>('show_report'),
  /** The last 30 days, the newest first. */
  listChanges: () => invoke<Change[]>('list_changes'),
  startsAtLogin: () => invoke<boolean>('starts_at_login'),
  /** Returns what's really set afterwards. */
  setStartsAtLogin: (on: boolean) => invoke<boolean>('set_starts_at_login', { on }),
  quit: () => invoke<void>('quit'),
  listStartup: () => invoke<StartupApp[]>('list_startup'),
  /** Opens a web search about it in the browser. */
  searchStartupApp: (key: string) => invoke<void>('search_startup_app', { key }),
  /** Opens the page of Windows' Settings where they can be turned off and on. */
  openStartupSettings: () => invoke<void>('open_startup_settings'),
  readMonitor: () => invoke<Monitor>('read_monitor'),
  listRecordings: () => invoke<Recordings>('list_recordings'),
  startRecording: (minutes: number) => invoke<void>('start_recording', { minutes }),
  stopRecording: () => invoke<void>('stop_recording'),
  /** Marks the moment in the running recording, or starts one of a minute. */
  laggingNow: () => invoke<void>('lagging_now'),
  deleteRecording: (id: number) => invoke<void>('delete_recording', { id }),
  listBusy: () => invoke<Busy>('list_busy'),
  /** Stops alerts about an app that's busy now. */
  ignoreApp: (key: string) => invoke<void>('ignore_app', { key }),
  stopIgnoringApp: (key: string) => invoke<void>('stop_ignoring_app', { key }),
  listSettings: () => invoke<Setting[]>('list_settings'),
  /** Makes the current value the normal one. */
  acceptSetting: (key: string) => invoke<void>('accept_setting', { key }),
  /** Opens the page of Windows' Settings where it can be changed. */
  openSetting: (kind: Setting['kind'] | 'space') => invoke<void>('open_setting', { kind }),
  listLimits: () => invoke<Limit[]>('list_limits'),
  /** The person knows that it's low. */
  acceptLimit: (key: string) => invoke<void>('accept_limit', { key }),
  listDrives: () => invoke<Drive[]>('list_drives'),
  /** The person knows about its problems. */
  acceptDrive: (key: string) => invoke<void>('accept_drive', { key }),
  listServices: () => invoke<Service[]>('list_services'),
  stopService: (id: string) => invoke<void>('stop_service', { id }),
}
