import { Button } from '@nerdstep/medina/ui/button'
import { Search } from 'lucide-react'
import { useState } from 'react'

import { api, type StartupApp } from '@/api'
import { Problem } from '@/components/Problem'
import { formatDuration, formatMemory } from '@/lib/format'
import { usePoll } from '@/lib/poll'

const REFRESH_MS = 10_000
/** What stands out: a share of one CPU core, averaged since it started, and memory. */
const HIGH_CPU = 0.05
const HIGH_MEMORY = 500 * 1024 ** 2

/** The apps that start at sign-in, the costliest first. */
export function Startup() {
  const { value: apps, error } = usePoll(api.listStartup, REFRESH_MS)
  const [failed, setFailed] = useState<string | null>(null)

  const run = async (act: Promise<void>) => {
    setFailed(null)
    try {
      await act
    } catch (e) {
      setFailed(String(e))
    }
  }
  const search = (app: StartupApp) => void run(api.searchStartupApp(app.key))

  return (
    <section className="flex flex-col gap-4">
      <div className="flex flex-col items-start gap-3 rounded-xl border bg-card p-4 text-sm">
        <p className="text-muted-foreground">
          These start when you sign in, the costliest first. CPU time counts from when each app last
          started, and memory is what it uses now.
        </p>
        <p className="text-muted-foreground">
          Turning one off in Windows doesn’t uninstall it: it just won’t start by itself, and you
          can turn it back on. Think twice about backup, sync and security apps, which only work
          while they’re running.
        </p>
        <Button variant="outline" onClick={() => void run(api.openStartupSettings())}>
          Turn apps off or on in Windows
        </Button>
      </div>
      <Problem>{failed ?? error}</Problem>
      {!apps && !error && <p className="text-sm text-muted-foreground">Looking…</p>}
      {apps && <Group title="On" apps={apps.filter((a) => a.on)} onSearch={search} />}
      {apps && <Group title="Off" apps={apps.filter((a) => !a.on)} onSearch={search} />}
    </section>
  )
}

function Group({
  title,
  apps,
  onSearch,
}: {
  title: string
  apps: StartupApp[]
  onSearch: (app: StartupApp) => void
}) {
  if (apps.length === 0) return null
  return (
    <div className="rounded-xl border bg-card">
      <table className="w-full table-fixed text-sm">
        <thead>
          <tr className="border-b">
            <th scope="col" className="px-4 py-2.5 text-left font-medium">
              {title} ({apps.length})
            </th>
            <th scope="col" className="w-24 py-2.5 text-right font-medium text-muted-foreground">
              CPU time
            </th>
            <th scope="col" className="w-24 py-2.5 text-right font-medium text-muted-foreground">
              Memory
            </th>
            <th scope="col" className="w-28">
              <span className="sr-only">Search the web</span>
            </th>
          </tr>
        </thead>
        <tbody>
          {apps.map((a) => (
            <tr key={a.key} className="border-b last:border-0">
              <th scope="row" className="px-4 py-2 text-left font-medium">
                <p className="truncate" title={a.title}>
                  {a.title}
                </p>
                {a.maker && (
                  <p className="truncate text-xs font-normal text-muted-foreground">{a.maker}</p>
                )}
              </th>
              <Costs app={a} />
              <td className="px-4 py-2 text-right">
                <Button
                  variant="outline"
                  size="sm"
                  aria-label={`Search the web for ${a.title}`}
                  title="Opens a Google search with its name and maker"
                  onClick={() => onSearch(a)}
                >
                  <Search /> Search
                </Button>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  )
}

const color = (high: boolean) => (high ? 'font-medium text-warning' : 'text-muted-foreground')

function Costs({ app: { cost } }: { app: StartupApp }) {
  if (!cost?.processes) {
    return (
      <td colSpan={2} className="py-2 text-right text-muted-foreground">
        {cost ? 'Not running' : 'Can’t tell'}
      </td>
    )
  }
  const share = cost.cpu_ms / Math.max(cost.running_ms, 1)
  return (
    <>
      <td
        className={`py-2 text-right tabular-nums ${color(share >= HIGH_CPU)}`}
        title={`${(share * 100).toFixed(1)}% of one CPU core on average`}
      >
        <p>{formatDuration(cost.cpu_ms)}</p>
        <p className="text-xs font-normal text-muted-foreground">
          in {formatDuration(cost.running_ms)}
        </p>
      </td>
      <td
        className={`py-2 text-right tabular-nums ${color(cost.private_bytes >= HIGH_MEMORY)}`}
        title={cost.processes === 1 ? '1 process' : `${cost.processes} processes`}
      >
        {formatMemory(cost.private_bytes)}
      </td>
    </>
  )
}
