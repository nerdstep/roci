/** How long something has run, such as `3h 12m`. */
export function formatAge(ms: number): string {
  const minutes = Math.max(0, Math.floor(ms / 60_000))
  const [days, hours] = [Math.floor(minutes / 1440), Math.floor(minutes / 60) % 24]
  if (days) return `${days}d ${hours}h`
  if (hours) return `${hours}h ${minutes % 60}m`
  return minutes ? `${minutes}m` : 'just now'
}

/** An amount of time, such as `4h 48m`. */
export const formatDuration = (ms: number): string => (ms < 60_000 ? '< 1m' : formatAge(ms))

export function formatMemory(bytes: number): string {
  const mb = bytes / 1024 ** 2
  return mb < 1000 ? `${Math.round(mb)} MB` : `${(mb / 1024).toFixed(1)} GB`
}

/** The end of a path, where the project's name usually is. */
export function shortPath(path: string): string {
  const parts = path.split(/[\\/]/).filter(Boolean)
  return parts.length > 2 ? `…\\${parts.slice(-2).join('\\')}` : path
}

/** A share from 0 to 1, such as `42%`. */
export const formatPercent = (share: number): string => `${Math.round(share * 100)}%`

/** A clock speed, such as `4.42 GHz` or `285 MHz`. */
export const formatClock = (mhz: number): string =>
  mhz < 1000 ? `${mhz} MHz` : `${(mhz / 1000).toFixed(2)} GHz`

/** An amount of memory or storage, such as `14.6 GB`. */
export const formatBytes = (bytes: number): string => `${(bytes / 1024 ** 3).toFixed(1)} GB`

/** An amount per second, such as `640 KB/s` or `1.5 MB/s`. */
export function formatRate(kb: number): string {
  if (kb < 1000) return `${Math.round(kb)} KB/s`
  const mb = kb / 1024
  return mb < 1000 ? `${mb.toFixed(1)} MB/s` : `${(mb / 1024).toFixed(1)} GB/s`
}

const pad = (n: number) => String(n).padStart(2, '0')

/** A time within a recording, such as `1:05` or `1:02:05`. */
export function formatTime(ms: number): string {
  const seconds = Math.max(0, Math.round(ms / 1000))
  const [h, m, s] = [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, seconds % 60]
  return h ? `${h}:${pad(m)}:${pad(s)}` : `${m}:${pad(s)}`
}

/** CPU use, such as `1 core` or `2.5 cores`. */
export function formatCores(cores: number): string {
  const rounded = Math.round(cores * 10) / 10
  return rounded === 1 ? '1 core' : `${rounded} cores`
}
