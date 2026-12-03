import { ArrowDown, ArrowUp } from 'lucide-react'
import { useState, type ReactNode } from 'react'

import type { Monitor as Reading, MonitorApp, Setting } from '@/api'
import { Bar, Gauge, type Limits } from '@/components/Gauge'
import { Problem } from '@/components/Problem'
import { Sparkline } from '@/components/Sparkline'
import { formatBytes, formatMemory, formatPercent, formatRate } from '@/lib/format'
import type { Live } from '@/lib/history'
import type { Poll } from '@/lib/poll'

// The same as in the rules for a recording, where there is one.
const CPU: Limits = { high: 0.75, full: 0.9 }
const GPU: Limits = { high: 0.8, full: 0.95 }
const MEMORY: Limits = { high: 0.85, full: 0.92 }
const DISK: Limits = { high: 0.8, full: 0.95 }

/** What the PC is doing right now. */
export function Monitor({ poll, wifi }: { poll: Poll<Live>; wifi: Setting | undefined }) {
  const { value: live, error } = poll
  return (
    <>
      <Problem>{error}</Problem>
      {live ? (
        <>
          <Meters now={live.now} history={live.history} wifi={wifi} />
          <TopApps apps={live.now.apps} />
        </>
      ) : (
        !error && <p className="text-sm text-muted-foreground">Taking a first look…</p>
      )}
    </>
  )
}

function Meters({
  now,
  history,
  wifi,
}: {
  now: Reading
  history: Reading[]
  wifi: Setting | undefined
}) {
  const { gpu, drive } = now
  return (
    <div className="grid grid-cols-6 gap-4">
      <Card title="CPU" wide>
        <div className="flex items-center gap-5">
          <Gauge label="CPU" share={now.cpu} limits={CPU} caption="Load" />
          <div className="flex min-w-0 flex-1 flex-col gap-4">
            <Bar label="Busiest core" share={now.busiest_core} />
            <Bar label="Driver interrupts" share={now.interrupts} />
          </div>
        </div>
        <Sparkline label="CPU" values={history.map((h) => h.cpu)} most={1} format={formatPercent} />
      </Card>
      <Card title="Graphics card" wide>
        {gpu ? (
          <>
            <div className="flex items-center gap-5">
              <Gauge label="Graphics card" share={gpu.load} limits={GPU} caption="Load" />
              <div className="min-w-0 flex-1">
                <Bar
                  label="Its memory"
                  share={gpu.memory_total ? gpu.memory_used / gpu.memory_total : 0}
                  value={`${formatBytes(gpu.memory_used)} of ${formatBytes(gpu.memory_total)}`}
                />
              </div>
            </div>
            <Sparkline
              label="Graphics card"
              values={history.map((h) => h.gpu?.load ?? 0)}
              most={1}
              format={formatPercent}
            />
          </>
        ) : (
          <p className="text-sm text-muted-foreground">Windows doesn’t say how busy it is.</p>
        )}
      </Card>

      <Card title="Memory">
        <Centered>
          <Gauge
            label="Memory"
            share={now.memory_used / now.memory_total}
            limits={MEMORY}
            caption="In use"
          />
        </Centered>
        <Facts
          facts={[
            ['In use', formatBytes(now.memory_used)],
            ['Free', formatBytes(now.memory_total - now.memory_used)],
            ['In total', formatBytes(now.memory_total)],
          ]}
        />
      </Card>
      <Card title="Disk">
        <Centered>
          <Gauge label="Disk" share={now.disk} limits={DISK} caption="Active" />
        </Centered>
        <Facts
          facts={[
            ['Speed', formatRate(now.disk_kb)],
            ['Response', `${now.disk_ms.toFixed(1)} ms`],
            ...(drive
              ? [
                  [
                    `${drive.name} drive`,
                    `${formatPercent(drive.used / drive.total)} full`,
                  ] as const,
                ]
              : []),
          ]}
        />
      </Card>
      <Card title="Network">
        <div className="flex flex-1 flex-col justify-center gap-2">
          <Rate icon={<ArrowUp aria-label="Up" />} kb={now.sent_kb} />
          <Rate icon={<ArrowDown aria-label="Down" />} kb={now.received_kb} />
        </div>
        <Sparkline
          label="Network, both ways"
          values={history.map((h) => h.sent_kb + h.received_kb)}
          format={formatRate}
        />
        {wifi && (
          <Facts
            facts={[
              ['Wi-Fi', wifi.worse ? `${wifi.current}, usually ${wifi.normal}` : wifi.current],
            ]}
          />
        )}
      </Card>
    </div>
  )
}

