import { useState } from 'react'

import { api } from '@/api'
import { Problem } from '@/components/Problem'
import { Button } from '@/components/ui/button'
import { usePoll } from '@/lib/poll'

/** The settings the watchdog follows, each next to its normal value. */
export function Settings() {
  const { value: settings, error, refresh } = usePoll(api.listSettings)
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
      <h2 className="text-lg font-medium">Settings</h2>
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
