import { ArrowDown, ArrowUp } from 'lucide-react'
import { useState, type ReactNode } from 'react'

import type { Drive, Monitor as Reading, Setting } from '@/api'
import { Bar, Gauge, type Limits } from '@/components/Gauge'
import { Problem } from '@/components/Problem'
import { Sparkline } from '@/components/Sparkline'
import { formatBytes, formatClock, formatMemory, formatPercent, formatRate } from '@/lib/format'
import type { Live } from '@/lib/history'
import type { Poll } from '@/lib/poll'

// The same as in the rules for a recording, where there is one.
const CPU: Limits = { high: 0.75, full: 0.9 }
const GPU: Limits = { high: 0.8, full: 0.95 }
const MEMORY: Limits = { high: 0.85, full: 0.92 }
const DISK: Limits = { high: 0.8, full: 0.95 }

/** What the PC is doing right now. */
export function Monitor({
  poll,
  wifi,
  drives,
}: {
  poll: Poll<Live>
  wifi: Setting | undefined
  drives: Drive[]
}) {
  const { value: live, error } = poll
  return (
    <>
      <Problem>{error}</Problem>
      {live ? (
        <>
          <Meters now={live.now} history={live.history} wifi={wifi} drives={drives} />
          <TopApps now={live.now} />
        </>
      ) : (
        !error && <p className="text-sm text-muted-foreground">Taking a first look…</p>
      )}
    </>
  )
}

/** One word for all drives, if any of them says. */
function Health({ drives }: { drives: Drive[] }) {
  if (drives.some((d) => d.healthy === false)) return <Badge tone="warning">Needs attention</Badge>
  return drives.some((d) => d.healthy) && <Badge tone="success">Healthy</Badge>
}

/** Below these, in percent, Wi-Fi gets slower, and then unreliable. */
const FAIR_SIGNAL = 60
const WEAK_SIGNAL = 40

function Signal({ percent }: { percent: number }) {
  const weak = percent < WEAK_SIGNAL
  return (
    <Badge tone={weak ? 'warning' : percent < FAIR_SIGNAL ? 'muted' : 'success'}>
      {weak ? 'Weak signal' : 'Signal'} {percent}%
    </Badge>
  )
}

const TONES = { success: 'bg-success', warning: 'bg-warning', muted: 'bg-muted-foreground' }

function Badge({ tone, children }: { tone: keyof typeof TONES; children: ReactNode }) {
  return (
    <span className="flex shrink-0 items-center gap-1.5 rounded-full border px-2 py-0.5 text-xs whitespace-nowrap text-muted-foreground tabular-nums">
      <span className={`size-1.5 rounded-full ${TONES[tone]}`} aria-hidden />
      {children}
    </span>
  )
}