function Card({ title, wide, children }: { title: string; wide?: boolean; children: ReactNode }) {
  return (
    <section
      className={`flex min-w-0 flex-col gap-3 rounded-xl border bg-card p-4 ${wide ? 'col-span-3' : 'col-span-2'}`}
    >
      <h2 className="font-medium">{title}</h2>
      {children}
    </section>
  )
}

const Centered = ({ children }: { children: ReactNode }) => (
  <div className="flex justify-center">{children}</div>
)

function Facts({ facts }: { facts: (readonly [string, string])[] }) {
  return (
    <dl className="mt-auto flex flex-col gap-1 text-sm">
      {facts.map(([name, value]) => (
        <div key={name} className="flex justify-between gap-3">
          <dt className="truncate text-muted-foreground">{name}</dt>
          <dd className="whitespace-nowrap tabular-nums">{value}</dd>
        </div>
      ))}
    </dl>
  )
}

function Rate({ icon, kb }: { icon: ReactNode; kb: number }) {
  return (
    <p className="flex items-center justify-end gap-3 text-data [&_svg]:size-5">
      <span className="font-heading text-2xl text-foreground tabular-nums">{formatRate(kb)}</span>
      {icon}
    </p>
  )
}

type Column = 'cpu' | 'gpu' | 'memory' | 'io_kb'

const COLUMNS: { key: Column; title: string; hint?: string; format: (value: number) => string }[] =
  [
    { key: 'cpu', title: 'CPU', format: formatPercent },
    { key: 'gpu', title: 'Graphics', format: formatPercent },
    { key: 'memory', title: 'Memory', format: formatMemory },
    {
      key: 'io_kb',
      title: 'Data',
      hint: 'What it reads and writes, on disk or elsewhere',
      format: formatRate,
    },
  ]
const ROWS = 7

function TopApps({ apps }: { apps: MonitorApp[] }) {
  const [by, setBy] = useState<Column>('cpu')
  const sorted = apps.toSorted((a, b) => b[by] - a[by] || b.memory - a.memory).slice(0, ROWS)
  return (
    <section className="rounded-xl border bg-card">
      <table className="w-full table-fixed text-sm">
        <thead>
          <tr className="border-b text-left">
            <th scope="col" className="px-4 py-2.5 font-medium">
              Top apps
            </th>
            {COLUMNS.map((c) => (
              <th
                key={c.key}
                scope="col"
                aria-sort={c.key === by ? 'descending' : undefined}
                className="w-[16%] px-4 py-2.5 text-right font-medium"
              >
                <button
                  type="button"
                  title={c.hint}
                  onClick={() => setBy(c.key)}
                  className={`inline-flex items-center gap-1 rounded-sm whitespace-nowrap hover:text-foreground ${c.key === by ? '' : 'text-muted-foreground'}`}
                >
                  {c.key === by && <ArrowDown className="size-3.5" aria-hidden />}
                  {c.title}
                </button>
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {sorted.map((a) => (
            <tr key={a.key} className="border-b last:border-0">
              <th
                scope="row"
                className="truncate px-4 py-1.5 text-left font-normal"
                title={a.title}
              >
                {a.title}
              </th>
              {COLUMNS.map((c) => (
                <td
                  key={c.key}
                  className={`px-4 py-1.5 text-right tabular-nums ${c.key === by ? '' : 'text-muted-foreground'}`}
                >
                  {c.format(a[c.key])}
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </section>
  )
}
