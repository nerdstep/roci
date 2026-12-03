import { formatPercent } from '@/lib/format'

/** From which share something is high, and from which it's full. */
export interface Limits {
  high: number
  full: number
}

type Level = 'normal' | 'high' | 'full'

const COLORS: Record<Level, string> = {
  normal: 'text-data',
  high: 'text-warning',
  full: 'text-destructive',
}

const levelOf = (share: number, { high, full }: Limits): Level => {
  if (share >= full) return 'full'
  return share >= high ? 'high' : 'normal'
}

/** The part of the circle that the arc covers. The rest is open at the bottom. */
const ARC = 75

/** A share of a whole, as an arc. The word under it changes along with the color. */
export function Gauge({
  label,
  share,
  limits,
  caption,
}: {
  /** For screen readers, such as `CPU`. */
  label: string
  share: number
  limits: Limits
  /** Under the number, unless it's high or full. */
  caption: string
}) {
  const level = levelOf(share, limits)
  const shown = Math.min(Math.max(share, 0), 1)
  const text = level === 'normal' ? caption : level === 'high' ? 'High' : 'Full'
  return (
    // Less high than wide, since the circle is open at the bottom.
    <div className={`relative h-24 w-28 shrink-0 ${COLORS[level]}`}>
      <meter className="sr-only" aria-label={label} max={1} value={shown}>
        {formatPercent(shown)}, {text}
      </meter>
      <svg viewBox="0 0 100 100" className="size-28 rotate-135" aria-hidden>
        <circle {...CIRCLE} strokeDasharray={`${ARC} 100`} className="opacity-18" />
        {/* A round end would show up even at 0. */}
        {shown >= 0.005 && (
          <circle
            {...CIRCLE}
            strokeDasharray={`${shown * ARC} 100`}
            className="transition-[stroke-dasharray] duration-500 motion-reduce:transition-none"
          />
        )}
      </svg>
      <div
        className="absolute inset-x-0 top-0 flex h-28 flex-col items-center justify-center"
        aria-hidden
      >
        <span className="font-heading text-2xl font-medium text-foreground tabular-nums">
          {formatPercent(shown)}
        </span>
        <span className="text-xs text-muted-foreground">{text}</span>
      </div>
    </div>
  )
}

const CIRCLE = {
  cx: 50,
  cy: 50,
  r: 45,
  fill: 'none',
  stroke: 'currentColor',
  strokeWidth: 7,
  strokeLinecap: 'round',
  pathLength: 100,
} as const

/** A smaller share, with its name and amount over a bar. */
export function Bar({ label, share, value }: { label: string; share: number; value?: string }) {
  const text = value ?? formatPercent(share)
  return (
    <div className="flex flex-col gap-1.5 text-sm">
      <div className="flex flex-wrap justify-between gap-x-3">
        <span className="text-muted-foreground">{label}</span>
        <span className="whitespace-nowrap tabular-nums">{text}</span>
      </div>
      <div className="h-1.5 overflow-hidden rounded-full bg-data/18" aria-hidden>
        <div
          className="h-full rounded-full bg-data transition-[width] duration-500 motion-reduce:transition-none"
          style={{ width: `${Math.min(share, 1) * 100}%` }}
        />
      </div>
    </div>
  )
}
