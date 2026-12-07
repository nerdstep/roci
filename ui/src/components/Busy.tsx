import { Button } from '@nerdstep/medina/ui/button'
import { useState } from 'react'

import { api, type Busy as BusyList } from '@/api'
import { Problem } from '@/components/Problem'
import { formatAge, formatCores } from '@/lib/format'
import type { Poll } from '@/lib/poll'

/** The apps that have kept a CPU core busy for a while, and the ones to say nothing about. */
export function Busy({ poll }: { poll: Poll<BusyList> }) {
  const { value: busy, error, refresh } = poll
  const [failed, setFailed] = useState<string | null>(null)

  const run = async (change: Promise<void>) => {
    setFailed(null)
    try {
      await change
    } catch (e) {
      setFailed(String(e))
    }
    await refresh()
  }

  const ignored = new Set(busy?.ignored.map((a) => a.key))

  if (!failed && !error && !busy?.apps.length && !busy?.ignored.length) return null

  return (
    <section className="flex flex-col gap-3">
      <Problem>{failed ?? error}</Problem>
      {busy && busy.apps.length > 0 && (
        <>
          <h2 className="text-sm text-muted-foreground">Busy for over a minute</h2>
          <ul className="divide-y rounded-xl border bg-card">
            {busy.apps.map((a) => (
              <li key={a.id} className="flex min-h-12 items-center gap-4 px-4 py-2 text-sm">
                <span className="min-w-0 flex-1 truncate font-medium" title={a.title}>
                  {a.title}
                </span>
                <span className={a.stuck ? 'text-warning' : 'text-muted-foreground'}>
                  {a.stuck ? 'may be stuck' : 'busy'}
                </span>
                <span className="text-right text-muted-foreground tabular-nums">
                  {formatCores(a.cores)}
                </span>
                <span className="w-16 text-right text-muted-foreground tabular-nums">
                  {formatAge(a.ms)}
                </span>
                <Button
                  variant="outline"
                  size="sm"
                  // Still takes up space, so the columns line up.
                  className={ignored.has(a.key) ? 'invisible' : undefined}
                  aria-label={`Ignore ${a.title}`}
                  onClick={() => void run(api.ignoreApp(a.key))}
                >
                  Ignore
                </Button>
              </li>
            ))}
          </ul>
        </>
      )}
      {busy && busy.ignored.length > 0 && (
        <div className="flex flex-wrap items-center gap-2 text-sm text-muted-foreground">
          No alerts about:
          {busy.ignored.map((a) => (
            <Button
              key={a.key}
              variant="outline"
              size="sm"
              title="Allow alerts again"
              aria-label={`Allow alerts about ${a.title} again`}
              onClick={() => void run(api.stopIgnoringApp(a.key))}
            >
              {a.title} <span aria-hidden>×</span>
            </Button>
          ))}
        </div>
      )}
    </section>
  )
}
