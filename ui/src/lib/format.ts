/** How long something has run, such as `3h 12m`. */
export function formatAge(ms: number): string {
  const minutes = Math.max(0, Math.floor(ms / 60_000))
  const [days, hours] = [Math.floor(minutes / 1440), Math.floor(minutes / 60) % 24]
  if (days) return `${days}d ${hours}h`
  if (hours) return `${hours}h ${minutes % 60}m`
  return minutes ? `${minutes}m` : 'just now'
}

export function formatMemory(bytes: number): string {
  const mb = bytes / 1024 ** 2
  return mb < 1000 ? `${Math.round(mb)} MB` : `${(mb / 1024).toFixed(1)} GB`
}

/** The end of a path, where the project's name usually is. */
export function shortPath(path: string): string {
  const parts = path.split(/[\\/]/).filter(Boolean)
  return parts.length > 2 ? `…\\${parts.slice(-2).join('\\')}` : path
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
