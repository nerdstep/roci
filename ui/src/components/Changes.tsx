import {
  AppWindow,
  Bell,
  CircleX,
  Cpu,
  Hourglass,
  Package,
  PowerOff,
  type LucideIcon,
} from 'lucide-react'

import { api, type Change } from '@/api'
import { Problem } from '@/components/Problem'
import { daysOf, type Line } from '@/lib/changes'
import { usePoll } from '@/lib/poll'

/** It's a list of days, so there's no hurry. */
const REFRESH_MS = 5 * 60_000

const ICONS: Record<Change['kind'], LucideIcon> = {
  windows: AppWindow,
  driver: Cpu,
  program: Package,
  crash: CircleX,
  freeze: Hourglass,
  failure: PowerOff,
  alert: Bell,
}

const formatDay = (at: number) =>
  new Date(at).toLocaleDateString(undefined, { weekday: 'short', month: 'short', day: 'numeric' })

/** What changed or went wrong in the last 30 days, by day. */
export function Changes() {
  const { value: changes, error } = usePoll(api.listChanges, REFRESH_MS)
  return (
    <section className="flex flex-col gap-4">
      <p className="text-sm text-muted-foreground">
        The last 30 days on this PC. If something got slower or started to fail, look at what came
        just before it. Drivers and Windows updates are marked, because they affect everything.
      </p>
      <Problem>{error}</Problem>
      {!changes && !error && <p className="text-sm text-muted-foreground">Looking…</p>}
      {changes?.length === 0 && <p className="text-sm">Nothing changed in the last 30 days.</p>}
      {changes && changes.length > 0 && (
        <>
          <ol className="divide-y rounded-xl border bg-card text-sm">
            {daysOf(changes, formatDay).map((day) => (
              <li key={day.at} className="flex gap-4 px-4 py-3">
                <h2 className="w-24 shrink-0 font-sans text-muted-foreground">
                  {formatDay(day.at)}
                </h2>
                <ul className="flex min-w-0 flex-1 flex-col gap-2">
                  {day.lines.map((line) => (
                    <Entry key={`${line.at} ${line.kind} ${line.title}`} line={line} />
                  ))}
                </ul>
              </li>
            ))}
          </ol>
          <p className="text-xs text-muted-foreground">
            Windows only keeps the latest update of each program. Store apps and virus definitions
            are left out.
          </p>
        </>
      )}
    </section>
  )
}

function Entry({ line }: { line: Line }) {
  const Icon = ICONS[line.kind]
  return (
    <li
      className="flex gap-3"
      title={new Date(line.at).toLocaleTimeString(undefined, { timeStyle: 'short' })}
    >
      <Icon
        className={`mt-0.5 size-4 shrink-0 ${line.important ? 'text-warning' : 'text-muted-foreground'}`}
        aria-hidden
      />
      <div className="min-w-0">
        <p className={line.important ? 'font-medium' : ''}>{line.title}</p>
        {line.detail && <p className="text-muted-foreground">{line.detail}</p>}
      </div>
    </li>
  )
}
