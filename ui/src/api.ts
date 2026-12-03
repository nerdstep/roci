// Typed wrappers around the Rust commands. The interfaces mirror the Serialize structs in
// src-tauri/src.

import { invoke } from '@tauri-apps/api/core'

/** A running dev server or tool, with everything it started. */
export interface Service {
  id: string
  pid: number
  /** Such as `node`. */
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
  label: string
  /** Such as `144 Hz`. */
  current: string
  normal: string
  worse: boolean
}

export const api = {
  listSettings: () => invoke<Setting[]>('list_settings'),
  /** Makes the current value the normal one. */
  acceptSetting: (key: string) => invoke<void>('accept_setting', { key }),
  listServices: () => invoke<Service[]>('list_services'),
  stopService: (id: string) => invoke<void>('stop_service', { id }),
}
