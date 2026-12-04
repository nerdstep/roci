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
import { SettingsMenu } from '@/components/SettingsMenu'
import { Button } from '@/components/ui/button'
import { formatTime } from '@/lib/format'

export type Page =
  | 'monitor'
  | 'recordings'
  | 'changes'
  | 'startup'
  | 'services'
  | 'watchdog'
  | 'help'

const PAGES: { page: Page; title: string; icon: ComponentType<{ className?: string }> }[] = [
  { page: 'monitor', title: 'Monitor', icon: Activity },
  { page: 'recordings', title: 'Doors and corners', icon: DoorOpen },
  { page: 'changes', title: 'What changed', icon: History },
  { page: 'startup', title: 'Startup', icon: Rocket },
  { page: 'services', title: 'Services', icon: Server },
  { page: 'watchdog', title: 'Watchdog', icon: Eye },
  { page: 'help', title: 'Get help', icon: LifeBuoy },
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
        {PAGES.map(({ page: p, title, icon: Icon }) => (
          <button
            key={p}
            type="button"
            title={attention[p] ?? title}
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
        ))}
      </nav>
      <div className="mt-auto flex flex-col gap-2">
        {running && (
          <div className="flex items-center justify-center gap-2 px-1 text-xs text-muted-foreground tabular-nums wide:justify-between">
            <span className="flex items-center gap-2">
              <span className="size-2 rounded-full bg-success" />
              <span className="hidden wide:inline">Recording {formatTime(running.ms)}</span>
            </span>
            <Button
              variant="ghost"
              size="icon-xs"
              title="Stop recording"
              aria-label="Stop recording"
              onClick={onStop}
            >
              <Square />
            </Button>
          </div>
        )}
        <SettingsMenu className={ROW} run={run} onUpdate={onUpdate} />
        <Button
          disabled={running?.looking}
          onClick={onLagging}
          title="It’s lagging now"
          aria-label="It’s lagging now"
          className="h-10 w-full px-0"
        >
          <Siren />
          <span className="hidden wide:inline">
            {running?.looking ? 'Looking…' : 'It’s lagging now'}
          </span>
        </Button>
      </div>
    </aside>
  )
}

/** The ship from the app's icon. */
const Mark = () => (
  <svg viewBox="0 0 64 100" className="h-7 w-5 shrink-0" aria-hidden>
    <path d="M32 2 62 72 32 60 2 72Z" className="fill-primary" />
    <path d="M32 67 46 73 32 98 18 73Z" className="fill-data" />
  </svg>
)
