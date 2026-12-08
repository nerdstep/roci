import { Button } from '@nerdstep/medina/ui/button'
import {
  Activity,
  DoorOpen,
  Eye,
  History,
  LifeBuoy,
  Rocket,
  Server,
  Siren,
  Square,
} from 'lucide-react'
import type { ComponentType } from 'react'

import type { Recordings } from '@/api'
import { Hint } from '@/components/Hint'
import { SettingsMenu } from '@/components/SettingsMenu'
import { formatTime } from '@/lib/format'

export type Page =
  | 'monitor'
  | 'recordings'
  | 'changes'
  | 'startup'
  | 'services'
  | 'watchdog'
  | 'help'

const PAGES: {
  page: Page
  title: string
  /** What the page is for. */
  about: string
  icon: ComponentType<{ className?: string }>
}[] = [
  {
    page: 'monitor',
    title: 'Monitor',
    about: 'How busy your PC is right now, and which apps use it most.',
    icon: Activity,
  },
  {
    page: 'recordings',
    title: 'Doors and corners',
    about: 'Record your PC while it’s slow, and see the likely cause.',
    icon: DoorOpen,
  },
  {
    page: 'changes',
    title: 'What changed',
    about: 'Updates, drivers, programs and crashes of the last 30 days.',
    icon: History,
  },
  {
    page: 'startup',
    title: 'Startup',
    about: 'What starts with Windows, and what each app costs.',
    icon: Rocket,
  },
  {
    page: 'services',
    title: 'Services',
    about: 'Dev servers and tools that are running, and a way to stop them.',
    icon: Server,
  },
  {
    page: 'watchdog',
    title: 'Watchdog',
    about: 'Settings, drives and limits that ROCI keeps an eye on.',
    icon: Eye,
  },
  {
    page: 'help',
    title: 'Get help',
    about: 'Make a report to send to someone who can help.',
    icon: LifeBuoy,
  },
]

const ROW =
  'relative flex h-10 items-center gap-3 rounded-lg px-2.5 text-sm font-medium text-muted-foreground outline-none hover:bg-muted hover:text-foreground focus-visible:ring-3 focus-visible:ring-ring/50 aria-[current]:bg-muted aria-[current]:text-foreground data-popup-open:bg-muted data-popup-open:text-foreground'

/**
 * The pages, and "It's lagging now" within reach of all of them. Only icons when there's
 * little room.
 */
export function Sidebar({
  page,
  onPage,
  attention,
  running,
  onLagging,
  run,
  onUpdate,
  onStop,
}: {
  page: Page
  onPage: (page: Page) => void
  /** The pages with something to look at, and what it is. */
  attention: Partial<Record<Page, string>>
  running: Recordings['running']
  onLagging: () => void
  /** Does something, and shows what went wrong if it fails. */
  run: (act: () => Promise<void>) => Promise<void>
  /** There may be an update now. */
  onUpdate: () => Promise<void>
  onStop: () => void
}) {
  return (
    <aside className="flex w-16 shrink-0 flex-col gap-1 border-r bg-card/60 p-3 wide:w-56">
      <p className="mb-4 flex items-center gap-2.5 px-2 pt-1 font-heading text-xl font-semibold tracking-wide">
        <Mark />
        <span className="hidden wide:inline">ROCI</span>
      </p>
      <nav className="flex flex-col gap-1">
        {PAGES.map(({ page: p, title, about, icon: Icon }) => (
          <Hint key={p} title={title} about={about} warning={attention[p]}>
            <button
              type="button"
              aria-current={p === page ? 'page' : undefined}
              onClick={() => onPage(p)}
              className={ROW}
            >
              <Icon className={`size-5 shrink-0 ${p === page ? 'text-primary' : ''}`} />
              <span className="sr-only wide:not-sr-only wide:truncate">{title}</span>
              {attention[p] && (
                <span className="absolute top-2 right-2 size-2 rounded-full bg-warning wide:top-4">
                  <span className="sr-only">{attention[p]}</span>
                </span>
              )}
            </button>
          </Hint>
        ))}
      </nav>
      <div className="mt-auto flex flex-col gap-2">
        {running && (
          <div className="flex items-center justify-center gap-2 px-1 text-xs text-muted-foreground tabular-nums wide:justify-between">
            <span className="flex items-center gap-2">
              <span className="size-2 rounded-full bg-success" />
              <span className="hidden wide:inline">Recording {formatTime(running.ms)}</span>
            </span>
            <Hint title="Stop recording" about="Ends it now. What it has so far is kept.">
              <Button variant="ghost" size="icon-xs" aria-label="Stop recording" onClick={onStop}>
                <Square />
              </Button>
            </Hint>
          </div>
        )}
        <SettingsMenu className={ROW} run={run} onUpdate={onUpdate} />
        <Hint
          title="It’s lagging now"
          about="Press this while your PC is slow. ROCI watches for a minute and names the likely cause."
        >
          <Button
            disabled={running?.looking}
            onClick={onLagging}
            aria-label="It’s lagging now"
            className="h-10 w-full px-0"
          >
            <Siren />
            <span className="hidden wide:inline">
              {running?.looking ? 'Looking…' : 'It’s lagging now'}
            </span>
          </Button>
        </Hint>
      </div>
    </aside>
  )
}

/** The ship from the app's icon. */
const Mark = () => (
  <svg viewBox="0 0 64 100" className="h-7 w-5 shrink-0" aria-hidden>
    <path d="M32 2 62 72 32 60 2 72Z" className="fill-secondary" />
    <path d="M32 67 46 73 32 98 18 73Z" className="fill-data" />
  </svg>
)
