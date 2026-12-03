import { useState, type PointerEvent } from 'react'

import { HISTORY } from '@/lib/history'

const HEIGHT = 32

/**
 * The last minute of something, the newest on the right. Pointing at it shows the value at
 * that time.
 */
export function Sparkline({
  label,
  values,
  most,
  format,
}: {
  /** What it shows, such as `CPU`. */
  label: string
  values: number[]
  /** What the top of the plot stands for. Without it, the highest value. */
  most?: number
  format: (value: number) => string
}) {
  const [pointed, setPointed] = useState<number | null>(null)
  const highest = Math.max(...values, 0)
  const top = most ?? Math.max(highest, 1)
  // New values push the old ones to the left, so an empty start stays empty.
  const x = (index: number) => ((HISTORY - values.length + index) / (HISTORY - 1)) * 100
  const y = (value: number) => HEIGHT - 1 - Math.min(value / top, 1) * (HEIGHT - 2)
  const line = values.map((v, i) => `${x(i)},${y(v)}`).join(' ')

  const point = (e: PointerEvent) => {
    const { left, width } = e.currentTarget.getBoundingClientRect()
    const slot = Math.round(((e.clientX - left) / width) * (HISTORY - 1))
    const index = slot - (HISTORY - values.length)
    setPointed(index >= 0 && index < values.length ? HISTORY - 1 - slot : null)
  }
  const index = pointed === null ? -1 : values.length - 1 - pointed
  const value = values[index]

  return (
    <figure className="flex flex-col gap-1">
      <div
        className="relative h-8 w-full"
        onPointerMove={point}
        onPointerLeave={() => setPointed(null)}
      >
        <svg
          viewBox={`0 0 100 ${HEIGHT}`}
          preserveAspectRatio="none"
          className="size-full overflow-visible text-data"
          role="img"
          aria-label={`${label} over the last minute, ${format(highest)} at most`}
        >
          {values.length > 1 && (
            <>
              <polygon
                points={`${x(0)},${HEIGHT} ${line} 100,${HEIGHT}`}
                className="fill-current opacity-12"
              />
              <polyline
                points={line}
                className="fill-none stroke-current"
                strokeWidth={1.5}
                strokeLinejoin="round"
                vectorEffect="non-scaling-stroke"
              />
            </>
          )}
        </svg>
        {value !== undefined && (
          <>
            <div
              className="absolute inset-y-0 w-px bg-muted-foreground/60"
              style={{ left: `${x(index)}%` }}
            />
            <div
              className="absolute size-2 -translate-1/2 rounded-full bg-data ring-2 ring-card"
              style={{ left: `${x(index)}%`, top: `${(y(value) / HEIGHT) * 100}%` }}
            />
          </>
        )}
      </div>
      <figcaption className="flex justify-between text-xs text-muted-foreground tabular-nums">
        {value === undefined ? (
          <>
            <span>Last minute</span>
            <span>{format(highest)} at most</span>
          </>
        ) : (
          <>
            <span>{pointed === 0 ? 'Now' : `${pointed} s ago`}</span>
            <span className="text-foreground">{format(value)}</span>
          </>
        )}
      </figcaption>
    </figure>
  )
}
