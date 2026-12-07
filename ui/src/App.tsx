import { UpdateBar } from '@nerdstep/medina/shell/update-bar'
import { useState } from 'react'

import { api } from './api'
import { Busy } from './components/Busy'
import { Changes } from './components/Changes'
import { Help } from './components/Help'
import { Monitor } from './components/Monitor'
import { Problem } from './components/Problem'
import { Recordings } from './components/Recordings'
import { Services } from './components/Services'
import { Sidebar, type Page } from './components/Sidebar'
import { Startup } from './components/Startup'
import { Watchdog } from './components/Watchdog'
import { useMonitor } from './lib/history'
import { usePoll } from './lib/poll'

const TITLES: Record<Page, string> = {
  monitor: 'Monitor',
  recordings: 'Doors and corners',
  changes: 'What changed',
  startup: 'Startup',
  services: 'Services',
  watchdog: 'Watchdog',
  help: 'Get help',
}

/** How often to see whether an update has downloaded. */
const UPDATES_MS = 30_000

export function App() {
  const [page, setPage] = useState<Page>('monitor')
  // Here rather than in the pages, so the sidebar can say where to look and the last minute
  // isn't lost on the way.
  const monitor = useMonitor()
  const recordings = usePoll(api.listRecordings)
  const busy = usePoll(api.listBusy)
  const settings = usePoll(api.listSettings)
  const drives = usePoll(api.listDrives)
  const limits = usePoll(api.listLimits)
  const updates = usePoll(api.getUpdates, UPDATES_MS)
  const [failed, setFailed] = useState<string | null>(null)

  const run = async (act: () => Promise<void>) => {
    setFailed(null)
    try {
      await act()
    } catch (e) {
      setFailed(String(e))
    }
  }
  const record = async (act: () => Promise<void>) => {
    await run(act)
    await recordings.refresh()
  }

  const stuck = busy.value?.apps.find((a) => a.stuck)
  const worse = settings.value?.find((s) => s.worse)
  const failing = drives.value?.find((d) => d.alerting)
  const low = limits.value?.find((l) => l.alerting)

  return (
    <div className="flex h-full">
      <Sidebar
        page={page}
        onPage={(next) => {
          setFailed(null)
          setPage(next)
        }}
        attention={{
          monitor: stuck && `${stuck.title} may be stuck`,
          watchdog: failing
            ? `${failing.name} needs attention`
            : low
              ? `${low.label}: ${low.status}`
              : worse && `${worse.label} is at ${worse.current}, usually ${worse.normal}`,
        }}
        running={recordings.value?.running ?? null}
        onLagging={() => {
          setPage('recordings')
          void record(api.laggingNow)
        }}
        run={run}
        onUpdate={updates.refresh}
        onStop={() => void record(api.stopRecording)}
      />
      <div className="flex min-w-0 flex-1 flex-col">
        {updates.value?.ready && (
          <UpdateBar
            name="ROCI"
            version={updates.value.ready}
            // If it works, ROCI closes and comes back as the new version.
            onInstall={() => run(api.installUpdate)}
            onWhatsNew={() => void run(api.openRelease)}
            className="px-5"
          />
        )}
        {/* A new one for each page, so it starts at the top. */}
        <main key={page} className="min-h-0 flex-1 overflow-y-auto">
          <div className="mx-auto flex max-w-6xl flex-col gap-4 p-5">
            <h1 className="text-xl font-medium">{TITLES[page]}</h1>
            <Problem>{failed}</Problem>
            {page === 'monitor' && (
              <>
                {stuck && <Busy poll={busy} />}
                <Monitor
                  poll={monitor}
                  wifi={settings.value?.find((s) => s.kind === 'wifi')}
                  drives={drives.value ?? []}
                />
                {!stuck && <Busy poll={busy} />}
              </>
            )}
            {page === 'recordings' && <Recordings poll={recordings} run={record} />}
            {page === 'changes' && <Changes />}
            {page === 'startup' && <Startup />}
            {page === 'help' && <Help />}
            {page === 'services' && <Services />}
            {page === 'watchdog' && (
              <Watchdog settings={settings} drives={drives} limits={limits} />
            )}
          </div>
        </main>
      </div>
    </div>
  )
}