function Meters({
  now,
  history,
  wifi,
  drives,
}: {
  now: Reading
  history: Reading[]
  wifi: Setting | undefined
  drives: Drive[]
}) {
  const { gpu, drive } = now
  return (
    <div className="grid grid-cols-6 gap-4">
      <Card title="CPU" wide>
        <div className="flex min-h-26 items-center gap-5">
          <Gauge label="CPU" share={now.cpu} limits={CPU} caption="Load" />
          <div className="flex min-w-0 flex-1 flex-col gap-2.5">
            <Bar label="Busiest core" share={now.busiest_core} />
            <Bar label="Driver interrupts" share={now.interrupts} />
            <Clock mhz={now.cpu_mhz} />
          </div>
        </div>
        <Sparkline label="CPU" values={history.map((h) => h.cpu)} most={1} format={formatPercent} />
      </Card>
      <Card title="GPU" wide>
        {gpu ? (
          <>
            <div className="flex min-h-26 items-center gap-5">
              <Gauge label="GPU" share={gpu.load} limits={GPU} caption="Load" />
              <div className="flex min-w-0 flex-1 flex-col gap-2.5">
                <Bar
                  label="Memory"
                  share={gpu.memory_total ? gpu.memory_used / gpu.memory_total : 0}
                  value={`${formatBytes(gpu.memory_used)} of ${formatBytes(gpu.memory_total)}`}
                />
                <Clock mhz={gpu.mhz} />
              </div>
            </div>
            <Sparkline
              label="GPU"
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
      <Card title="Disk" badge={<Health drives={drives} />}>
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
      <Card
        title="Network"
        badge={typeof wifi?.signal === 'number' && <Signal percent={wifi.signal} />}
      >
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

function Card({
  title,
  badge,
  wide,
  children,
}: {
  title: string
  /** In the top right corner. */
  badge?: ReactNode
  wide?: boolean
  children: ReactNode
}) {
  return (
    <section
      className={`flex min-w-0 flex-col gap-3 rounded-xl border bg-card p-4 ${wide ? 'col-span-3' : 'col-span-2'}`}
    >
      <div className="flex min-h-6 items-center justify-between gap-2">
        <h2 className="font-medium">{title}</h2>
        {badge}
      </div>
      {children}
    </section>
  )
}

const Centered = ({ children }: { children: ReactNode }) => (
  <div className="flex justify-center">{children}</div>
)

const Clock = ({ mhz }: { mhz: number | null }) =>
  mhz !== null && <Facts facts={[['Clock', formatClock(mhz)]]} />

function Facts({ facts }: { facts: (readonly [string, string])[] }) {
  return (
    <dl className="flex flex-col gap-1 text-sm">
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

type Column = 'cpu' | 'gpu' | 'memory' | 'io_kb' | 'network_kb'

const COLUMNS: { key: Column; title: string; hint?: string; format: (value: number) => string }[] =
  [
    { key: 'cpu', title: 'CPU', format: formatPercent },
    { key: 'gpu', title: 'GPU', format: formatPercent },
    { key: 'memory', title: 'Memory', format: formatMemory },
    {
      key: 'io_kb',
      title: 'Data',
      hint: 'What it reads and writes, on disk or elsewhere',
      format: formatRate,
    },
    {
      key: 'network_kb',
      title: 'Network',
      hint: 'What it sends and receives',
      format: formatRate,
    },
  ]
const ROWS = 7
/** Less can be packet headers, which apps aren't counted for, or a difference in timing. */
const OTHER = { kb: 100, share: 0.2 }

type Row = { key: string; title: string; hint?: string } & Record<Column, number | null>

/** The programs whose network use Windows keeps to itself, as one. */
const other = (network_kb: number): Row => ({
  key: '(other)',
  title: 'System programs',
  hint: 'Windows doesn’t say which, so this is what’s left of the total. Backup and update services are often among them.',
  cpu: null,
  gpu: null,
  memory: null,
  io_kb: null,
  network_kb,
})

function TopApps({ now }: { now: Reading }) {
  const [by, setBy] = useState<Column>('cpu')
  const apps: Row[] = now.apps
  const least = Math.max(OTHER.kb, (now.sent_kb + now.received_kb) * OTHER.share)
  const all =
    by === 'network_kb' && now.other_network_kb >= least
      ? [...apps, other(now.other_network_kb)]
      : apps
  const sorted = all
    .toSorted((a, b) => (b[by] ?? -1) - (a[by] ?? -1) || (b.memory ?? 0) - (a.memory ?? 0))
    .slice(0, ROWS)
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
                className="w-[14%] py-2.5 pr-4 text-right font-medium"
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
                title={a.hint ?? a.title}
              >
                {a.title}
              </th>
              {COLUMNS.map((c) => (
                <Amount key={c.key} value={a[c.key]} format={c.format} sorted={c.key === by} />
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </section>
  )
}

function Amount({
  value,
  format,
  sorted,
}: {
  value: number | null
  format: (value: number) => string
  sorted: boolean
}) {
  return (
    <td
      className={`py-1.5 pr-4 text-right whitespace-nowrap tabular-nums ${sorted ? '' : 'text-muted-foreground'}`}
      title={value === null ? 'Windows doesn’t say' : undefined}
    >
      {value === null ? '–' : format(value)}
    </td>
  )
}
