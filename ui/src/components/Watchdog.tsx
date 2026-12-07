import { Button } from '@nerdstep/medina/ui/button'
import {
  Cable,
  Database,
  HardDrive,
  MemoryStick,
  Monitor,
  Network,
  Wifi,
  Zap,
  type LucideIcon,
} from 'lucide-react'
import { useState, type ReactNode } from 'react'

import { api, type Drive, type Limit, type Setting } from '@/api'
import { Problem } from '@/components/Problem'
import type { Poll } from '@/lib/poll'

const ICONS: Record<Setting['kind'] | Limit['key'], LucideIcon> = {
  display: Monitor,
  wifi: Wifi,
  wired: Cable,
  power: Zap,
  memory: MemoryStick,
  space: Database,
  ports: Network,
}

/** What ROCI keeps an eye on: each thing as it is now, and why it matters. */
export function Watchdog({
  settings,
  drives,
  limits,
}: {
  settings: Poll<Setting[]>
  drives: Poll<Drive[]>
  limits: Poll<Limit[]>
}) {
  const [failed, setFailed] = useState<string | null>(null)

  const run = async (act: () => Promise<void>) => {
    setFailed(null)
    try {
      await act()
    } catch (e) {
      setFailed(String(e))
    }
    await Promise.all([settings.refresh(), drives.refresh(), limits.refresh()])
  }

  return (
    <section className="flex flex-col gap-4">
      <p className="text-sm text-muted-foreground">
        ROCI checks these in the background and tells you when one gets worse. The tray icon keeps a
        red dot until it’s fixed or you dismiss it.
      </p>
      <Problem>{failed ?? settings.error ?? drives.error ?? limits.error}</Problem>
      <ul className="divide-y rounded-xl border bg-card">
        {settings.value?.map((s) => (
          <Item
            key={s.key}
            icon={ICONS[s.kind]}
            title={s.label}
            detail={s.detail}
            status={s.current}
            warn={s.worse || s.possible !== null}
            note={noteFor(s)}
          >
            {(s.worse || s.possible) && s.kind !== 'memory' && (
              <Button
                variant="outline"
                size="sm"
                onClick={() => void run(() => api.openSetting(s.kind))}
              >
                {FIXES[s.kind]}
              </Button>
            )}
            {s.worse && (
              <Button
                variant="outline"
                size="sm"
                onClick={() => void run(() => api.acceptSetting(s.key))}
              >
                Keep {s.kind === 'power' ? s.current.toLowerCase() : s.current}
              </Button>
            )}
          </Item>
        ))}
        {limits.value?.map((l) => (
          <Item
            key={l.key}
            icon={ICONS[l.key]}
            title={l.label}
            detail={[l.detail, peakText(l)].join(' ')}
            status={l.status}
            warn={l.low}
            note={l.note}
          >
            {l.low && l.key === 'space' && (
              <Button
                variant="outline"
                size="sm"
                onClick={() => void run(() => api.openSetting('space'))}
              >
                Free up space
              </Button>
            )}
            {l.alerting && (
              <Button
                variant="outline"
                size="sm"
                onClick={() => void run(() => api.acceptLimit(l.key))}
              >
                Dismiss
              </Button>
            )}
          </Item>
        ))}
        {drives.value?.map((d) => (
          <Item
            key={d.key}
            icon={HardDrive}
            title="Drive health"
            detail={`${d.name}. ${d.detail}`}
            status={d.healthy === null ? 'Unknown' : d.healthy ? 'Healthy' : 'Needs attention'}
            warn={d.healthy === false}
          >
            {d.alerting && (
              <Button
                variant="outline"
                size="sm"
                onClick={() => void run(() => api.acceptDrive(d.key))}
              >
                Dismiss
              </Button>
            )}
          </Item>
        ))}
      </ul>
    </section>
  )
}

/** What the button that opens Windows' settings is for. Memory speed isn't among them. */
const FIXES: Record<Exclude<Setting['kind'], 'memory'>, string> = {
  display: 'Change refresh rate',
  wifi: 'Open Wi-Fi settings',
  wired: 'Open network settings',
  power: 'Change power mode',
}

function noteFor(s: Setting): string | undefined {
  if (s.worse) return `usually ${s.normal}`
  if (s.possible) return `could be ${s.possible}`
  // It can't change by itself, so there's no normal.
  return s.kind === 'memory' ? undefined : 'normal'
}

function peakText({ peak }: Limit): string {
  if (!peak) return ''
  const at = new Date(peak.at).toLocaleString(undefined, {
    weekday: 'short',
    hour: 'numeric',
    minute: '2-digit',
  })
  const whose = peak.app ? `, mostly ${peak.app}` : ''
  return `Most since ROCI started: ${peak.used.toLocaleString('en')} on ${at}${whose}.`
}

function Item({
  icon: Icon,
  title,
  detail,
  status,
  warn,
  note,
  children,
}: {
  icon: LucideIcon
  title: string
  detail: string
  status: string
  warn: boolean
  note?: string
  /** What can be done about it. */
  children: ReactNode
}) {
  return (
    <li className="flex gap-4 px-4 py-3 text-sm">
      <Icon className="mt-0.5 size-5 shrink-0 text-muted-foreground" aria-hidden />
      <div className="min-w-0 flex-1">
        <p className="font-medium">{title}</p>
        <p className="text-muted-foreground">{detail}</p>
        <div className="flex flex-wrap gap-2 not-empty:mt-2">{children}</div>
      </div>
      <div className="shrink-0 text-right">
        <p className={`font-medium ${warn ? 'text-warning' : ''}`}>{status}</p>
        {note && <p className="text-xs text-muted-foreground">{note}</p>}
      </div>
    </li>
  )
}
