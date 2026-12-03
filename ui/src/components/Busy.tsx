import { useState } from 'react'

import { api } from '@/api'
import { Problem } from '@/components/Problem'
import { Button } from '@/components/ui/button'
import { formatAge, formatCores } from '@/lib/format'
import { usePoll } from '@/lib/poll'

/** The apps that have kept a CPU core busy for a while, and the ones to say nothing about. */
export function Busy() {
  const { value: busy, error, refresh } = usePoll(api.listBusy)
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

  return (
    <section className="flex flex-col gap-3">
      <h2 className="text-lg font-medium">Busy now</h2>
      <Problem>{failed ?? error}</Problem>
      {busy?.apps.length === 0 && (
        <p className="text-sm text-muted-foreground">
          No app has kept a CPU core busy for more than a minute.
        </p>
      )}
      {busy && busy.apps.length > 0 && (
        <ul className="divide-y rounded-xl border bg-card">
          {busy.apps.map((a) => (
            <li key={a.id} className="flex min-h-12 items-center gap-4 px-4 py-2 text-sm">
              <span className="min-w-0 flex-1 truncate font-medium" title={a.title}>
                {a.title}
              </span>
              {a.stuck && <span className="text-warning">may be stuck</span>}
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
