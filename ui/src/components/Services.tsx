import { useCallback, useEffect, useState } from 'react'

import { api, type Service } from '@/api'
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from '@/components/ui/alert-dialog'
import { Button } from '@/components/ui/button'
import { Empty, EmptyDescription, EmptyHeader, EmptyTitle } from '@/components/ui/empty'
import { formatAge, formatMemory, shortPath } from '@/lib/format'

const REFRESH_MS = 3000

const nameOf = (s: Service) => s.label ?? s.runtime

/** The running dev servers and tools, kept up to date while the window is open. */
export function Services() {
  const [services, setServices] = useState<Service[] | null>(null)
  /** When the list was read, to work out ages. */
  const [now, setNow] = useState(0)
  const [error, setError] = useState<string | null>(null)
  const [stopping, setStopping] = useState<Service | null>(null)

  const refresh = useCallback(
    () =>
      api.listServices().then(
        (found) => {
          setServices(found)
          setNow(Date.now())
        },
        (e: unknown) => setError(String(e)),
      ),
    [],
  )

  useEffect(() => {
    void refresh()
    const timer = setInterval(() => {
      if (!document.hidden) void refresh()
    }, REFRESH_MS)
    return () => clearInterval(timer)
  }, [refresh])

  const stop = async (service: Service) => {
    setStopping(null)
    setError(null)
    try {
      await api.stopService(service.id)
    } catch (e) {
      setError(`Couldn’t stop ${nameOf(service)}: ${String(e)}`)
    }
    await refresh()
  }

  const servers = services?.filter((s) => s.listening.length > 0) ?? []
  const tools = services?.filter((s) => s.listening.length === 0) ?? []

  return (
    <main className="flex h-full flex-col gap-5 overflow-y-auto p-5">
      <h1 className="text-lg font-medium">Services</h1>
      {error && (
        <p role="alert" className="rounded-lg border border-destructive/40 px-3 py-2 text-sm">
          {error}
        </p>
      )}
      {services?.length === 0 && (
        <Empty>
          <EmptyHeader>
            <EmptyTitle>Nothing running</EmptyTitle>
            <EmptyDescription>
              Dev servers and tools show up here, whoever started them.
            </EmptyDescription>
          </EmptyHeader>
        </Empty>
      )}
      <Group title="Servers" services={servers} now={now} onStop={setStopping} />
      <Group title="Background tools" services={tools} now={now} onStop={setStopping} />
      <StopDialog service={stopping} onCancel={() => setStopping(null)} onStop={stop} />
    </main>
  )
}

function Group({
  title,
  services,
  now,
  onStop,
}: {
  title: string
  services: Service[]
  now: number
  onStop: (service: Service) => void
}) {
  if (services.length === 0) return null
  return (
    <section className="flex flex-col gap-2">
      <h2 className="text-sm text-muted-foreground">
        {title} ({services.length})
      </h2>
      <ul className="divide-y rounded-xl border bg-card">
        {services.map((s) => (
          <Row key={s.id} service={s} now={now} onStop={onStop} />
        ))}
      </ul>
    </section>
  )
}

function Row({
  service: s,
  now,
  onStop,
}: {
  service: Service
  now: number
  onStop: (service: Service) => void
}) {
  return (
    <li className="flex items-center gap-4 px-4 py-2.5 text-sm">
      <div className="min-w-0 flex-1">
        <p className="flex items-baseline gap-2">
          <span className="truncate font-medium">{nameOf(s)}</span>
          {s.listening.map((port) => (
            <span key={port} className="font-mono text-xs text-primary">
              :{port}
            </span>
          ))}
        </p>
        <p className="truncate text-xs text-muted-foreground" title={s.folder ?? undefined}>
          {s.runtime} {s.pid}
          {s.folder && ` · ${shortPath(s.folder)}`}
        </p>
      </div>
      <span className="w-16 text-right text-muted-foreground tabular-nums">
        {formatAge(now - s.started)}
      </span>
      <span className="w-16 text-right text-muted-foreground tabular-nums">
        {formatMemory(s.private_bytes)}
      </span>
      <Button
        variant="outline"
        size="sm"
        aria-label={`Stop ${nameOf(s)}`}
        onClick={() => onStop(s)}
      >
        Stop
      </Button>
    </li>
  )
}

function StopDialog({
  service,
  onCancel,
  onStop,
}: {
  service: Service | null
  onCancel: () => void
  onStop: (service: Service) => Promise<void>
}) {
  if (!service) return null
  const { descendants } = service
  return (
    <AlertDialog open onOpenChange={(open) => !open && onCancel()}>
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogTitle>Stop {nameOf(service)}?</AlertDialogTitle>
          <AlertDialogDescription>
            {descendants > 0 &&
              `This also stops ${descendants === 1 ? 'a process' : `${descendants} processes`} it started. `}
            It ends right away, so anything it hasn’t saved is lost.
          </AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel>Cancel</AlertDialogCancel>
          <AlertDialogAction variant="destructive" onClick={() => void onStop(service)}>
            Stop
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  )
}
