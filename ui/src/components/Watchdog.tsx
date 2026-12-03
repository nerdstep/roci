import { useState } from 'react'

import { api, type Setting } from '@/api'
import { Problem } from '@/components/Problem'
import { Button } from '@/components/ui/button'
import type { Poll } from '@/lib/poll'

/** The PC's settings that ROCI keeps an eye on, each next to its normal value. */
export function Watchdog({ poll }: { poll: Poll<Setting[]> }) {
  const { value: settings, error, refresh } = poll
  const [failed, setFailed] = useState<string | null>(null)

  const accept = async (key: string) => {
    setFailed(null)
    try {
      await api.acceptSetting(key)
    } catch (e) {
      setFailed(String(e))
    }
    await refresh()
  }

  return (
    <section className="flex flex-col gap-3">
      <p className="text-sm text-muted-foreground">
        ROCI keeps an eye on these settings of your PC, and tells you when one gets worse than
        usual.
      </p>
      <Problem>{failed ?? error}</Problem>
      {settings?.length === 0 && (
        <p className="text-sm text-muted-foreground">No display or Wi-Fi to watch right now.</p>
      )}
      {settings && settings.length > 0 && (
        <ul className="divide-y rounded-xl border bg-card">
          {settings.map((s) => (
            <li key={s.key} className="flex min-h-12 items-center gap-4 px-4 py-2 text-sm">
              <span className="min-w-0 flex-1 truncate font-medium">{s.label}</span>
              {s.worse && <span className="text-muted-foreground">usually {s.normal}</span>}
              <span className={s.worse ? 'text-warning' : 'text-muted-foreground'}>
                {s.current}
              </span>
              {s.worse && (
                <Button variant="outline" size="sm" onClick={() => void accept(s.key)}>
                  This is my new normal
                </Button>
              )}
            </li>
          ))}
        </ul>
      )}
    </section>
  )
}
