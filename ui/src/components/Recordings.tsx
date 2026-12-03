import { useState } from 'react'

import { api, type Recording, type Recordings as List, type Zone } from '@/api'
import { Problem } from '@/components/Problem'
import { Button } from '@/components/ui/button'
import { formatTime } from '@/lib/format'
import { usePoll } from '@/lib/poll'

const LIMITS = [
  { minutes: 10, label: '10 minutes' },
  { minutes: 60, label: '1 hour' },
  { minutes: 480, label: '8 hours' },
]

/** "Doors and corners": recording the PC while it's slow, and the likely reasons why. */
export function Recordings() {
  const { value: list, error, refresh } = usePoll(api.listRecordings)
  const [failed, setFailed] = useState<string | null>(null)

  const run = async (act: () => Promise<void>) => {
    setFailed(null)
    try {
      await act()
    } catch (e) {
      setFailed(String(e))
    }
    await refresh()
  }

  return (
    <section className="flex flex-col gap-3">
      <h2 className="text-lg font-medium">Doors and corners</h2>
      <Problem>{failed ?? error}</Problem>
      {list && <Controls running={list.running} run={run} />}
      {list?.recordings.map((r) => (
        <Result
          key={r.id}
          recording={r}
          running={r.id === list.running?.id}
          onDelete={() => void run(() => api.deleteRecording(r.id))}
        />
      ))}
    </section>
  )
}

function Controls({
  running,
  run,
}: {
  running: List['running']
  run: (act: () => Promise<void>) => Promise<void>
}) {
  const [minutes, setMinutes] = useState(60)
  return (
    <div className="flex flex-col gap-3 rounded-xl border bg-card p-4 text-sm">
      <p className="text-muted-foreground">{status(running)}</p>
      <div className="flex flex-wrap items-center gap-2">
        <Button disabled={running?.looking} onClick={() => void run(api.laggingNow)}>
          It’s lagging now
        </Button>
        {running ? (
          <Button variant="outline" onClick={() => void run(api.stopRecording)}>
            Stop recording
          </Button>
        ) : (
          <>
            <Button variant="outline" onClick={() => void run(() => api.startRecording(minutes))}>
              Start recording
            </Button>
            <label className="flex items-center gap-2 text-muted-foreground">
              for
              <select
                className="h-8 rounded-lg border bg-card px-2 text-foreground"
                value={minutes}
                onChange={(e) => setMinutes(Number(e.target.value))}
              >
                {LIMITS.map((l) => (
                  <option key={l.minutes} value={l.minutes}>
                    {l.label}
                  </option>
                ))}
              </select>
            </label>
          </>
        )}
      </div>
    </div>
  )
}

function status(running: List['running']): string {
  if (!running) {
    return 'Press “It’s lagging now” while your PC feels slow, and keep using it for a minute. For lag that comes and goes, start recording first.'
  }
  const time = `Recording: ${formatTime(running.ms)} of ${formatTime(running.limit_ms)}.`
  return running.looking
    ? `${time} Looking for the cause. Keep using your PC, and move the mouse if that’s what lags.`
    : `${time} Press “It’s lagging now” when it happens.`
}

function Result({
  recording: r,
  running,
  onDelete,
}: {
  recording: Recording
  running: boolean
  onDelete: () => void
}) {
  const [asked, setAsked] = useState(false)
  const started = new Date(r.id).toLocaleString(undefined, {
    dateStyle: 'medium',
    timeStyle: 'short',
  })
  return (
    <article className="rounded-xl border bg-card text-sm">
      <header className="flex min-h-12 items-center gap-4 px-4 py-2">
        <h3 className="min-w-0 flex-1 truncate font-medium">{started}</h3>
        <span className="text-muted-foreground tabular-nums">{formatTime(r.ms)}</span>
        {!running && (
          <Button
            variant={asked ? 'destructive' : 'outline'}
            size="sm"
            aria-label={asked ? `Really delete ${started}` : `Delete ${started}`}
            onClick={() => (asked ? onDelete() : setAsked(true))}
            onBlur={() => setAsked(false)}
          >
            {asked ? 'Really delete?' : 'Delete'}
          </Button>
        )}
      </header>
      {r.error && <p className="border-t px-4 py-3">It can’t be read: {r.error}</p>}
      {!r.error && r.zones.length === 0 && (
        <p className="border-t px-4 py-3 text-muted-foreground">Nothing stood out.</p>
      )}
      {r.zones.map((z) => (
        <SlowZone key={z.from_ms} zone={z} />
      ))}
    </article>
  )
}

function SlowZone({ zone: z }: { zone: Zone }) {
  return (
    <div className="flex flex-col gap-2 border-t px-4 py-3">
      <p className="text-xs text-muted-foreground tabular-nums">
        {formatTime(z.from_ms)} to {formatTime(z.to_ms)}
        {z.mark_ms !== null && `, lagging at ${formatTime(z.mark_ms)}`}
      </p>
      {z.findings.length === 0 && <p>Nothing stood out.</p>}
      {z.findings.map((f) => (
        <div key={f.title}>
          <p className="font-medium">
            <span className={f.likely ? 'text-warning' : 'text-muted-foreground'}>
              {f.likely ? 'Likely' : 'Possibly'}:
            </span>{' '}
            {f.title}
          </p>
          <p className="text-muted-foreground">{f.evidence}</p>
          <p>{f.next}</p>
        </div>
      ))}
      <p className="text-xs text-muted-foreground">{z.summary}</p>
    </div>
  )
}
